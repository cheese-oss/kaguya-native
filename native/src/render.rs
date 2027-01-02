//! Software RGBA frame buffer, compositing, fallback 5x7 text and UI overlay.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;

use crate::alp::Animation;
use crate::alp::{Image, MAX_IMAGE_DIM, MAX_RGBA_BYTES};
use crate::anim::LayerAnimations;
use crate::binary::{Diagnostic, KaguyaError, Result, format_error, info, warn};
use crate::fonts::{
    CHOICE_STYLE, MESSAGE_BODY_STYLE, NAME_MIN_BOX_HEIGHT, NAME_STYLE, TextHorizontalAlign,
    TextRenderer, TextStyle, name_min_box_width,
};
use crate::text::{
    DisplayItem,
    DrawRect, EffectSpec, FallbackGlyphProvider, TextLayoutStyle, draw_display_items,
    measure_display, parse_display_string,
};
use crate::game::Game;
use crate::png;
use crate::scr::LayerRecord;
use crate::ui::{
    CHOICE_STRIP, MESSAGE_WINDOW, Rect, Rgb, Rgba, UITheme, extract_ui_theme, scaled_rect,
};
use crate::vm::{EffectClass, LayerUpdateState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MenuHitRegion {
    pub index: i32,
    pub label: String,
    pub rect: Rect,
}

#[derive(Clone)]
pub struct FrameBuffer {
    pub width: i32,
    pub height: i32,
    pub rgba: Vec<u8>,
}

/// `floor(alpha * channel / 255)`.
pub fn scale_by_alpha(alpha: u8, channel: u8) -> u8 {
    ((u32::from(alpha) * u32::from(channel)) / 255) as u8
}

/// `floor((255 - alpha) * channel / 255)`.
pub fn scale_by_inverse_alpha(alpha: u8, channel: u8) -> u8 {
    let inv = 255u8.saturating_sub(alpha);
    ((u32::from(inv) * u32::from(channel)) / 255) as u8
}

/// Straight-alpha blend rounding down. The source
/// pixel's alpha times `scalar_alpha`, divided by 255, is the effective alpha
/// `a`; each channel becomes `floor(a * src / 255) + floor((255 - a) * dst / 255)`. Identical colours leave the destination unchanged. A destination
/// that already has coverage keeps its alpha; an empty one takes the source.
pub fn blend_straight_floor(src: [u8; 4], dst: [u8; 4], scalar_alpha: u8) -> [u8; 4] {
    let effective = scale_by_alpha(src[3], scalar_alpha);
    if effective == 0 {
        return dst;
    }
    if dst[3] == 0 {
        return [src[0], src[1], src[2], effective];
    }
    if src[..3] == dst[..3] {
        return dst;
    }
    if effective == 255 {
        return [src[0], src[1], src[2], 255];
    }
    let blend = |s: u8, d: u8| -> u8 {
        scale_by_alpha(effective, s).saturating_add(scale_by_inverse_alpha(effective, d))
    };
    [
        blend(src[0], dst[0]),
        blend(src[1], dst[1]),
        blend(src[2], dst[2]),
        dst[3],
    ]
}

/// Whether the red, green and blue of a pixel equal those of the key; alpha is
/// ignored.
pub fn color_key_matches_rgb(pixel: u32, key: u32) -> bool {
    ((pixel ^ key) & 0x00FF_FFFF) == 0
}

/// Whether a pixel equals the key in all four channels, alpha included.
pub fn color_key_matches_dword(pixel: u32, key: u32) -> bool {
    pixel == key
}

impl FrameBuffer {
    pub fn new(width: i32, height: i32) -> Result<Self> {
        Self::new_with_clear(width, height, [0, 0, 0, 0])
    }

    pub fn new_with_clear(width: i32, height: i32, clear_color: Rgba) -> Result<Self> {
        if width <= 0 || height <= 0 {
            return Err(format_error(format!(
                "invalid frame dimensions: {width}x{height}"
            )));
        }
        if width as usize > MAX_IMAGE_DIM || height as usize > MAX_IMAGE_DIM {
            return Err(format_error(format!(
                "frame dimensions {width}x{height} exceed maximum {MAX_IMAGE_DIM}"
            )));
        }
        let total = (width as usize)
            .checked_mul(height as usize)
            .and_then(|v| v.checked_mul(4))
            .ok_or_else(|| format_error("frame RGBA size overflow"))?;
        if total > MAX_RGBA_BYTES {
            return Err(format_error(format!(
                "frame RGBA size exceeds safety limit {MAX_RGBA_BYTES}"
            )));
        }
        let mut frame = Self {
            width,
            height,
            rgba: vec![0u8; total],
        };
        if clear_color != [0, 0, 0, 0] {
            frame.clear(clear_color);
        }
        Ok(frame)
    }

    pub fn clear(&mut self, color: Rgba) {
        let pixel = [color[0], color[1], color[2], color[3]];
        for chunk in self.rgba.chunks_exact_mut(4) {
            chunk.copy_from_slice(&pixel);
        }
    }

    fn blend_pixel(&mut self, offset: usize, sr: u8, sg: u8, sb: u8, sa: u8) {
        if sa == 0 {
            return;
        }
        if sa == 255 && self.rgba[offset..offset + 3] != [sr, sg, sb] {
            self.rgba[offset] = sr;
            self.rgba[offset + 1] = sg;
            self.rgba[offset + 2] = sb;
            self.rgba[offset + 3] = 255;
            return;
        }
        let da = self.rgba[offset + 3];
        if da == 0 {
            self.rgba[offset] = sr;
            self.rgba[offset + 1] = sg;
            self.rgba[offset + 2] = sb;
            self.rgba[offset + 3] = sa;
            return;
        }
        let dst = [
            self.rgba[offset],
            self.rgba[offset + 1],
            self.rgba[offset + 2],
            da,
        ];
        let out = blend_straight_floor([sr, sg, sb, sa], dst, 255);
        self.rgba[offset] = out[0];
        self.rgba[offset + 1] = out[1];
        self.rgba[offset + 2] = out[2];
        self.rgba[offset + 3] = out[3];
    }

    pub fn blend_pixel_at(&mut self, x: i32, y: i32, sr: u8, sg: u8, sb: u8, sa: u8) {
        if x < 0 || x >= self.width || y < 0 || y >= self.height || sa == 0 {
            return;
        }
        let offset = (y as usize * self.width as usize + x as usize) * 4;
        self.blend_pixel(offset, sr, sg, sb, sa);
    }

    pub fn fill_rect(&mut self, x: i32, y: i32, width: i32, height: i32, color: Rgba) {
        if width <= 0 || height <= 0 {
            return;
        }
        let [r, g, b, a] = color;
        if a == 0 {
            return;
        }
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + width).min(self.width);
        let y1 = (y + height).min(self.height);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let stride = self.width as usize * 4;
        if a == 255 {
            let row_len = (x1 - x0) as usize * 4;
            let mut row = vec![0u8; row_len];
            for chunk in row.chunks_exact_mut(4) {
                chunk.copy_from_slice(&[r, g, b, a]);
            }
            for yy in y0..y1 {
                let start = yy as usize * stride + x0 as usize * 4;
                self.rgba[start..start + row_len].copy_from_slice(&row);
            }
            return;
        }
        for yy in y0..y1 {
            let base = yy as usize * stride;
            for xx in x0..x1 {
                self.blend_pixel(base + xx as usize * 4, r, g, b, a);
            }
        }
    }

    pub fn draw_image(&mut self, image: &Image, offset_x: i32, offset_y: i32) {
        self.draw_rgba(&image.rgba, image.width, image.height, offset_x, offset_y);
    }

    /// Draw only the bottom `rows` rows of an image placed at the offset.
    pub fn draw_image_bottom(&mut self, image: &Image, offset_x: i32, offset_y: i32, rows: usize) {
        let skipped = image.height - rows.min(image.height);
        self.draw_rgba(
            &image.rgba[skipped * image.width * 4..],
            image.width,
            image.height - skipped,
            offset_x,
            offset_y + skipped as i32,
        );
    }

    fn draw_rgba(&mut self, rgba: &[u8], width: usize, height: usize, offset_x: i32, offset_y: i32) {
        let x0 = (-offset_x).max(0) as usize;
        let y0 = (-offset_y).max(0) as usize;
        let x1 = width.min((self.width - offset_x).max(0) as usize);
        let y1 = height.min((self.height - offset_y).max(0) as usize);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let src_stride = width * 4;
        let dst_stride = self.width as usize * 4;
        for sy in y0..y1 {
            let dy = (offset_y + sy as i32) as usize;
            let src_row = sy * src_stride;
            for sx in x0..x1 {
                let s = src_row + sx * 4;
                let sa = rgba[s + 3];
                if sa == 0 {
                    continue;
                }
                let dx = (offset_x + sx as i32) as usize;
                let d = dy * dst_stride + dx * 4;
                if sa == 255 && self.rgba[d + 3] == 255 {
                    self.rgba[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
                } else {
                    self.blend_pixel(d, rgba[s], rgba[s + 1], rgba[s + 2], sa);
                }
            }
        }
    }

    pub fn draw_image_scaled(&mut self, image: &Image, x: i32, y: i32, width: i32, height: i32) {
        self.draw_image_scaled_alpha(image, x, y, width, height, 255);
    }

    /// Draw a scaled image with its source alpha multiplied by `alpha_scale`
    /// (0..=255, straight source-over). Used for window tree
    /// transparency compositing of opaque UI frame art.
    pub fn draw_image_scaled_alpha(
        &mut self,
        image: &Image,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        alpha_scale: u8,
    ) {
        if width <= 0 || height <= 0 || alpha_scale == 0 {
            return;
        }
        if alpha_scale == 255 && width as usize == image.width && height as usize == image.height {
            self.draw_image(image, x, y);
            return;
        }
        let src_stride = image.width * 4;
        let dst_stride = self.width as usize * 4;
        for dy in 0..height {
            let ty = y + dy;
            if ty < 0 || ty >= self.height {
                continue;
            }
            let sy = (((dy as i64 * image.height as i64) / height as i64) as usize)
                .min(image.height - 1);
            let src_row = sy * src_stride;
            let dst_row = ty as usize * dst_stride;
            for dx in 0..width {
                let tx = x + dx;
                if tx < 0 || tx >= self.width {
                    continue;
                }
                let sx = (((dx as i64 * image.width as i64) / width as i64) as usize)
                    .min(image.width - 1);
                let s = src_row + sx * 4;
                let raw_sa = image.rgba[s + 3];
                if raw_sa == 0 {
                    continue;
                }
                let sa = if alpha_scale == 255 {
                    raw_sa
                } else {
                    scale_by_alpha(raw_sa, alpha_scale)
                };
                if sa == 0 {
                    continue;
                }
                let d = dst_row + tx as usize * 4;
                if sa == 255 && self.rgba[d + 3] == 255 {
                    self.rgba[d..d + 4].copy_from_slice(&image.rgba[s..s + 4]);
                } else {
                    self.blend_pixel(d, image.rgba[s], image.rgba[s + 1], image.rgba[s + 2], sa);
                }
            }
        }
    }

    /// Draw a scaled image made more transparent by `transparency` percent:
    /// `floor(transparency * 256 / 100)`, at most 255, is subtracted from each
    /// pixel's alpha, stopping at 0. A negative value changes nothing.
    pub fn draw_image_scaled_with_transparency(
        &mut self,
        image: &Image,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        transparency: i32,
    ) {
        if transparency < 0 {
            self.draw_image_scaled(image, x, y, width, height);
            return;
        }
        let stored = crate::ui::stored_transparency_alpha(transparency) as u8;
        self.draw_image_scaled_with_stored_transparency(image, x, y, width, height, stored);
    }

    /// Draw a scaled image with a raw stored transparency-subtraction byte
    /// (0 = opaque, 255 = fully transparent) applied directly.
    pub fn draw_image_scaled_with_stored_transparency(
        &mut self,
        image: &Image,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
        stored: u8,
    ) {
        if width <= 0 || height <= 0 || image.width == 0 || image.height == 0 {
            return;
        }
        let src_stride = image.width * 4;
        let dst_stride = self.width as usize * 4;
        for dy in 0..height {
            let ty = y + dy;
            if ty < 0 || ty >= self.height {
                continue;
            }
            let sy = (((dy as i64 * image.height as i64) / height as i64) as usize)
                .min(image.height - 1);
            let src_row = sy * src_stride;
            let dst_row = ty as usize * dst_stride;
            for dx in 0..width {
                let tx = x + dx;
                if tx < 0 || tx >= self.width {
                    continue;
                }
                let sx = (((dx as i64 * image.width as i64) / width as i64) as usize)
                    .min(image.width - 1);
                let s = src_row + sx * 4;
                let raw_sa = image.rgba[s + 3];
                if raw_sa == 0 {
                    continue;
                }
                let sa = raw_sa.saturating_sub(stored);
                if sa == 0 {
                    continue;
                }
                let d = dst_row + tx as usize * 4;
                if sa == 255 && self.rgba[d + 3] == 255 {
                    self.rgba[d..d + 4].copy_from_slice(&[
                        image.rgba[s],
                        image.rgba[s + 1],
                        image.rgba[s + 2],
                        255,
                    ]);
                } else {
                    self.blend_pixel(d, image.rgba[s], image.rgba[s + 1], image.rgba[s + 2], sa);
                }
            }
        }
    }

    pub fn composite_from(&mut self, src: &FrameBuffer) {
        if src.width != self.width || src.height != self.height {
            return;
        }
        for index in 0..(self.width as usize * self.height as usize) {
            let o = index * 4;
            let sa = src.rgba[o + 3];
            if sa == 0 {
                continue;
            }
            self.blend_pixel(
                o,
                src.rgba[o],
                src.rgba[o + 1],
                src.rgba[o + 2],
                sa,
            );
        }
    }

    /// Binary color-key copy path: pixels matching the 24-bit RGB key are
    /// skipped (destination unchanged); non-key pixels copy source channel
    /// bytes and preserve source alpha.
    pub fn draw_image_color_keyed(
        &mut self,
        image: &Image,
        offset_x: i32,
        offset_y: i32,
        key_rgb: u32,
    ) {
        let x0 = (-offset_x).max(0) as usize;
        let y0 = (-offset_y).max(0) as usize;
        let x1 = image.width.min((self.width - offset_x).max(0) as usize);
        let y1 = image.height.min((self.height - offset_y).max(0) as usize);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        let src_stride = image.width * 4;
        let dst_stride = self.width as usize * 4;
        for sy in y0..y1 {
            let dy = (offset_y + sy as i32) as usize;
            for sx in x0..x1 {
                let s = sy * src_stride + sx * 4;
                let pixel_rgb = (u32::from(image.rgba[s]) << 16)
                    | (u32::from(image.rgba[s + 1]) << 8)
                    | u32::from(image.rgba[s + 2]);
                if color_key_matches_rgb(pixel_rgb, key_rgb) {
                    continue;
                }
                let dx = (offset_x + sx as i32) as usize;
                let d = dy * dst_stride + dx * 4;
                self.rgba[d..d + 4].copy_from_slice(&image.rgba[s..s + 4]);
            }
        }
    }

    pub fn draw_rect_outline(&mut self, rect: Rect, color: Rgba, thickness: i32) {
        if rect.width <= 0 || rect.height <= 0 {
            return;
        }
        self.fill_rect(rect.x, rect.y, rect.width, thickness, color);
        self.fill_rect(
            rect.x,
            rect.y + rect.height - thickness,
            rect.width,
            thickness,
            color,
        );
        self.fill_rect(rect.x, rect.y, thickness, rect.height, color);
        self.fill_rect(
            rect.x + rect.width - thickness,
            rect.y,
            thickness,
            rect.height,
            color,
        );
    }

    pub fn to_png(&self, path: impl AsRef<Path>) -> Result<()> {
        png::write_png(path, self.width as u32, self.height as u32, &self.rgba)
    }
}

pub(crate) fn glyph_bits(char: char) -> [u8; 7] {
    let key = if char.is_ascii_lowercase() {
        char.to_ascii_uppercase()
    } else {
        char
    };
    match key {
        ' ' => [0, 0, 0, 0, 0, 0, 0],
        'A' => [0x0E, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'B' => [0x1E, 0x11, 0x11, 0x1E, 0x11, 0x11, 0x1E],
        'C' => [0x0E, 0x11, 0x10, 0x10, 0x10, 0x11, 0x0E],
        'D' => [0x1C, 0x12, 0x11, 0x11, 0x11, 0x12, 0x1C],
        'E' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x1F],
        'F' => [0x1F, 0x10, 0x10, 0x1E, 0x10, 0x10, 0x10],
        'G' => [0x0E, 0x11, 0x10, 0x17, 0x11, 0x11, 0x0E],
        'H' => [0x11, 0x11, 0x11, 0x1F, 0x11, 0x11, 0x11],
        'I' => [0x0E, 0x04, 0x04, 0x04, 0x04, 0x04, 0x0E],
        'J' => [0x07, 0x02, 0x02, 0x02, 0x02, 0x12, 0x0C],
        'K' => [0x11, 0x12, 0x14, 0x18, 0x14, 0x12, 0x11],
        'L' => [0x10, 0x10, 0x10, 0x10, 0x10, 0x10, 0x1F],
        'M' => [0x11, 0x1B, 0x15, 0x15, 0x11, 0x11, 0x11],
        'N' => [0x11, 0x19, 0x15, 0x13, 0x11, 0x11, 0x11],
        'O' => [0x0E, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'P' => [0x1E, 0x11, 0x11, 0x1E, 0x10, 0x10, 0x10],
        'Q' => [0x0E, 0x11, 0x11, 0x11, 0x15, 0x12, 0x0D],
        'R' => [0x1E, 0x11, 0x11, 0x1E, 0x14, 0x12, 0x11],
        'S' => [0x0F, 0x10, 0x10, 0x0E, 0x01, 0x01, 0x1E],
        'T' => [0x1F, 0x04, 0x04, 0x04, 0x04, 0x04, 0x04],
        'U' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x11, 0x0E],
        'V' => [0x11, 0x11, 0x11, 0x11, 0x11, 0x0A, 0x04],
        'W' => [0x11, 0x11, 0x11, 0x15, 0x15, 0x15, 0x0A],
        'X' => [0x11, 0x11, 0x0A, 0x04, 0x0A, 0x11, 0x11],
        'Y' => [0x11, 0x11, 0x0A, 0x04, 0x04, 0x04, 0x04],
        'Z' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x1F],
        '0' => [0x0E, 0x11, 0x13, 0x15, 0x19, 0x11, 0x0E],
        '1' => [0x04, 0x0C, 0x04, 0x04, 0x04, 0x04, 0x0E],
        '2' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x08, 0x1F],
        '3' => [0x1E, 0x01, 0x01, 0x0E, 0x01, 0x01, 0x1E],
        '4' => [0x02, 0x06, 0x0A, 0x12, 0x1F, 0x02, 0x02],
        '5' => [0x1F, 0x10, 0x1E, 0x01, 0x01, 0x11, 0x0E],
        '6' => [0x06, 0x08, 0x10, 0x1E, 0x11, 0x11, 0x0E],
        '7' => [0x1F, 0x01, 0x02, 0x04, 0x08, 0x08, 0x08],
        '8' => [0x0E, 0x11, 0x11, 0x0E, 0x11, 0x11, 0x0E],
        '9' => [0x0E, 0x11, 0x11, 0x0F, 0x01, 0x02, 0x0C],
        '.' => [0, 0, 0, 0, 0, 0x06, 0x06],
        ',' => [0, 0, 0, 0, 0, 0x06, 0x04],
        '!' => [0x04, 0x04, 0x04, 0x04, 0x04, 0x00, 0x04],
        '?' => [0x0E, 0x11, 0x01, 0x02, 0x04, 0x00, 0x04],
        ':' => [0, 0x06, 0x06, 0, 0x06, 0x06, 0],
        '-' => [0, 0, 0, 0x1F, 0, 0, 0],
        '_' => [0, 0, 0, 0, 0, 0, 0x1F],
        '/' => [0x01, 0x02, 0x02, 0x04, 0x08, 0x08, 0x10],
        '>' => [0x10, 0x08, 0x04, 0x02, 0x04, 0x08, 0x10],
        '<' => [0x02, 0x04, 0x08, 0x10, 0x08, 0x04, 0x02],
        '(' => [0x02, 0x04, 0x08, 0x08, 0x08, 0x04, 0x02],
        ')' => [0x08, 0x04, 0x02, 0x02, 0x02, 0x04, 0x08],
        '[' => [0x0E, 0x08, 0x08, 0x08, 0x08, 0x08, 0x0E],
        ']' => [0x0E, 0x02, 0x02, 0x02, 0x02, 0x02, 0x0E],
        '{' => [0x02, 0x04, 0x04, 0x08, 0x04, 0x04, 0x02],
        '}' => [0x08, 0x04, 0x04, 0x02, 0x04, 0x04, 0x08],
        '\'' => [0x04, 0x04, 0, 0, 0, 0, 0],
        _ => {
            if (key as u32) < 32 {
                [0; 7]
            } else {
                [0x1F, 0x11, 0x11, 0x11, 0x11, 0x11, 0x1F]
            }
        }
    }
}

