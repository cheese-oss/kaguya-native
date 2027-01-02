//! Synthetic fixture builders for native Rust tests (clean-room, no samples).

#![allow(dead_code)]

use encoding_rs::SHIFT_JIS;
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

pub fn u16le(v: u16) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
pub fn i16le(v: i16) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
pub fn u32le(v: u32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
pub fn i32le(v: i32) -> Vec<u8> {
    v.to_le_bytes().to_vec()
}
pub fn concat(parts: &[Vec<u8>]) -> Vec<u8> {
    let mut out = Vec::new();
    for p in parts {
        out.extend_from_slice(p);
    }
    out
}
/// Path to a bundled test font under `tests/fixtures/fonts`.
pub fn fixture_font(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fonts")
        .join(name)
        .to_string_lossy()
        .into_owned()
}
pub fn cp932(text: &str) -> Vec<u8> {
    let (bytes, _, had_errors) = SHIFT_JIS.encode(text);
    assert!(!had_errors, "fixture cp932 encode failed for {text:?}");
    bytes.into_owned()
}
pub fn u16str(text: &str) -> Vec<u8> {
    let mut raw = Vec::new();
    for unit in text.encode_utf16() {
        raw.extend_from_slice(&unit.to_le_bytes());
    }
    let mut out = u16le(raw.len() as u16);
    out.extend_from_slice(&raw);
    out
}
pub fn xor_bytes(data: &[u8], key: &[u8]) -> Vec<u8> {
    data.iter()
        .enumerate()
        .map(|(i, b)| b ^ key[i % key.len()])
        .collect()
}

// ---------------------------------------------------------------------------
// BMR

fn pack_bits(bits: &[u8]) -> Vec<u8> {
    let mut out = vec![0u8; (bits.len() + 7) / 8];
    for (index, bit) in bits.iter().enumerate() {
        if *bit != 0 {
            out[index / 8] |= 1 << (7 - (index % 8));
        }
    }
    out
}

pub fn build_bmr_from_symbols(
    symbols: &[u8],
    primary_index: i32,
    lane_count: u8,
    file_size: Option<i32>,
) -> Vec<u8> {
    let mut distinct: Vec<u8> = symbols.to_vec();
    distinct.sort_unstable();
    distinct.dedup();
    if distinct.is_empty() {
        distinct.push(0);
    }
    assert!(distinct.len() <= 2);
    let mut bits: Vec<u8> = Vec::new();
    let mut codes: Vec<(u8, Vec<u8>)> = Vec::new();
    if distinct.len() == 1 {
        bits.push(0);
        for i in (0..8).rev() {
            bits.push((distinct[0] >> i) & 1);
        }
        codes.push((distinct[0], Vec::new()));
    } else {
        let (left, right) = (distinct[0], distinct[1]);
        bits.push(1);
        bits.push(0);
        for i in (0..8).rev() {
            bits.push((left >> i) & 1);
        }
        bits.push(0);
        for i in (0..8).rev() {
            bits.push((right >> i) & 1);
        }
        codes.push((left, vec![0]));
        codes.push((right, vec![1]));
    }
    for &sym in symbols {
        let code = &codes.iter().find(|(s, _)| *s == sym).unwrap().1;
        bits.extend_from_slice(code);
    }
    let payload = pack_bits(&bits);
    let unpacked = symbols.len() as i32;
    let file_size = file_size.unwrap_or(unpacked);
    let compressed = payload.len() as i32;
    let mut out = b"BMR".to_vec();
    out.push(lane_count);
    out.extend_from_slice(&i32le(file_size));
    out.extend_from_slice(&i32le(primary_index));
    out.extend_from_slice(&i32le(unpacked));
    out.extend_from_slice(&i32le(compressed));
    out.extend_from_slice(&payload);
    out
}

// ---------------------------------------------------------------------------
// LINK archives

#[derive(Clone)]
pub struct LinkEntry {
    pub name: String,
    pub payload: Vec<u8>,
    pub flags: u16,
    pub timestamp: [u16; 6],
}

impl LinkEntry {
    pub fn new(name: &str, payload: &[u8]) -> Self {
        Self {
            name: name.to_string(),
            payload: payload.to_vec(),
            flags: 0,
            timestamp: [2024, 1, 2, 3, 4, 5],
        }
    }
    pub fn flags(mut self, flags: u16) -> Self {
        self.flags = flags;
        self
    }
    pub fn timestamp(mut self, ts: [u16; 6]) -> Self {
        self.timestamp = ts;
        self
    }
}

pub fn build_link6(
    entries: &[LinkEntry],
    archive_label: &[u8],
    reserved: u16,
    trailing: &[u8],
    omit_end_marker: bool,
) -> Vec<u8> {
    let mut out = b"LINK6".to_vec();
    out.extend_from_slice(&u16le(reserved));
    out.push(archive_label.len() as u8);
    out.extend_from_slice(archive_label);
    for entry in entries {
        let mut name_raw = Vec::new();
        for unit in entry.name.encode_utf16() {
            name_raw.extend_from_slice(&unit.to_le_bytes());
        }
        let size = 0x0F + name_raw.len() + entry.payload.len();
        out.extend_from_slice(&u32le(size as u32));
        out.extend_from_slice(&u16le(entry.flags));
        out.extend_from_slice(&u16le(entry.timestamp[0]));
        for v in &entry.timestamp[1..] {
            out.push(*v as u8);
        }
        out.extend_from_slice(&u16le(name_raw.len() as u16));
        out.extend_from_slice(&name_raw);
        out.extend_from_slice(&entry.payload);
    }
    if !omit_end_marker {
        out.extend_from_slice(&u32le(0));
    }
    out.extend_from_slice(trailing);
    out
}

pub fn build_link45(
    version: u8,
    entries: &[LinkEntry],
    header_prefix: Option<&[u8]>,
    trailing: &[u8],
) -> Vec<u8> {
    let default_prefix = format!("LINK{version}\0\0\0\0\0").into_bytes();
    let prefix = header_prefix.unwrap_or(&default_prefix);
    assert_eq!(prefix.len(), 0x0A);
    let mut out = prefix.to_vec();
    for entry in entries {
        let name_raw = cp932(&entry.name);
        let size = 0x10 + name_raw.len() + entry.payload.len();
        out.extend_from_slice(&u32le(size as u32));
        out.extend_from_slice(&u16le(entry.flags));
        out.extend_from_slice(&[0u8; 7]);
        out.push(name_raw.len() as u8);
        out.extend_from_slice(&[0, 0]);
        out.extend_from_slice(&name_raw);
        out.extend_from_slice(&entry.payload);
    }
    out.extend_from_slice(&u32le(0));
    out.extend_from_slice(trailing);
    out
}

pub fn build_legacy_link(entries: &[(&str, &[u8])], trailing: &[u8]) -> Vec<u8> {
    let mut names_block = Vec::new();
    for (name, _) in entries {
        names_block.extend_from_slice(&cp932(name));
        names_block.push(0);
    }
    let header_len = 12usize;
    let table_len = entries.len() * 8;
    let payload_start = header_len + names_block.len() + table_len;
    let mut offsets = Vec::new();
    let mut cursor = payload_start;
    for (_, payload) in entries {
        offsets.push((cursor, payload.len()));
        cursor += payload.len();
    }
    let mut out = b"LINK".to_vec();
    out.extend_from_slice(&u32le(entries.len() as u32));
    out.extend_from_slice(&u32le(names_block.len() as u32));
    out.extend_from_slice(&names_block);
    for (offset, size) in offsets {
        out.extend_from_slice(&u32le(offset as u32));
        out.extend_from_slice(&u32le(size as u32));
    }
    for (_, payload) in entries {
        out.extend_from_slice(payload);
    }
    out.extend_from_slice(trailing);
    out
}

// ---------------------------------------------------------------------------
// Images

pub type Pixel = [u8; 4];
pub type Rows = Vec<Vec<Pixel>>;

fn bgra_payload(rows: &Rows) -> Vec<u8> {
    let mut out = Vec::new();
    for row in rows.iter().rev() {
        for px in row {
            out.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
        }
    }
    out
}

pub fn rgba_expected(rows: &Rows) -> Vec<u8> {
    let mut out = Vec::new();
    for row in rows {
        for px in row {
            out.extend_from_slice(px);
        }
    }
    out
}

pub fn build_ap(width: u32, height: u32, rows: &Rows, depth: i16, trailing: &[u8]) -> Vec<u8> {
    let mut out = b"AP".to_vec();
    out.extend_from_slice(&u32le(width));
    out.extend_from_slice(&u32le(height));
    out.extend_from_slice(&i16le(depth));
    out.extend_from_slice(&bgra_payload(rows));
    out.extend_from_slice(trailing);
    out
}

pub fn build_ap0(width: u32, height: u32, rows: &[Vec<u8>], trailing: &[u8]) -> Vec<u8> {
    let mut out = b"AP-0".to_vec();
    out.extend_from_slice(&u32le(width));
    out.extend_from_slice(&u32le(height));
    for row in rows.iter().rev() {
        out.extend_from_slice(row);
    }
    out.extend_from_slice(trailing);
    out
}

pub fn build_ap2(
    ox: i32,
    oy: i32,
    width: u32,
    height: u32,
    rows: &Rows,
    header_depth: i32,
    trailing: &[u8],
) -> Vec<u8> {
    let mut out = b"AP-2".to_vec();
    out.extend_from_slice(&i32le(ox));
    out.extend_from_slice(&i32le(oy));
    out.extend_from_slice(&u32le(width));
    out.extend_from_slice(&u32le(height));
    out.extend_from_slice(&i32le(header_depth));
    out.extend_from_slice(&bgra_payload(rows));
    out.extend_from_slice(trailing);
    out
}

pub fn build_ap3(
    ox: i32,
    oy: i32,
    width: u32,
    height: u32,
    rows: &Rows,
    bpp: i32,
    trailing: &[u8],
) -> Vec<u8> {
    let mut out = b"AP-3".to_vec();
    out.extend_from_slice(&i32le(ox));
    out.extend_from_slice(&i32le(oy));
    out.extend_from_slice(&u32le(width));
    out.extend_from_slice(&u32le(height));
    out.extend_from_slice(&i32le(bpp));
    for row in rows.iter().rev() {
        for px in row {
            match bpp {
                8 => out.push(px[0]),
                24 => out.extend_from_slice(&[px[2], px[1], px[0]]),
                32 => out.extend_from_slice(&[px[2], px[1], px[0], px[3]]),
                _ => panic!("bad fixture bpp"),
            }
        }
    }
    out.extend_from_slice(trailing);
    out
}

pub fn build_bmp(
    width: i32,
    height: i32,
    rows: &Rows,
    bpp: u16,
    top_down: bool,
    palette: Option<&[Pixel]>,
    compression: u32,
    trailing: &[u8],
) -> Vec<u8> {
    let w = width as usize;
    let h = height.unsigned_abs() as usize;
    let row_bytes = match bpp {
        8 => w,
        24 => w * 3,
        32 => w * 4,
        _ => panic!("bad bmp bpp"),
    };
    let stride = (row_bytes + 3) & !3;
    let ordered: Vec<&Vec<Pixel>> = if top_down {
        rows.iter().collect()
    } else {
        rows.iter().rev().collect()
    };
    assert_eq!(ordered.len(), h);
    let mut pixels = Vec::new();
    for row in ordered {
        let mut row_data = Vec::new();
        for px in row {
            match bpp {
                8 => {
                    let pal = palette.expect("palette required");
                    let idx = pal.iter().position(|p| p == px).expect("pixel in palette");
                    row_data.push(idx as u8);
                }
                24 => row_data.extend_from_slice(&[px[2], px[1], px[0]]),
                32 => row_data.extend_from_slice(&[px[2], px[1], px[0], px[3]]),
                _ => unreachable!(),
            }
        }
        pixels.extend_from_slice(&row_data);
        pixels.extend(std::iter::repeat(0).take(stride - row_data.len()));
    }
    let mut palette_bytes = Vec::new();
    for px in palette.unwrap_or(&[]) {
        palette_bytes.extend_from_slice(&[px[2], px[1], px[0], 0]);
    }
    let pixel_offset = 14 + 40 + palette_bytes.len();
    let file_size = pixel_offset + pixels.len();
    let mut out = b"BM".to_vec();
    out.extend_from_slice(&u32le(file_size as u32));
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&u32le(pixel_offset as u32));
    out.extend_from_slice(&u32le(40));
    out.extend_from_slice(&i32le(width));
    out.extend_from_slice(&i32le(if top_down { -height } else { height }));
    out.extend_from_slice(&u16le(1));
    out.extend_from_slice(&u16le(bpp));
    out.extend_from_slice(&u32le(compression));
    out.extend_from_slice(&u32le(pixels.len() as u32));
    out.extend_from_slice(&i32le(2835));
    out.extend_from_slice(&i32le(2835));
    out.extend_from_slice(&u32le(if palette.is_some() {
        palette.unwrap().len() as u32
    } else {
        0
    }));
    out.extend_from_slice(&u32le(0));
    out.extend_from_slice(&palette_bytes);
    out.extend_from_slice(&pixels);
    out.extend_from_slice(trailing);
    out
}

