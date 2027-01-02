//! AP*/BMP image decoders, AN*/PL container parsing, and encrypted-range rules.

use std::ops::Range;

use crate::binary::{
    Diagnostic, Result, format_error, info, read_i16_at, read_i32_at, read_u16_at, read_u32_at,
    slice_at, truncated_error, unsupported_error, warn,
};
use crate::compression::expand_lanes;

/// Largest width or height of any kind of picture (16384 pixels).
pub const MAX_IMAGE_DIM: usize = 16384;
pub const MAX_RGBA_BYTES: usize = 256 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Image {
    pub format: String,
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
    pub offset_x: i32,
    pub offset_y: i32,
    pub positioned: bool,
    pub bits_per_pixel: Option<i32>,
    pub header_bits_per_pixel: Option<i32>,
    pub diagnostics: Vec<Diagnostic>,
}

fn validate_dimensions(width: i64, height: i64, what: &str) -> Result<(usize, usize)> {
    if width <= 0 || height <= 0 {
        return Err(format_error(format!(
            "invalid {what} dimensions: {width}x{height}"
        )));
    }
    let w = width as usize;
    let h = height as usize;
    if w > MAX_IMAGE_DIM || h > MAX_IMAGE_DIM {
        return Err(format_error(format!(
            "{what} dimensions {width}x{height} exceed maximum {MAX_IMAGE_DIM}"
        )));
    }
    let bytes = w
        .checked_mul(h)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| format_error(format!("{what} RGBA output size overflow")))?;
    if bytes > MAX_RGBA_BYTES {
        return Err(format_error(format!(
            "{what} RGBA output size exceeds safety limit {MAX_RGBA_BYTES}"
        )));
    }
    Ok((w, h))
}

enum PixelKind {
    Bgra,
    Bgr,
    Gray,
    Palette,
}

#[allow(clippy::too_many_arguments)]
fn convert_rows(
    source: &[u8],
    width: usize,
    height: usize,
    channels: usize,
    kind: PixelKind,
    stride: usize,
    top_down: bool,
    flip: bool,
    palette: Option<&[(u8, u8, u8)]>,
) -> Result<Vec<u8>> {
    let row_bytes = if matches!(kind, PixelKind::Palette) {
        width
    } else {
        width
            .checked_mul(channels)
            .ok_or_else(|| format_error("row size overflow"))?
    };
    if stride < row_bytes {
        return Err(format_error("row stride is smaller than row payload"));
    }
    let need = stride
        .checked_mul(height)
        .ok_or_else(|| format_error("pixel buffer size overflow"))?;
    if source.len() < need {
        return Err(truncated_error(format!(
            "pixel data truncated: need {need} bytes, have {}",
            source.len()
        )));
    }
    let out_len = width
        .checked_mul(height)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| format_error("RGBA output size overflow"))?;
    let mut out = vec![0u8; out_len];
    for dest_row in 0..height {
        let src_row = if top_down {
            dest_row
        } else if flip {
            height - 1 - dest_row
        } else {
            dest_row
        };
        let src_base = src_row * stride;
        let dst_base = dest_row * width * 4;
        match kind {
            PixelKind::Bgra => {
                for x in 0..width {
                    let s = src_base + x * 4;
                    let d = dst_base + x * 4;
                    out[d] = source[s + 2];
                    out[d + 1] = source[s + 1];
                    out[d + 2] = source[s];
                    out[d + 3] = source[s + 3];
                }
            }
            PixelKind::Bgr => {
                for x in 0..width {
                    let s = src_base + x * 3;
                    let d = dst_base + x * 4;
                    out[d] = source[s + 2];
                    out[d + 1] = source[s + 1];
                    out[d + 2] = source[s];
                    out[d + 3] = 0xFF;
                }
            }
            PixelKind::Gray => {
                for x in 0..width {
                    let gray = source[src_base + x];
                    let d = dst_base + x * 4;
                    out[d] = gray;
                    out[d + 1] = gray;
                    out[d + 2] = gray;
                    out[d + 3] = 0xFF;
                }
            }
            PixelKind::Palette => {
                let palette =
                    palette.ok_or_else(|| format_error("missing palette for indexed image"))?;
                for x in 0..width {
                    let index = source[src_base + x] as usize;
                    if index >= palette.len() {
                        return Err(format_error(format!(
                            "palette index {index} outside palette size {}",
                            palette.len()
                        )));
                    }
                    let (r, g, b) = palette[index];
                    let d = dst_base + x * 4;
                    out[d] = r;
                    out[d + 1] = g;
                    out[d + 2] = b;
                    out[d + 3] = 0xFF;
                }
            }
        }
    }
    Ok(out)
}

fn trailing_diagnostic(
    diagnostics: &mut Vec<Diagnostic>,
    actual: usize,
    expected: usize,
    what: &str,
) {
    if actual > expected {
        diagnostics.push(warn(
            "image.trailing_bytes",
            format!(
                "{what} has {} trailing bytes after pixel data",
                actual - expected
            ),
            None,
        ));
    }
}

fn decode_ap_legacy(data: &[u8]) -> Result<Image> {
    slice_at(data, 0, 0x0C, "AP header")?;
    let width = read_u32_at(data, 0x02, "AP width")? as i64;
    let height = read_u32_at(data, 0x06, "AP height")? as i64;
    let bpp = i32::from(read_i16_at(data, 0x0A, "AP bit depth")?);
    let (width, height) = validate_dimensions(width, height, "AP")?;
    if bpp != 24 && bpp != 32 {
        return Err(unsupported_error(format!(
            "unsupported AP bit depth: {bpp}"
        )));
    }
    let expected = width * height * 4;
    let payload = &data[0x0C..];
    if payload.len() < expected {
        return Err(truncated_error(format!(
            "AP pixel data truncated: need {expected} bytes, have {}",
            payload.len()
        )));
    }
    let mut diagnostics = Vec::new();
    trailing_diagnostic(&mut diagnostics, payload.len(), expected, "AP");
    if bpp == 24 {
        diagnostics.push(info(
            "ap.depth_24_is_bgra32",
            "AP bit depth 24 still stores 32-bit BGRA pixels",
            None,
        ));
    }
    let rgba = convert_rows(
        &payload[..expected],
        width,
        height,
        4,
        PixelKind::Bgra,
        width * 4,
        false,
        true,
        None,
    )?;
    Ok(Image {
        format: "AP".into(),
        width,
        height,
        rgba,
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(bpp),
        diagnostics,
    })
}

