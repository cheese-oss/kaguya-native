//! Parser and text codec for [SCR-MESSAGE]ver4.0 message.dat files.

use std::collections::HashSet;

use encoding_rs::{DecoderResult, Encoding, GBK, SHIFT_JIS, UTF_8};

use crate::binary::{
    ByteReader, Diagnostic, Result, check_count, decode_utf16le, format_error, info,
    truncated_error, unsupported_error, warn,
};

pub const MESSAGE_SIGNATURE: &[u8] = b"[SCR-MESSAGE]ver4.0";
pub const MESSAGE_SIGNATURE_PREFIX: &[u8] = b"[SCR-MESSAGE]";
pub const PLACEHOLDER_FIRST_BYTES: &[u8] = b"\xF0\x40";
pub const PLACEHOLDER_LAST_BYTES: &[u8] = b"\xF0\x41";
pub const PLACEHOLDER_FIRST_TOKEN: &str = "{FN}";
pub const PLACEHOLDER_LAST_TOKEN: &str = "{LN}";
pub const DEFAULT_MESSAGE_ENCODING: &str = "cp932";
pub const SJIS_EXT_FILENAME: &str = "sjis_ext.bin";
pub const ENCODING_ISSUE_SAMPLE_LIMIT: usize = 16;
pub const ENCODING_DIAGNOSTIC_SAMPLE_LIMIT: usize = 8;
pub const MAX_MESSAGE_FILE_BYTES: usize = 128 * 1024 * 1024;

fn is_cp932_lead(byte: u8) -> bool {
    (0x81..=0x9F).contains(&byte) || (0xE0..=0xFC).contains(&byte)
}

fn is_cp932_trail(byte: u8) -> bool {
    (0x40..=0x7E).contains(&byte) || (0x80..=0xFC).contains(&byte)
}

fn is_cp932_like(encoding: &str) -> bool {
    let normalized = encoding.trim().to_lowercase().replace('_', "-");
    matches!(
        normalized.as_str(),
        "cp932" | "shift-jis" | "shiftjis" | "sjis" | "ms932" | "windows-31j"
    )
}

/// Error handling policy for byte-sequence decoding/encoding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EncodingErrorPolicy {
    Strict,
    Replace,
    Ignore,
}

impl Default for EncodingErrorPolicy {
    fn default() -> Self {
        Self::Replace
    }
}

impl EncodingErrorPolicy {
    pub fn parse(label: &str) -> Result<Self> {
        match label.trim().to_lowercase().as_str() {
            "strict" => Ok(Self::Strict),
            "replace" | "lossy" => Ok(Self::Replace),
            "ignore" | "skip" => Ok(Self::Ignore),
            other => Err(format_error(format!(
                "invalid encoding error policy {other:?}; expected strict, replace or ignore"
            ))),
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Replace => "replace",
            Self::Ignore => "ignore",
        }
    }
}

/// Message/script text decoding configuration propagated by loaders and CLI.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextDecodeConfig {
    pub encoding: String,
    pub error_policy: EncodingErrorPolicy,
    /// External patch table: entry `i` maps bytes `81 (01+i)` to a
    /// UTF-16LE code unit before CP932 decoding.
    pub extension_table: Vec<u16>,
}

impl Default for TextDecodeConfig {
    fn default() -> Self {
        Self {
            encoding: DEFAULT_MESSAGE_ENCODING.into(),
            error_policy: EncodingErrorPolicy::Replace,
            extension_table: Vec::new(),
        }
    }
}

impl TextDecodeConfig {
    pub fn new(encoding: impl Into<String>, error_policy: EncodingErrorPolicy) -> Result<Self> {
        let encoding = encoding.into();
        validate_encoding_label(&encoding)?;
        Ok(Self {
            encoding,
            error_policy,
            extension_table: Vec::new(),
        })
    }

    pub fn with_extension_table(mut self, extension_table: Vec<u16>) -> Self {
        self.extension_table = extension_table;
        self
    }

    pub fn extension_char(&self, lead: u8, trail: u8) -> Option<char> {
        extension_table_char(&self.extension_table, lead, trail)
    }
}