// ---------------------------------------------------------------------------
// Animations

#[derive(Clone)]
pub struct AnimFrame {
    pub dx: i32,
    pub dy: i32,
    pub width: u32,
    pub height: u32,
    pub channels: i32,
    pub rows: Rows,
}

fn append_frame_pixels(out: &mut Vec<u8>, channels: i32, rows: &Rows) {
    for row in rows.iter().rev() {
        for px in row {
            match channels {
                1 => out.push(px[0]),
                3 => out.extend_from_slice(&[px[2], px[1], px[0]]),
                4 => out.extend_from_slice(&[px[2], px[1], px[0], px[3]]),
                _ => panic!("bad channels"),
            }
        }
    }
}

pub fn build_an00(
    frames: &[AnimFrame],
    base_offset: (i32, i32),
    base_size: (u32, u32),
    timing: &[[u8; 4]],
    reserved16: [u8; 2],
) -> Vec<u8> {
    let mut out = b"AN00".to_vec();
    out.extend_from_slice(&i32le(base_offset.0));
    out.extend_from_slice(&i32le(base_offset.1));
    out.extend_from_slice(&u32le(base_size.0));
    out.extend_from_slice(&u32le(base_size.1));
    out.extend_from_slice(&i16le(timing.len() as i16));
    out.extend_from_slice(&reserved16);
    for t in timing {
        out.extend_from_slice(t);
    }
    out.extend_from_slice(&i16le(frames.len() as i16));
    for frame in frames {
        out.extend_from_slice(&i32le(frame.dx));
        out.extend_from_slice(&i32le(frame.dy));
        out.extend_from_slice(&u32le(frame.width));
        out.extend_from_slice(&u32le(frame.height));
        append_frame_pixels(&mut out, frame.channels, &frame.rows);
    }
    out
}