fn decode_ap0(data: &[u8]) -> Result<Image> {
    slice_at(data, 0, 0x0C, "AP-0 header")?;
    let width = read_u32_at(data, 0x04, "AP-0 width")? as i64;
    let height = read_u32_at(data, 0x08, "AP-0 height")? as i64;
    let (width, height) = validate_dimensions(width, height, "AP-0")?;
    let expected = width * height;
    let payload = &data[0x0C..];
    if payload.len() < expected {
        return Err(truncated_error(format!(
            "AP-0 pixel data truncated: need {expected} bytes, have {}",
            payload.len()
        )));
    }
    let mut diagnostics = Vec::new();
    trailing_diagnostic(&mut diagnostics, payload.len(), expected, "AP-0");
    let rgba = convert_rows(
        &payload[..expected],
        width,
        height,
        1,
        PixelKind::Gray,
        width,
        false,
        true,
        None,
    )?;
    Ok(Image {
        format: "AP-0".into(),
        width,
        height,
        rgba,
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(8),
        header_bits_per_pixel: Some(8),
        diagnostics,
    })
}

fn decode_ap2(data: &[u8]) -> Result<Image> {
    slice_at(data, 0, 0x18, "AP-2 header")?;
    let offset_x = read_i32_at(data, 0x04, "AP-2 offset X")?;
    let offset_y = read_i32_at(data, 0x08, "AP-2 offset Y")?;
    let width = read_u32_at(data, 0x0C, "AP-2 width")? as i64;
    let height = read_u32_at(data, 0x10, "AP-2 height")? as i64;
    let header_bpp = read_i32_at(data, 0x14, "AP-2 bit depth field")?;
    let (width, height) = validate_dimensions(width, height, "AP-2")?;
    let expected = width * height * 4;
    let payload = &data[0x18..];
    if payload.len() < expected {
        return Err(truncated_error(format!(
            "AP-2 pixel data truncated: need {expected} bytes, have {}",
            payload.len()
        )));
    }
    let mut diagnostics = Vec::new();
    trailing_diagnostic(&mut diagnostics, payload.len(), expected, "AP-2");
    if header_bpp != 0 && header_bpp != 24 {
        diagnostics.push(warn(
            "ap2.unusual_depth_field",
            format!("AP-2 header bit-depth field is {header_bpp}; payload decoded as BGRA32"),
            Some(0x14),
        ));
    }
    let rgba = convert_rows(
        &payload[..expected],
        width,
        height,
        4,
        PixelKind::Bgra,
        width * 4,
        false,
        true,
        None,
    )?;
    Ok(Image {
        format: "AP-2".into(),
        width,
        height,
        rgba,
        offset_x,
        offset_y,
        positioned: true,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(header_bpp),
        diagnostics,
    })
}

fn decode_ap3(data: &[u8]) -> Result<Image> {
    slice_at(data, 0, 0x18, "AP-3 header")?;
    let offset_x = read_i32_at(data, 0x04, "AP-3 offset X")?;
    let offset_y = read_i32_at(data, 0x08, "AP-3 offset Y")?;
    let width = read_u32_at(data, 0x0C, "AP-3 width")? as i64;
    let height = read_u32_at(data, 0x10, "AP-3 height")? as i64;
    let bpp = read_i32_at(data, 0x14, "AP-3 bits per pixel")?;
    let (width, height) = validate_dimensions(width, height, "AP-3")?;
    if bpp != 8 && bpp != 24 && bpp != 32 {
        return Err(unsupported_error(format!(
            "unsupported AP-3 bits per pixel: {bpp}"
        )));
    }
    let channels = match bpp {
        8 => 1usize,
        24 => 3usize,
        _ => 4usize,
    };
    let kind = match bpp {
        8 => PixelKind::Gray,
        24 => PixelKind::Bgr,
        _ => PixelKind::Bgra,
    };
    let expected = width
        .checked_mul(height)
        .and_then(|v| v.checked_mul(channels))
        .ok_or_else(|| format_error("AP-3 pixel size overflow"))?;
    let payload = &data[0x18..];
    if payload.len() < expected {
        return Err(truncated_error(format!(
            "AP-3 pixel data truncated: need {expected} bytes, have {}",
            payload.len()
        )));
    }
    let mut diagnostics = Vec::new();
    trailing_diagnostic(&mut diagnostics, payload.len(), expected, "AP-3");
    let rgba = convert_rows(
        &payload[..expected],
        width,
        height,
        channels,
        kind,
        width * channels,
        false,
        true,
        None,
    )?;
    Ok(Image {
        format: "AP-3".into(),
        width,
        height,
        rgba,
        offset_x,
        offset_y,
        positioned: true,
        bits_per_pixel: Some(bpp),
        header_bits_per_pixel: Some(bpp),
        diagnostics,
    })
}