pub fn draw_text(
    frame: &mut FrameBuffer,
    text: &str,
    x: i32,
    y: i32,
    color: Rgba,
    scale: i32,
    line_spacing: i32,
) -> (i32, i32, i32, i32) {
    let scale = scale.max(1);
    let [r, g, b, a] = color;
    let mut cursor_x = x;
    let mut cursor_y = y;
    let mut max_x = x;
    for ch in text.chars() {
        if ch == '\n' {
            cursor_x = x;
            cursor_y += (7 + line_spacing) * scale;
            continue;
        }
        if ch == '\r' {
            continue;
        }
        let g_bits = glyph_bits(ch);
        for (row_index, row_bits) in g_bits.iter().enumerate() {
            for col in 0..5 {
                if row_bits & (1 << (4 - col)) != 0 {
                    let px = cursor_x + col * scale;
                    let py = cursor_y + row_index as i32 * scale;
                    for dy in 0..scale {
                        for dx in 0..scale {
                            let tx = px + dx;
                            let ty = py + dy;
                            if tx >= 0 && tx < frame.width && ty >= 0 && ty < frame.height {
                                frame.blend_pixel(
                                    (ty as usize * frame.width as usize + tx as usize) * 4,
                                    r,
                                    g,
                                    b,
                                    a,
                                );
                            }
                        }
                    }
                }
            }
        }
        cursor_x += 6 * scale;
        max_x = max_x.max(cursor_x);
    }
    (x, y, max_x, cursor_y + 7 * scale)
}