/// Map a extended-SJIS pair `81 01..81 NN` through the table.
/// `entry i` (0-based) corresponds to pair `81 (01+i)`.
pub fn extension_table_char(table: &[u16], lead: u8, trail: u8) -> Option<char> {
    if lead != 0x81 || trail == 0 {
        return None;
    }
    let index = usize::from(trail - 1);
    let unit = *table.get(index)?;
    char::from_u32(u32::from(unit))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EncodingIssue {
    pub offset: usize,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageEncodingIssue {
    pub field: String,
    pub offset: usize,
    pub file_offset: usize,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DecodeReport {
    pub text: String,
    pub error_count: usize,
    pub issues: Vec<EncodingIssue>,
}

impl DecodeReport {
    fn push_issue(&mut self, offset: usize, bytes: Vec<u8>) {
        self.error_count += 1;
        if self.issues.len() < ENCODING_ISSUE_SAMPLE_LIMIT {
            self.issues.push(EncodingIssue { offset, bytes });
        }
    }

    fn append(&mut self, mut other: DecodeReport) {
        self.text.push_str(&other.text);
        self.error_count += other.error_count;
        for issue in other.issues.drain(..) {
            if self.issues.len() >= ENCODING_ISSUE_SAMPLE_LIMIT {
                break;
            }
            self.issues.push(issue);
        }
    }
}

fn bytes_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn validate_encoding_label(label: &str) -> Result<()> {
    encoding_for_label(label)
        .map(|_| ())
        .map_err(|_| format_error(format!("unknown encoding label: {label:?}")))
}

fn encoding_for_label(label: &str) -> Result<&'static Encoding> {
    if is_cp932_like(label) {
        return Ok(SHIFT_JIS);
    }
    let normalized = label.trim().to_lowercase();
    if matches!(normalized.as_str(), "gbk" | "gb2312" | "gb18030") {
        return Ok(GBK);
    }
    if matches!(normalized.as_str(), "utf-8" | "utf8") {
        return Ok(UTF_8);
    }
    Encoding::for_label(label.trim().as_bytes()).ok_or_else(|| {
        format_error(format!(
            "cannot decode text as {label}: unknown encoding label"
        ))
    })
}

/// Human-readable bounded summary of invalid encoding sequences.
pub fn describe_encoding_issues(
    issues: &[EncodingIssue],
    total: usize,
    encoding: &str,
    policy: EncodingErrorPolicy,
) -> String {
    let mut parts = Vec::new();
    for issue in issues.iter().take(ENCODING_DIAGNOSTIC_SAMPLE_LIMIT) {
        parts.push(format!(
            "+0x{:X} [{}]",
            issue.offset,
            bytes_hex(&issue.bytes)
        ));
    }
    if issues.len() > ENCODING_DIAGNOSTIC_SAMPLE_LIMIT {
        parts.push(format!(
            "... {} further sample(s) omitted",
            issues.len() - ENCODING_DIAGNOSTIC_SAMPLE_LIMIT
        ));
    }
    if total > issues.len() {
        parts.push(format!(
            "... {} additional occurrence(s) not sampled",
            total - issues.len()
        ));
    }
    format!(
        "{encoding} invalid sequence(s): total={total}, policy={}, samples=[{}]",
        policy.as_str(),
        parts.join(", ")
    )
}

fn decode_segment_detailed(
    data: &[u8],
    offsets: &[usize],
    encoding: &str,
    policy: EncodingErrorPolicy,
) -> Result<DecodeReport> {
    let enc = encoding_for_label(encoding)?;
    let cp932 = is_cp932_like(encoding);
    let mut report = DecodeReport::default();
    let mut cursor = 0usize;
    while cursor < data.len() {
        let mut decoder = enc.new_decoder_without_bom_handling();
        let remaining = &data[cursor..];
        let capacity = decoder
            .max_utf8_buffer_length_without_replacement(remaining.len())
            .ok_or_else(|| {
                format_error(format!(
                    "cannot decode text as {encoding}: decoder buffer size overflow"
                ))
            })?;
        let mut chunk = String::with_capacity(capacity);
        let (result, read) =
            decoder.decode_to_string_without_replacement(remaining, &mut chunk, true);
        match result {
            DecoderResult::InputEmpty => {
                report.text.push_str(&chunk);
                if read == 0 {
                    break;
                }
                cursor += read;
            }
            DecoderResult::OutputFull => {
                return Err(format_error(format!(
                    "cannot decode text as {encoding}: decoder output buffer overflow"
                )));
            }
            DecoderResult::Malformed(first, second) => {
                report.text.push_str(&chunk);
                let first = usize::from(first.max(1));
                let second = usize::from(second);
                let malformed_rel = read
                    .saturating_sub(second)
                    .saturating_sub(first)
                    .min(data.len().saturating_sub(cursor));
                let malformed_abs = cursor + malformed_rel;
                let mut issue_len = first;
                if cp932
                    && issue_len == 1
                    && malformed_abs < data.len()
                    && is_cp932_lead(data[malformed_abs])
                    && malformed_abs + 1 < data.len()
                    && !is_cp932_trail(data[malformed_abs + 1])
                {
                    // Treat a CP932 lead plus an invalid control/trail byte as one
                    // invalid pair so patched control pairs are reported atomically.
                    issue_len = 2;
                }
                let start = malformed_abs.min(data.len());
                let end = (start + issue_len).min(data.len());
                let bytes = data[start..end].to_vec();
                let offset = offsets.get(start).copied().unwrap_or(start);
                report.push_issue(offset, bytes.clone());
                match policy {
                    EncodingErrorPolicy::Strict => {
                        return Err(format_error(format!(
                            "cannot decode text as {encoding}: invalid byte sequence at offset +0x{offset:X} ([{}]); use a tolerant --encoding-errors policy to continue",
                            bytes_hex(&bytes)
                        )));
                    }
                    EncodingErrorPolicy::Replace => report.text.push('\u{FFFD}'),
                    EncodingErrorPolicy::Ignore => {}
                }
                let next = (cursor + read).max(end);
                if next <= cursor {
                    break;
                }
                cursor = next;
            }
        }
    }
    Ok(report)
}

fn decode_text_report_impl(
    raw: &[u8],
    encoding: &str,
    policy: EncodingErrorPolicy,
    placeholders: bool,
    skip_cr: bool,
    extension_table: &[u16],
) -> Result<DecodeReport> {
    let cp932 = is_cp932_like(encoding);
    let raw = match raw.iter().position(|byte| *byte == 0) {
        Some(end) => &raw[..end],
        None => raw,
    };
    let filtered: Vec<(u8, usize)> = raw
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, byte)| !skip_cr || *byte != 0x0D)
        .map(|(index, byte)| (byte, index))
        .collect();
    let mut report = DecodeReport::default();
    let flush = |segment: &mut Vec<u8>,
                 offsets: &mut Vec<usize>,
                 report: &mut DecodeReport|
     -> Result<()> {
        if segment.is_empty() {
            return Ok(());
        }
        let part = decode_segment_detailed(segment, offsets, encoding, policy)?;
        report.append(part);
        segment.clear();
        offsets.clear();
        Ok(())
    };
    let token_for = |pair: [u8; 2]| -> Option<&'static str> {
        if pair == [0xF0, 0x40] {
            Some(PLACEHOLDER_FIRST_TOKEN)
        } else if pair == [0xF0, 0x41] {
            Some(PLACEHOLDER_LAST_TOKEN)
        } else {
            None
        }
    };
    let mut segment = Vec::new();
    let mut offsets = Vec::new();
    let mut i = 0usize;
    while i < filtered.len() {
        let (byte, offset) = filtered[i];
        if cp932 && is_cp932_lead(byte) {
            if i + 1 < filtered.len() {
                let (next, next_offset) = filtered[i + 1];
                if placeholders {
                    if let Some(token) = token_for([byte, next]) {
                        flush(&mut segment, &mut offsets, &mut report)?;
                        report.text.push_str(token);
                        i += 2;
                        continue;
                    }
                }
                if let Some(ch) = extension_table_char(extension_table, byte, next) {
                    flush(&mut segment, &mut offsets, &mut report)?;
                    report.text.push(ch);
                    i += 2;
                    continue;
                }
                segment.push(byte);
                offsets.push(offset);
                segment.push(next);
                offsets.push(next_offset);
                i += 2;
                continue;
            }
            segment.push(byte);
            offsets.push(offset);
            i += 1;
            continue;
        }
        if placeholders && !cp932 && i + 1 < filtered.len() {
            let (next, _) = filtered[i + 1];
            if let Some(token) = token_for([byte, next]) {
                flush(&mut segment, &mut offsets, &mut report)?;
                report.text.push_str(token);
                i += 2;
                continue;
            }
        }
        segment.push(byte);
        offsets.push(offset);
        i += 1;
    }
    flush(&mut segment, &mut offsets, &mut report)?;
    Ok(report)
}