fn decode_bmp(data: &[u8]) -> Result<Image> {
    slice_at(data, 0, 0x36, "BMP headers")?;
    if &data[0..2] != b"BM" {
        return Err(format_error("bad BMP signature"));
    }
    let pixel_offset = read_u32_at(data, 0x0A, "BMP pixel offset")? as usize;
    let dib_size = read_u32_at(data, 0x0E, "BMP DIB header size")? as usize;
    if dib_size < 40 {
        return Err(unsupported_error(format!(
            "unsupported BMP DIB header size: {dib_size}"
        )));
    }
    slice_at(data, 0x0E, dib_size, "BMP DIB header")?;
    let width_raw = read_i32_at(data, 0x12, "BMP width")?;
    let height_raw = read_i32_at(data, 0x16, "BMP height")?;
    let planes = read_u16_at(data, 0x1A, "BMP planes")?;
    let bpp = read_u16_at(data, 0x1C, "BMP bits per pixel")?;
    let compression = read_u32_at(data, 0x1E, "BMP compression")?;
    let colors_used = read_u32_at(data, 0x2E, "BMP colors used")?;
    let mut diagnostics = Vec::new();
    if width_raw <= 0 || height_raw == 0 {
        return Err(format_error(format!(
            "invalid BMP dimensions: {width_raw}x{height_raw}"
        )));
    }
    let top_down = height_raw < 0;
    let height_abs = i64::from(height_raw).unsigned_abs() as i64;
    let (width, height) = validate_dimensions(width_raw as i64, height_abs, "BMP")?;
    if planes != 1 {
        diagnostics.push(warn(
            "bmp.planes",
            format!("BMP planes field is {planes}, expected 1"),
            Some(0x1A),
        ));
    }
    if compression != 0 {
        return Err(unsupported_error(format!(
            "unsupported BMP compression method {compression} (only BI_RGB supported)"
        )));
    }
    if bpp != 8 && bpp != 24 && bpp != 32 {
        return Err(unsupported_error(format!(
            "unsupported BMP bits per pixel: {bpp}"
        )));
    }
    let header_end = 14usize
        .checked_add(dib_size)
        .ok_or_else(|| format_error("BMP header size overflow"))?;
    if pixel_offset < header_end {
        return Err(format_error(format!(
            "BMP pixel offset 0x{pixel_offset:X} overlaps header/metadata"
        )));
    }
    if pixel_offset > data.len() {
        return Err(truncated_error(format!(
            "BMP pixel offset 0x{pixel_offset:X} is beyond file length 0x{:X}",
            data.len()
        )));
    }
    let row_bytes = (width
        .checked_mul(bpp as usize)
        .ok_or_else(|| format_error("BMP row size overflow"))?
        + 7)
        / 8;
    let stride = (row_bytes + 3) & !3;
    let pixel_bytes = stride
        .checked_mul(height)
        .ok_or_else(|| format_error("BMP pixel size overflow"))?;
    let pixel_data = slice_at(data, pixel_offset, pixel_bytes, "BMP pixel data")?;

    let palette: Option<Vec<(u8, u8, u8)>> = if bpp == 8 {
        let palette_count = if colors_used != 0 {
            colors_used as usize
        } else {
            256
        };
        let palette_offset = 14usize + dib_size;
        let palette_end = palette_offset
            .checked_add(
                palette_count
                    .checked_mul(4)
                    .ok_or_else(|| truncated_error("BMP palette size overflow"))?,
            )
            .ok_or_else(|| truncated_error("BMP palette size overflow"))?;
        if palette_end > pixel_offset || palette_end > data.len() {
            return Err(truncated_error(
                "BMP palette extends into pixel data or past EOF",
            ));
        }
        let mut entries = Vec::with_capacity(palette_count);
        for i in 0..palette_count {
            let off = palette_offset + i * 4;
            entries.push((data[off + 2], data[off + 1], data[off]));
        }
        Some(entries)
    } else {
        None
    };
    let (channels, kind) = match bpp {
        8 => (1usize, PixelKind::Palette),
        24 => (3usize, PixelKind::Bgr),
        _ => (4usize, PixelKind::Bgra),
    };
    let rgba = convert_rows(
        pixel_data,
        width,
        height,
        channels,
        kind,
        stride,
        top_down,
        true,
        palette.as_deref(),
    )?;
    Ok(Image {
        format: "BMP".into(),
        width,
        height,
        rgba,
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(bpp as i32),
        header_bits_per_pixel: Some(bpp as i32),
        diagnostics,
    })
}

pub fn decode_image(data: &[u8]) -> Result<Image> {
    if data.len() < 2 {
        return Err(truncated_error("image data is too short for a signature"));
    }
    let magic4 = if data.len() >= 4 { &data[..4] } else { &[][..] };
    if magic4 == b"AP-0" {
        return decode_ap0(data);
    }
    if magic4 == b"AP-2" {
        return decode_ap2(data);
    }
    if magic4 == b"AP-3" {
        return decode_ap3(data);
    }
    if magic4.starts_with(b"AP-") {
        return Err(unsupported_error(format!(
            "unsupported AP variant: {magic4:?}"
        )));
    }
    if &data[..2] == b"AP" {
        return decode_ap_legacy(data);
    }
    if &data[..2] == b"BM" {
        return decode_bmp(data);
    }
    Err(unsupported_error(format!(
        "unrecognized image signature: {:?}",
        &data[..data.len().min(4)]
    )))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlEntry {
    pub offset: usize,
    pub tag: u8,
    pub payload: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnimationFrame {
    pub index: usize,
    pub delta_x: i32,
    pub delta_y: i32,
    pub width: usize,
    pub height: usize,
    pub channels: usize,
    pub data_offset: usize,
    pub stored_size: usize,
    pub record_offset: usize,
    /// Lanes of a run-length packed difference frame.
    pub lanes: Option<u8>,
    pub rgba: Option<Vec<u8>>,
}

/// One playback command for AN00/AN10, AN20 and AN21 animations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimationCommand {
    Nop,
    SetFrame { slot: u32, frame: i32 },
    Wait(u32),
    SetCounter(u32),
    Branch(u32),
    SetValue(u32),
}

/// Most frame slots one animation may use.
const MAX_ANIMATION_SLOTS: u32 = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Animation {
    pub commands: Vec<AnimationCommand>,
    /// Branch records as (target command, value).
    pub branches: Vec<(u32, i32)>,
    pub loop_flag: bool,
    pub slot_count: usize,
    pub magic: String,
    pub base_offset_x: Option<i32>,
    pub base_offset_y: Option<i32>,
    pub base_width: Option<usize>,
    pub base_height: Option<usize>,
    pub frame_count: usize,
    pub frames: Vec<AnimationFrame>,
    pub control_table: Vec<ControlEntry>,
    pub table2: Vec<Vec<u8>>,
    pub reserved_06: Option<Vec<u8>>,
    pub control_table_raw: Vec<Vec<u8>>,
    pub skipped_16: Option<Vec<u8>>,
    pub diagnostics: Vec<Diagnostic>,
}

fn parse_control_entries(
    data: &[u8],
    start: usize,
    count: i32,
) -> Result<(Vec<ControlEntry>, usize)> {
    if count < 0 {
        return Err(format_error(format!(
            "negative animation control entry count: {count}"
        )));
    }
    let mut entries = Vec::new();
    let mut pos = start;
    for _ in 0..count {
        let tag_slice = slice_at(data, pos, 1, "animation control tag")?;
        let tag = tag_slice[0];
        let extra = match tag {
            0 => 0usize,
            1 => 8,
            2..=5 => 4,
            _ => {
                return Err(format_error(format!(
                    "invalid animation control entry tag {tag} at offset 0x{pos:X}"
                )));
            }
        };
        let payload = slice_at(data, pos + 1, extra, "animation control payload")?.to_vec();
        entries.push(ControlEntry {
            offset: pos,
            tag,
            payload,
        });
        pos += 1 + extra;
    }
    Ok((entries, pos))
}

fn le_u32(bytes: &[u8]) -> u32 {
    u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])
}

