//! Original build-D (new-family v5.8) save slot `.dat` / `.bmp` formats.
//!
//! The `.dat` file holds a 32-byte engine banner, a timestamp, and two
//! variable-length blocks (metadata/thumbnail and script state). The `.bmp`
//! beside it is a 294x166 24-bit thumbnail.
//! The 32-byte engine banner is title-specific opaque data and is always
//! supplied by the caller (or discovered from an existing compatible save);
//! this module never embeds or hardcodes a title banner.

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::UNIX_EPOCH;

use encoding_rs::SHIFT_JIS;
use serde_json::{Value, json};

use crate::binary::{ByteReader, Result, format_error, json_hex, truncated_error};
use crate::persistence::SlotFamily;
use crate::render::FrameBuffer;

pub const ORIGINAL_SAVE_BANNER_LEN: usize = 32;
pub const ORIGINAL_SAVE_BLOCK1_LEN: usize = 2056;
pub const ORIGINAL_SAVE_VARIABLE_COUNT: usize = 512;
pub const ORIGINAL_SAVE_MAX_STRING_BYTES: usize = 4096;
pub const ORIGINAL_SAVE_NORMAL_MAX_PAGE: u32 = 50;
pub const ORIGINAL_SAVE_NORMAL_SLOTS_PER_PAGE: u32 = 8;
pub const ORIGINAL_SAVE_QUICK_AUTO_MAX_SLOTS: u32 = 8;
pub const ORIGINAL_SAVE_NORMAL_MAX_SLOT: u32 =
    ORIGINAL_SAVE_NORMAL_MAX_PAGE * ORIGINAL_SAVE_NORMAL_SLOTS_PER_PAGE;
pub const ORIGINAL_SAVE_MAX_DAT_BYTES: u64 = 64 * 1024 * 1024;

/// Decode a 64-hex-character banner configuration value into 32 opaque bytes.
pub fn parse_original_banner_hex(text: &str) -> Result<[u8; ORIGINAL_SAVE_BANNER_LEN]> {
    let trimmed = text.trim();
    let bytes = trimmed.as_bytes();
    if bytes.len() != ORIGINAL_SAVE_BANNER_LEN * 2 {
        return Err(format_error(format!(
            "original save banner hex must be {} hex characters ({} bytes), got {} character(s)",
            ORIGINAL_SAVE_BANNER_LEN * 2,
            ORIGINAL_SAVE_BANNER_LEN,
            bytes.len()
        )));
    }
    let mut out = [0u8; ORIGINAL_SAVE_BANNER_LEN];
    for (index, pair) in bytes.chunks_exact(2).enumerate() {
        let s = std::str::from_utf8(pair)
            .map_err(|_| format_error("original save banner hex is not UTF-8"))?;
        out[index] = u8::from_str_radix(s, 16)
            .map_err(|_| format_error(format!("invalid original save banner hex byte {s:?}")))?;
    }
    Ok(out)
}

pub const ORIGINAL_BMP_WIDTH: i32 = 294;
pub const ORIGINAL_BMP_HEIGHT: i32 = 166;
pub const ORIGINAL_BMP_BITS_PER_PIXEL: u16 = 24;
pub const ORIGINAL_BMP_HEADER_SIZE: u32 = 54;
pub const ORIGINAL_BMP_DIB_SIZE: u32 = 40;
pub const ORIGINAL_BMP_PIXELS_PER_METER: i32 = 3780;
pub const ORIGINAL_BMP_STRIDE: usize = 884;
pub const ORIGINAL_BMP_FILE_SIZE: usize = 146_798;
pub const ORIGINAL_BMP_MAX_BYTES: u64 = 64 * 1024 * 1024;
pub const ORIGINAL_BMP_MAX_DIMENSION: i32 = crate::alp::MAX_IMAGE_DIM as i32;

/// CP932 decode tolerant policy used by existing persistence helpers.
pub fn decode_original_cp932(bytes: &[u8]) -> String {
    let (decoded, _) = SHIFT_JIS.decode_without_bom_handling(bytes);
    decoded.into_owned()
}

/// CP932 encode tolerant policy consistent with existing Link6 helpers.
/// Returns `(bytes, had_errors)` so callers can emit a diagnostic when needed.
pub fn encode_original_cp932(text: &str) -> (Vec<u8>, bool) {
    let (encoded, _, had_errors) = SHIFT_JIS.encode(text);
    (encoded.into_owned(), had_errors)
}