pub fn decode_message_text_report_with_extension(
    raw: &[u8],
    encoding: &str,
    policy: EncodingErrorPolicy,
    placeholders: bool,
    extension_table: &[u16],
) -> Result<DecodeReport> {
    decode_text_report_impl(raw, encoding, policy, placeholders, true, extension_table)
}

pub fn decode_message_text_report(
    raw: &[u8],
    encoding: &str,
    policy: EncodingErrorPolicy,
    placeholders: bool,
) -> Result<DecodeReport> {
    decode_message_text_report_with_extension(raw, encoding, policy, placeholders, &[])
}

/// Decode arbitrary text bytes (such as script save titles) with offset tracking.
pub fn decode_text_report_with_extension(
    raw: &[u8],
    encoding: &str,
    policy: EncodingErrorPolicy,
    placeholders: bool,
    extension_table: &[u16],
) -> Result<DecodeReport> {
    decode_text_report_impl(raw, encoding, policy, placeholders, false, extension_table)
}

pub fn decode_text_report(
    raw: &[u8],
    encoding: &str,
    policy: EncodingErrorPolicy,
    placeholders: bool,
) -> Result<DecodeReport> {
    decode_text_report_with_extension(raw, encoding, policy, placeholders, &[])
}

fn encode_segment(text: &str, encoding: &str, policy: EncodingErrorPolicy) -> Result<Vec<u8>> {
    let enc = encoding_for_label(encoding)?;
    let (encoded, _, had_errors) = enc.encode(text);
    if had_errors && policy == EncodingErrorPolicy::Strict {
        return Err(format_error(format!(
            "cannot encode text as {encoding}: unrepresentable character"
        )));
    }
    Ok(encoded.into_owned())
}

