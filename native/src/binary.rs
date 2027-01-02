//! Bounds-checked binary reader, error/diagnostic model and shared helpers.

use std::fmt;

use encoding_rs::SHIFT_JIS;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KaguyaError {
    Format(String),
    Truncated(String),
    Unsupported(String),
    MissingKey(String),
    Vm(String),
    GameLoad(String),
    AssetResolution(String),
    Io(String),
    Value(String),
}

pub type Result<T> = std::result::Result<T, KaguyaError>;

impl fmt::Display for KaguyaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            KaguyaError::Format(m)
            | KaguyaError::Truncated(m)
            | KaguyaError::Unsupported(m)
            | KaguyaError::MissingKey(m)
            | KaguyaError::Vm(m)
            | KaguyaError::GameLoad(m)
            | KaguyaError::AssetResolution(m)
            | KaguyaError::Io(m)
            | KaguyaError::Value(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for KaguyaError {}

impl From<std::io::Error> for KaguyaError {
    fn from(value: std::io::Error) -> Self {
        KaguyaError::Io(value.to_string())
    }
}

pub fn format_error(message: impl Into<String>) -> KaguyaError {
    KaguyaError::Format(message.into())
}

pub fn truncated_error(message: impl Into<String>) -> KaguyaError {
    KaguyaError::Truncated(message.into())
}

pub fn unsupported_error(message: impl Into<String>) -> KaguyaError {
    KaguyaError::Unsupported(message.into())
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub level: String,
    pub code: String,
    pub message: String,
    pub offset: Option<usize>,
}

impl Diagnostic {
    pub fn new(
        level: impl Into<String>,
        code: impl Into<String>,
        message: impl Into<String>,
        offset: Option<usize>,
    ) -> Self {
        Self {
            level: level.into(),
            code: code.into(),
            message: message.into(),
            offset,
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "level": self.level,
            "code": self.code,
            "message": self.message,
            "offset": self.offset,
        })
    }
}

pub fn warn(
    code: impl Into<String>,
    message: impl Into<String>,
    offset: Option<usize>,
) -> Diagnostic {
    Diagnostic::new("warning", code, message, offset)
}

pub fn info(
    code: impl Into<String>,
    message: impl Into<String>,
    offset: Option<usize>,
) -> Diagnostic {
    Diagnostic::new("info", code, message, offset)
}

pub fn diagnostics_to_json(diagnostics: &[Diagnostic]) -> serde_json::Value {
    serde_json::Value::Array(diagnostics.iter().map(Diagnostic::to_json).collect())
}

/// Immutable bounds-checked little-endian byte reader.
#[derive(Debug, Clone)]
pub struct ByteReader<'a> {
    data: &'a [u8],
    pos: usize,
    pub base_offset: usize,
}

impl<'a> ByteReader<'a> {
    pub fn new(data: &'a [u8], base_offset: usize) -> Self {
        Self {
            data,
            pos: 0,
            base_offset,
        }
    }

    pub fn offset(&self) -> usize {
        self.base_offset + self.pos
    }

    pub fn pos(&self) -> usize {
        self.pos
    }

    pub fn length(&self) -> usize {
        self.data.len()
    }

    pub fn remaining(&self) -> usize {
        self.data.len().saturating_sub(self.pos)
    }

    pub fn eof(&self) -> bool {
        self.pos >= self.data.len()
    }

    fn require(&self, n: usize, what: &str) -> Result<()> {
        let end = self.pos.checked_add(n).ok_or_else(|| {
            truncated_error(format!(
                "truncated {what} at offset 0x{:X}: length overflow",
                self.offset()
            ))
        })?;
        if end > self.data.len() {
            return Err(truncated_error(format!(
                "truncated {what} at offset 0x{:X}: need {n} bytes, have {}",
                self.offset(),
                self.remaining()
            )));
        }
        Ok(())
    }

    pub fn peek(&self, n: usize, what: &str) -> Result<&'a [u8]> {
        self.require(n, what)?;
        Ok(&self.data[self.pos..self.pos + n])
    }

    pub fn read(&mut self, n: usize, what: &str) -> Result<&'a [u8]> {
        self.require(n, what)?;
        let start = self.pos;
        self.pos += n;
        Ok(&self.data[start..self.pos])
    }

    pub fn skip(&mut self, n: usize, what: &str) -> Result<&'a [u8]> {
        self.read(n, what)
    }

    pub fn subreader(&mut self, n: usize, what: &str) -> Result<ByteReader<'a>> {
        let start = self.offset();
        let data = self.read(n, what)?;
        Ok(ByteReader::new(data, start))
    }

    pub fn unread(&mut self, n: usize) -> Result<()> {
        if n > self.pos {
            return Err(KaguyaError::Value(
                "cannot rewind past start of reader".into(),
            ));
        }
        self.pos -= n;
        Ok(())
    }

    pub fn u8(&mut self, what: &str) -> Result<u8> {
        Ok(self.read(1, what)?[0])
    }

    pub fn i8(&mut self, what: &str) -> Result<i8> {
        Ok(self.read(1, what)?[0] as i8)
    }

    pub fn u16(&mut self, what: &str) -> Result<u16> {
        let b = self.read(2, what)?;
        Ok(u16::from_le_bytes([b[0], b[1]]))
    }

    pub fn i16(&mut self, what: &str) -> Result<i16> {
        let b = self.read(2, what)?;
        Ok(i16::from_le_bytes([b[0], b[1]]))
    }

    pub fn u32(&mut self, what: &str) -> Result<u32> {
        let b = self.read(4, what)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn i32(&mut self, what: &str) -> Result<i32> {
        let b = self.read(4, what)?;
        Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }

    pub fn u64(&mut self, what: &str) -> Result<u64> {
        let b = self.read(8, what)?;
        Ok(u64::from_le_bytes([
            b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7],
        ]))
    }

    pub fn remaining_slice(&self) -> &'a [u8] {
        &self.data[self.pos..]
    }
}