/// Decode an AN20/AN21 command list and branch records and check them.
fn decode_commands(
    magic: &str,
    control: &[ControlEntry],
    table2: &[Vec<u8>],
) -> Result<(Vec<AnimationCommand>, Vec<(u32, i32)>, usize)> {
    if control.is_empty() {
        return Err(format_error(format!("{magic} has no commands")));
    }
    let mut slot_count = 0u32;
    let mut commands = Vec::with_capacity(control.len());
    for entry in control {
        commands.push(match entry.tag {
            0 => AnimationCommand::Nop,
            1 => {
                let slot = le_u32(&entry.payload);
                if slot >= MAX_ANIMATION_SLOTS {
                    return Err(format_error(format!(
                        "{magic} frame slot {slot} exceeds the limit {MAX_ANIMATION_SLOTS}"
                    )));
                }
                slot_count = slot_count.max(slot + 1);
                AnimationCommand::SetFrame {
                    slot,
                    frame: le_u32(&entry.payload[4..]) as i32,
                }
            }
            2 => AnimationCommand::Wait(le_u32(&entry.payload)),
            3 => AnimationCommand::SetCounter(le_u32(&entry.payload)),
            4 => AnimationCommand::Branch(le_u32(&entry.payload)),
            _ => AnimationCommand::SetValue(le_u32(&entry.payload)),
        });
    }
    if slot_count == 0 {
        return Err(format_error(format!("{magic} never sets a frame")));
    }
    let mut branches = Vec::with_capacity(table2.len());
    for record in table2 {
        let target = le_u32(record);
        if target as usize >= commands.len() {
            return Err(format_error(format!(
                "{magic} branch target {target} is outside the {} commands",
                commands.len()
            )));
        }
        branches.push((target, le_u32(&record[4..]) as i32));
    }
    Ok((commands, branches, slot_count as usize))
}

fn parse_anim00_10(data: &[u8], magic: &str) -> Result<Animation> {
    slice_at(data, 0, 0x14, &format!("{magic} header"))?;
    let min_frame = if magic == "AN00" {
        0x10usize
    } else {
        0x14usize
    };
    let base_ox = read_i32_at(data, 0x04, &format!("{magic} base offset X"))?;
    let base_oy = read_i32_at(data, 0x08, &format!("{magic} base offset Y"))?;
    let base_w = read_u32_at(data, 0x0C, &format!("{magic} base width"))?;
    let base_h = read_u32_at(data, 0x10, &format!("{magic} base height"))?;
    let table_count = read_u16_at(data, 0x14, &format!("{magic} timing count"))?;
    if table_count == 0 {
        return Err(format_error(format!("{magic} has no timing pairs")));
    }
    let timing_bytes = (table_count as usize)
        .checked_mul(4)
        .ok_or_else(|| format_error("timing table size overflow"))?;
    let header_need = 0x16usize
        .checked_add(2)
        .and_then(|v| v.checked_add(timing_bytes))
        .and_then(|v| v.checked_add(2))
        .ok_or_else(|| format_error("timing/frame header size overflow"))?;
    slice_at(
        data,
        0x16,
        header_need - 0x16,
        &format!("{magic} timing/frame header"),
    )?;
    let diagnostics = Vec::new();
    let loop_flag = data[0x16] != 0;
    let mut raw_entries = Vec::new();
    let mut table_pos = 0x18usize;
    for _ in 0..table_count {
        raw_entries.push(data[table_pos..table_pos + 4].to_vec());
        table_pos += 4;
    }
    let frame_count = read_u16_at(data, table_pos, &format!("{magic} frame count"))?;
    if frame_count == 0 {
        return Err(format_error(format!("{magic} has no frames")));
    }
    // Each pair is "set slot 0" followed by "wait".
    let mut commands = Vec::with_capacity(raw_entries.len() * 2);
    for pair in &raw_entries {
        let wait = u16::from_le_bytes([pair[0], pair[1]]);
        let frame = u16::from_le_bytes([pair[2], pair[3]]);
        commands.push(AnimationCommand::SetFrame {
            slot: 0,
            frame: if frame == u16::MAX {
                -1
            } else {
                i32::from(frame)
            },
        });
        commands.push(AnimationCommand::Wait(u32::from(wait)));
    }
    let mut pos = table_pos + 2;
    if frame_count as usize > (data.len() - pos) / min_frame {
        return Err(truncated_error(format!(
            "{magic} frame count cannot fit in remaining bytes"
        )));
    }
    let mut frames = Vec::new();
    for index in 0..frame_count as usize {
        let rec = pos;
        let (header_size, channels) = if magic == "AN00" {
            slice_at(data, rec, 0x10, "AN00 frame header")?;
            (0x10usize, 4usize)
        } else {
            slice_at(data, rec, 0x14, "AN10 frame header")?;
            let channels = read_i32_at(data, rec + 16, "AN10 channels")?;
            if channels != 1 && channels != 3 && channels != 4 {
                return Err(unsupported_error(format!(
                    "unsupported {magic} frame channel count: {channels}"
                )));
            }
            (0x14usize, channels as usize)
        };
        let dx = read_i32_at(data, rec, &format!("{magic} delta X"))?;
        let dy = read_i32_at(data, rec + 4, &format!("{magic} delta Y"))?;
        let w = read_u32_at(data, rec + 8, &format!("{magic} width"))? as i64;
        let h = read_u32_at(data, rec + 12, &format!("{magic} height"))? as i64;
        let (w, h) = validate_dimensions(w, h, &format!("{magic} frame {index}"))?;
        let pixel_size = w
            .checked_mul(h)
            .and_then(|v| v.checked_mul(channels))
            .ok_or_else(|| format_error("animation frame pixel size overflow"))?;
        if pixel_size > MAX_RGBA_BYTES {
            return Err(format_error(
                "animation frame pixel size exceeds safety limit",
            ));
        }
        let pixel_offset = rec + header_size;
        slice_at(
            data,
            pixel_offset,
            pixel_size,
            &format!("{magic} frame pixels"),
        )?;
        frames.push(AnimationFrame {
            index,
            delta_x: dx,
            delta_y: dy,
            width: w,
            height: h,
            channels,
            data_offset: pixel_offset,
            stored_size: pixel_size,
            record_offset: rec,
            lanes: None,
            rgba: None,
        });
        pos = pixel_offset + pixel_size;
    }
    Ok(Animation {
        commands,
        branches: Vec::new(),
        loop_flag,
        slot_count: 1,
        magic: magic.into(),
        base_offset_x: Some(base_ox),
        base_offset_y: Some(base_oy),
        base_width: Some(base_w as usize),
        base_height: Some(base_h as usize),
        frame_count: frame_count as usize,
        frames,
        control_table: Vec::new(),
        table2: Vec::new(),
        reserved_06: None,
        control_table_raw: raw_entries,
        skipped_16: None,
        diagnostics,
    })
}

