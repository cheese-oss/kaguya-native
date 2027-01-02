//! LINK6/LINK4/LINK5 and legacy LINK archive parsing, encryption and extraction.

use std::borrow::Cow;
use std::fs::File;
use std::io::{Cursor, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::Arc;

use encoding_rs::SHIFT_JIS;

use crate::alp::encrypted_blocks;
use crate::binary::{
    Diagnostic, KaguyaError, Result, decode_ansi, decode_utf16le, format_error, read_u32_at,
    slice_at, truncated_error, unsupported_error, warn,
};
use crate::compression::{MAX_UNPACKED_SIZE, unpack_bmr};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryTimestamp {
    pub year: u16,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
}

fn parse_timestamp(data: &[u8], offset: usize) -> Result<EntryTimestamp> {
    let b = slice_at(data, offset, 7, "entry timestamp")?;
    Ok(EntryTimestamp {
        year: u16::from_le_bytes([b[0], b[1]]),
        month: b[2],
        day: b[3],
        hour: b[4],
        minute: b[5],
        second: b[6],
    })
}

const FLAG_STORED: u16 = 0;
const FLAG_PACKED: u16 = 2;
const FLAG_ENCRYPTED: u16 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArchiveEntry {
    pub index: usize,
    pub name: String,
    pub name_raw: Vec<u8>,
    pub offset: usize,
    pub entry_size: usize,
    pub flags: u16,
    pub timestamp: Option<EntryTimestamp>,
    pub data_offset: usize,
    pub payload_size: usize,
    data: EntryData,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum EntryData {
    Memory(Vec<u8>),
    /// Read from this archive file when needed.
    File(Arc<Path>),
}

impl ArchiveEntry {
    /// Entries with any flag other than stored, packed or encrypted are
    /// refused when opened.
    fn check_flag(&self) -> Result<()> {
        if matches!(self.flags, FLAG_STORED | FLAG_PACKED | FLAG_ENCRYPTED) {
            return Ok(());
        }
        Err(unsupported_error(format!(
            "archive entry {:?} has the unsupported flag {}",
            self.name, self.flags
        )))
    }

    /// The stored payload, still compressed or encrypted as flagged.
    pub fn read(&self) -> Result<Cow<'_, [u8]>> {
        self.read_prefix(usize::MAX)
    }

    /// At most the first `limit` bytes of the stored payload.
    pub fn read_prefix(&self, limit: usize) -> Result<Cow<'_, [u8]>> {
        self.check_flag()?;
        let size = self.payload_size.min(limit);
        match &self.data {
            EntryData::Memory(data) => Ok(Cow::Borrowed(&data[..size])),
            EntryData::File(path) => {
                let mut data = vec![0; size];
                File::open(path)
                    .and_then(|mut file| {
                        file.seek(SeekFrom::Start(self.data_offset as u64))?;
                        file.read_exact(&mut data)
                    })
                    .map_err(|exc| {
                        KaguyaError::Io(format!(
                            "could not read entry {:?} from {}: {exc}",
                            self.name,
                            path.display()
                        ))
                    })?;
                Ok(Cow::Owned(data))
            }
        }
    }

    pub fn compressed(&self) -> bool {
        self.flags == FLAG_PACKED
    }

    pub fn encrypted(&self) -> bool {
        self.flags == FLAG_ENCRYPTED
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Archive {
    pub format: String,
    pub archive_label: Option<String>,
    pub archive_label_raw: Option<Vec<u8>>,
    pub entries: Vec<ArchiveEntry>,
    pub diagnostics: Vec<Diagnostic>,
    pub trailing: Vec<u8>,
    pub header_reserved: Option<u16>,
    pub header_prefix: Vec<u8>,
    pub end_marker_offset: Option<usize>,
    pub data_length: usize,
}

impl Archive {
    pub fn find_entries(&self, name: &str) -> Vec<&ArchiveEntry> {
        self.entries.iter().filter(|e| e.name == name).collect()
    }

    pub fn extract_entry(
        &self,
        entry_index: usize,
        key: Option<&[u8]>,
        diagnostics: &mut Vec<Diagnostic>,
        max_bmr_output: usize,
    ) -> Result<Vec<u8>> {
        extract_entry(self, entry_index, key, diagnostics, max_bmr_output)
    }

    pub fn extract_entry_default(&self, entry_index: usize, key: Option<&[u8]>) -> Result<Vec<u8>> {
        let mut diagnostics = Vec::new();
        self.extract_entry(entry_index, key, &mut diagnostics, MAX_UNPACKED_SIZE)
    }
}

/// An archive being listed. Without a path the payloads are copied into the
/// entries, otherwise they are skipped.
struct Input<R> {
    reader: R,
    len: usize,
    path: Option<Arc<Path>>,
}

impl<R: Read + Seek> Input<R> {
    /// `size` bytes at `offset`; the caller has checked the range against `len`.
    fn at(&mut self, offset: usize, size: usize) -> Result<Vec<u8>> {
        let mut data = vec![0; size];
        self.reader.seek(SeekFrom::Start(offset as u64))?;
        self.reader.read_exact(&mut data)?;
        Ok(data)
    }

    fn entry_data(&mut self, offset: usize, size: usize) -> Result<EntryData> {
        Ok(match &self.path {
            Some(path) => EntryData::File(Arc::clone(path)),
            None => EntryData::Memory(self.at(offset, size)?),
        })
    }
}

fn parse_link6<R: Read + Seek>(
    input: &mut Input<R>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Archive> {
    let header = input.at(0, input.len.min(8))?;
    slice_at(&header, 0, 8, "LINK6 header")?;
    let reserved = u16::from_le_bytes([header[5], header[6]]);
    let name_len = header[7] as usize;
    let name_start = 8usize;
    let name_end = name_start
        .checked_add(name_len)
        .ok_or_else(|| truncated_error("LINK6 archive name extends past EOF"))?;
    if name_end > input.len {
        return Err(truncated_error("LINK6 archive name extends past EOF"));
    }
    let name_raw = input.at(name_start, name_len)?;
    if name_raw.iter().any(|&b| b >= 0x80) {
        diagnostics.push(warn(
            "link6.non_ascii_archive_label",
            "LINK6 archive name contains non-ASCII bytes; decoded as CP932",
            Some(8),
        ));
    }
    let archive_label = decode_ansi(&name_raw, "LINK6 archive name")?;
    let mut entries = Vec::new();
    let mut pos = name_end;
    let end_offset;
    let trailing;
    loop {
        if pos + 4 > input.len {
            return Err(truncated_error(format!(
                "LINK6 archive ended at 0x{pos:X} without a zero end marker"
            )));
        }
        let entry_size = read_u32_at(&input.at(pos, 4)?, 0, "LINK6 chunk size")? as usize;
        if entry_size == 0 {
            end_offset = pos;
            if input.len > pos + 4 {
                return Err(format_error(format!(
                    "LINK6 archive has {} trailing bytes after end marker at 0x{:X}",
                    input.len - (pos + 4),
                    pos + 4
                )));
            }
            trailing = Vec::new();
            break;
        }
        if entry_size < 0x0F {
            return Err(format_error(format!(
                "LINK6 chunk size 0x{entry_size:X} at 0x{pos:X} is smaller than header"
            )));
        }
        let chunk_end = pos
            .checked_add(entry_size)
            .ok_or_else(|| truncated_error(format!("LINK6 chunk at 0x{pos:X} extends past EOF")))?;
        if chunk_end > input.len {
            return Err(truncated_error(format!(
                "LINK6 chunk at 0x{pos:X} extends past EOF"
            )));
        }
        let head = input.at(pos, 0x0F)?;
        let flags = u16::from_le_bytes([head[4], head[5]]);
        let timestamp = parse_timestamp(&head, 6)?;
        let name_bytes_len = u16::from_le_bytes([head[0x0D], head[0x0E]]) as usize;
        if 0x0Fusize
            .checked_add(name_bytes_len)
            .map(|v| v > entry_size)
            .unwrap_or(true)
        {
            return Err(format_error(format!(
                "LINK6 chunk at 0x{pos:X} name length {name_bytes_len} exceeds chunk"
            )));
        }
        if name_bytes_len % 2 != 0 {
            return Err(format_error(format!(
                "LINK6 chunk at 0x{pos:X} has odd UTF-16LE name byte length {name_bytes_len}"
            )));
        }
        let entry_name_raw = input.at(pos + 0x0F, name_bytes_len)?;
        let name = decode_utf16le(&entry_name_raw, "LINK6 entry name")?;
        let data_offset = pos + 0x0F + name_bytes_len;
        let payload_size = entry_size - 0x0F - name_bytes_len;
        if !matches!(flags, FLAG_STORED | FLAG_PACKED | FLAG_ENCRYPTED) {
            diagnostics.push(warn(
                "link.unknown_flags",
                format!("LINK6 entry {name:?} has unknown flags 0x{flags:04X}"),
                Some(pos + 4),
            ));
        }
        entries.push(ArchiveEntry {
            index: entries.len(),
            name,
            name_raw: entry_name_raw,
            offset: pos,
            entry_size,
            flags,
            timestamp: Some(timestamp),
            data_offset,
            payload_size,
            data: input.entry_data(data_offset, payload_size)?,
        });
        pos += entry_size;
    }
    Ok(Archive {
        format: "LINK6".into(),
        archive_label: Some(archive_label),
        archive_label_raw: Some(name_raw),
        entries,
        diagnostics: diagnostics.clone(),
        trailing,
        header_reserved: Some(reserved),
        header_prefix: Vec::new(),
        end_marker_offset: Some(end_offset),
        data_length: input.len,
    })
}

fn parse_link45<R: Read + Seek>(
    input: &mut Input<R>,
    version: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Archive> {
    if input.len < 0x0A {
        return Err(truncated_error(format!("truncated LINK{version} header")));
    }
    let prefix = input.at(0, 0x0A)?;
    let mut entries = Vec::new();
    let mut pos = 0x0A;
    let end_offset;
    let trailing;
    loop {
        if pos + 4 > input.len {
            return Err(truncated_error(format!(
                "LINK{version} archive ended at 0x{pos:X} without a zero end marker"
            )));
        }
        let entry_size = read_u32_at(&input.at(pos, 4)?, 0, "chunk size")? as usize;
        if entry_size == 0 {
            end_offset = pos;
            trailing = input.at(pos + 4, input.len - (pos + 4))?;
            if !trailing.is_empty() {
                diagnostics.push(warn(
                    "link.trailing_after_end_marker",
                    format!(
                        "LINK{version} archive has {} trailing bytes after end marker",
                        trailing.len()
                    ),
                    Some(pos + 4),
                ));
            }
            break;
        }
        if entry_size < 0x10 {
            return Err(format_error(format!(
                "LINK{version} chunk size 0x{entry_size:X} at 0x{pos:X} is too small"
            )));
        }
        let chunk_end = pos.checked_add(entry_size).ok_or_else(|| {
            truncated_error(format!("LINK{version} chunk at 0x{pos:X} extends past EOF"))
        })?;
        if chunk_end > input.len {
            return Err(truncated_error(format!(
                "LINK{version} chunk at 0x{pos:X} extends past EOF"
            )));
        }
        let head = input.at(pos, 0x10)?;
        let flags = u16::from_le_bytes([head[4], head[5]]);
        let timestamp = parse_timestamp(&head, 6)?;
        let name_len = head[0x0D] as usize;
        if 0x10usize
            .checked_add(name_len)
            .map(|v| v > entry_size)
            .unwrap_or(true)
        {
            return Err(format_error(format!(
                "LINK{version} chunk at 0x{pos:X} name length {name_len} exceeds chunk"
            )));
        }
        let name_raw = input.at(pos + 0x10, name_len)?;
        let name = decode_ansi(&name_raw, &format!("LINK{version} entry name"))?;
        let data_offset = pos + 0x10 + name_len;
        let payload_size = entry_size - 0x10 - name_len;
        if !matches!(flags, FLAG_STORED | FLAG_PACKED | FLAG_ENCRYPTED) {
            diagnostics.push(warn(
                "link.unknown_flags",
                format!("LINK{version} entry {name:?} has unknown flags 0x{flags:04X}"),
                Some(pos + 4),
            ));
        }
        entries.push(ArchiveEntry {
            index: entries.len(),
            name,
            name_raw,
            offset: pos,
            entry_size,
            flags,
            timestamp: Some(timestamp),
            data_offset,
            payload_size,
            data: input.entry_data(data_offset, payload_size)?,
        });
        pos += entry_size;
    }
    diagnostics.push(warn(
        "link45.layout_notes",
        format!("LINK{version} reserved header/name bytes are treated as opaque"),
        Some(0),
    ));
    Ok(Archive {
        format: format!("LINK{version}"),
        archive_label: None,
        archive_label_raw: None,
        entries,
        diagnostics: diagnostics.clone(),
        trailing,
        header_reserved: None,
        header_prefix: prefix,
        end_marker_offset: Some(end_offset),
        data_length: input.len,
    })
}

fn parse_legacy<R: Read + Seek>(
    input: &mut Input<R>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Archive> {
    if input.len < 0x0C {
        return Err(truncated_error("truncated legacy LINK archive header"));
    }
    let header = input.at(0, 0x0C)?;
    let count = read_u32_at(&header, 4, "legacy LINK entry count")? as usize;
    let name_block_size = read_u32_at(&header, 8, "legacy LINK name block size")? as usize;
    let names_start = 0x0Cusize;
    let names_end = names_start
        .checked_add(name_block_size)
        .ok_or_else(|| truncated_error("legacy LINK name block extends past EOF"))?;
    if names_end > input.len {
        return Err(truncated_error("legacy LINK name block extends past EOF"));
    }
    if count > name_block_size {
        return Err(format_error(format!(
            "legacy LINK entry count {count} exceeds name block size {name_block_size}"
        )));
    }
    let table_offset = names_end;
    if count > (input.len - table_offset) / 8 {
        return Err(truncated_error("legacy LINK table extends past EOF"));
    }
    let block = input.at(names_start, name_block_size)?;
    let mut names = Vec::new();
    let mut cursor = names_start;
    for i in 0..count {
        let rest = &block[cursor - names_start..];
        let len = rest.iter().position(|&b| b == 0).ok_or_else(|| {
            format_error(format!("legacy LINK name {i} is missing NUL terminator"))
        })?;
        names.push(decode_ansi(
            &rest[..len],
            &format!("legacy LINK entry name {i}"),
        )?);
        cursor += len + 1;
    }
    if cursor < names_end {
        diagnostics.push(warn(
            "link.legacy_name_block_padding",
            format!(
                "legacy LINK name block has {} unused bytes",
                names_end - cursor
            ),
            Some(cursor),
        ));
    }
    let table = input.at(table_offset, count * 8)?;
    let mut entries = Vec::new();
    for (i, name) in names.iter().enumerate() {
        let offset = read_u32_at(&table, i * 8, "legacy LINK entry offset")? as usize;
        let size = read_u32_at(&table, i * 8 + 4, "legacy LINK entry size")? as usize;
        let end = offset
            .checked_add(size)
            .ok_or_else(|| truncated_error(format!("legacy LINK entry {name:?} range overflow")))?;
        if offset > input.len || end > input.len {
            return Err(truncated_error(format!(
                "legacy LINK entry {name:?} range [0x{offset:X}, 0x{end:X}) extends past EOF"
            )));
        }
        let (encoded, _, _) = SHIFT_JIS.encode(name);
        entries.push(ArchiveEntry {
            index: i,
            name: name.clone(),
            name_raw: encoded.into_owned(),
            offset,
            entry_size: size,
            flags: 0,
            timestamp: None,
            data_offset: offset,
            payload_size: size,
            data: input.entry_data(offset, size)?,
        });
    }
    let table_end = table_offset + count * 8;
    let payload_end = entries
        .iter()
        .map(|e| e.offset + e.payload_size)
        .chain(std::iter::once(table_end))
        .max()
        .unwrap_or(table_end);
    let trailing = if payload_end <= input.len {
        input.at(payload_end, input.len - payload_end)?
    } else {
        Vec::new()
    };
    if !trailing.is_empty() {
        diagnostics.push(warn(
            "link.trailing_after_index",
            format!(
                "legacy LINK archive has {} trailing bytes after indexed data",
                trailing.len()
            ),
            Some(payload_end),
        ));
    }
    diagnostics.push(warn(
        "link.legacy_layout_unknown",
        "legacy/low-version LINK index layout is only a best-effort approximation",
        Some(0),
    ));
    Ok(Archive {
        format: "LEGACY".into(),
        archive_label: None,
        archive_label_raw: None,
        entries,
        diagnostics: diagnostics.clone(),
        trailing,
        header_reserved: None,
        header_prefix: header[..4].to_vec(),
        end_marker_offset: Some(table_end),
        data_length: input.len,
    })
}

/// Parse an archive held in memory; the entries keep copies of their payloads.
pub fn parse_archive(data: &[u8]) -> Result<Archive> {
    parse_input(Input {
        reader: Cursor::new(data),
        len: data.len(),
        path: None,
    })
}

/// List the archive file at `path`, read through `reader`, without reading the
/// payloads. The entries read them from `path` when asked.
pub fn list_archive<R: Read + Seek>(mut reader: R, path: &Path) -> Result<Archive> {
    let len = reader.seek(SeekFrom::End(0))?;
    parse_input(Input {
        reader,
        len: usize::try_from(len).map_err(|_| format_error("archive is too large"))?,
        path: Some(std::path::absolute(path)?.into()),
    })
}

fn parse_input<R: Read + Seek>(mut input: Input<R>) -> Result<Archive> {
    if input.len < 5 {
        return Err(truncated_error(
            "archive data is too short for a LINK signature",
        ));
    }
    let magic = input.at(0, 5)?;
    if &magic[..4] != b"LINK" {
        return Err(format_error(format!("bad archive magic: {:?}", &magic[..4])));
    }
    let mut diagnostics = Vec::new();
    let version_byte = magic[4];
    match version_byte {
        b'6' => parse_link6(&mut input, &mut diagnostics),
        b'4' | b'5' => {
            let version = (version_byte as char).to_string();
            parse_link45(&mut input, &version, &mut diagnostics)
        }
        _ => {
            diagnostics.push(warn(
                "link.version_fallback",
                format!(
                    "LINK version byte {:?} uses legacy fallback layout",
                    &magic[4..5]
                ),
                Some(4),
            ));
            parse_legacy(&mut input, &mut diagnostics)
        }
    }
}

/// Decrypt one block in place. Whole groups of four bytes take the key in
/// order, the bytes left over take the following key bytes in reverse order.
/// The same call encrypts.
pub fn decrypt_block(block: &mut [u8], key: &[u8]) -> Result<()> {
    if key.is_empty() || key.len() % 32 != 0 {
        return Err(format_error(format!(
            "the picture key has {} bytes; its length must be a multiple of 32",
            key.len()
        )));
    }
    let whole = block.len() / 4 * 4;
    let (groups, rest) = block.split_at_mut(whole);
    for (byte, k) in groups.iter_mut().zip(key.iter().cycle()) {
        *byte ^= k;
    }
    let count = rest.len();
    for (j, byte) in rest.iter_mut().enumerate() {
        *byte ^= key[(whole + count - 1 - j) % key.len()];
    }
    Ok(())
}

fn unknown_encrypted_ranges_warning(payload: &[u8]) -> Diagnostic {
    warn(
        "link.encrypted_ranges_unknown",
        format!(
            "flagged payload begins {:?}, neither a picture nor an animation; left unchanged",
            String::from_utf8_lossy(&payload[..payload.len().min(4)])
        ),
        None,
    )
}

/// Decrypt the payload of a flagged entry. `animations` says whether the
/// archive is one whose animations are encrypted (LINK5 and LINK6). A payload
/// that is neither a picture nor such an animation is returned unchanged.
pub fn decrypt_payload(
    mut payload: Vec<u8>,
    key: &[u8],
    animations: bool,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<u8>> {
    let Some(blocks) = encrypted_blocks(&payload, animations)? else {
        diagnostics.push(unknown_encrypted_ranges_warning(&payload));
        return Ok(payload);
    };
    for block in blocks {
        decrypt_block(&mut payload[block], key)?;
    }
    Ok(payload)
}

pub fn extract_entry(
    archive: &Archive,
    entry_index: usize,
    key: Option<&[u8]>,
    diagnostics: &mut Vec<Diagnostic>,
    max_bmr_output: usize,
) -> Result<Vec<u8>> {
    let entry = archive.entries.get(entry_index).ok_or_else(|| {
        KaguyaError::Value(format!("archive entry index out of range: {entry_index}"))
    })?;
    entry.check_flag()?;
    if entry.encrypted() {
        let mut payload = entry.read()?.into_owned();
        let animations = matches!(archive.format.as_str(), "LINK5" | "LINK6");
        let Some(blocks) = encrypted_blocks(&payload, animations)? else {
            diagnostics.push(unknown_encrypted_ranges_warning(&payload));
            return Ok(payload);
        };
        let key = key.ok_or_else(|| {
            KaguyaError::MissingKey(format!(
                "archive entry {:?} is encrypted; supply params picture key or a key",
                entry.name
            ))
        })?;
        for block in blocks {
            decrypt_block(&mut payload[block], key)?;
        }
        return Ok(payload);
    }
    let payload = entry.read()?;
    if entry.compressed() {
        unpack_bmr(&payload, max_bmr_output, diagnostics)
    } else {
        Ok(payload.into_owned())
    }
}