pub fn read_u16_at(data: &[u8], offset: usize, what: &str) -> Result<u16> {
    let b = slice_at(data, offset, 2, what)?;
    Ok(u16::from_le_bytes([b[0], b[1]]))
}

pub fn read_i16_at(data: &[u8], offset: usize, what: &str) -> Result<i16> {
    let b = slice_at(data, offset, 2, what)?;
    Ok(i16::from_le_bytes([b[0], b[1]]))
}

pub fn read_u32_at(data: &[u8], offset: usize, what: &str) -> Result<u32> {
    let b = slice_at(data, offset, 4, what)?;
    Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn read_i32_at(data: &[u8], offset: usize, what: &str) -> Result<i32> {
    let b = slice_at(data, offset, 4, what)?;
    Ok(i32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub fn slice_at<'a>(data: &'a [u8], offset: usize, size: usize, what: &str) -> Result<&'a [u8]> {
    let end = offset
        .checked_add(size)
        .ok_or_else(|| truncated_error(format!("truncated {what}: range overflow")))?;
    if end > data.len() {
        return Err(truncated_error(format!(
            "truncated {what}: need bytes [0x{offset:X}, 0x{end:X}), file length is 0x{:X}",
            data.len()
        )));
    }
    Ok(&data[offset..end])
}

pub fn pack_u16(value: u16) -> [u8; 2] {
    value.to_le_bytes()
}

pub fn pack_i16(value: i16) -> [u8; 2] {
    value.to_le_bytes()
}

pub fn pack_u32(value: u32) -> [u8; 4] {
    value.to_le_bytes()
}

pub fn pack_i32(value: i32) -> [u8; 4] {
    value.to_le_bytes()
}

pub fn xor_repeat(data: &[u8], key: &[u8]) -> Result<Vec<u8>> {
    if key.is_empty() {
        return Err(format_error("XOR key must be non-empty"));
    }
    if key.len() == 1 {
        let k = key[0];
        return Ok(data.iter().map(|b| b ^ k).collect());
    }
    let mut out = Vec::with_capacity(data.len());
    for (i, b) in data.iter().enumerate() {
        out.push(b ^ key[i % key.len()]);
    }
    Ok(out)
}

pub fn decode_utf16le(raw: &[u8], what: &str) -> Result<String> {
    if raw.len() % 2 != 0 {
        return Err(format_error(format!(
            "{what} has odd byte length {}",
            raw.len()
        )));
    }
    let units = raw
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]));
    let mut out = String::new();
    for decoded in char::decode_utf16(units) {
        match decoded {
            Ok(c) => out.push(c),
            Err(exc) => {
                return Err(format_error(format!(
                    "invalid {what}: invalid UTF-16LE surrogate 0x{:04X}",
                    exc.unpaired_surrogate()
                )));
            }
        }
    }
    Ok(out)
}

pub fn decode_ansi(raw: &[u8], _what: &str) -> Result<String> {
    let (decoded, had_errors) = SHIFT_JIS.decode_without_bom_handling(raw);
    if !had_errors {
        return Ok(decoded.into_owned());
    }
    // Public notes say ANSI/CP932; preserve something readable for odd bytes.
    Ok(raw.iter().map(|b| *b as char).collect())
}

pub fn require_nonnegative(value: i64, what: &str, offset: Option<usize>) -> Result<i64> {
    if value < 0 {
        let where_ = offset
            .map(|o| format!(" at offset 0x{o:X}"))
            .unwrap_or_default();
        return Err(format_error(format!("negative {what}{where_}: {value}")));
    }
    Ok(value)
}

pub fn check_min_size(data: &[u8], minimum: usize, what: &str) -> Result<()> {
    if data.len() < minimum {
        return Err(truncated_error(format!(
            "truncated {what}: need at least {minimum} bytes, have {}",
            data.len()
        )));
    }
    Ok(())
}

pub fn check_count(count: i64, min_item_size: usize, remaining: usize, what: &str) -> Result<()> {
    if count < 0 {
        return Err(format_error(format!("negative count for {what}: {count}")));
    }
    let count_usize = usize::try_from(count)
        .map_err(|_| truncated_error(format!("{what} count {count} cannot fit")))?;
    if min_item_size > 0 && count_usize > remaining / min_item_size {
        return Err(truncated_error(format!(
            "{what} count {count} cannot fit in {remaining} remaining bytes"
        )));
    }
    Ok(())
}

pub fn json_hex(data: &[u8]) -> serde_json::Value {
    let mut out = String::with_capacity(data.len() * 2);
    for b in data {
        out.push_str(&format!("{b:02x}"));
    }
    serde_json::Value::String(out)
}

/// A JSON number for a decoded integer field.
pub fn json_i64(value: i64) -> serde_json::Value {
    serde_json::Number::from(value).into()
}