pub fn build_an10(frames: &[AnimFrame], base_offset: (i32, i32), base_size: (u32, u32)) -> Vec<u8> {
    let mut out = b"AN10".to_vec();
    out.extend_from_slice(&i32le(base_offset.0));
    out.extend_from_slice(&i32le(base_offset.1));
    out.extend_from_slice(&u32le(base_size.0));
    out.extend_from_slice(&u32le(base_size.1));
    // One timing pair (wait 1, frame i) per frame; an empty table is invalid.
    out.extend_from_slice(&i16le(frames.len() as i16));
    out.extend_from_slice(&[0, 0]);
    for index in 0..frames.len() as u16 {
        out.extend_from_slice(&u16le(1));
        out.extend_from_slice(&u16le(index));
    }
    out.extend_from_slice(&i16le(frames.len() as i16));
    for frame in frames {
        out.extend_from_slice(&i32le(frame.dx));
        out.extend_from_slice(&i32le(frame.dy));
        out.extend_from_slice(&u32le(frame.width));
        out.extend_from_slice(&u32le(frame.height));
        out.extend_from_slice(&i32le(frame.channels));
        append_frame_pixels(&mut out, frame.channels, &frame.rows);
    }
    out
}

pub fn build_an20(
    frames: &[AnimFrame],
    control: &[(u8, Vec<u8>)],
    table2: &[[u8; 8]],
    base_offset: (i32, i32),
    base_size: (u32, u32),
    reserved06: [u8; 2],
) -> Vec<u8> {
    let mut out = b"AN20".to_vec();
    out.extend_from_slice(&i16le(control.len() as i16));
    out.extend_from_slice(&reserved06);
    for (tag, payload) in control {
        out.push(*tag);
        out.extend_from_slice(payload);
    }
    out.extend_from_slice(&u16le(table2.len() as u16));
    for entry in table2 {
        out.extend_from_slice(entry);
    }
    out.extend_from_slice(&i16le(frames.len() as i16));
    out.extend_from_slice(&i32le(base_offset.0));
    out.extend_from_slice(&i32le(base_offset.1));
    out.extend_from_slice(&u32le(base_size.0));
    out.extend_from_slice(&u32le(base_size.1));
    for frame in frames {
        out.extend_from_slice(&i32le(frame.dx));
        out.extend_from_slice(&i32le(frame.dy));
        out.extend_from_slice(&u32le(frame.width));
        out.extend_from_slice(&u32le(frame.height));
        out.extend_from_slice(&i32le(frame.channels));
        append_frame_pixels(&mut out, frame.channels, &frame.rows);
    }
    out
}