pub fn decode_message_text(
    raw: &[u8],
    encoding: &str,
    errors: &str,
    placeholders: bool,
) -> Result<String> {
    let policy = EncodingErrorPolicy::parse(errors)?;
    Ok(decode_message_text_report(raw, encoding, policy, placeholders)?.text)
}

/// Decode raw message/name/choice bytes and expand only the raw CP932
/// `F0 40`/`F0 41` name tokens directly into `first_name`/`last_name`.
/// Literal ASCII `{FN}`/`{LN}` bytes remain ordinary glyphs, and replacement
/// text is appended verbatim (never re-parsed for tokens or CR/LF).
pub fn decode_message_text_with_name_expansion(
    raw: &[u8],
    config: &TextDecodeConfig,
    first_name: &str,
    last_name: &str,
) -> Result<String> {
    let encoding = &config.encoding;
    let policy = config.error_policy;
    let extension_table = config.extension_table.as_slice();
    validate_encoding_label(encoding)?;
    let cp932 = is_cp932_like(encoding);
    if cp932 {
        let items = crate::text::parse_display_bytes(raw, first_name, last_name, extension_table);
        return Ok(crate::text::display_items_to_string(&items));
    }
    let filtered: Vec<(u8, usize)> = raw
        .iter()
        .copied()
        .enumerate()
        .filter(|(_, byte)| *byte != 0x0D)
        .map(|(index, byte)| (byte, index))
        .collect();
    let mut out = String::new();
    let mut segment = Vec::new();
    let mut offsets = Vec::new();
    let flush = |segment: &mut Vec<u8>,
                 offsets: &mut Vec<usize>,
                 out: &mut String|
     -> Result<()> {
        if segment.is_empty() {
            return Ok(());
        }
        let part = decode_segment_detailed(segment, offsets, encoding, policy)?;
        out.push_str(&part.text);
        segment.clear();
        offsets.clear();
        Ok(())
    };
    let mut i = 0usize;
    while i < filtered.len() {
        let (byte, offset) = filtered[i];
        if cp932 && is_cp932_lead(byte) {
            if i + 1 < filtered.len() {
                let (next, next_offset) = filtered[i + 1];
                if byte == 0xF0 && (next == 0x40 || next == 0x41) {
                    flush(&mut segment, &mut offsets, &mut out)?;
                    if next == 0x40 {
                        out.push_str(first_name);
                    } else {
                        out.push_str(last_name);
                    }
                    i += 2;
                    continue;
                }
                if let Some(ch) = extension_table_char(extension_table, byte, next) {
                    flush(&mut segment, &mut offsets, &mut out)?;
                    out.push(ch);
                    i += 2;
                    continue;
                }
                segment.push(byte);
                offsets.push(offset);
                segment.push(next);
                offsets.push(next_offset);
                i += 2;
                continue;
            }
            segment.push(byte);
            offsets.push(offset);
            i += 1;
            continue;
        }
        if !cp932 && i + 1 < filtered.len() {
            let (next, _) = filtered[i + 1];
            if byte == 0xF0 && (next == 0x40 || next == 0x41) {
                flush(&mut segment, &mut offsets, &mut out)?;
                if next == 0x40 {
                    out.push_str(first_name);
                } else {
                    out.push_str(last_name);
                }
                i += 2;
                continue;
            }
        }
        segment.push(byte);
        offsets.push(offset);
        i += 1;
    }
    flush(&mut segment, &mut offsets, &mut out)?;
    Ok(out)
}