fn checked_u32_len(bytes: usize, what: &str) -> Result<u32> {
    u32::try_from(bytes).map_err(|_| format_error(format!("{what} length {bytes} exceeds u32")))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OriginalSlotLocation {
    pub family: SlotFamily,
    pub page: Option<u32>,
    pub slot: u32,
    pub logical_slot: u32,
}

/// Native logical slot N maps to original normal page `(N-1)/8+1`, row
/// `(N-1)%8+1` (1-based). Supports the full page 1..50 range.
pub fn original_normal_slot_location(native_slot: u32) -> Result<(u32, u32)> {
    if native_slot == 0 || native_slot > ORIGINAL_SAVE_NORMAL_MAX_SLOT {
        return Err(format_error(format!(
            "original normal slot {native_slot} is outside 1..={ORIGINAL_SAVE_NORMAL_MAX_SLOT}"
        )));
    }
    let index = native_slot - 1;
    Ok((
        index / ORIGINAL_SAVE_NORMAL_SLOTS_PER_PAGE + 1,
        index % ORIGINAL_SAVE_NORMAL_SLOTS_PER_PAGE + 1,
    ))
}

pub fn original_slot_location(family: SlotFamily, slot: u32) -> Result<OriginalSlotLocation> {
    match family {
        SlotFamily::Normal => {
            let (page, row) = original_normal_slot_location(slot)?;
            Ok(OriginalSlotLocation {
                family,
                page: Some(page),
                slot: row,
                logical_slot: slot,
            })
        }
        SlotFamily::Quick | SlotFamily::Auto => {
            if slot == 0 || slot > ORIGINAL_SAVE_QUICK_AUTO_MAX_SLOTS {
                return Err(format_error(format!(
                    "original {} slot {slot} is outside 1..={ORIGINAL_SAVE_QUICK_AUTO_MAX_SLOTS}",
                    family.as_str()
                )));
            }
            Ok(OriginalSlotLocation {
                family,
                page: None,
                slot,
                logical_slot: slot,
            })
        }
    }
}

pub fn original_slot_stem(family: SlotFamily, slot: u32) -> Result<String> {
    let location = original_slot_location(family, slot)?;
    Ok(match family {
        SlotFamily::Normal => format!(
            "save{:04}_{:02}",
            location.page.unwrap_or(1),
            location.slot
        ),
        SlotFamily::Quick => format!("qsave{:02}", location.slot),
        SlotFamily::Auto => format!("asave{:02}", location.slot),
    })
}

pub fn original_slot_dat_filename(family: SlotFamily, slot: u32) -> Result<String> {
    Ok(format!("{}.dat", original_slot_stem(family, slot)?))
}

pub fn original_slot_bmp_filename(family: SlotFamily, slot: u32) -> Result<String> {
    Ok(format!("{}.bmp", original_slot_stem(family, slot)?))
}

/// Parse original `.dat` / `.bmp` filename stems. Both extensions
/// resolve to the same slot location.
pub fn parse_original_slot_filename(name: &str) -> Option<OriginalSlotLocation> {
    let lower = name.to_ascii_lowercase();
    let stem = lower
        .strip_suffix(".dat")
        .or_else(|| lower.strip_suffix(".bmp"))?;
    if let Some(rest) = stem.strip_prefix("save") {
        if rest.len() != 7 || rest.as_bytes()[4] != b'_' {
            return None;
        }
        let page_text = &rest[0..4];
        let slot_text = &rest[5..7];
        if !page_text.bytes().all(|b| b.is_ascii_digit())
            || !slot_text.bytes().all(|b| b.is_ascii_digit())
        {
            return None;
        }
        let page: u32 = page_text.parse().ok()?;
        let slot: u32 = slot_text.parse().ok()?;
        if page == 0
            || page > ORIGINAL_SAVE_NORMAL_MAX_PAGE
            || slot == 0
            || slot > ORIGINAL_SAVE_NORMAL_SLOTS_PER_PAGE
        {
            return None;
        }
        return Some(OriginalSlotLocation {
            family: SlotFamily::Normal,
            page: Some(page),
            slot,
            logical_slot: (page - 1) * ORIGINAL_SAVE_NORMAL_SLOTS_PER_PAGE + slot,
        });
    }
    for (prefix, family) in [
        ("qsave", SlotFamily::Quick),
        ("asave", SlotFamily::Auto),
    ] {
        if let Some(rest) = stem.strip_prefix(prefix) {
            if rest.len() != 2 || !rest.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let slot: u32 = rest.parse().ok()?;
            if slot == 0 || slot > ORIGINAL_SAVE_QUICK_AUTO_MAX_SLOTS {
                return None;
            }
            return Some(OriginalSlotLocation {
                family,
                page: None,
                slot,
                logical_slot: slot,
            });
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalSaveDat {
    pub banner: [u8; 32],
    pub seed: u32,
    pub title_raw: Vec<u8>,
    pub comment_raw: Vec<u8>,
    pub title: String,
    pub comment: String,
    pub script_index: u32,
    pub save_point_index: u32,
    pub variables: [i32; ORIGINAL_SAVE_VARIABLE_COUNT],
    pub command_ids: Vec<u32>,
}

impl OriginalSaveDat {
    pub fn display_caption(&self) -> &str {
        if !self.comment.is_empty() {
            &self.comment
        } else {
            &self.title
        }
    }

    pub fn from_text(
        banner: [u8; 32],
        seed: u32,
        title: &str,
        comment: &str,
        script_index: u32,
        save_point_index: u32,
        variables: &[i32],
        command_ids: Vec<u32>,
    ) -> Result<Self> {
        let (title_raw, _) = encode_original_cp932(title);
        let (comment_raw, _) = encode_original_cp932(comment);
        let mut padded = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
        for (index, value) in variables
            .iter()
            .take(ORIGINAL_SAVE_VARIABLE_COUNT)
            .enumerate()
        {
            padded[index] = *value;
        }
        Ok(Self {
            banner,
            seed,
            title: decode_original_cp932(&title_raw),
            comment: decode_original_cp932(&comment_raw),
            title_raw,
            comment_raw,
            script_index,
            save_point_index,
            variables: padded,
            command_ids,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "format": "original-build-d-save-dat-v1",
            "banner_hex": json_hex(&self.banner),
            "seed": self.seed,
            "seed_hex": format!("0x{:04X}", self.seed),
            "xor_key": self.seed & 0xFF,
            "title": self.title,
            "title_raw_hex": json_hex(&self.title_raw),
            "comment": self.comment,
            "comment_raw_hex": json_hex(&self.comment_raw),
            "script_index": self.script_index,
            "save_point_index": self.save_point_index,
            "variable_count": ORIGINAL_SAVE_VARIABLE_COUNT,
            "variables": self.variables.to_vec(),
            "resume_position_variable_54": self.variables[54],
            "command_count": self.command_ids.len(),
            "command_ids": self.command_ids,
            "checksum": Value::Null,
            "compatibility": "original build-D/newer v5.8 format; exact auto-save replay conversion and title-specific variable semantics remain unknown",
        })
    }
}

fn parse_nul_strings_block0(block: &[u8]) -> Result<(Vec<u8>, Vec<u8>)> {
    let find_nul = |slice: &[u8], what: &str| -> Result<usize> {
        slice
            .iter()
            .position(|byte| *byte == 0)
            .ok_or_else(|| truncated_error(format!("{what} is missing NUL terminator")))
    };
    let first_end = find_nul(block, "original save title string")?;
    if first_end > ORIGINAL_SAVE_MAX_STRING_BYTES {
        return Err(format_error(format!(
            "original save title exceeds {ORIGINAL_SAVE_MAX_STRING_BYTES}-byte safety limit"
        )));
    }
    let first = block[..first_end].to_vec();
    let rest = &block[first_end + 1..];
    let second_end = find_nul(rest, "original save comment string")?;
    if second_end > ORIGINAL_SAVE_MAX_STRING_BYTES {
        return Err(format_error(format!(
            "original save comment exceeds {ORIGINAL_SAVE_MAX_STRING_BYTES}-byte safety limit"
        )));
    }
    let second = rest[..second_end].to_vec();
    let consumed = first_end + 1 + second_end + 1;
    if consumed != block.len() {
        return Err(format_error(format!(
            "original save block0 has {} trailing byte(s) after two NUL-terminated strings",
            block.len().saturating_sub(consumed)
        )));
    }
    Ok((first, second))
}

fn xor_bytes(bytes: &mut [u8], key: u8) {
    if key != 0 {
        for byte in bytes {
            *byte ^= key;
        }
    }
}

/// Parse an original build-D `.dat`. When `expected_banner` is supplied it
/// must be exactly 32 bytes and must match the file banner or parsing fails.
pub fn parse_original_save_dat(data: &[u8], expected_banner: &[u8]) -> Result<OriginalSaveDat> {
    if expected_banner.len() != ORIGINAL_SAVE_BANNER_LEN {
        return Err(format_error(format!(
            "expected original save banner must be {ORIGINAL_SAVE_BANNER_LEN} bytes, got {}",
            expected_banner.len()
        )));
    }
    parse_original_save_dat_with_banner(data, Some(expected_banner))
}

/// Parse without comparing the opaque title banner (used for read-only
/// inspection/listing where caller did not supply a banner).
pub fn parse_original_save_dat_any_banner(data: &[u8]) -> Result<OriginalSaveDat> {
    parse_original_save_dat_with_banner(data, None)
}

pub fn parse_original_save_dat_with_banner(
    data: &[u8],
    expected_banner: Option<&[u8]>,
) -> Result<OriginalSaveDat> {
    if data.len() < 36 {
        return Err(truncated_error(format!(
            "original save .dat is too short ({} bytes; need at least 36)",
            data.len()
        )));
    }
    let mut banner = [0u8; ORIGINAL_SAVE_BANNER_LEN];
    banner.copy_from_slice(&data[..ORIGINAL_SAVE_BANNER_LEN]);
    if let Some(expected) = expected_banner {
        if expected.len() != ORIGINAL_SAVE_BANNER_LEN {
            return Err(format_error(format!(
                "expected original save banner must be {ORIGINAL_SAVE_BANNER_LEN} bytes, got {}",
                expected.len()
            )));
        }
        if banner.as_slice() != expected {
            return Err(format_error(
                "original save banner does not match the expected 32-byte engine banner",
            ));
        }
    }
    let seed = u32::from_le_bytes([data[32], data[33], data[34], data[35]]);
    let key = (seed & 0xFF) as u8;
    let mut reader = ByteReader::new(&data[36..], 36);
    let mut blocks: [Vec<u8>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for (index, block) in blocks.iter_mut().enumerate() {
        let length = reader.u32(&format!("original save block{index} length"))? as usize;
        if length > reader.remaining() {
            return Err(truncated_error(format!(
                "original save block{index} length {length} exceeds remaining {} byte(s)",
                reader.remaining()
            )));
        }
        let mut bytes = reader
            .read(length, &format!("original save block{index}"))?
            .to_vec();
        xor_bytes(&mut bytes, key);
        *block = bytes;
    }
    if !reader.eof() {
        return Err(format_error(format!(
            "original save .dat has {} trailing byte(s) after block2",
            reader.remaining()
        )));
    }

    let (title_raw, comment_raw) = parse_nul_strings_block0(&blocks[0])?;
    if blocks[1].len() != ORIGINAL_SAVE_BLOCK1_LEN {
        return Err(format_error(format!(
            "original save block1 length {} does not equal fixed {ORIGINAL_SAVE_BLOCK1_LEN}",
            blocks[1].len()
        )));
    }
    let mut block1 = ByteReader::new(&blocks[1], 0);
    let script_index = block1.u32("original save script_index")?;
    let save_point_index = block1.u32("original save save_point_index")?;
    let mut variables = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
    for (index, variable) in variables.iter_mut().enumerate() {
        *variable = block1.i32(&format!("original save variable[{index}]"))?;
    }
    if !block1.eof() {
        return Err(format_error(
            "original save block1 did not consume exactly 2056 bytes",
        ));
    }

    let mut block2 = ByteReader::new(&blocks[2], 0);
    let count = block2.u32("original save command id count")?;
    let expected_len = 4usize
        .checked_add((count as usize).checked_mul(4).ok_or_else(|| {
            format_error(format!("original save command count {count} length overflow"))
        })?)
        .ok_or_else(|| format_error(format!("original save command count {count} length overflow")))?;
    if blocks[2].len() != expected_len {
        return Err(format_error(format!(
            "original save block2 length {} does not match 4+4*{count}={expected_len}",
            blocks[2].len()
        )));
    }
    let mut command_ids = Vec::with_capacity(count as usize);
    for _ in 0..count {
        command_ids.push(block2.u32("original save command id")?);
    }
    if !block2.eof() {
        return Err(format_error(
            "original save block2 did not consume exactly declared count",
        ));
    }

    Ok(OriginalSaveDat {
        banner,
        seed,
        title: decode_original_cp932(&title_raw),
        comment: decode_original_cp932(&comment_raw),
        title_raw,
        comment_raw,
        script_index,
        save_point_index,
        variables,
        command_ids,
    })
}

pub fn encode_original_save_dat(dat: &OriginalSaveDat) -> Result<Vec<u8>> {
    if dat.title_raw.len() > ORIGINAL_SAVE_MAX_STRING_BYTES
        || dat.comment_raw.len() > ORIGINAL_SAVE_MAX_STRING_BYTES
    {
        return Err(format_error(format!(
            "original save title/comment exceeds {ORIGINAL_SAVE_MAX_STRING_BYTES}-byte safety limit"
        )));
    }
    if dat.title_raw.contains(&0) || dat.comment_raw.contains(&0) {
        return Err(format_error(
            "original save title/comment raw CP932 bytes must not contain interior NUL",
        ));
    }
    let mut block0 = Vec::with_capacity(dat.title_raw.len() + dat.comment_raw.len() + 2);
    block0.extend_from_slice(&dat.title_raw);
    block0.push(0);
    block0.extend_from_slice(&dat.comment_raw);
    block0.push(0);

    let mut block1 = Vec::with_capacity(ORIGINAL_SAVE_BLOCK1_LEN);
    block1.extend_from_slice(&dat.script_index.to_le_bytes());
    block1.extend_from_slice(&dat.save_point_index.to_le_bytes());
    for variable in &dat.variables {
        block1.extend_from_slice(&variable.to_le_bytes());
    }
    debug_assert_eq!(block1.len(), ORIGINAL_SAVE_BLOCK1_LEN);

    let count = u32::try_from(dat.command_ids.len())
        .map_err(|_| format_error("original save command id count exceeds u32"))?;
    let mut block2 = Vec::with_capacity(4 + dat.command_ids.len() * 4);
    block2.extend_from_slice(&count.to_le_bytes());
    for id in &dat.command_ids {
        block2.extend_from_slice(&id.to_le_bytes());
    }

    let key = (dat.seed & 0xFF) as u8;
    let mut out = Vec::with_capacity(
        36 + 12 + block0.len() + block1.len() + block2.len(),
    );
    out.extend_from_slice(&dat.banner);
    out.extend_from_slice(&dat.seed.to_le_bytes());
    for block in [&block0, &block1, &block2] {
        let length = checked_u32_len(block.len(), "original save block")?;
        out.extend_from_slice(&length.to_le_bytes());
        let mut encrypted = block.clone();
        xor_bytes(&mut encrypted, key);
        out.extend_from_slice(&encrypted);
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalBmp {
    pub width: i32,
    pub height: i32,
    pub top_down: bool,
    pub pixel_offset: u32,
    pub dib_size: u32,
    pub stride: usize,
    pub file_size_declared: u32,
    pub pixels_rgb: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OriginalBmpInfo {
    pub width: i32,
    pub height: i32,
    pub top_down: bool,
    pub pixel_offset: u32,
    pub dib_size: u32,
    pub stride: usize,
    pub file_size: usize,
}

impl OriginalBmpInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "width": self.width,
            "height": self.height,
            "height_sign": if self.top_down { -self.height } else { self.height },
            "top_down": self.top_down,
            "pixel_offset": self.pixel_offset,
            "dib_size": self.dib_size,
            "stride": self.stride,
            "bits_per_pixel": ORIGINAL_BMP_BITS_PER_PIXEL,
            "file_size": self.file_size,
        })
    }
}

impl OriginalBmp {
    pub fn info(&self, file_size: usize) -> OriginalBmpInfo {
        OriginalBmpInfo {
            width: self.width,
            height: self.height,
            top_down: self.top_down,
            pixel_offset: self.pixel_offset,
            dib_size: self.dib_size,
            stride: self.stride,
            file_size,
        }
    }

    pub fn to_frame_buffer(&self) -> Result<FrameBuffer> {
        let mut frame = FrameBuffer::new_with_clear(self.width, self.height, [0, 0, 0, 255])?;
        for (dst, rgb) in frame.rgba.chunks_exact_mut(4).zip(self.pixels_rgb.chunks_exact(3)) {
            dst[0] = rgb[0];
            dst[1] = rgb[1];
            dst[2] = rgb[2];
            dst[3] = 255;
        }
        Ok(frame)
    }
}

fn read_u16_le(data: &[u8], offset: usize, what: &str) -> Result<u16> {
    let slice = data
        .get(offset..offset + 2)
        .ok_or_else(|| truncated_error(format!("{what} truncated at offset {offset}")))?;
    Ok(u16::from_le_bytes([slice[0], slice[1]]))
}

fn read_u32_le(data: &[u8], offset: usize, what: &str) -> Result<u32> {
    let slice = data
        .get(offset..offset + 4)
        .ok_or_else(|| truncated_error(format!("{what} truncated at offset {offset}")))?;
    Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn read_i32_le(data: &[u8], offset: usize, what: &str) -> Result<i32> {
    Ok(read_u32_le(data, offset, what)? as i32)
}

/// Decode a standard Windows 24-bit uncompressed BMP (bottom-up or top-down).
pub fn parse_original_bmp(data: &[u8]) -> Result<OriginalBmp> {
    if data.len() < 54 {
        return Err(truncated_error(format!(
            "original BMP is too short ({} bytes; need at least 54-byte header)",
            data.len()
        )));
    }
    if &data[0..2] != b"BM" {
        return Err(format_error("original BMP missing BM signature"));
    }
    let file_size_declared = read_u32_le(data, 2, "BMP file size")?;
    let pixel_offset = read_u32_le(data, 10, "BMP pixel offset")?;
    let dib_size = read_u32_le(data, 14, "BMP DIB size")?;
    if dib_size < ORIGINAL_BMP_DIB_SIZE {
        return Err(format_error(format!(
            "original BMP DIB header size {dib_size} is smaller than 40"
        )));
    }
    let header_end = 14usize
        .checked_add(dib_size as usize)
        .ok_or_else(|| format_error("BMP header size overflow"))?;
    if header_end > data.len() {
        return Err(truncated_error(format!(
            "original BMP DIB header extends past EOF ({header_end} > {})",
            data.len()
        )));
    }
    let width = read_i32_le(data, 18, "BMP width")?;
    let raw_height = read_i32_le(data, 22, "BMP height")?;
    if width <= 0 || width > ORIGINAL_BMP_MAX_DIMENSION {
        return Err(format_error(format!(
            "original BMP width {width} is outside 1..={ORIGINAL_BMP_MAX_DIMENSION}"
        )));
    }
    if raw_height == 0 || raw_height == i32::MIN {
        return Err(format_error(format!(
            "original BMP height {raw_height} is invalid"
        )));
    }
    let top_down = raw_height < 0;
    let height = raw_height.abs();
    if height > ORIGINAL_BMP_MAX_DIMENSION {
        return Err(format_error(format!(
            "original BMP height {height} is outside 1..={ORIGINAL_BMP_MAX_DIMENSION}"
        )));
    }
    let planes = read_u16_le(data, 26, "BMP planes")?;
    let bpp = read_u16_le(data, 28, "BMP bpp")?;
    let compression = read_u32_le(data, 30, "BMP compression")?;
    if planes != 1 {
        return Err(format_error(format!(
            "original BMP planes {planes}, expected 1"
        )));
    }
    if bpp != ORIGINAL_BMP_BITS_PER_PIXEL {
        return Err(format_error(format!(
            "original BMP bpp {bpp}, expected {ORIGINAL_BMP_BITS_PER_PIXEL}"
        )));
    }
    if compression != 0 {
        return Err(format_error(format!(
            "original BMP compression {compression}, expected BI_RGB=0"
        )));
    }
    let pixel_offset_usize = pixel_offset as usize;
    if pixel_offset_usize < header_end {
        return Err(format_error(format!(
            "original BMP pixel offset {pixel_offset} overlaps header ending at {header_end}"
        )));
    }
    let width_usize = width as usize;
    let height_usize = height as usize;
    let row_bytes = width_usize
        .checked_mul(3)
        .ok_or_else(|| format_error("BMP row byte size overflow"))?;
    let stride = row_bytes
        .checked_add(3)
        .map(|v| (v / 4) * 4)
        .ok_or_else(|| format_error("BMP stride overflow"))?;
    let pixel_bytes = stride
        .checked_mul(height_usize)
        .ok_or_else(|| format_error("BMP pixel data size overflow"))?;
    let needed = pixel_offset_usize
        .checked_add(pixel_bytes)
        .ok_or_else(|| format_error("BMP total size overflow"))?;
    if needed > data.len() {
        return Err(truncated_error(format!(
            "original BMP declares {needed} bytes, file has {}",
            data.len()
        )));
    }
    let mut pixels_rgb = Vec::with_capacity(width_usize * height_usize * 3);
    for row in 0..height_usize {
        let src_row = if top_down {
            row
        } else {
            height_usize - 1 - row
        };
        let start = pixel_offset_usize + src_row * stride;
        let line = &data[start..start + row_bytes];
        for pixel in line.chunks_exact(3) {
            pixels_rgb.push(pixel[2]);
            pixels_rgb.push(pixel[1]);
            pixels_rgb.push(pixel[0]);
        }
    }
    Ok(OriginalBmp {
        width,
        height,
        top_down,
        pixel_offset,
        dib_size,
        stride,
        file_size_declared,
        pixels_rgb,
    })
}

/// Encode a standard bottom-up 24-bit BI_RGB BMP with 54-byte header.
pub fn encode_original_bmp_rgb(width: i32, height: i32, rgb_top_down: &[u8]) -> Result<Vec<u8>> {
    if width <= 0 || height <= 0 {
        return Err(format_error(format!(
            "BMP encode dimensions {width}x{height} must be positive"
        )));
    }
    let width_usize = width as usize;
    let height_usize = height as usize;
    let row_bytes = width_usize
        .checked_mul(3)
        .ok_or_else(|| format_error("BMP encode row size overflow"))?;
    let expected_rgb = row_bytes
        .checked_mul(height_usize)
        .ok_or_else(|| format_error("BMP encode pixel size overflow"))?;
    if rgb_top_down.len() != expected_rgb {
        return Err(format_error(format!(
            "BMP encode RGB length {} does not match {width}x{height}*3={expected_rgb}",
            rgb_top_down.len()
        )));
    }
    let stride = ((row_bytes + 3) / 4) * 4;
    let pixel_bytes = stride
        .checked_mul(height_usize)
        .ok_or_else(|| format_error("BMP encode stride overflow"))?;
    let file_size = (ORIGINAL_BMP_HEADER_SIZE as usize)
        .checked_add(pixel_bytes)
        .ok_or_else(|| format_error("BMP encode file size overflow"))?;
    let file_size_u32 = checked_u32_len(file_size, "BMP file")?;
    let mut out = Vec::with_capacity(file_size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&file_size_u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&ORIGINAL_BMP_HEADER_SIZE.to_le_bytes());
    out.extend_from_slice(&ORIGINAL_BMP_DIB_SIZE.to_le_bytes());
    out.extend_from_slice(&width.to_le_bytes());
    out.extend_from_slice(&height.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&ORIGINAL_BMP_BITS_PER_PIXEL.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&ORIGINAL_BMP_PIXELS_PER_METER.to_le_bytes());
    out.extend_from_slice(&ORIGINAL_BMP_PIXELS_PER_METER.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    debug_assert_eq!(out.len(), ORIGINAL_BMP_HEADER_SIZE as usize);
    for row in (0..height_usize).rev() {
        for x in 0..width_usize {
            let src = (row * width_usize + x) * 3;
            out.push(rgb_top_down[src + 2]);
            out.push(rgb_top_down[src + 1]);
            out.push(rgb_top_down[src]);
        }
        for _ in row_bytes..stride {
            out.push(0);
        }
    }
    debug_assert_eq!(out.len(), file_size);
    Ok(out)
}

pub fn encode_original_bmp_thumbnail_rgb(rgb_top_down: &[u8], width: i32, height: i32) -> Result<Vec<u8>> {
    if width <= 0 || height <= 0 {
        return Err(format_error("thumbnail source dimensions must be positive"));
    }
    let src_w = width as usize;
    let src_h = height as usize;
    if rgb_top_down.len() != src_w * src_h * 3 {
        return Err(format_error(format!(
            "thumbnail RGB length {} does not match {width}x{height}*3",
            rgb_top_down.len()
        )));
    }
    let dst_w = ORIGINAL_BMP_WIDTH as usize;
    let dst_h = ORIGINAL_BMP_HEIGHT as usize;
    let mut scaled = Vec::with_capacity(dst_w * dst_h * 3);
    for y in 0..dst_h {
        let sy = (y * src_h / dst_h).min(src_h - 1);
        for x in 0..dst_w {
            let sx = (x * src_w / dst_w).min(src_w - 1);
            let src = (sy * src_w + sx) * 3;
            scaled.extend_from_slice(&rgb_top_down[src..src + 3]);
        }
    }
    encode_original_bmp_rgb(ORIGINAL_BMP_WIDTH, ORIGINAL_BMP_HEIGHT, &scaled)
}

/// Encode a saved RGBA frame as the 294x166 build-D BMP thumbnail.
/// Source frames are nearest-neighbor scaled to the fixed thumbnail size.
pub fn encode_original_bmp_frame(frame: &FrameBuffer) -> Result<Vec<u8>> {
    let width = frame.width.max(1) as usize;
    let height = frame.height.max(1) as usize;
    let mut rgb = Vec::with_capacity(width * height * 3);
    for pixel in frame.rgba.chunks_exact(4) {
        rgb.push(pixel[0]);
        rgb.push(pixel[1]);
        rgb.push(pixel[2]);
    }
    encode_original_bmp_thumbnail_rgb(&rgb, frame.width.max(1), frame.height.max(1))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalSavePointExport {
    pub save_point_index: u32,
    pub resume_offset: u32,
    pub matched_resume_position: bool,
    pub auto_adjusted: bool,
}

/// Resolve export `save_point_index` from script `[SAVE]` offsets.
/// Normal/quick use exact `SAVE[k] == resume_position`; auto stores the
/// one-past index `k+1` whose `SAVE[w1-1] == resume_position`.
pub fn resolve_original_export_save_point(
    offsets: &[u32],
    resume_position: Option<i32>,
    current_position: usize,
    family: SlotFamily,
) -> Result<OriginalSavePointExport> {
    if offsets.is_empty() {
        return Err(format_error(
            "script [SAVE] offset table is empty; cannot derive original save_point_index",
        ));
    }
    let mut matched: Option<(usize, bool)> = None;
    if let Some(value) = resume_position.filter(|v| *v >= 0) {
        if let Some(index) = offsets.iter().position(|offset| *offset == value as u32) {
            matched = Some((index, true));
        }
    }
    if matched.is_none() {
        let current = u32::try_from(current_position).unwrap_or(u32::MAX);
        if let Some(index) = offsets.iter().position(|offset| *offset == current) {
            matched = Some((index, false));
        }
    }
    let Some((index, matched_resume_position)) = matched else {
        return Err(format_error(format!(
            "current position/resume_position {:?} does not match any [SAVE] offset in {} entries",
            resume_position,
            offsets.len()
        )));
    };
    let auto_adjusted = family == SlotFamily::Auto;
    let save_point_index = if auto_adjusted {
        u32::try_from(index + 1)
            .map_err(|_| format_error("save_point_index overflow"))?
    } else {
        u32::try_from(index).map_err(|_| format_error("save_point_index overflow"))?
    };
    Ok(OriginalSavePointExport {
        save_point_index,
        resume_offset: offsets[index],
        matched_resume_position,
        auto_adjusted,
    })
}

/// Choose the calling script's save point for a save made while the
/// selection modal is open. Prefer the VM's last executed save-point position
/// when it belongs to the script table; otherwise use the latest table offset
/// strictly before the selection call (the calling-script contract has one
/// explicit save point before the call). This ignores any stale last-text
/// offset variable-54 mismatch.
pub fn resolve_modal_export_save_point_offset(
    offsets: &[u32],
    last_save_point_position: Option<usize>,
    current_position: usize,
) -> Option<u32> {
    if let Some(position) = last_save_point_position.and_then(|value| u32::try_from(value).ok()) {
        if offsets.contains(&position) {
            return Some(position);
        }
    }
    let call = u32::try_from(current_position).ok()?;
    offsets
        .iter()
        .copied()
        .filter(|offset| *offset < call)
        .max()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalSavePointImport {
    pub save_point_index: u32,
    pub resume_offset: u32,
    pub save_table_index: usize,
    pub auto_relation_applied: bool,
}

/// Resolve an imported original save's `save_point_index` back to the
/// resumed script byte offset from the script `[SAVE]` table.
pub fn resolve_original_import_save_point(
    offsets: &[u32],
    save_point_index: u32,
    resume_position: Option<i32>,
    family: SlotFamily,
) -> Result<OriginalSavePointImport> {
    if offsets.is_empty() {
        return Err(format_error(
            "script [SAVE] offset table is empty; cannot resolve original save point",
        ));
    }
    let auto_relation_applied = family == SlotFamily::Auto;
    let table_index = if auto_relation_applied {
        if save_point_index == 0 {
            return Err(format_error(
                "original auto save_point_index 0 cannot satisfy the SAVE[w1-1] relation",
            ));
        }
        (save_point_index - 1) as usize
    } else {
        save_point_index as usize
    };
    let offset = offsets.get(table_index).copied().ok_or_else(|| {
        format_error(format!(
            "original save_point_index {save_point_index} resolves to [SAVE] index {table_index}, outside {} entries",
            offsets.len()
        ))
    })?;
    if let Some(restart) = resume_position.filter(|v| *v >= 0) {
        if offset != restart as u32 {
            return Err(format_error(format!(
                "original save point mismatch: SAVE[{table_index}]=0x{offset:X} but resume_position variable is 0x{restart:X}"
            )));
        }
    }
    Ok(OriginalSavePointImport {
        save_point_index,
        resume_offset: offset,
        save_table_index: table_index,
        auto_relation_applied,
    })
}

/// Script-aware direct `[SAVE][w1]` resolution per the uniform policy.
/// For all families `save_point_index` indexes `[SAVE]` directly; `resume_position`
/// must match the instruction offset, except at a `0x08` choices instruction or
/// a `0x19` save point, which variable 54 does not name. Auto saves that fail direct
/// validation fall back to the documented legacy `[SAVE][w1-1]` mapping.
pub fn resolve_original_import_save_point_with_script(
    offsets: &[u32],
    save_point_index: u32,
    resume_position: Option<i32>,
    family: SlotFamily,
    opcode_at_offset: impl Fn(u32) -> Option<u16>,
) -> Result<(OriginalSavePointImport, bool)> {
    if offsets.is_empty() {
        return Err(format_error(
            "script [SAVE] offset table is empty; cannot resolve original save point",
        ));
    }
    let validate_direct = |table_index: usize| -> Result<OriginalSavePointImport> {
        let offset = offsets.get(table_index).copied().ok_or_else(|| {
            format_error(format!(
                "original save_point_index {save_point_index} resolves to [SAVE] index {table_index}, outside {} entries",
                offsets.len()
            ))
        })?;
        let opcode = opcode_at_offset(offset).ok_or_else(|| {
            format_error(format!(
                "original save point 0x{offset:X} is not a parsed instruction start; cannot validate save-point instruction"
            ))
        })?;
        if !crate::scr::SAVE_ELIGIBLE_OPCODES.contains(&opcode) {
            return Err(format_error(format!(
                "original save point [SAVE][{table_index}]=0x{offset:X} points to non-save-eligible opcode 0x{opcode:02X}"
            )));
        }
        if let Some(restart) = resume_position.filter(|v| *v >= 0) {
            let matches_current = offset == restart as u32;
            // Variable 54 (last text instruction offset) is updated only by
            // text instructions. A save at an explicit save point (0x19) used
            // before a selection-modal call therefore legitimately carries a
            // stale/zero text offset; do not reject that mismatch.
            let explicit_save_point = opcode == 0x19;
            // The same holds for a choice that no text line directly precedes.
            let choices = opcode == 0x08;
            if !matches_current && !choices && !explicit_save_point {
                return Err(format_error(format!(
                    "original save point mismatch: SAVE[{table_index}]=0x{offset:X} (opcode 0x{opcode:02X}) but resume_position variable is 0x{restart:X}"
                )));
            }
        }
        Ok(OriginalSavePointImport {
            save_point_index,
            resume_offset: offset,
            save_table_index: table_index,
            auto_relation_applied: false,
        })
    };
    let direct_index = usize::try_from(save_point_index).map_err(|_| {
        format_error(format!(
            "original save_point_index {save_point_index} exceeds addressable range"
        ))
    })?;
    match validate_direct(direct_index) {
        Ok(import) => Ok((import, false)),
        Err(direct_error) => {
            if family == SlotFamily::Auto && save_point_index > 0 {
                let legacy_index = (save_point_index - 1) as usize;
                if let Some(offset) = offsets.get(legacy_index).copied() {
                    let matches_restart = match resume_position.filter(|v| *v >= 0) {
                        Some(restart) => offset == restart as u32,
                        None => true,
                    };
                    let opcode_ok = opcode_at_offset(offset)
                        .map(|opcode| crate::scr::SAVE_ELIGIBLE_OPCODES.contains(&opcode))
                        .unwrap_or(true);
                    if matches_restart && opcode_ok {
                        return Ok((
                            OriginalSavePointImport {
                                save_point_index,
                                resume_offset: offset,
                                save_table_index: legacy_index,
                                auto_relation_applied: true,
                            },
                            true,
                        ));
                    }
                }
            }
            Err(direct_error)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalSaveLoadInfo {
    pub script_index: u32,
    pub save_point_index: u32,
    pub save_table_index: usize,
    pub resume_offset: u32,
    pub script_name: String,
    pub auto_relation_applied: bool,
    pub legacy_auto_fallback: bool,
    pub variables_restored: usize,
    pub command_ids: Vec<u32>,
}

impl OriginalSaveLoadInfo {
    pub fn to_json(&self) -> Value {
        json!({
            "script_index": self.script_index,
            "save_point_index": self.save_point_index,
            "save_table_index": self.save_table_index,
            "resume_offset": self.resume_offset,
            "script_name": self.script_name,
            "auto_relation_applied": self.auto_relation_applied,
            "legacy_auto_fallback": self.legacy_auto_fallback,
            "variables_restored": self.variables_restored,
            "command_ids_count": self.command_ids.len(),
            "command_ids": self.command_ids,
            "original_replay_semantics_unknown": true,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalBmpFileError {
    pub filename: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalSaveEntry {
    pub filename: String,
    pub stem: String,
    pub location: OriginalSlotLocation,
    pub dat: OriginalSaveDat,
    pub mtime_unix: Option<i64>,
    pub timestamp: String,
    pub thumbnail: Option<OriginalBmpInfo>,
    pub thumbnail_error: Option<String>,
    pub banner_matches_expected: Option<bool>,
}

impl OriginalSaveEntry {
    /// Shared display precedence for imported original slots: block-0 second
    /// string (comment) when non-empty, otherwise first string (title).
    pub fn display_caption(&self) -> &str {
        if !self.dat.comment.is_empty() {
            &self.dat.comment
        } else {
            &self.dat.title
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "format": "original-build-d-save-entry-v1",
            "filename": self.filename,
            "stem": self.stem,
            "family": self.location.family.as_str(),
            "page": self.location.page,
            "slot": self.location.slot,
            "logical_slot": self.location.logical_slot,
            "mtime_unix": self.mtime_unix,
            "timestamp_from_file_mtime": self.timestamp,
            "banner_matches_expected": self.banner_matches_expected,
            "dat": self.dat.to_json(),
            "thumbnail": self.thumbnail.map(|info| info.to_json()),
            "thumbnail_error": self.thumbnail_error,
            "read_only": true,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OriginalSaveFileError {
    pub filename: String,
    pub message: String,
}

impl OriginalSaveFileError {
    pub fn to_json(&self) -> Value {
        json!({
            "filename": self.filename,
            "error": self.message,
        })
    }
}

fn file_mtime_unix(metadata: &fs::Metadata) -> Option<i64> {
    metadata
        .modified()
        .ok()
        .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
        .map(|duration| duration.as_secs() as i64)
}

/// Convert Unix seconds to host-local `YY/MM/DD HH:MM` (file mtime is the
/// source, not payload bytes; honors the system timezone/`TZ`).
pub fn format_unix_timestamp_legacy(seconds: i64) -> String {
    crate::persistence::format_unix_timestamp_local(seconds)
}

fn find_bmp_sidecar(path: &Path) -> Option<std::path::PathBuf> {
    let exact = path.with_extension("bmp");
    if exact.is_file() {
        return Some(exact);
    }
    let parent = path.parent()?;
    let stem = path.file_stem()?.to_string_lossy();
    let expected = format!("{stem}.bmp");
    let entries = fs::read_dir(parent).ok()?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.eq_ignore_ascii_case(&expected) && entry.path().is_file() {
            return Some(entry.path());
        }
    }
    None
}

pub fn read_original_save_entry(
    path: &Path,
    filename: &str,
    location: OriginalSlotLocation,
    expected_banner: Option<&[u8]>,
) -> Result<OriginalSaveEntry> {
    read_original_save_entry_with_timezone(path, filename, location, expected_banner, None)
}

/// Like `read_original_save_entry` with an optional explicit timezone offset
/// (seconds east of UTC) used to format the `.dat` mtime display timestamp.
/// `None` uses the host local timezone (`TZ`/system zoneinfo).
pub fn read_original_save_entry_with_timezone(
    path: &Path,
    filename: &str,
    location: OriginalSlotLocation,
    expected_banner: Option<&[u8]>,
    timezone_offset: Option<i64>,
) -> Result<OriginalSaveEntry> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > ORIGINAL_SAVE_MAX_DAT_BYTES {
        return Err(format_error(format!(
            "original save {} is too large ({} bytes; safety limit {})",
            filename,
            metadata.len(),
            ORIGINAL_SAVE_MAX_DAT_BYTES
        )));
    }
    let data = fs::read(path)?;
    let banner_matches_expected = expected_banner.map(|expected| {
        expected.len() == ORIGINAL_SAVE_BANNER_LEN
            && data.len() >= ORIGINAL_SAVE_BANNER_LEN
            && data[..ORIGINAL_SAVE_BANNER_LEN] == *expected
    });
    let dat = parse_original_save_dat_with_banner(&data, expected_banner)?;
    let stem = filename
        .rsplit_once('.')
        .map(|(stem, _)| stem.to_string())
        .unwrap_or_else(|| filename.to_string());
    let mtime_unix = file_mtime_unix(&metadata);
    let timestamp = mtime_unix
        .map(|seconds| match timezone_offset {
            Some(offset) => crate::persistence::format_unix_timestamp_with_offset(seconds, offset),
            None => format_unix_timestamp_legacy(seconds),
        })
        .unwrap_or_else(|| "00/00/00 00:00".into());
    let bmp_path = find_bmp_sidecar(path);
    let (thumbnail, thumbnail_error) = if let Some(bmp_path) = bmp_path {
        match fs::metadata(&bmp_path) {
            Ok(bmp_meta) if bmp_meta.len() > ORIGINAL_BMP_MAX_BYTES => (
                None,
                Some(format!(
                    "BMP too large ({} bytes; safety limit {ORIGINAL_BMP_MAX_BYTES})",
                    bmp_meta.len()
                )),
            ),
            _ => match fs::read(&bmp_path) {
                Ok(bytes) => match parse_original_bmp(&bytes) {
                    Ok(bmp) => (Some(bmp.info(bytes.len())), None),
                    Err(exc) => (None, Some(exc.to_string())),
                },
                Err(exc) => (None, Some(exc.to_string())),
            },
        }
    } else {
        (None, None)
    };
    Ok(OriginalSaveEntry {
        filename: filename.to_string(),
        stem,
        location,
        dat,
        mtime_unix,
        timestamp,
        thumbnail,
        thumbnail_error,
        banner_matches_expected,
    })
}

pub fn read_original_save_dat_file(
    path: &Path,
    expected_banner: Option<&[u8]>,
) -> Result<OriginalSaveDat> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > ORIGINAL_SAVE_MAX_DAT_BYTES {
        return Err(format_error(format!(
            "original save {} is too large ({} bytes; safety limit {})",
            path.display(),
            metadata.len(),
            ORIGINAL_SAVE_MAX_DAT_BYTES
        )));
    }
    let data = fs::read(path)?;
    parse_original_save_dat_with_banner(&data, expected_banner)
}

pub fn original_command_ids_unique(ids: &[u32]) -> Vec<u32> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for id in ids {
        if seen.insert(*id) {
            out.push(*id);
        }
    }
    out
}