pub fn build_an21(
    width: u32,
    height: u32,
    channels: i32,
    base_rows: &Rows,
    deltas: &[(u8, Vec<u8>)],
    control: &[(u8, Vec<u8>)],
    table2: &[[u8; 8]],
    base_offset: (i32, i32),
    skipped16: [u8; 16],
) -> Vec<u8> {
    let mut out = b"AN21".to_vec();
    out.extend_from_slice(&i16le(control.len() as i16));
    out.extend_from_slice(&[0, 0]);
    for (tag, payload) in control {
        out.push(*tag);
        out.extend_from_slice(payload);
    }
    out.extend_from_slice(&u16le(table2.len() as u16));
    for entry in table2 {
        out.extend_from_slice(entry);
    }
    out.extend_from_slice(b"[PIC]10");
    out.extend_from_slice(&i16le((1 + deltas.len()) as i16));
    out.extend_from_slice(&skipped16);
    out.extend_from_slice(&i32le(base_offset.0));
    out.extend_from_slice(&i32le(base_offset.1));
    out.extend_from_slice(&u32le(width));
    out.extend_from_slice(&u32le(height));
    out.extend_from_slice(&i32le(channels));
    append_frame_pixels(&mut out, channels, base_rows);
    for (step, packed) in deltas {
        out.push(*step);
        out.extend_from_slice(&u32le(packed.len() as u32));
        out.extend_from_slice(packed);
    }
    out
}

pub fn build_pl00() -> Vec<u8> {
    let mut out = b"PL00".to_vec();
    out.extend_from_slice(&[0u8; 32]);
    out
}

pub fn build_pl10(
    width: u32,
    height: u32,
    channels: i32,
    pixels: &[u8],
    prefix_payload: &[u8],
) -> Vec<u8> {
    assert!(prefix_payload.len() <= 0x1E - 4);
    let mut body = b"PL10".to_vec();
    body.extend_from_slice(prefix_payload);
    body.resize(0x1E, 0);
    body.extend_from_slice(&u32le(width));
    body.extend_from_slice(&u32le(height));
    body.extend_from_slice(&i32le(channels));
    body.extend_from_slice(pixels);
    body
}

// ---------------------------------------------------------------------------
// message.dat

pub struct MessageItem {
    pub text: Vec<u8>,
    pub voices: Vec<String>,
    pub tail: Vec<u8>,
}
impl MessageItem {
    pub fn text(text: &str) -> Self {
        Self {
            text: cp932(text),
            voices: Vec::new(),
            tail: Vec::new(),
        }
    }
    pub fn raw(text: &[u8]) -> Self {
        Self {
            text: text.to_vec(),
            voices: Vec::new(),
            tail: Vec::new(),
        }
    }
    pub fn voices(mut self, voices: &[&str]) -> Self {
        self.voices = voices.iter().map(|s| s.to_string()).collect();
        self
    }
    pub fn tail(mut self, tail: &[u8]) -> Self {
        self.tail = tail.to_vec();
        self
    }
}