fn overlay_scale(width: i32, height: i32) -> i32 {
    if width.min(height) >= 32 {
        (width / 320).min(height / 180).min(2).max(1)
    } else {
        1
    }
}

fn overlay_message_rect(width: i32, height: i32) -> Rect {
    let mut rect = scaled_rect(MESSAGE_WINDOW, width, height);
    if rect.width <= 0 {
        rect = Rect::new(rect.x, rect.y, width, 1);
    }
    if rect.height <= 0 {
        rect = Rect::new(rect.x, rect.y, rect.width, 1);
    }
    rect
}

fn image_top_opaque_inset(image: &Image, target_height: i32) -> i32 {
    if image.width == 0 || image.height == 0 || target_height <= 0 {
        return 0;
    }
    let row_bytes = image.width * 4;
    let mut first_opaque: Option<usize> = None;
    for y in 0..image.height {
        let start = y * row_bytes;
        let mut sum: u64 = 0;
        for x in 0..image.width {
            sum += u64::from(image.rgba[start + x * 4 + 3]);
        }
        let avg = sum / image.width as u64;
        if avg >= 128 {
            first_opaque = Some(y);
            break;
        }
    }
    let Some(row) = first_opaque else {
        return 0;
    };
    let scaled = ((row as i64 * i64::from(target_height) + image.height as i64 / 2)
        / image.height as i64) as i32;
    scaled.clamp(0, target_height)
}