fn parse_anim20(data: &[u8]) -> Result<Animation> {
    slice_at(data, 0, 0x08, "AN20 header")?;
    let count = i32::from(read_u16_at(data, 0x04, "AN20 control count")?);
    let loop_flag = data[0x06] != 0;
    let reserved = data[0x06..0x08].to_vec();
    let mut diagnostics = Vec::new();
    let (control, mut pos) = parse_control_entries(data, 0x08, count)?;
    let table2_count = read_u16_at(data, pos, "AN20 table2 count")? as usize;
    pos += 2;
    let table2_bytes = table2_count
        .checked_mul(8)
        .ok_or_else(|| truncated_error("AN20 table2 size overflow"))?;
    let table2_data = slice_at(data, pos, table2_bytes, "AN20 table2")?;
    let mut table2 = Vec::new();
    for i in 0..table2_count {
        table2.push(table2_data[i * 8..(i + 1) * 8].to_vec());
    }
    pos += table2_bytes;
    let (commands, branches, slot_count) = decode_commands("AN20", &control, &table2)?;
    let frame_count = read_u16_at(data, pos, "AN20 frame count")?;
    pos += 2;
    if frame_count == 0 {
        return Err(format_error("AN20 has no frames"));
    }
    slice_at(data, pos, 16, "AN20 global placement")?;
    let base_ox = read_i32_at(data, pos, "AN20 base offset X")?;
    let base_oy = read_i32_at(data, pos + 4, "AN20 base offset Y")?;
    let base_w = read_u32_at(data, pos + 8, "AN20 base width")?;
    let base_h = read_u32_at(data, pos + 12, "AN20 base height")?;
    pos += 16;
    if frame_count as usize > (data.len() - pos) / 0x14 {
        return Err(truncated_error(
            "AN20 frame count cannot fit in remaining bytes",
        ));
    }
    let mut frames = Vec::new();
    for index in 0..frame_count as usize {
        let rec = pos;
        slice_at(data, rec, 0x14, "AN20 frame header")?;
        let dx = read_i32_at(data, rec, "AN20 delta X")?;
        let dy = read_i32_at(data, rec + 4, "AN20 delta Y")?;
        let w = read_u32_at(data, rec + 8, "AN20 width")? as i64;
        let h = read_u32_at(data, rec + 12, "AN20 height")? as i64;
        let channels = read_i32_at(data, rec + 16, "AN20 channels")?;
        let (w, h) = validate_dimensions(w, h, &format!("AN20 frame {index}"))?;
        if channels != 1 && channels != 3 && channels != 4 {
            return Err(unsupported_error(format!(
                "unsupported AN20 frame channel count: {channels}"
            )));
        }
        let pixel_size = (channels as usize)
            .checked_mul(w)
            .and_then(|v| v.checked_mul(h))
            .ok_or_else(|| format_error("AN20 frame pixel size overflow"))?;
        if pixel_size > MAX_RGBA_BYTES {
            return Err(format_error("AN20 frame pixel size exceeds safety limit"));
        }
        let pixel_offset = rec + 0x14;
        slice_at(data, pixel_offset, pixel_size, "AN20 frame pixels")?;
        frames.push(AnimationFrame {
            index,
            delta_x: dx,
            delta_y: dy,
            width: w,
            height: h,
            channels: channels as usize,
            data_offset: pixel_offset,
            stored_size: pixel_size,
            record_offset: rec,
            lanes: None,
            rgba: None,
        });
        pos = pixel_offset + pixel_size;
    }
    if pos != data.len() {
        diagnostics.push(warn(
            "an.trailing_bytes",
            format!("AN20 has {} byte(s) after the last frame", data.len() - pos),
            Some(pos),
        ));
    }
    Ok(Animation {
        commands,
        branches,
        loop_flag,
        slot_count,
        magic: "AN20".into(),
        base_offset_x: Some(base_ox),
        base_offset_y: Some(base_oy),
        base_width: Some(base_w as usize),
        base_height: Some(base_h as usize),
        frame_count: frame_count as usize,
        frames,
        control_table: control,
        table2,
        reserved_06: Some(reserved),
        control_table_raw: Vec::new(),
        skipped_16: None,
        diagnostics,
    })
}