pub struct MessageBuilder {
    pub names: Vec<Vec<u8>>,
    pub choices: Vec<Vec<u8>>,
    pub messages: Vec<MessageItem>,
    pub commands: Vec<(i32, Vec<i32>)>,
    pub encrypted: bool,
    pub encryption_flag: Option<u8>,
    pub xor_key: u8,
    pub trailing: Vec<u8>,
    pub signature: Vec<u8>,
}
impl Default for MessageBuilder {
    fn default() -> Self {
        Self {
            names: Vec::new(),
            choices: Vec::new(),
            messages: Vec::new(),
            commands: Vec::new(),
            encrypted: false,
            encryption_flag: None,
            xor_key: 0xA7,
            trailing: Vec::new(),
            signature: b"[SCR-MESSAGE]ver4.0".to_vec(),
        }
    }
}
impl MessageBuilder {
    pub fn build(&self) -> Vec<u8> {
        let flag = self
            .encryption_flag
            .unwrap_or(if self.encrypted { 1 } else { 0 });
        let xor_active = flag != 0;
        let mut out = self.signature.clone();
        out.push(flag);
        out.push(self.xor_key);
        let push_string = |out: &mut Vec<u8>, raw: &[u8]| {
            let stored = if xor_active {
                raw.iter().map(|b| b ^ self.xor_key).collect::<Vec<_>>()
            } else {
                raw.to_vec()
            };
            out.extend_from_slice(&u16le(stored.len() as u16));
            out.extend_from_slice(&stored);
        };
        out.extend_from_slice(&u32le(self.names.len() as u32));
        for name in &self.names {
            push_string(&mut out, name);
        }
        out.extend_from_slice(&u32le(self.choices.len() as u32));
        for choice in &self.choices {
            push_string(&mut out, choice);
        }
        out.extend_from_slice(&u32le(self.messages.len() as u32));
        for message in &self.messages {
            let mut payload = Vec::new();
            payload.extend_from_slice(&u32le(message.text.len() as u32));
            payload.extend_from_slice(&message.text);
            payload.push(message.voices.len() as u8);
            for voice in &message.voices {
                for unit in voice.encode_utf16() {
                    payload.extend_from_slice(&unit.to_le_bytes());
                }
                payload.extend_from_slice(&[0, 0]);
            }
            payload.extend_from_slice(&message.tail);
            let stored = if xor_active {
                payload.iter().map(|b| b ^ self.xor_key).collect::<Vec<_>>()
            } else {
                payload
            };
            out.extend_from_slice(&u32le(stored.len() as u32));
            out.extend_from_slice(&stored);
        }
        out.extend_from_slice(&u32le(self.commands.len() as u32));
        for (name_index, params) in &self.commands {
            out.extend_from_slice(&i32le(*name_index));
            out.push(params.len() as u8);
            for param in params {
                out.extend_from_slice(&i32le(*param));
            }
        }
        out.extend_from_slice(&self.trailing);
        out
    }
}

// ---------------------------------------------------------------------------
// params.dat

pub struct SettingSpec {
    pub name: String,
    pub values: Vec<(String, String)>,
    pub children: Vec<SettingSpec>,
}
impl SettingSpec {
    pub fn leaf(name: &str, values: &[(&str, &str)]) -> Self {
        Self {
            name: name.into(),
            values: values
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            children: Vec::new(),
        }
    }
    fn encode(&self) -> Vec<u8> {
        let mut out = u16str(&self.name);
        out.extend_from_slice(&i32le(self.values.len() as i32));
        for (k, v) in &self.values {
            out.extend_from_slice(&u16str(k));
            out.extend_from_slice(&u16str(v));
        }
        out.extend_from_slice(&i32le(self.children.len() as i32));
        for child in &self.children {
            out.extend_from_slice(&child.encode());
        }
        out
    }
}

pub enum FileSpec {
    Plain(String),
    Group(String, Vec<String>),
    Exc(String, String, i32, i32),
}

pub struct SequenceSpec {
    pub name: String,
    pub commands: Vec<(u8, Vec<u8>)>,
}

pub struct ThumbSpec {
    pub name: String,
    pub labels: Vec<String>,
    pub unknown_value_2: i32,
    pub unknown_value_3: i32,
    pub unknown_value_4: i32,
}

pub struct CgSpec {
    pub name: String,
    pub items: Vec<(String, (i32, i32), i32)>,
}

pub struct SceneRegSpec {
    pub name: String,
    pub items: Vec<(String, String, Option<i32>)>,
}

pub struct ParamsSpec {
    pub version: (u8, u8),
    pub signature: Option<Vec<u8>>,
    pub unknown_value_1: u16,
    pub screen: (u32, u32),
    pub layer_capacities: Vec<u8>,
    pub title: String,
    pub subtitle: String,
    pub maker_name: String,
    pub name_edit_permissions: u8,
    pub given_name: String,
    pub family_name: String,
    pub archives: Vec<(String, String)>,
    pub one_shot_channels: i32,
    pub effect_loop_channels: i32,
    pub voice_channels: i32,
    pub character_loop_channels: i32,
    pub ducking_mode: u8,
    pub sound_tree: Option<SettingSpec>,
    pub colour_tree: Option<SettingSpec>,
    pub window_tree: Option<SettingSpec>,
    pub unknown_list_1: Vec<(i32, i32, i32)>,
    pub picture_key: Vec<u8>,
    pub sequences: Vec<SequenceSpec>,
    pub unknown_list_2: Vec<String>,
    pub unknown_list_3: Vec<(String, i32)>,
    pub unknown_string_1: String,
    pub unknown_list_4: Vec<Vec<String>>,
    pub thumbnails: Vec<ThumbSpec>,
    pub scene_names: Vec<String>,
    pub picture_gallery: Vec<CgSpec>,
    pub scene_gallery: Vec<SceneRegSpec>,
    pub file_table: Vec<FileSpec>,
    pub layer_group_table: Vec<Vec<i32>>,
    pub picture_groups: Vec<(String, Vec<i32>)>,
    pub background_groups: Vec<(String, Vec<i32>)>,
    pub named_positions: Vec<(String, i32, i32)>,
    pub trailing: Vec<u8>,
}