pub fn encode_message_text(
    text: &str,
    encoding: &str,
    errors: &str,
    placeholders: bool,
) -> Result<Vec<u8>> {
    let policy = EncodingErrorPolicy::parse(errors)?;
    if !placeholders {
        return encode_segment(text, encoding, policy);
    }
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos < text.len() {
        let first = text[pos..].find(PLACEHOLDER_FIRST_TOKEN).map(|i| pos + i);
        let last = text[pos..].find(PLACEHOLDER_LAST_TOKEN).map(|i| pos + i);
        let (earliest, token, bytes) = match (first, last) {
            (Some(f), Some(l)) if f <= l => (f, PLACEHOLDER_FIRST_TOKEN, PLACEHOLDER_FIRST_BYTES),
            (Some(_), Some(l)) => (l, PLACEHOLDER_LAST_TOKEN, PLACEHOLDER_LAST_BYTES),
            (Some(f), None) => (f, PLACEHOLDER_FIRST_TOKEN, PLACEHOLDER_FIRST_BYTES),
            (None, Some(l)) => (l, PLACEHOLDER_LAST_TOKEN, PLACEHOLDER_LAST_BYTES),
            (None, None) => {
                out.extend_from_slice(&encode_segment(&text[pos..], encoding, policy)?);
                break;
            }
        };
        if earliest > pos {
            out.extend_from_slice(&encode_segment(&text[pos..earliest], encoding, policy)?);
        }
        out.extend_from_slice(bytes);
        pos = earliest + token.len();
    }
    Ok(out)
}