fn parse_anim21(data: &[u8]) -> Result<Animation> {
    slice_at(data, 0, 0x08, "AN21 header")?;
    let count = i32::from(read_u16_at(data, 0x04, "AN21 control count")?);
    let loop_flag = data[0x06] != 0;
    let (control, mut pos) = parse_control_entries(data, 0x08, count)?;
    let table2_count = read_u16_at(data, pos, "AN21 table2 count")? as usize;
    pos += 2;
    let table2_bytes = table2_count
        .checked_mul(8)
        .ok_or_else(|| truncated_error("AN21 table2 size overflow"))?;
    let table2_data = slice_at(data, pos, table2_bytes, "AN21 table2")?;
    let mut table2 = Vec::new();
    for i in 0..table2_count {
        table2.push(table2_data[i * 8..(i + 1) * 8].to_vec());
    }
    pos += table2_bytes;
    let marker = slice_at(data, pos, 7, "AN21 marker")?;
    let cpos = pos + 7;
    if marker != b"[PIC]00" && marker != b"[PIC]10" {
        return Err(unsupported_error(format!(
            "unsupported AN21 marker {:?}",
            String::from_utf8_lossy(marker)
        )));
    }
    let (commands, branches, slot_count) = decode_commands("AN21", &control, &table2)?;
    if marker == b"[PIC]00" {
        // After the marker the layout is that of AN20 from its frame count on.
        slice_at(data, cpos, 0x12, "AN21 [PIC]00 frame/global metadata")?;
        let frame_count = read_u16_at(data, cpos, "AN21 frame count")?;
        if frame_count == 0 {
            return Err(format_error("AN21 has no frames"));
        }
        let base_ox = read_i32_at(data, cpos + 0x02, "AN21 base offset X")?;
        let base_oy = read_i32_at(data, cpos + 0x06, "AN21 base offset Y")?;
        let base_w = read_u32_at(data, cpos + 0x0A, "AN21 base width")?;
        let base_h = read_u32_at(data, cpos + 0x0E, "AN21 base height")?;
        let mut cursor = cpos + 0x12;
        if frame_count as usize > (data.len() - cursor) / 0x14 {
            return Err(truncated_error(
                "AN21 frame count cannot fit in remaining bytes",
            ));
        }
        let mut frames = Vec::new();
        for index in 0..frame_count as usize {
            let rec = cursor;
            slice_at(data, rec, 0x14, "AN21 frame header")?;
            let dx = read_i32_at(data, rec, "AN21 delta X")?;
            let dy = read_i32_at(data, rec + 4, "AN21 delta Y")?;
            let w = read_u32_at(data, rec + 8, "AN21 width")? as i64;
            let h = read_u32_at(data, rec + 12, "AN21 height")? as i64;
            let channels = read_i32_at(data, rec + 16, "AN21 channels")?;
            let (w, h) = validate_dimensions(w, h, &format!("AN21 frame {index}"))?;
            if channels != 1 && channels != 3 && channels != 4 {
                return Err(unsupported_error(format!(
                    "unsupported AN21 frame channel count: {channels}"
                )));
            }
            let pixel_size = (channels as usize)
                .checked_mul(w)
                .and_then(|v| v.checked_mul(h))
                .ok_or_else(|| format_error("AN21 frame pixel size overflow"))?;
            if pixel_size > MAX_RGBA_BYTES {
                return Err(format_error("AN21 frame pixel size exceeds safety limit"));
            }
            let pixel_offset = rec + 0x14;
            slice_at(data, pixel_offset, pixel_size, "AN21 frame pixels")?;
            frames.push(AnimationFrame {
                index,
                delta_x: dx,
                delta_y: dy,
                width: w,
                height: h,
                channels: channels as usize,
                data_offset: pixel_offset,
                stored_size: pixel_size,
                record_offset: rec,
                lanes: None,
                rgba: None,
            });
            cursor = pixel_offset + pixel_size;
        }
        let mut diagnostics = Vec::new();
        if cursor != data.len() {
            diagnostics.push(warn(
                "an.trailing_bytes",
                format!("AN21 has {} byte(s) after the last frame", data.len() - cursor),
                Some(cursor),
            ));
        }
        return Ok(Animation {
            commands,
            branches,
            loop_flag,
            slot_count,
            magic: "AN21".into(),
            base_offset_x: Some(base_ox),
            base_offset_y: Some(base_oy),
            base_width: Some(base_w as usize),
            base_height: Some(base_h as usize),
            frame_count: frame_count as usize,
            frames,
            control_table: control,
            table2,
            reserved_06: None,
            control_table_raw: Vec::new(),
            skipped_16: None,
            diagnostics,
        });
    }
    slice_at(data, cpos, 0x26, "AN21 frame/global metadata")?;
    let frame_count = read_u16_at(data, cpos, "AN21 frame count")?;
    if frame_count < 1 {
        return Err(format_error(format!(
            "AN21 frame count must be at least 1, got {frame_count}"
        )));
    }
    let base_ox = read_i32_at(data, cpos + 0x02, "AN21 base offset X")?;
    let base_oy = read_i32_at(data, cpos + 0x06, "AN21 base offset Y")?;
    let base_w = read_u32_at(data, cpos + 0x0A, "AN21 base width")?;
    let base_h = read_u32_at(data, cpos + 0x0E, "AN21 base height")?;
    // All frames share frame 0's position.
    let frame_x = read_i32_at(data, cpos + 0x12, "AN21 frame X")?;
    let frame_y = read_i32_at(data, cpos + 0x16, "AN21 frame Y")?;
    let width = read_u32_at(data, cpos + 0x1A, "AN21 width")? as i64;
    let height = read_u32_at(data, cpos + 0x1E, "AN21 height")? as i64;
    let channels = read_i32_at(data, cpos + 0x22, "AN21 channels")?;
    let (width, height) = validate_dimensions(width, height, "AN21")?;
    if channels != 1 && channels != 3 && channels != 4 {
        return Err(unsupported_error(format!(
            "unsupported AN21 channel count: {channels}"
        )));
    }
    let raw_size = (channels as usize)
        .checked_mul(width)
        .and_then(|v| v.checked_mul(height))
        .ok_or_else(|| format_error("AN21 frame size overflow"))?;
    if raw_size > MAX_RGBA_BYTES {
        return Err(format_error("AN21 frame size exceeds safety limit"));
    }
    let base_offset = cpos + 0x26;
    slice_at(data, base_offset, raw_size, "AN21 base frame pixels")?;
    let mut frames = vec![AnimationFrame {
        index: 0,
        delta_x: frame_x,
        delta_y: frame_y,
        width,
        height,
        channels: channels as usize,
        data_offset: base_offset,
        stored_size: raw_size,
        record_offset: cpos,
        lanes: None,
        rgba: None,
    }];
    let mut cursor = base_offset + raw_size;
    for index in 1..frame_count as usize {
        let rec = cursor;
        let head = slice_at(data, rec, 5, "AN21 delta frame header")?;
        let step = head[0];
        if step == 0 {
            return Err(format_error(format!(
                "AN21 delta frame {index} has invalid step 0"
            )));
        }
        let packed_size = u32::from_le_bytes([head[1], head[2], head[3], head[4]]) as usize;
        let packed_offset = rec + 5;
        if packed_size > data.len() - packed_offset {
            return Err(truncated_error(format!(
                "AN21 delta frame {index} packed data ({packed_size} bytes) exceeds remaining file"
            )));
        }
        if packed_size > MAX_RGBA_BYTES {
            return Err(format_error("AN21 packed frame size exceeds safety limit"));
        }
        frames.push(AnimationFrame {
            index,
            delta_x: frame_x,
            delta_y: frame_y,
            width,
            height,
            channels: channels as usize,
            data_offset: packed_offset,
            stored_size: packed_size,
            record_offset: rec,
            lanes: Some(step),
            rgba: None,
        });
        cursor = packed_offset + packed_size;
    }
    if cursor != data.len() {
        return Err(format_error(format!(
            "AN21 has {} unused byte(s) after the last frame",
            data.len() - cursor
        )));
    }
    Ok(Animation {
        commands,
        branches,
        loop_flag,
        slot_count,
        magic: "AN21".into(),
        base_offset_x: Some(base_ox),
        base_offset_y: Some(base_oy),
        base_width: Some(base_w as usize),
        base_height: Some(base_h as usize),
        frame_count: frame_count as usize,
        frames,
        control_table: control,
        table2,
        reserved_06: None,
        control_table_raw: Vec::new(),
        skipped_16: None,
        diagnostics: Vec::new(),
    })
}