impl ParamsSpec {
    pub fn new(version: (u8, u8)) -> Self {
        Self {
            version,
            signature: None,
            unknown_value_1: 0x1234,
            screen: (1280, 720),
            layer_capacities: vec![1, 2, 3, 4, 5, 6, 7],
            title: "Synthetic Title".into(),
            subtitle: "Synthetic Subtitle".into(),
            maker_name: "Synthetic Company".into(),
            name_edit_permissions: 1,
            given_name: "PlayerFirst".into(),
            family_name: "PlayerLast".into(),
            archives: Vec::new(),
            one_shot_channels: 3,
            effect_loop_channels: 3,
            voice_channels: 1,
            character_loop_channels: if version.1 >= 8 { 3 } else { 2 },
            ducking_mode: 2,
            sound_tree: None,
            colour_tree: None,
            window_tree: None,
            unknown_list_1: Vec::new(),
            picture_key: vec![0x12, 0x34, 0x56, 0x78],
            sequences: Vec::new(),
            unknown_list_2: Vec::new(),
            unknown_list_3: Vec::new(),
            unknown_string_1: "E0".into(),
            unknown_list_4: Vec::new(),
            thumbnails: Vec::new(),
            scene_names: Vec::new(),
            picture_gallery: Vec::new(),
            scene_gallery: Vec::new(),
            file_table: Vec::new(),
            layer_group_table: Vec::new(),
            picture_groups: Vec::new(),
            background_groups: Vec::new(),
            named_positions: Vec::new(),
            trailing: Vec::new(),
        }
    }