fn menu_layout(width: i32, height: i32, options: &[String]) -> Vec<MenuHitRegion> {
    let scale = overlay_scale(width, height);
    let message_rect = overlay_message_rect(width, height);
    let strip_scaled = scaled_rect(CHOICE_STRIP, width, height);
    let mut row_w = strip_scaled.width.min(width).max(1);
    let mut row_h = (if strip_scaled.height == 0 {
        1
    } else {
        strip_scaled.height
    })
    .min(height)
    .max(1);
    let count = options.len().max(1) as i32;
    let mut gap = (row_h / 16).max(1);
    let bottom = if message_rect.y > 1 {
        message_rect.y
    } else {
        height
    };
    let max_stack = bottom.saturating_sub(1).max(1);
    let desired = count * row_h + (count - 1).max(0) * gap;
    if desired > max_stack {
        let usable_rows = (max_stack - (count - 1).max(0)).max(count);
        let new_h = (usable_rows / count).max(1);
        let ratio = new_h as f64 / row_h as f64;
        row_w = ((row_w as f64) * ratio).floor().max(1.0) as i32;
        row_h = new_h;
        gap = 0;
        let mut total = count * row_h + (count - 1).max(0) * gap;
        if total > max_stack {
            row_h = (max_stack / count).max(1);
            let ratio = row_h as f64 / (strip_scaled.height.max(1) as f64);
            row_w = ((strip_scaled.width.min(width).max(1) as f64) * ratio)
                .floor()
                .max(1.0) as i32;
            total = count * row_h;
        }
        let _ = total;
    }
    let x = (width - row_w).div_euclid(2).max(0);
    let total_height = count * row_h + (count - 1).max(0) * gap;
    let top = (bottom - total_height).max(0);
    let mut regions = Vec::new();
    for (index, option) in options.iter().enumerate() {
        regions.push(MenuHitRegion {
            index: index as i32,
            label: option.clone(),
            rect: Rect::new(
                x,
                top + index as i32 * (row_h + gap),
                row_w,
                row_h,
            ),
        });
    }
    let _ = scale;
    regions
}

pub fn compute_menu_hit_regions(width: i32, height: i32, options: &[String]) -> Vec<MenuHitRegion> {
    if options.is_empty() || width <= 0 || height <= 0 {
        return Vec::new();
    }
    menu_layout(width, height, options)
}

fn val_string(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(Value::as_str)
        .map(|s| s.to_string())
}

fn val_i64(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64)
}

fn val_string_array(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|v| v.as_str().unwrap_or("").to_string())
                .collect()
        })
        .unwrap_or_default()
}

#[derive(Debug, Clone, Copy)]
struct ScaledTextStyle {
    height_px: i32,
    line_gap_px: i32,
    letter_spacing_px: i32,
    base_x: i32,
    base_y: i32,
    align: TextHorizontalAlign,
    effect_mode: u8,
}

fn scale_text_style(frame: &FrameBuffer, style: &TextStyle) -> ScaledTextStyle {
    let sx = frame.width as f64 / 1280.0;
    let sy = frame.height as f64 / 720.0;
    let min_height = if frame.height >= 120 { 7 } else { 1 };
    let height_px = ((style.height as f64 * sy).round_ties_even() as i32)
        .max(min_height)
        .min(160);
    let line_gap_px = ((style.line_gap as f64 * sy).round_ties_even() as i32).max(0);
    let letter_spacing_px = (style.letter_spacing as f64 * sx).round_ties_even() as i32;
    ScaledTextStyle {
        height_px,
        line_gap_px,
        letter_spacing_px,
        base_x: (style.base_x as f64 * sx).round_ties_even() as i32,
        base_y: (style.base_y as f64 * sy).round_ties_even() as i32,
        align: style.align,
        effect_mode: style.effect_mode,
    }
}

fn scale_effect_offset(dx: i32, dy: i32, sx: f64, sy: f64) -> (i32, i32) {
    let x = ((dx as f64) * sx).round_ties_even() as i32;
    let y = ((dy as f64) * sy).round_ties_even() as i32;
    (x.max(1), y.max(1))
}

fn spec_effect_for(
    theme: &UITheme,
    layout_vars: &BTreeMap<String, i64>,
    base_mode: u8,
    main_rgb: Rgb,
    sx: f64,
    sy: f64,
    diagnostics: &mut Vec<Diagnostic>,
) -> EffectSpec {
    let mode = if layout_vars.get("text_effect_mode2").copied().unwrap_or(0) != 0 {
        2
    } else if theme.text_anti_aliasing {
        2
    } else {
        base_mode
    };
    if mode >= 2 {
        diagnostics.push(info(
            "render.text_effect_mode23_approximated",
            format!(
                "text effect mode {mode} uses a {mode}x coverage grid (floor(255*k/f^2))"
            ),
            None,
        ));
    }
    let shadow_enabled = layout_vars
        .get("text_shadow_enabled")
        .map(|value| *value != 0)
        .unwrap_or(theme.text_shadow);
    let mut spec = EffectSpec::plain(main_rgb).with_mode(mode);
    if shadow_enabled {
        let color = theme.name_decoration_color.unwrap_or_else(|| {
            diagnostics.push(info(
                "render.text_shadow_complement_approximated",
                "body/name text shadow uses the default black (0,0,0)",
                None,
            ));
            [0, 0, 0]
        });
        let (dx, dy) = scale_effect_offset(1, 2, sx, sy);
        spec = spec.with_shadow(color, dx, dy);
    }
    spec
}

pub fn choice_effect_spec(theme: &UITheme, offset_x: i32, offset_y: i32) -> EffectSpec {
    let mut effect = EffectSpec::plain(theme.choice_text_color).with_mode(2);
    if theme.choice_decoration_present {
        effect = effect.with_shadow(theme.choice_decoration_color, offset_x, offset_y);
    }
    effect
}