pub fn parse_sjis_extension_table(data: &[u8], big_endian: bool) -> Result<Vec<u16>> {
    if data.len() % 2 != 0 {
        return Err(format_error(format!(
            "sjis extension table has odd byte length {}",
            data.len()
        )));
    }
    let mut out = Vec::with_capacity(data.len() / 2);
    for chunk in data.chunks_exact(2) {
        out.push(if big_endian {
            u16::from_be_bytes([chunk[0], chunk[1]])
        } else {
            u16::from_le_bytes([chunk[0], chunk[1]])
        });
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub index: usize,
    pub text_raw: Vec<u8>,
    pub text: String,
    pub voices: Vec<String>,
    pub voice_raw: Vec<Vec<u8>>,
    pub tail: Vec<u8>,
    pub payload_length: u32,
    pub data_offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub index: usize,
    pub name_index: i32,
    pub params: Vec<i32>,
    pub offset: usize,
}

impl Command {
    pub fn message_number(&self) -> Option<i32> {
        self.params.first().copied()
    }

    pub fn message_numbers(&self) -> &[i32] {
        &self.params
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageFile {
    pub signature: String,
    pub encryption_flag: u8,
    pub encrypted: bool,
    pub xor_key: u8,
    pub names: Vec<String>,
    pub choices: Vec<String>,
    pub name_raw: Vec<Vec<u8>>,
    pub choice_raw: Vec<Vec<u8>>,
    pub messages: Vec<Message>,
    pub commands: Vec<Command>,
    pub trailing: Vec<u8>,
    pub diagnostics: Vec<Diagnostic>,
    pub encoding: String,
    pub error_policy: EncodingErrorPolicy,
    pub extension_table_entries: usize,
    pub encoding_error_count: usize,
    pub encoding_issues: Vec<MessageEncodingIssue>,
}

impl MessageFile {
    pub fn resolve_name(&self, command: &Command) -> Option<&str> {
        if command.name_index < 0 || command.name_index as usize >= self.names.len() {
            return None;
        }
        Some(&self.names[command.name_index as usize])
    }

    pub fn resolve_message(&self, command: &Command) -> Option<&Message> {
        let number = command.message_number()?;
        if number < 0 || number as usize >= self.messages.len() {
            return None;
        }
        Some(&self.messages[number as usize])
    }

    pub fn resolve_choice(&self, index: usize) -> Option<&str> {
        self.choices.get(index).map(String::as_str)
    }
}

fn xor_bytes(data: &[u8], key: u8) -> Vec<u8> {
    if key == 0 {
        return data.to_vec();
    }
    data.iter().map(|b| b ^ key).collect()
}

#[allow(clippy::too_many_arguments)]
fn read_string_item(
    reader: &mut ByteReader<'_>,
    encrypted: bool,
    xor_key: u8,
    encoding: &str,
    policy: EncodingErrorPolicy,
    extension_table: &[u16],
    placeholders: bool,
    what: &str,
) -> Result<(Vec<u8>, DecodeReport, usize)> {
    let item_offset = reader.offset();
    let length = reader.u16(&format!("{what} byte length"))? as usize;
    let raw = reader.read(length, what)?.to_vec();
    let raw = if encrypted {
        xor_bytes(&raw, xor_key)
    } else {
        raw
    };
    let report = decode_message_text_report_with_extension(
        &raw,
        encoding,
        policy,
        placeholders,
        extension_table,
    )?;
    Ok((raw, report, item_offset.saturating_add(2)))
}

fn append_issue_samples(
    samples: &mut Vec<MessageEncodingIssue>,
    field: &str,
    raw_file_offset: usize,
    report: &DecodeReport,
) {
    for issue in &report.issues {
        if samples.len() >= ENCODING_ISSUE_SAMPLE_LIMIT {
            break;
        }
        samples.push(MessageEncodingIssue {
            field: field.to_string(),
            offset: issue.offset,
            file_offset: raw_file_offset.saturating_add(issue.offset),
            bytes: issue.bytes.clone(),
        });
    }
}

fn read_voice_strings(
    reader: &mut ByteReader<'_>,
    count: usize,
    message_index: usize,
) -> Result<(Vec<String>, Vec<Vec<u8>>)> {
    let mut voices = Vec::new();
    let mut raw_voices = Vec::new();
    for voice_index in 0..count {
        let mut buf = Vec::new();
        loop {
            if reader.remaining() < 2 {
                return Err(truncated_error(format!(
                    "message {message_index} voice {voice_index} is missing UTF-16LE terminator"
                )));
            }
            let unit = reader.read(2, "voice UTF-16LE code unit")?;
            if unit == [0, 0] {
                break;
            }
            buf.extend_from_slice(unit);
        }
        let text = decode_utf16le(
            &buf,
            &format!("message {message_index} voice {voice_index}"),
        )?;
        voices.push(text);
        raw_voices.push(buf);
    }
    Ok((voices, raw_voices))
}

pub fn parse_message_file(
    data: &[u8],
    encoding: &str,
    errors: &str,
    placeholders: bool,
) -> Result<MessageFile> {
    let policy = EncodingErrorPolicy::parse(errors)?;
    parse_message_file_with_policy(data, encoding, policy, placeholders)
}

pub fn parse_message_file_with_policy(
    data: &[u8],
    encoding: &str,
    policy: EncodingErrorPolicy,
    placeholders: bool,
) -> Result<MessageFile> {
    let config = TextDecodeConfig::new(encoding, policy)?;
    parse_message_file_with_text_config(data, &config, placeholders)
}

pub fn parse_message_file_with_text_config(
    data: &[u8],
    text_config: &TextDecodeConfig,
    placeholders: bool,
) -> Result<MessageFile> {
    let encoding = &text_config.encoding;
    let policy = text_config.error_policy;
    let extension_table = text_config.extension_table.as_slice();
    validate_encoding_label(encoding)?;
    if data.len() > MAX_MESSAGE_FILE_BYTES {
        return Err(format_error(format!(
            "message.dat is too large ({} bytes; safety limit {MAX_MESSAGE_FILE_BYTES})",
            data.len()
        )));
    }
    if data.len() < 0x15 {
        return Err(truncated_error("message.dat is shorter than its header"));
    }
    let signature = &data[..19];
    if signature != MESSAGE_SIGNATURE {
        if signature.starts_with(MESSAGE_SIGNATURE_PREFIX) {
            return Err(unsupported_error(format!(
                "unsupported message.dat version signature: {signature:?}"
            )));
        }
        return Err(format_error(format!(
            "bad message.dat signature: {signature:?}"
        )));
    }
    let mut diagnostics = Vec::new();
    let encryption_flag = data[0x13];
    let encrypted = encryption_flag != 0;
    let xor_key = data[0x14];
    if encryption_flag != 0 && encryption_flag != 1 {
        diagnostics.push(warn(
            "message.unknown_encryption_flag",
            format!("unknown message encryption flag {encryption_flag}; treated as enabled"),
            Some(0x13),
        ));
    }
    let mut reader = ByteReader::new(data, 0);
    reader.skip(0x15, "message header")?;
    let mut names = Vec::new();
    let mut name_raw = Vec::new();
    let mut choices = Vec::new();
    let mut choice_raw = Vec::new();
    let mut encoding_error_count = 0usize;
    let mut encoding_issues: Vec<MessageEncodingIssue> = Vec::new();
    let mut name_errors = 0usize;
    let mut choice_errors = 0usize;
    let mut text_errors = 0usize;

    let name_count = reader.u32("name count")? as i64;
    check_count(name_count, 2, reader.remaining(), "name table")?;
    for index in 0..name_count {
        let (raw, report, raw_file_offset) = read_string_item(
            &mut reader,
            encrypted,
            xor_key,
            encoding,
            policy,
            extension_table,
            placeholders,
            "name string",
        )?;
        if report.error_count > 0 {
            encoding_error_count += report.error_count;
            name_errors += report.error_count;
            append_issue_samples(
                &mut encoding_issues,
                &format!("name[{index}]"),
                raw_file_offset,
                &report,
            );
        }
        name_raw.push(raw);
        names.push(report.text);
    }

    let choice_count = reader.u32("choice count")? as i64;
    check_count(choice_count, 2, reader.remaining(), "choice table")?;
    for index in 0..choice_count {
        let (raw, report, raw_file_offset) = read_string_item(
            &mut reader,
            encrypted,
            xor_key,
            encoding,
            policy,
            extension_table,
            placeholders,
            "choice string",
        )?;
        if report.error_count > 0 {
            encoding_error_count += report.error_count;
            choice_errors += report.error_count;
            append_issue_samples(
                &mut encoding_issues,
                &format!("choice[{index}]"),
                raw_file_offset,
                &report,
            );
        }
        choice_raw.push(raw);
        choices.push(report.text);
    }

    let message_count = reader.u32("message count")? as i64;
    check_count(message_count, 4, reader.remaining(), "message table")?;
    let mut messages = Vec::new();
    let mut tail_count = 0usize;
    let mut first_tail_offset = 0usize;
    for index in 0..message_count as usize {
        let data_offset = reader.offset();
        let block_length = reader.u32("message block length")?;
        if block_length as usize > reader.remaining() {
            return Err(truncated_error(format!(
                "message {index} payload length {block_length} exceeds remaining bytes"
            )));
        }
        let payload = reader
            .read(block_length as usize, "message payload")?
            .to_vec();
        let payload = if encrypted {
            xor_bytes(&payload, xor_key)
        } else {
            payload
        };
        let mut payload_reader = ByteReader::new(&payload, data_offset.saturating_add(4));
        let text_length = payload_reader.u32("message text length")? as usize;
        if text_length > payload_reader.remaining() {
            return Err(truncated_error(format!(
                "message {index} text length {text_length} exceeds payload"
            )));
        }
        let text_raw = payload_reader.read(text_length, "message text")?.to_vec();
        let text_report = decode_message_text_report_with_extension(
            &text_raw,
            encoding,
            policy,
            placeholders,
            extension_table,
        )?;
        if text_report.error_count > 0 {
            encoding_error_count += text_report.error_count;
            text_errors += text_report.error_count;
            append_issue_samples(
                &mut encoding_issues,
                &format!("message[{index}]"),
                data_offset.saturating_add(8),
                &text_report,
            );
        }
        let text = text_report.text;
        let voice_count = payload_reader.u8("message voice count")? as usize;
        let (voices, raw_voices) = read_voice_strings(&mut payload_reader, voice_count, index)?;
        let tail = payload_reader
            .read(payload_reader.remaining(), "message tail")?
            .to_vec();
        if !tail.is_empty() {
            if tail_count == 0 {
                first_tail_offset = payload_reader.offset().saturating_sub(tail.len());
            }
            tail_count += 1;
        }
        messages.push(Message {
            index,
            text_raw,
            text,
            voices,
            voice_raw: raw_voices,
            tail,
            payload_length: block_length,
            data_offset,
        });
    }
    if tail_count > 0 {
        diagnostics.push(info(
            "message.trailing_payload_bytes",
            format!("{tail_count} message payload(s) contain trailing bytes after voices"),
            Some(first_tail_offset),
        ));
    }

    let command_count = reader.u32("command count")? as i64;
    check_count(command_count, 5, reader.remaining(), "command table")?;
    let mut commands = Vec::new();
    let mut invalid_negative_names = 0usize;
    let mut out_of_range_names = 0usize;
    for index in 0..command_count as usize {
        let command_offset = reader.offset();
        let name_index = reader.i32("command name index")?;
        let param_count = reader.u8("command param count")? as usize;
        if param_count > reader.remaining() / 4 {
            return Err(truncated_error(format!(
                "command {index} param count {param_count} exceeds remaining bytes"
            )));
        }
        let mut params = Vec::with_capacity(param_count);
        for _ in 0..param_count {
            params.push(reader.i32("command param")?);
        }
        if name_index < -1 {
            invalid_negative_names += 1;
        } else if name_index >= names.len() as i32 {
            out_of_range_names += 1;
        }
        commands.push(Command {
            index,
            name_index,
            params,
            offset: command_offset,
        });
    }
    if invalid_negative_names > 0 {
        diagnostics.push(warn(
            "message.negative_name_index",
            format!("{invalid_negative_names} command row(s) have a name index below -1"),
            None,
        ));
    }
    if out_of_range_names > 0 {
        diagnostics.push(warn(
            "message.name_index_out_of_range",
            format!("{out_of_range_names} command row(s) reference missing name indices"),
            None,
        ));
    }

    let mut unusual_param_counts = 0usize;
    let mut invalid_params = 0usize;
    let mut duplicate_params = 0usize;
    let mut non_increasing_params = 0usize;
    let mut nonconsecutive_pairs = 0usize;
    let mut seen_params: HashSet<i32> = HashSet::new();
    let mut previous_param: Option<i32> = None;
    let mut first_param_offset: Option<usize> = None;
    for command in &commands {
        if command.params.len() != 1 && command.params.len() != 2 {
            unusual_param_counts += 1;
        }
        for &param in &command.params {
            if param < 0 || param as usize >= messages.len() {
                invalid_params += 1;
            }
            if seen_params.contains(&param) {
                duplicate_params += 1;
            }
            seen_params.insert(param);
            if let Some(previous) = previous_param {
                if param <= previous {
                    non_increasing_params += 1;
                }
            } else {
                first_param_offset = Some(command.offset);
            }
            previous_param = Some(param);
        }
        if command.params.len() == 2 && command.params[1] != command.params[0].saturating_add(1) {
            nonconsecutive_pairs += 1;
        }
    }
    if unusual_param_counts > 0 {
        diagnostics.push(warn(
            "message.unusual_param_count",
            format!("{unusual_param_counts} command row(s) have param_count outside 1..2"),
            None,
        ));
    }
    if invalid_params > 0 {
        diagnostics.push(warn(
            "message.param_index_out_of_range",
            format!("{invalid_params} command param(s) reference missing message indices"),
            None,
        ));
    }
    if duplicate_params > 0 {
        diagnostics.push(warn(
            "message.duplicate_param",
            format!("{duplicate_params} command param(s) repeat a message index"),
            None,
        ));
    }
    if non_increasing_params > 0 {
        diagnostics.push(warn(
            "message.non_increasing_params",
            format!("{non_increasing_params} command param(s) are not strictly increasing"),
            first_param_offset,
        ));
    }
    if nonconsecutive_pairs > 0 {
        diagnostics.push(warn(
            "message.nonconsecutive_pair",
            format!(
                "{nonconsecutive_pairs} two-param command row(s) are not consecutive message indices"
            ),
            None,
        ));
    }

    let trailing_offset = reader.offset();
    let trailing = reader.read(reader.remaining(), "trailing bytes")?.to_vec();
    if !trailing.is_empty() {
        diagnostics.push(warn(
            "message.trailing_bytes",
            format!(
                "message.dat has {} trailing bytes after command table",
                trailing.len()
            ),
            Some(trailing_offset),
        ));
    }
    if encoding_error_count > 0 {
        let mut samples = Vec::new();
        for issue in encoding_issues
            .iter()
            .take(ENCODING_DIAGNOSTIC_SAMPLE_LIMIT)
        {
            samples.push(format!(
                "{} +0x{:X} [{}]",
                issue.field,
                issue.offset,
                bytes_hex(&issue.bytes)
            ));
        }
        if encoding_issues.len() > ENCODING_DIAGNOSTIC_SAMPLE_LIMIT {
            samples.push(format!(
                "... {} further sample(s) omitted",
                encoding_issues.len() - ENCODING_DIAGNOSTIC_SAMPLE_LIMIT
            ));
        }
        if encoding_error_count > encoding_issues.len() {
            samples.push(format!(
                "... {} additional occurrence(s) not sampled",
                encoding_error_count - encoding_issues.len()
            ));
        }
        diagnostics.push(warn(
            "message.encoding_errors",
            format!(
                "message.dat has {encoding_error_count} invalid {encoding} sequence(s) (policy={}; names={name_errors}, choices={choice_errors}, messages={text_errors}); samples=[{}]",
                policy.as_str(),
                samples.join(", ")
            ),
            encoding_issues.first().map(|issue| issue.file_offset),
        ));
    }

    Ok(MessageFile {
        signature: String::from_utf8_lossy(signature).into_owned(),
        encryption_flag,
        encrypted,
        xor_key,
        names,
        choices,
        name_raw,
        choice_raw,
        messages,
        commands,
        trailing,
        diagnostics,
        encoding: encoding.to_string(),
        error_policy: policy,
        extension_table_entries: extension_table.len(),
        encoding_error_count,
        encoding_issues,
    })
}