    pub fn build(&self) -> Vec<u8> {
        let (major, minor) = self.version;
        let signature = self
            .signature
            .clone()
            .unwrap_or_else(|| format!("[SCR-PARAMS]v0{major}.{minor}").into_bytes());
        let mut out = signature;
        out.extend_from_slice(&u16le(self.unknown_value_1));
        out.extend_from_slice(&u32le(self.screen.0));
        out.extend_from_slice(&u32le(self.screen.1));
        out.push(self.layer_capacities.len() as u8);
        out.extend_from_slice(&self.layer_capacities);
        out.extend_from_slice(&u16str(&self.title));
        out.extend_from_slice(&u16str(&self.subtitle));
        out.extend_from_slice(&u16str(&self.maker_name));
        out.push(self.name_edit_permissions);
        out.extend_from_slice(&u16str(&self.given_name));
        out.extend_from_slice(&u16str(&self.family_name));
        out.push(self.archives.len() as u8);
        for (name, source) in &self.archives {
            out.extend_from_slice(&u16str(name));
            out.extend_from_slice(&u16str(source));
        }
        out.extend_from_slice(&i32le(self.one_shot_channels));
        out.extend_from_slice(&i32le(self.effect_loop_channels));
        out.extend_from_slice(&i32le(self.voice_channels));
        if minor >= 3 {
            out.extend_from_slice(&i32le(self.character_loop_channels));
        }
        if minor >= 5 {
            out.push(self.ducking_mode);
        }
        if minor >= 2 {
            for spec in [
                &self.sound_tree,
                &self.colour_tree,
                &self.window_tree,
            ] {
                match spec {
                    None => out.push(0),
                    Some(tag) => {
                        out.push(1);
                        out.extend_from_slice(&tag.encode());
                    }
                }
            }
        }
        if minor >= 3 {
            out.extend_from_slice(&i32le(self.unknown_list_1.len() as i32));
            for (x, y, z) in &self.unknown_list_1 {
                out.extend_from_slice(&i32le(*x));
                out.extend_from_slice(&i32le(*y));
                out.extend_from_slice(&i32le(*z));
            }
        }
        out.extend_from_slice(&i32le(self.picture_key.len() as i32));
        out.extend_from_slice(&self.picture_key);
        if minor >= 2 {
            out.push(self.sequences.len() as u8);
            for sequence in &self.sequences {
                out.extend_from_slice(&u16str(&sequence.name));
                out.extend_from_slice(b"[Demo3.0]");
                out.extend_from_slice(&i16le(sequence.commands.len() as i16));
                for (code, payload) in &sequence.commands {
                    out.push(*code);
                    out.push((payload.len() + 2) as u8);
                    out.extend_from_slice(payload);
                }
            }
        }
        if minor >= 1 {
            out.extend_from_slice(&i32le(self.unknown_list_2.len() as i32));
            for item in &self.unknown_list_2 {
                out.extend_from_slice(&u16str(item));
            }
            out.extend_from_slice(&i32le(self.unknown_list_3.len() as i32));
            for (name, value) in &self.unknown_list_3 {
                out.extend_from_slice(&u16str(name));
                out.extend_from_slice(&i32le(*value));
            }
        }
        if minor >= 4 {
            out.extend_from_slice(&u16str(&self.unknown_string_1));
            out.extend_from_slice(&i32le(self.unknown_list_4.len() as i32));
            for inner in &self.unknown_list_4 {
                out.extend_from_slice(&i32le(inner.len() as i32));
                for item in inner {
                    out.extend_from_slice(&u16str(item));
                }
            }
        }
        if minor >= 3 {
            out.extend_from_slice(&i32le((self.thumbnails.len() * 11) as i32));
            for thumb in &self.thumbnails {
                out.extend_from_slice(&tagged_text(&thumb.name));
                for label in &thumb.labels {
                    out.extend_from_slice(&tagged_text(label));
                }
                out.extend_from_slice(&tagged_number(thumb.unknown_value_2));
                out.extend_from_slice(&tagged_number(thumb.unknown_value_3));
                out.extend_from_slice(&tagged_number(thumb.unknown_value_4));
            }
        }
        out.extend_from_slice(&i32le(self.scene_names.len() as i32));
        for scene in &self.scene_names {
            out.extend_from_slice(&tagged_text(scene));
        }
        let total_cg: i32 = self
            .picture_gallery
            .iter()
            .map(|e| 2 + 3 * e.items.len() as i32)
            .sum();
        out.extend_from_slice(&i32le(total_cg));
        for entry in &self.picture_gallery {
            out.extend_from_slice(&tagged_text(&entry.name));
            out.extend_from_slice(&tagged_number(entry.items.len() as i32));
            for (name, (x, y), unknown_value_6) in &entry.items {
                out.extend_from_slice(&tagged_text(name));
                out.extend_from_slice(&tagged_pair(*x, *y));
                out.extend_from_slice(&tagged_number(*unknown_value_6));
            }
        }
        let fields_per_item = if minor >= 8 { 3 } else { 2 };
        let total_scenes: i32 = self
            .scene_gallery
            .iter()
            .map(|e| 2 + fields_per_item * e.items.len() as i32)
            .sum();
        out.extend_from_slice(&i32le(total_scenes));
        for entry in &self.scene_gallery {
            out.extend_from_slice(&tagged_text(&entry.name));
            out.extend_from_slice(&tagged_number(entry.items.len() as i32));
            for (name, file, int_val) in &entry.items {
                out.extend_from_slice(&tagged_text(name));
                if minor >= 8 {
                    out.extend_from_slice(&tagged_number(int_val.unwrap_or(1)));
                }
                out.extend_from_slice(&tagged_text(file));
            }
        }
        if minor >= 7 {
            out.extend_from_slice(&i32le(self.file_table.len() as i32));
            for spec in &self.file_table {
                match spec {
                    FileSpec::Plain(name) => {
                        out.extend_from_slice(&u16str(name));
                        out.push(0);
                    }
                    FileSpec::Group(name, group) => {
                        out.extend_from_slice(&u16str(name));
                        out.push(1);
                        out.extend_from_slice(&i32le(group.len() as i32));
                        for alt in group {
                            out.extend_from_slice(&u16str(alt));
                        }
                    }
                    FileSpec::Exc(name, exc_name, f4, f8) => {
                        out.extend_from_slice(&u16str(name));
                        out.push(2);
                        out.extend_from_slice(&u16str(exc_name));
                        out.extend_from_slice(&i32le(*f4));
                        out.extend_from_slice(&i32le(*f8));
                    }
                }
            }
        }
        out.extend_from_slice(&i32le(self.layer_group_table.len() as i32));
        for indices in &self.layer_group_table {
            out.push(indices.len() as u8);
            for index in indices {
                out.extend_from_slice(&i32le(*index));
            }
        }
        for groups in [&self.picture_groups, &self.background_groups] {
            out.extend_from_slice(&i32le(groups.len() as i32));
            for (name, items) in groups {
                out.extend_from_slice(&u16str(name));
                if minor >= 6 {
                    out.extend_from_slice(&u16le(items.len() as u16));
                } else {
                    out.push(items.len() as u8);
                }
                for item in items {
                    out.extend_from_slice(&i32le(*item));
                }
            }
        }
        out.extend_from_slice(&i32le(self.named_positions.len() as i32));
        for (name, script_number, byte_offset) in &self.named_positions {
            out.extend_from_slice(&u16str(name));
            out.extend_from_slice(&i32le(*script_number));
            out.extend_from_slice(&i32le(*byte_offset));
        }
        out.extend_from_slice(&self.trailing);
        out
    }
}

pub fn tagged_text(text: &str) -> Vec<u8> {
    concat(&[i32le(0), u16str(text)])
}
pub fn tagged_number(value: i32) -> Vec<u8> {
    concat(&[i32le(1), i32le(value)])
}
pub fn tagged_pair(x: i32, y: i32) -> Vec<u8> {
    concat(&[i32le(2), i32le(x), i32le(y)])
}

// ---------------------------------------------------------------------------
// Scripts

pub fn instruction(opcode: u16, payload: &[u8]) -> Vec<u8> {
    let mut out = u16le(opcode);
    out.extend_from_slice(&u16le((4 + payload.len()) as u16));
    out.extend_from_slice(payload);
    out
}

pub fn instruction_with_length(opcode: u16, payload: &[u8], length: u16) -> Vec<u8> {
    let mut out = u16le(opcode);
    out.extend_from_slice(&u16le(length));
    out.extend_from_slice(payload);
    out
}