fn measure_spec_text(
    renderer: &mut Option<&mut TextRenderer>,
    text: &str,
    height: i32,
    weight: i32,
    letter_spacing: i32,
    line_gap: i32,
) -> Option<DrawRect> {
    let items = parse_display_string(text);
    let style = TextLayoutStyle::horizontal(height, weight, letter_spacing, line_gap);
    if let Some(r) = renderer.as_deref_mut() {
        r.measure_display_items(&items, 0, 0, &style)
    } else {
        let mut provider = FallbackGlyphProvider::new();
        measure_display(&mut provider, &items, 0, 0, &style)
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_spec_text(
    renderer: &mut Option<&mut TextRenderer>,
    frame: &mut FrameBuffer,
    text: &str,
    base_x: i32,
    base_y: i32,
    height: i32,
    weight: i32,
    letter_spacing: i32,
    line_gap: i32,
    effect: &EffectSpec,
    reveal: Option<i64>,
) -> Option<DrawRect> {
    let mut items = parse_display_string(text);
    // The layout runs left to right, so dropping the glyphs that have not
    // appeared yet moves none of the others.
    if let Some(mut left) = reveal {
        items.retain(|item| match item {
            DisplayItem::Glyph(glyph) if !glyph.zero_width => {
                left -= 1;
                left >= 0
            }
            _ => true,
        });
    }
    let style = TextLayoutStyle::horizontal(height, weight, letter_spacing, line_gap);
    if let Some(r) = renderer.as_deref_mut() {
        draw_display_items(r, frame, &items, base_x, base_y, &style, effect)
    } else {
        let mut provider = FallbackGlyphProvider::new();
        draw_display_items(&mut provider, frame, &items, base_x, base_y, &style, effect)
    }
}

/// Body glyph cells of a line, as counted by the reveal and the auto delay.
pub fn body_glyph_count(text: &str) -> usize {
    parse_display_string(&text.replace('\r', ""))
        .iter()
        .filter(|item| matches!(item, DisplayItem::Glyph(glyph) if !glyph.zero_width))
        .count()
}

fn valid_window_style(window_style: i64) -> bool {
    window_style == 0 || window_style == 1
}

/// Choice row geometry. The 5-slot coordinates are title data; this
/// authored table keeps equivalent readable rows above the message window
/// and remains replaceable.
pub const CHOICE_SLOT_COUNT: usize = 5;
const CHOICE_CURSOR_ALPHA: u8 = 48;

pub fn choice_slot_rects(width: i32, height: i32, options: &[String]) -> Vec<Rect> {
    menu_layout(width, height, options)
        .into_iter()
        .map(|region| region.rect)
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn draw_overlay(
    frame: &mut FrameBuffer,
    text_state: Option<&Value>,
    menu_state: Option<&Value>,
    theme: &UITheme,
    layout_vars: &BTreeMap<String, i64>,
    ui_assets: &BTreeMap<String, Image>,
    selected_index: i32,
    diagnostics: &mut Vec<Diagnostic>,
    menu_hit_regions: Option<&mut Vec<MenuHitRegion>>,
    mut text_renderer: Option<&mut TextRenderer>,
) {
    diagnostics.push(info(
        "render.ui_order_note",
        "text/choice styles, explicit-LF layout, transparency subtraction and effect colors use the engine text rules; overlay z-order and message-window clipping are native behavior",
        None,
    ));
    let message_rect = overlay_message_rect(frame.width, frame.height);
    let window_style = layout_vars.get("window_style").copied().unwrap_or(0);
    let normal_frame = ui_assets.get("message_frame");
    let alt_frame = ui_assets.get("message_frame_alt");
    let selected_frame: Option<&Image> = match window_style {
        0 => normal_frame,
        1 => alt_frame,
        other => {
            diagnostics.push(info(
                "render.window_style_out_of_range",
                format!(
                    "window_style={other} is outside the frame/style child indices 0..1; no message frame is drawn"
                ),
                None,
            ));
            None
        }
    };
    let window_hidden = layout_vars.get("window_hidden").is_some();
    let secondary_window = window_style == 1;
    let message_transparency_stored =
        theme.message_window_stored_transparency(secondary_window) as u8;
    // A title with a frame for one style only: the other style's band stays
    // empty rather than borrowing it.
    let other_frame = if secondary_window { normal_frame } else { alt_frame };
    if !window_hidden && valid_window_style(window_style) {
        if let Some(image) = selected_frame {
            frame.draw_image_scaled_with_stored_transparency(
                image,
                message_rect.x,
                message_rect.y,
                message_rect.width,
                message_rect.height,
                message_transparency_stored,
            );
        } else if other_frame.is_some() {
            diagnostics.push(warn(
                "render.message_frame_unavailable",
                format!("no frame image for message window style {window_style}"),
                None,
            ));
        } else {
            let alpha = 255u8.saturating_sub(message_transparency_stored);
            let color = if secondary_window {
                theme.alternate_window_background_color
            } else {
                theme.window_background_color
            };
            frame.fill_rect(
                message_rect.x,
                message_rect.y,
                message_rect.width,
                message_rect.height,
                [color[0], color[1], color[2], alpha],
            );
        }
    }
    let mut speaker = None;
    let mut display_text = String::new();
    if let Some(text) = text_state {
        speaker = val_string(text, "speaker");
        display_text = val_string(text, "text").unwrap_or_default();
    }
    if let Some(menu) = menu_state {
        if display_text.is_empty() {
            display_text = val_string(menu, "prompt").unwrap_or_default();
        }
        if speaker.is_none() {
            speaker = val_string(menu, "speaker");
        }
    }
    let message_top_inset = selected_frame
        .map(|image| image_top_opaque_inset(image, message_rect.height))
        .unwrap_or(0);
    if selected_frame.is_some() && message_top_inset > 0 {
        diagnostics.push(info(
            "render.message_frame_alpha_inset",
            format!(
                "clamping style base text below the message frame's opaque body inset {message_top_inset}px (derived from the frame's alpha profile)"
            ),
            None,
        ));
    }
    if window_hidden {
        speaker = None;
        display_text.clear();
    }
    let free_text_x = layout_vars.get("free_text_x").copied();
    let free_text_y = layout_vars.get("free_text_y").copied();
    let override_x = free_text_x.filter(|v| *v != 0).map(|v| v as i32);
    let override_y = free_text_y.filter(|v| *v != 0).map(|v| v as i32);
    let already_read = layout_vars.get("text_already_read").copied().unwrap_or(0) != 0
        && layout_vars
            .get("text_read_style_bypass")
            .copied()
            .unwrap_or(0)
            == 0;
    let body_color_rgb = if already_read {
        theme.read_text_color
    } else {
        theme.text_color
    };
    let body_color = theme.rgba(body_color_rgb, None);
    let name_color = theme.rgba(body_color_rgb, None);
    let body_style = scale_text_style(frame, &MESSAGE_BODY_STYLE);
    let name_style = scale_text_style(frame, &NAME_STYLE);
    let sx = frame.width as f64 / 1280.0;
    let sy = frame.height as f64 / 720.0;
    let body_effect = spec_effect_for(
        theme,
        layout_vars,
        body_style.effect_mode,
        [body_color[0], body_color[1], body_color[2]],
        sx,
        sy,
        diagnostics,
    );
    let name_effect = spec_effect_for(
        theme,
        layout_vars,
        name_style.effect_mode,
        [name_color[0], name_color[1], name_color[2]],
        sx,
        sy,
        diagnostics,
    );

    // Free-text centering variable behavior: center the measured
    // draw rect on (free_text_x, free_text_y); only explicit LF separates lines.
    let center_flag = layout_vars.get("free_text_centred").copied().unwrap_or(0);
    if let Some(free_text_effect_value) = layout_vars.get("free_text_effect").copied() {
        if free_text_effect_value != 0 {
            diagnostics.push(info("render.free_text_effect_unknown", "free-text effect value ignored by the free-standing text renderer fallback", None));
        }
    }

    // Serialize name and body: name field first (its own -28/700/gap0 style
    // and optional alignment), then body (-26/700/gap18).
    if let Some(speaker) = speaker.as_deref().filter(|s| !s.is_empty()) {
        let name_text = speaker.replace('\r', "");
        if let Some(rect) =
            measure_spec_text(&mut text_renderer, &name_text, name_style.height_px, 700, name_style.letter_spacing_px, name_style.line_gap_px)
        {
            let text_width = rect.width();
            let min_box_width = name_min_box_width(text_width);
            let _ = (min_box_width, NAME_MIN_BOX_HEIGHT, sx, sy);
            let name_x = if let Some(x) = override_x {
                x
            } else {
                match name_style.align {
                    TextHorizontalAlign::Left => name_style.base_x,
                    TextHorizontalAlign::Center => name_style.base_x - text_width.div_euclid(2),
                    TextHorizontalAlign::Right => name_style.base_x - text_width,
                }
            };
            let name_y = if let Some(y) = override_y {
                y
            } else {
                name_style
                    .base_y
                    .max(message_rect.y + message_top_inset)
            };
            draw_spec_text(
                &mut text_renderer,
                frame,
                &name_text,
                name_x,
                name_y,
                name_style.height_px,
                700,
                name_style.letter_spacing_px,
                name_style.line_gap_px,
                &name_effect,
                None,
            );
        }
    }
    if !display_text.is_empty() {
        let body_text = display_text.replace('\r', "");
        let rect = measure_spec_text(
            &mut text_renderer,
            &body_text,
            body_style.height_px,
            700,
            body_style.letter_spacing_px,
            body_style.line_gap_px,
        );
        let text_width = rect.map(|r| r.width()).unwrap_or(0);
        let text_height = rect.map(|r| r.height()).unwrap_or(0);
        let mut body_x = override_x.unwrap_or(body_style.base_x);
        let mut body_y = override_y.unwrap_or_else(|| {
            body_style
                .base_y
                .max(message_rect.y + message_top_inset)
        });
        if center_flag != 0 {
            let target_x = free_text_x.unwrap_or(body_style.base_x as i64) as i32;
            let target_y = free_text_y.unwrap_or(body_style.base_y as i64) as i32;
            body_x = target_x - text_width.div_euclid(2);
            body_y = target_y - text_height.div_euclid(2);
        }
        draw_spec_text(
            &mut text_renderer,
            frame,
            &body_text,
            body_x,
            body_y,
            body_style.height_px,
            700,
            body_style.letter_spacing_px,
            body_style.line_gap_px,
            &body_effect,
            layout_vars.get("text_reveal").copied(),
        );
    }
    if let Some(menu_state) = menu_state {
        let options = val_string_array(menu_state, "options");
        if !options.is_empty() {
            diagnostics.push(info(
                "render.choice_slot_geometry_note",
                "choice rows use authored slot rects (title-specific coordinates and state textures are data); text is centered both axes using measured glyph bounds with choice -24/700/gap20 style and decoration shadow (1,2)",
                None,
            ));
            if theme.choice_text2_color.is_some() || theme.selected_choice2_color.is_some() {
                diagnostics.push(info(
                    "render.choice_extra_colors_unused",
                    "v5.8 choice-2/already-selected-2 color keys are not used for choice rendering; decoration color supplies color1 shadow",
                    None,
                ));
            }
            let regions = menu_layout(frame.width, frame.height, &options);
            if let Some(out) = menu_hit_regions {
                out.extend(regions.clone());
            }
            let selected = val_i64(menu_state, "selected_index")
                .map(|v| v as i32)
                .unwrap_or(selected_index);
            let choice_style = scale_text_style(frame, &CHOICE_STYLE);
            let (shadow_dx, shadow_dy) = scale_effect_offset(1, 2, sx, sy);
            let base_choice_effect = choice_effect_spec(theme, shadow_dx, shadow_dy);
            // Choice text is always effect mode 2 with a 2x coverage grid.
            diagnostics.push(info(
                "render.text_effect_mode23_approximated",
                "choice text effect mode 2 uses a 2x coverage grid",
                None,
            ));
            for region in &regions {
                let row_rect = region.rect;
                if let Some(image) = ui_assets.get("choice_strip") {
                    frame.draw_image_scaled_with_transparency(
                        image,
                        row_rect.x,
                        row_rect.y,
                        row_rect.width,
                        row_rect.height,
                        theme.choice_transparency,
                    );
                } else {
                    frame.fill_rect(
                        row_rect.x,
                        row_rect.y,
                        row_rect.width,
                        row_rect.height,
                        theme.rgba(
                            theme.window_background_color,
                            Some(theme.choice_transparency),
                        ),
                    );
                }
                let option = &options[region.index as usize];
                // Row under the cursor (or preselected): a light wash. Its
                // look in the original is unknown.
                if region.index == selected {
                    frame.fill_rect(
                        row_rect.x,
                        row_rect.y,
                        row_rect.width,
                        row_rect.height,
                        [255, 255, 255, CHOICE_CURSOR_ALPHA],
                    );
                }
                let highlighted = menu_state
                    .get("highlighted")
                    .and_then(|rows| rows.get(region.index as usize))
                    .and_then(Value::as_bool)
                    .unwrap_or(false);
                let main_rgb = if highlighted {
                    theme.selected_choice_color
                } else {
                    theme.choice_text_color
                };
                let mut effect = base_choice_effect;
                effect.main = main_rgb;
                let text = option.replace('\r', "");
                let rect = measure_spec_text(
                    &mut text_renderer,
                    &text,
                    choice_style.height_px,
                    700,
                    choice_style.letter_spacing_px,
                    choice_style.line_gap_px,
                );
                let text_width = rect.map(|r| r.width()).unwrap_or(0);
                let text_height = rect.map(|r| r.height()).unwrap_or(0);
                // Floor centering both axes inside row strip.
                let x = row_rect.x + (row_rect.width - text_width).div_euclid(2);
                let y = row_rect.y + (row_rect.height - text_height).div_euclid(2);
                draw_spec_text(
                    &mut text_renderer,
                    frame,
                    &text,
                    x,
                    y,
                    choice_style.height_px,
                    700,
                    choice_style.letter_spacing_px,
                    choice_style.line_gap_px,
                    &effect,
                    None,
                );
            }
        }
    }
    if let Some(renderer) = text_renderer.as_deref_mut() {
        let missing = renderer.take_missing_glyph_reports();
        diagnostics.extend(crate::text::missing_glyph_diagnostics(&missing));
    }
}

fn filter_malformed(
    diagnostics: &mut Vec<Diagnostic>,
    kind: i8,
    expected: usize,
    got: usize,
) {
    diagnostics.push(warn(
        "render.layer_filter_malformed",
        format!(
            "layer filter kind {kind} expects {expected} dword parameter(s), got {got}; filter skipped"
        ),
        None,
    ));
}

const MAX_BLUR_RADIUS: u32 = 32;

/// Luma with exact integer arithmetic.
pub fn luma(red: u8, green: u8, blue: u8) -> u8 {
    ((29891 * u32::from(red) + 58661 * u32::from(green) + 11448 * u32::from(blue)) / 100_000) as u8
}

/// One horizontal and one vertical box pass with clamped edges, rounding each
/// channel down.
fn box_blur(frame: &mut FrameBuffer, radius_x: usize, radius_y: usize) {
    let width = frame.width as usize;
    let height = frame.height as usize;
    let mut pass = |radius: usize, lines: usize, length: usize, step: usize, line_step: usize| {
        if radius == 0 {
            return;
        }
        let mut line = vec![0u8; length * 4];
        for index in 0..lines {
            let start = index * line_step;
            for i in 0..length {
                let o = (start + i * step) * 4;
                line[i * 4..i * 4 + 4].copy_from_slice(&frame.rgba[o..o + 4]);
            }
            let at = |i: isize, c: usize| {
                u32::from(line[i.clamp(0, length as isize - 1) as usize * 4 + c])
            };
            let r = radius as isize;
            for c in 0..4 {
                let mut sum: u32 = (-r..=r).map(|d| at(d, c)).sum();
                for i in 0..length as isize {
                    let o = (start + i as usize * step) * 4;
                    frame.rgba[o + c] = (sum / (2 * radius as u32 + 1)) as u8;
                    sum = sum + at(i + r + 1, c) - at(i - r, c);
                }
            }
        }
    };
    pass(radius_x, height, width, 1, width);
    pass(radius_y, width, height, width, 1);
}

/// Apply a unified layer-record record-order post-draw filter to the layer
/// rendering surface. Kinds <= 0 or > 9 do nothing.
pub fn apply_layer_filter(
    frame: &mut FrameBuffer,
    filter_kind: i8,
    params: &[u32],
    diagnostics: &mut Vec<Diagnostic>,
) {
    if filter_kind <= 0 || filter_kind > 9 {
        return;
    }
    let kind = filter_kind;
    let pixels = frame.width as usize * frame.height as usize;
    match kind {
        1 | 8 | 9 => {
            if params.len() != 3 {
                filter_malformed(diagnostics, kind, 3, params.len());
                return;
            }
            // Red, green, blue; larger values use the low byte.
            let [cr, cg, cb] = [params[0] as u8, params[1] as u8, params[2] as u8];
            let screen = luma(cr, cg, cb);
            for pixel in frame.rgba.chunks_exact_mut(4) {
                match kind {
                    1 => {
                        let l = luma(pixel[0], pixel[1], pixel[2]);
                        pixel[0] = scale_by_alpha(l, cr);
                        pixel[1] = scale_by_alpha(l, cg);
                        pixel[2] = scale_by_alpha(l, cb);
                    }
                    8 => {
                        pixel[0] = scale_by_alpha(cr, pixel[0]);
                        pixel[1] = scale_by_alpha(cg, pixel[1]);
                        pixel[2] = scale_by_alpha(cb, pixel[2]);
                    }
                    _ => {
                        for c in 0..3 {
                            pixel[c] =
                                pixel[c].saturating_add(scale_by_alpha(screen, 255 - pixel[c]));
                        }
                        // Alpha becomes opaque, but empty areas stay empty so
                        // that they do not turn into a box.
                        if pixel[3] != 0 {
                            pixel[3] = 255;
                        }
                    }
                }
            }
        }
        2 => {
            if !params.is_empty() {
                filter_malformed(diagnostics, kind, 0, params.len());
                return;
            }
            // This kind changes no pixels in this renderer.
        }
        3 => {
            if params.len() != 2 {
                filter_malformed(diagnostics, kind, 2, params.len());
                return;
            }
            let radius_x = params[0].min(MAX_BLUR_RADIUS) as usize;
            let radius_y = params[1].min(MAX_BLUR_RADIUS) as usize;
            diagnostics.push(info(
                "render.layer_filter_approximated",
                format!(
                    "layer filter kind 3 (params {radius_x},{radius_y}) uses a separable box blur; the original Gaussian weights are unknown"
                ),
                None,
            ));
            box_blur(frame, radius_x, radius_y);
        }
        4 => {
            if params.len() != 3 {
                filter_malformed(diagnostics, kind, 3, params.len());
                return;
            }
            let delta = [
                params[0] as i32,
                params[1] as i32,
                params[2] as i32,
            ];
            for index in 0..pixels {
                let o = index * 4;
                for c in 0..3 {
                    // Add the signed amount and keep the channel within 0..255.
                    let value = i32::from(frame.rgba[o + c]) + delta[c];
                    frame.rgba[o + c] = value.clamp(0, 255) as u8;
                }
            }
        }
        5 => {
            if params.len() != 1 {
                filter_malformed(diagnostics, kind, 1, params.len());
                return;
            }
            let value = params[0];
            if value >= 0xFF {
                return;
            }
            if value == 0 {
                frame.clear([0, 0, 0, 0]);
                return;
            }
            let alpha_mul = value as u8;
            for index in 0..pixels {
                let o = index * 4;
                frame.rgba[o + 3] = scale_by_alpha(alpha_mul, frame.rgba[o + 3]);
            }
        }
        6 => {
            diagnostics.push(info(
                "render.layer_filter_approximated",
                "layer filter kind 6 references an external sub-surface that is not present in the layer record; skipped",
                None,
            ));
        }
        7 => {
            if params.len() != 1 {
                filter_malformed(diagnostics, kind, 1, params.len());
                return;
            }
            apply_mosaic_to_frame(frame, params[0].min(i32::MAX as u32) as i32);
        }
        _ => {}
    }
}

#[allow(clippy::too_many_arguments)]
pub fn compose_scene(
    game: &Game,
    layer_state: &BTreeMap<i32, LayerRecord>,
    width: i32,
    height: i32,
    text_state: Option<&Value>,
    menu_state: Option<&Value>,
    overlay: bool,
    theme: Option<&UITheme>,
    layout_vars: &BTreeMap<String, i64>,
    ui_assets: &BTreeMap<String, Image>,
    selected_index: i32,
    menu_hit_regions: Option<&mut Vec<MenuHitRegion>>,
) -> Result<(FrameBuffer, Vec<Diagnostic>)> {
    compose_scene_with_renderer(
        game,
        layer_state,
        width,
        height,
        text_state,
        menu_state,
        overlay,
        theme,
        layout_vars,
        ui_assets,
        selected_index,
        menu_hit_regions,
        None,
    )
}

/// Draws an animation frame from the cached pixels.
fn draw_animation_frame(
    target: &mut FrameBuffer,
    anim: &Animation,
    index: usize,
    origin: (i32, i32),
    base_position: Option<(i32, i32)>,
) {
    let Some(frame) = anim.frames.get(index) else {
        return;
    };
    let Some(rgba) = frame.rgba.as_deref() else {
        return;
    };
    let (base_x, base_y) = base_position
        .unwrap_or((anim.base_offset_x.unwrap_or(0), anim.base_offset_y.unwrap_or(0)));
    let x = base_x.saturating_add(frame.delta_x);
    let y = base_y.saturating_add(frame.delta_y);
    target.draw_rgba(
        rgba,
        frame.width,
        frame.height,
        x.saturating_add(origin.0),
        y.saturating_add(origin.1),
    );
}

fn draw_layer_image(target: &mut FrameBuffer, image: &Image, origin: (i32, i32)) {
    let x = image.offset_x.saturating_add(origin.0);
    let y = image.offset_y.saturating_add(origin.1);
    target.draw_image(image, x, y);
}

#[derive(Clone, Copy, Default)]
pub struct RenderHooks<'a> {
    /// Playing animations; without them animation files show their first
    /// frame.
    pub animation: Option<&'a LayerAnimations>,
    /// Offset of the cyclic layer motion, applied to the layer images.
    pub motion_offset: (i32, i32),
    pub layer_update: Option<&'a BTreeMap<i32, LayerUpdateState>>,
    /// Pre-transition screen snapshot for 0x06 effects (Blend/Transit/Universal).
    pub old_screen: Option<&'a FrameBuffer>,
}

/// Mosaic draw block size `min(progress, 512-progress) >> 3`.
pub fn mosaic_block_size(progress: i32) -> i32 {
    let p = progress.clamp(0, 512);
    (p.min(512 - p) >> 3).clamp(0, 32)
}

/// Blend/Transit draw: linear per-channel cross-fade with scalar
/// alpha = progress (0 shows old snapshot, 255 shows new scene).
pub fn blend_transition_pixel(old: [u8; 4], new: [u8; 4], progress: i32) -> [u8; 4] {
    let p = progress.clamp(0, 255) as u8;
    if p == 0 {
        return old;
    }
    if p == 255 {
        return new;
    }
    // Both pictures are whole screens, so only the global alpha applies.
    blend_straight_floor(
        [new[0], new[1], new[2], 255],
        [old[0], old[1], old[2], 255],
        p,
    )
}

/// Weight of the new picture in a mask transition, for a mask gray value `m`
/// and progress `p`.
pub fn mask_weight(mask: u8, progress: i32) -> u8 {
    let zone = (i32::from(mask) - progress).clamp(0, 128);
    (zone * 255 / 128) as u8
}

fn pixel_of(buffer: &FrameBuffer, offset: usize) -> [u8; 4] {
    let p = &buffer.rgba[offset..offset + 4];
    [p[0], p[1], p[2], p[3]]
}

/// Draw the running effect over the new picture, which `frame` holds.
fn apply_effect(
    game: &Game,
    frame: &mut FrameBuffer,
    old: Option<&FrameBuffer>,
    state: &LayerUpdateState,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<()> {
    let Some(class) = state.resolved_effect_class() else {
        return Ok(());
    };
    let progress = state.effect_progress;
    let new = frame.clone();
    let old = old
        .filter(|old| old.width == new.width && old.height == new.height)
        .unwrap_or(&new);
    let bytes = new.rgba.len();
    match class {
        // Pattern styles are drawn as a blend.
        EffectClass::Blend | EffectClass::Transit(_) => {
            for o in (0..bytes).step_by(4) {
                let mixed = blend_transition_pixel(pixel_of(old, o), pixel_of(&new, o), progress);
                frame.rgba[o..o + 4].copy_from_slice(&mixed);
            }
        }
        EffectClass::Universal => {
            let resource = state.resource.as_deref().unwrap_or("");
            let resolved = resolve_effect_asset(game, resource);
            let mut local = Vec::new();
            let mask = if resolved.kind == "archive" || resolved.kind == "loose" {
                game.get_image(&resolved, &mut local).ok().filter(|mask| {
                    mask.width == new.width as usize && mask.height == new.height as usize
                })
            } else {
                None
            };
            if mask.is_none() {
                diagnostics.push(warn(
                    "render.transition_effect_unresolved",
                    format!("mask {resource:?} cannot be used; blending instead"),
                    None,
                ));
            }
            for o in (0..bytes).step_by(4) {
                let weight = match &mask {
                    // The blue byte of the mask (images are stored as RGBA).
                    Some(mask) => mask_weight(mask.rgba[o + 2], progress),
                    None => (255 - progress).clamp(0, 255) as u8,
                };
                let mixed =
                    blend_transition_pixel(pixel_of(old, o), pixel_of(&new, o), i32::from(weight));
                frame.rgba[o..o + 4].copy_from_slice(&mixed);
            }
        }
        EffectClass::Mosaic => {
            if progress < 256 {
                *frame = old.clone();
            }
            apply_mosaic_to_frame(frame, mosaic_block_size(progress));
        }
        EffectClass::Shake => {
            let (dx, dy) = state.shake_offset();
            if (dx, dy) != (0, 0) {
                frame.clear([0, 0, 0, 255]);
                let width = new.width;
                for y in 0..new.height {
                    for x in 0..width {
                        let (sx, sy) = (x - dx, y - dy);
                        if sx < 0 || sy < 0 || sx >= width || sy >= new.height {
                            continue;
                        }
                        let s = (sy as usize * width as usize + sx as usize) * 4;
                        let d = (y as usize * width as usize + x as usize) * 4;
                        frame.rgba[d..d + 4].copy_from_slice(&new.rgba[s..s + 4]);
                    }
                }
            }
        }
        EffectClass::Flash => {
            let alpha = progress.clamp(0, 255) as u8;
            if alpha > 0 {
                frame.fill_rect(0, 0, new.width, new.height, [255, 255, 255, alpha]);
            }
        }
        // Applied at once; nothing to draw.
        EffectClass::Move => {}
    }
    Ok(())
}

/// Give every pixel of a block the block's average colour. Blocks are anchored
/// at the top left; partial blocks average only their own pixels.
fn apply_mosaic_to_frame(frame: &mut FrameBuffer, block: i32) {
    if block < 2 {
        return;
    }
    let w = frame.width;
    let h = frame.height;
    let block_x = block.min(w);
    let block_y = block.min(h);
    // A block larger than the image covers it whole.
    for by in (0..h).step_by(block_y as usize) {
        for bx in (0..w).step_by(block_x as usize) {
            let mut sum = [0u64; 4];
            let mut count = 0u64;
            let y_end = by.saturating_add(block).min(h);
            let x_end = bx.saturating_add(block).min(w);
            for y in by..y_end {
                for x in bx..x_end {
                    let o = (y as usize * w as usize + x as usize) * 4;
                    for c in 0..4 {
                        sum[c] += u64::from(frame.rgba[o + c]);
                    }
                    count += 1;
                }
            }
            let color = sum.map(|channel| (channel / count.max(1)) as u8);
            for y in by..y_end {
                for x in bx..x_end {
                    let o = (y as usize * w as usize + x as usize) * 4;
                    frame.rgba[o..o + 4].copy_from_slice(&color);
                }
            }
        }
    }
}

fn resolve_effect_asset(game: &Game, resource: &str) -> crate::game::ResolvedFile {
    let mut resolved = game.resolve_name(resource, None);
    if resolved.kind == "archive" || resolved.kind == "loose" {
        return resolved;
    }
    let target = resource
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(resource)
        .to_lowercase();
    for (index, entry) in game.params.file_table.iter().enumerate() {
        let entry_name = entry.name.as_str();
        if entry_name.is_empty() {
            continue;
        }
        let base = entry_name
            .replace('\\', "/")
            .rsplit('/')
            .next()
            .unwrap_or(entry_name)
            .to_lowercase();
        if entry_name.to_lowercase() == resource.to_lowercase() || base == target {
            let attempt = game.resolve_file(index as i32, None);
            if attempt.kind == "archive" || attempt.kind == "loose" {
                return attempt;
            }
        }
    }
    for (archive_index, source) in game.archive_sources.iter().enumerate() {
        for (entry_index, entry) in source.archive.entries.iter().enumerate() {
            let base = entry
                .name
                .replace('\\', "/")
                .rsplit('/')
                .next()
                .unwrap_or(&entry.name)
                .to_lowercase();
            if base == target {
                resolved = crate::game::ResolvedFile {
                    files_index: -1,
                    file_entry: None,
                    name: entry.name.clone(),
                    kind: "archive".into(),
                    syntax: "effect_archive_scan".into(),
                    archive_label: Some(source.name.clone()),
                    archive_path: Some(source.path.clone()),
                    archive_index: Some(archive_index),
                    entry_index: Some(entry_index),
                    path: None,
                    resolved_name: Some(entry.name.clone()),
                    diagnostics: Vec::new(),
                };
                return resolved;
            }
        }
    }
    resolved
}

#[allow(clippy::too_many_arguments)]
pub fn compose_scene_with_renderer(
    game: &Game,
    layer_state: &BTreeMap<i32, LayerRecord>,
    width: i32,
    height: i32,
    text_state: Option<&Value>,
    menu_state: Option<&Value>,
    overlay: bool,
    theme: Option<&UITheme>,
    layout_vars: &BTreeMap<String, i64>,
    ui_assets: &BTreeMap<String, Image>,
    selected_index: i32,
    menu_hit_regions: Option<&mut Vec<MenuHitRegion>>,
    text_renderer: Option<&mut TextRenderer>,
) -> Result<(FrameBuffer, Vec<Diagnostic>)> {
    compose_scene_with_hooks(
        game,
        layer_state,
        width,
        height,
        text_state,
        menu_state,
        overlay,
        theme,
        layout_vars,
        ui_assets,
        selected_index,
        menu_hit_regions,
        text_renderer,
        RenderHooks::default(),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn compose_scene_with_hooks(
    game: &Game,
    layer_state: &BTreeMap<i32, LayerRecord>,
    width: i32,
    height: i32,
    text_state: Option<&Value>,
    menu_state: Option<&Value>,
    overlay: bool,
    theme: Option<&UITheme>,
    layout_vars: &BTreeMap<String, i64>,
    ui_assets: &BTreeMap<String, Image>,
    selected_index: i32,
    mut menu_hit_regions: Option<&mut Vec<MenuHitRegion>>,
    mut text_renderer: Option<&mut TextRenderer>,
    hooks: RenderHooks<'_>,
) -> Result<(FrameBuffer, Vec<Diagnostic>)> {
    // The screen is opaque.
    let mut frame = FrameBuffer::new_with_clear(width, height, [0, 0, 0, 255])?;
    let mut diagnostics: Vec<Diagnostic> = Vec::new();
    let mut seen_empty = false;
    let mut resolution_diags = Vec::new();
    for (&slot, record) in layer_state {
        let resolved_files =
            game.resolve_layer_group(record.layer_group as i32, Some(&mut resolution_diags));
        diagnostics.extend(std::mem::take(&mut resolution_diags));
        // Filters work on the layer's own accumulated surface.
        let mut layer_frame = if matches!(record.filter_kind, 1..=9) {
            Some(FrameBuffer::new(width, height)?)
        } else {
            None
        };
        let (dx, dy) = hooks.motion_offset;
        let origin = (record.x as i32 + dx, record.y as i32 + dy);
        let mut filter_ran = false;
        for (index, resolved) in resolved_files.into_iter().enumerate() {
            if resolved.kind == "empty" {
                if !seen_empty {
                    diagnostics.push(info(
                        "render.empty_file_entry",
                        "layer group contains empty-name Files entries; skipping them",
                        None,
                    ));
                    seen_empty = true;
                }
                continue;
            }
            if resolved.kind != "archive" && resolved.kind != "loose" {
                diagnostics.extend(resolved.diagnostics.clone());
                continue;
            }
            {
                let target = layer_frame.as_mut().unwrap_or(&mut frame);
                if let Some((anim, player)) = hooks
                    .animation
                    .and_then(|animations| animations.get(slot, index))
                {
                    for frame_index in player.shown_frames() {
                        draw_animation_frame(
                            target,
                            anim,
                            frame_index,
                            origin,
                            resolved.kind2_position(),
                        );
                    }
                } else {
                    let mut local_diags = Vec::new();
                    let image_result = game.get_image(&resolved, &mut local_diags);
                    diagnostics.extend(local_diags);
                    match image_result {
                        Ok(image) => draw_layer_image(target, &image, origin),
                        Err(exc) => diagnostics.push(warn(
                            "render.asset_failed",
                            format!(
                                "could not draw Files entry {} ({:?}): {exc}",
                                resolved.files_index, resolved.name
                            ),
                            None,
                        )),
                    }
                }
            }
            // The filter pass runs after each image part on the accumulated
            // layer surface, in part order.
            if let Some(layer_frame) = layer_frame.as_mut() {
                apply_layer_filter(
                    layer_frame,
                    record.filter_kind,
                    &record.filter_params,
                    &mut diagnostics,
                );
                filter_ran = true;
            }
        }
        if let Some(mut layer_frame) = layer_frame {
            // Report malformed filters on a layer with no drawable parts too.
            if !filter_ran {
                apply_layer_filter(
                    &mut layer_frame,
                    record.filter_kind,
                    &record.filter_params,
                    &mut diagnostics,
                );
            }
            frame.composite_from(&layer_frame);
        }
    }
    let effect = hooks
        .layer_update
        .and_then(|states| states.values().find(|state| state.is_effect_active()));
    if let Some(state) = effect {
        apply_effect(game, &mut frame, hooks.old_screen, state, &mut diagnostics)?;
    }
    // A transition's new picture has no message window.
    let overlay = overlay && effect.is_none();
    if overlay && (text_state.is_some() || menu_state.is_some()) {
        let default_theme;
        let theme_ref = match theme {
            Some(theme) => theme,
            None => {
                default_theme = extract_ui_theme(&game.params);
                &default_theme
            }
        };
        if text_renderer.is_none() {
            diagnostics.push(info(
                "render.overlay_fallback_note",
                "using 5x7 fallback glyphs with style heights/gaps, explicit-LF-only layout and transparency/effect formulas; glyph metrics are approximated",
                None,
            ));
        } else {
            diagnostics.push(info(
                "render.overlay_font_note",
                "using fontdue TrueType glyph metrics with style heights/gaps, explicit-LF-only layout and transparency/effect formulas; font weight and rasterization are approximated",
                None,
            ));
        }
        draw_overlay(
            &mut frame,
            text_state,
            menu_state,
            theme_ref,
            layout_vars,
            ui_assets,
            selected_index,
            &mut diagnostics,
            menu_hit_regions.as_deref_mut(),
            text_renderer.as_deref_mut(),
        );
    }
    Ok((frame, diagnostics))
}

pub fn render_scene(
    game: &Game,
    layer_state: &BTreeMap<i32, LayerRecord>,
    width: i32,
    height: i32,
    text_state: Option<&Value>,
    menu_state: Option<&Value>,
    overlay: bool,
    theme: Option<&UITheme>,
    layout_vars: &BTreeMap<String, i64>,
    ui_assets: &BTreeMap<String, Image>,
    selected_index: i32,
    menu_hit_regions: Option<&mut Vec<MenuHitRegion>>,
) -> Result<(FrameBuffer, Vec<Diagnostic>)> {
    compose_scene(
        game,
        layer_state,
        width,
        height,
        text_state,
        menu_state,
        overlay,
        theme,
        layout_vars,
        ui_assets,
        selected_index,
        menu_hit_regions,
    )
}

pub fn error_to_string(err: &KaguyaError) -> String {
    err.to_string()
}

#[allow(dead_code)]
fn _unused_rgb(_: Rgb) {}