pub fn parse_animation(data: &[u8], decode: bool) -> Result<Animation> {
    if data.len() < 4 {
        return Err(truncated_error("animation data too short for magic"));
    }
    let magic = String::from_utf8_lossy(&data[..4]).into_owned();
    let mut anim = match magic.as_str() {
        "AN00" | "AN10" => parse_anim00_10(data, &magic)?,
        "AN20" => parse_anim20(data)?,
        "AN21" => parse_anim21(data)?,
        _ => {
            return Err(unsupported_error(format!(
                "unsupported animation signature: {magic:?}"
            )));
        }
    };
    if !decode {
        return Ok(anim);
    }
    let mut previous: Option<Vec<u8>> = None;
    let mut decoded_total = 0usize;
    for frame in &mut anim.frames {
        let frame_output_bytes = frame
            .width
            .checked_mul(frame.height)
            .and_then(|v| v.checked_mul(4))
            .ok_or_else(|| format_error("decoded animation frame size overflow"))?;
        decoded_total = decoded_total
            .checked_add(frame_output_bytes)
            .ok_or_else(|| format_error("decoded animation total size overflow"))?;
        if decoded_total > MAX_RGBA_BYTES {
            return Err(format_error("decoded animation frames exceed safety limit"));
        }
        let stored = &data[frame.data_offset..frame.data_offset + frame.stored_size];
        let raw = if let Some(lanes) = frame.lanes {
            let delta_size = frame.channels * frame.width * frame.height;
            let delta = expand_lanes(stored, usize::from(lanes), delta_size)?;
            let previous = previous
                .as_ref()
                .ok_or_else(|| format_error("AN21 delta frame without a base frame"))?;
            previous
                .iter()
                .zip(delta.iter())
                .map(|(&a, &b)| a.wrapping_add(b))
                .collect()
        } else {
            stored.to_vec()
        };
        previous = Some(raw.clone());
        let (channels, kind) = match frame.channels {
            1 => (1usize, PixelKind::Gray),
            3 => (3usize, PixelKind::Bgr),
            _ => (4usize, PixelKind::Bgra),
        };
        frame.rgba = Some(convert_rows(
            &raw,
            frame.width,
            frame.height,
            channels,
            kind,
            frame.width * channels,
            false,
            true,
            None,
        )?);
    }
    Ok(anim)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlInfo {
    pub magic: String,
    pub width: Option<usize>,
    pub height: Option<usize>,
    pub channels: Option<i32>,
    pub pixel_offset: Option<usize>,
    pub pixel_size: Option<usize>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn parse_pl(data: &[u8]) -> Result<PlInfo> {
    if data.len() < 4 {
        return Err(truncated_error("PL data too short for magic"));
    }
    let magic = &data[..4];
    if magic == b"PL00" {
        return Ok(PlInfo {
            magic: "PL00".into(),
            width: None,
            height: None,
            channels: None,
            pixel_offset: None,
            pixel_size: None,
            diagnostics: vec![warn(
                "pl00.layout_note",
                "PL00 layout is not defined beyond its magic; frame data not parsed",
                Some(0),
            )],
        });
    }
    if magic != b"PL10" {
        return Err(unsupported_error(format!(
            "unsupported PL signature: {magic:?}"
        )));
    }
    slice_at(data, 0, 0x2A, "PL10 partial header")?;
    let width = read_u32_at(data, 0x1E, "PL10 width")? as i64;
    let height = read_u32_at(data, 0x22, "PL10 height")? as i64;
    let channels = read_i32_at(data, 0x26, "PL10 channels")?;
    let (width, height) = validate_dimensions(width, height, "PL10")?;
    if channels != 1 && channels != 3 && channels != 4 {
        return Err(unsupported_error(format!(
            "unsupported PL10 channel count: {channels}"
        )));
    }
    let pixel_size = (channels as usize)
        .checked_mul(width)
        .and_then(|v| v.checked_mul(height))
        .ok_or_else(|| format_error("PL10 pixel size overflow"))?;
    if pixel_size > MAX_RGBA_BYTES {
        return Err(format_error("PL10 pixel size exceeds safety limit"));
    }
    slice_at(data, 0x2A, pixel_size, "PL10 pixel data")?;
    Ok(PlInfo {
        magic: "PL10".into(),
        width: Some(width),
        height: Some(height),
        channels: Some(channels),
        pixel_offset: Some(0x2A),
        pixel_size: Some(pixel_size),
        diagnostics: vec![warn(
            "pl10.layout_note",
            "PL10 files are read for width, height, channels and pixel start only",
            Some(0),
        )],
    })
}

fn is_animation(data: &[u8]) -> bool {
    data.starts_with(b"AN") || data.starts_with(b"PL")
}

/// The pixels of `count` frame records starting at `pos`; `channels` is 4 for
/// AN00, whose records do not state it.
fn frame_blocks(
    data: &[u8],
    mut pos: usize,
    count: u16,
    channels: Option<usize>,
) -> Result<Vec<Range<usize>>> {
    let mut blocks = Vec::new();
    for _ in 0..count {
        let header = if channels.is_some() { 16 } else { 20 };
        slice_at(data, pos, header, "animation frame record")?;
        let width = read_u32_at(data, pos + 8, "animation frame width")? as usize;
        let height = read_u32_at(data, pos + 12, "animation frame height")? as usize;
        let channels = match channels {
            Some(channels) => channels,
            None => read_u32_at(data, pos + 16, "animation frame channels")? as usize,
        };
        let size = width
            .checked_mul(height)
            .and_then(|v| v.checked_mul(channels))
            .ok_or_else(|| format_error("animation frame size overflow"))?;
        slice_at(data, pos + header, size, "animation frame pixels")?;
        blocks.push(pos + header..pos + header + size);
        pos += header + size;
    }
    Ok(blocks)
}

/// The position after the command list and branch records of AN20 and AN21.
fn skip_commands(data: &[u8]) -> Result<usize> {
    let count = i32::from(read_u16_at(data, 4, "animation command count")?);
    let (_, pos) = parse_control_entries(data, 8, count)?;
    let branches = usize::from(read_u16_at(data, pos, "animation branch count")?);
    Ok(pos + 2 + branches * 8)
}

/// The frame pixels that are encrypted in a flagged animation. Only frame
/// pixel blocks are encrypted; headers and difference data stay clear.
fn animation_blocks(data: &[u8]) -> Result<Vec<Range<usize>>> {
    let magic = slice_at(data, 0, 4, "animation signature")?;
    match magic {
        b"AN00" | b"AN10" => {
            let pairs = usize::from(read_u16_at(data, 20, "animation timing count")?);
            let pos = 24 + pairs * 4;
            let count = read_u16_at(data, pos, "animation frame count")?;
            frame_blocks(data, pos + 2, count, (magic == b"AN00").then_some(4))
        }
        b"AN20" => {
            let pos = skip_commands(data)?;
            let count = read_u16_at(data, pos, "AN20 frame count")?;
            frame_blocks(data, pos + 18, count, None)
        }
        b"AN21" => {
            let pos = skip_commands(data)?;
            let marker = slice_at(data, pos, 7, "AN21 marker")?;
            let first_only = match marker {
                b"[PIC]10" => true,
                b"[PIC]00" => false,
                _ => {
                    return Err(unsupported_error(format!(
                        "unsupported AN21 marker {:?}",
                        String::from_utf8_lossy(marker)
                    )));
                }
            };
            let count = read_u16_at(data, pos + 7, "AN21 frame count")?;
            let count = if first_only { count.min(1) } else { count };
            frame_blocks(data, pos + 25, count, None)
        }
        b"PL00" | b"PL10" => {
            let count = read_u16_at(data, 4, "PL frame count")?;
            if count == 0 {
                return Err(format_error("PL animation without frames"));
            }
            let count = if magic == b"PL10" { 1 } else { count };
            frame_blocks(data, 22, count, None)
        }
        _ => Err(unsupported_error(format!(
            "unsupported animation version {:?}",
            String::from_utf8_lossy(magic)
        ))),
    }
}

/// The blocks of a flagged entry that are encrypted, each by itself.
/// `animations` says whether the archive is one whose animations are
/// encrypted. `None` means the entry is neither a picture nor an animation
/// and is left as it is.
pub fn encrypted_blocks(data: &[u8], animations: bool) -> Result<Option<Vec<Range<usize>>>> {
    let header = if data.len() >= 54 && data.starts_with(b"BM") {
        read_u32_at(data, 10, "BMP pixel offset")? as usize
    } else if data.starts_with(b"AP-2") || data.starts_with(b"AP-3") {
        24
    } else if data.starts_with(b"AP") {
        12
    } else if is_animation(data) && animations {
        return animation_blocks(data).map(Some);
    } else {
        return Ok(None);
    };
    slice_at(data, 0, header, "clear header of an encrypted picture")?;
    Ok(Some(std::iter::once(header..data.len()).collect()))
}