pub fn layer_record_0e(
    layer_group: u16,
    flags: u16,
    layer: u8,
    x: i16,
    y: i16,
    reserved: u8,
    trailer: &[u8],
) -> Vec<u8> {
    assert_eq!(trailer.len(), 2);
    let mut out = u16le(0x000E);
    out.extend_from_slice(&u16le(layer_group));
    out.extend_from_slice(&u16le(flags));
    out.push(layer);
    out.extend_from_slice(&i16le(x));
    out.extend_from_slice(&i16le(y));
    out.push(reserved);
    out.extend_from_slice(trailer);
    out
}

pub fn layer_record_1a(
    layer_group: u16,
    flags: u16,
    layer: u8,
    x: i16,
    y: i16,
    reserved: u8,
    mode: u8,
    constant: u8,
    values: (i32, i32, i32),
) -> Vec<u8> {
    let mut out = u16le(0x001A);
    out.extend_from_slice(&u16le(layer_group));
    out.extend_from_slice(&u16le(flags));
    out.push(layer);
    out.extend_from_slice(&i16le(x));
    out.extend_from_slice(&i16le(y));
    out.push(reserved);
    out.push(mode);
    out.push(constant);
    out.extend_from_slice(&i32le(values.0));
    out.extend_from_slice(&i32le(values.1));
    out.extend_from_slice(&i32le(values.2));
    out
}

pub fn build_script(
    instructions: &[Vec<u8>],
    minor: u8,
    save_offsets: Option<Vec<u32>>,
    layer_groups: &[Vec<Vec<u8>>],
    layer_region_trailing: &[u8],
) -> Vec<u8> {
    let code = concat(instructions);
    let mut header = format!("[SCR-Ver5.{minor}]").into_bytes();
    header.extend_from_slice(&u32le(code.len() as u32));
    let save_offsets = save_offsets.unwrap_or_else(|| {
        let mut offsets = Vec::new();
        let mut pos = 0usize;
        for raw in instructions {
            let opcode = u16::from_le_bytes([raw[0], raw[1]]);
            let length = u16::from_le_bytes([raw[2], raw[3]]) as usize;
            if matches!(opcode, 0x07 | 0x08 | 0x19) {
                offsets.push((0x10 + pos) as u32);
            }
            pos += length;
        }
        offsets
    });
    let mut region = Vec::new();
    let mut group_offsets = Vec::new();
    for group in layer_groups {
        group_offsets.push(region.len() as u32);
        region.push(group.len() as u8);
        for record in group {
            region.extend_from_slice(record);
        }
    }
    region.extend_from_slice(layer_region_trailing);
    let mut out = header;
    out.extend_from_slice(&code);
    out.extend_from_slice(b"[SAVE]");
    out.extend_from_slice(&u32le(save_offsets.len() as u32));
    for off in save_offsets {
        out.extend_from_slice(&u32le(off));
    }
    out.extend_from_slice(b"[LAYER]");
    out.extend_from_slice(&u32le(group_offsets.len() as u32));
    for off in group_offsets {
        out.extend_from_slice(&u32le(off));
    }
    out.extend_from_slice(&region);
    out
}

// ---------------------------------------------------------------------------
// Temporary game directories

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

pub struct TempDir {
    pub path: PathBuf,
}
impl TempDir {
    pub fn new(tag: &str) -> Self {
        let id = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "kaguya-native-test-{}-{}-{}",
            std::process::id(),
            tag,
            id
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

#[derive(Clone)]
pub struct AssetSpec {
    pub archive: String,
    pub name: String,
    pub payload: Vec<u8>,
    pub flags: u16,
}
impl AssetSpec {
    pub fn new(archive: &str, name: &str, payload: &[u8]) -> Self {
        Self {
            archive: archive.into(),
            name: name.into(),
            payload: payload.to_vec(),
            flags: 0,
        }
    }
    pub fn flags(mut self, flags: u16) -> Self {
        self.flags = flags;
        self
    }
}

pub fn write_game_dir(
    root: &std::path::Path,
    params: &ParamsSpec,
    message: &MessageBuilder,
    assets: &[AssetSpec],
) {
    fs::create_dir_all(root).unwrap();
    fs::write(root.join("params.dat"), params.build()).unwrap();
    fs::write(root.join("message.dat"), message.build()).unwrap();
    let mut archives: Vec<String> = Vec::new();
    for asset in assets {
        if !archives.contains(&asset.archive) {
            archives.push(asset.archive.clone());
        }
    }
    for archive in archives {
        let entries: Vec<LinkEntry> = assets
            .iter()
            .filter(|a| a.archive == archive)
            .map(|a| LinkEntry::new(&a.name, &a.payload).flags(a.flags))
            .collect();
        let bytes = build_link6(&entries, archive.as_bytes(), 0, b"", false);
        fs::write(root.join(format!("{archive}.arc")), bytes).unwrap();
    }
}

// ---------------------------------------------------------------------------
// Picture decryption

/// A made-up picture key of a valid length.
pub fn test_key() -> Vec<u8> {
    (0x11..0x31).collect()
}

/// Encryption of one block: whole groups of four take the key in order, the
/// bytes left over take the next ones reversed.
pub fn encrypt_block(block: &[u8], key: &[u8]) -> Vec<u8> {
    let s = block.len() / 4 * 4;
    let r = block.len() - s;
    (0..block.len())
        .map(|i| {
            let k = if i < s { i } else { s + r - 1 - (i - s) };
            block[i] ^ key[k % key.len()]
        })
        .collect()
}
