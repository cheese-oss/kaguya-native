//! Minimal std-only PNG writer for decoded RGBA images.

use std::fs;
use std::path::Path;

use crate::binary::{Result, format_error};

pub const PNG_SIGNATURE: &[u8; 8] = b"\x89PNG\r\n\x1a\n";

fn crc32(data: &[u8]) -> u32 {
    let mut crc: u32 = 0xFFFF_FFFF;
    for &byte in data {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xEDB8_8320;
            } else {
                crc >>= 1;
            }
        }
    }
    !crc
}

fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + u32::from(byte)) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

fn chunk(kind: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + payload.len());
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(payload);
    let mut crc_input = Vec::with_capacity(4 + payload.len());
    crc_input.extend_from_slice(kind);
    crc_input.extend_from_slice(payload);
    out.extend_from_slice(&crc32(&crc_input).to_be_bytes());
    out
}

/// Wrap bytes in a valid zlib stream using uncompressed stored deflate blocks.
fn zlib_store(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + raw.len() / 65535 * 5 + 16);
    out.push(0x78);
    out.push(0x01);
    if raw.is_empty() {
        out.push(0x01);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    } else {
        let chunks: Vec<&[u8]> = raw.chunks(65535).collect();
        for (index, part) in chunks.iter().enumerate() {
            let final_block = index + 1 == chunks.len();
            out.push(if final_block { 0x01 } else { 0x00 });
            let len = part.len() as u16;
            out.extend_from_slice(&len.to_le_bytes());
            out.extend_from_slice(&(!len).to_le_bytes());
            out.extend_from_slice(part);
        }
    }
    out.extend_from_slice(&adler32(raw).to_be_bytes());
    out
}

pub fn encode_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>> {
    if width == 0 || height == 0 {
        return Err(format_error(format!(
            "invalid PNG dimensions: {width}x{height}"
        )));
    }
    if width > 0x7FFF_FFFF || height > 0x7FFF_FFFF {
        return Err(format_error(format!(
            "PNG dimensions out of range: {width}x{height}"
        )));
    }
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| format_error("PNG dimensions overflow RGBA size"))?;
    if rgba.len() != expected {
        return Err(format_error(format!(
            "RGBA buffer size mismatch: expected {expected}, got {}",
            rgba.len()
        )));
    }
    let stride = width as usize * 4;
    let mut scanlines = Vec::with_capacity(expected + height as usize);
    for y in 0..height as usize {
        scanlines.push(0);
        let start = y * stride;
        scanlines.extend_from_slice(&rgba[start..start + stride]);
    }
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]);
    let mut out = Vec::new();
    out.extend_from_slice(PNG_SIGNATURE);
    out.extend_from_slice(&chunk(b"IHDR", &ihdr));
    out.extend_from_slice(&chunk(b"IDAT", &zlib_store(&scanlines)));
    out.extend_from_slice(&chunk(b"IEND", b""));
    Ok(out)
}

pub fn write_png(path: impl AsRef<Path>, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    let data = encode_png(width, height, rgba)?;
    fs::write(path, data)?;
    Ok(())
}
