//! Text decoding, layout and glyph-cell effect rendering.
//!
//! This module decodes display text, lays out glyph cells and renders effect
//! modes without depending on any particular font backend. Glyph bitmaps and cell
//! metrics are supplied through `TextGlyphProvider`; `SyntheticGlyphProvider`
//! allows tests to supply exact bitmaps and metrics, while `fonts::TextRenderer`
//! and `FallbackGlyphProvider` provide TrueType and built-in backends.

use std::collections::{HashMap, HashSet};

use encoding_rs::SHIFT_JIS;

use crate::binary::{Diagnostic, warn};
use crate::render::FrameBuffer;

pub const MISSING_GLYPH_CHAR: char = '\u{FFFD}';
/// Internal display-string sentinel preserving a trailing lead-byte missing box.
const FORCED_MISSING_SENTINEL: char = '\u{F0000}';

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GlyphWidthClass {
    Half,
    Full,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DisplayGlyph {
    pub ch: char,
    pub width_class: GlyphWidthClass,
    /// Bytes below hex 20 are passed to the font but draw nothing and have
    /// zero width.
    pub zero_width: bool,
    /// A trailing lead byte draws the missing-glyph box and stops.
    pub forced_missing_box: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DisplayItem {
    Newline,
    Glyph(DisplayGlyph),
}

fn is_lead_byte(byte: u8) -> bool {
    (0x81..=0x9F).contains(&byte) || (0xE0..=0xFC).contains(&byte)
}

/// Width class for a Unicode scalar in the default CP932 face: characters
/// representable in two CP932 bytes are full-width, others half-width.
pub fn glyph_width_class(ch: char) -> GlyphWidthClass {
    let mut buf = [0u8; 4];
    let encoded = ch.encode_utf8(&mut buf);
    let (bytes, _, had_errors) = SHIFT_JIS.encode(encoded);
    if !had_errors {
        if bytes.len() >= 2 {
            GlyphWidthClass::Full
        } else {
            GlyphWidthClass::Half
        }
    } else if ch.is_ascii() {
        GlyphWidthClass::Half
    } else {
        // Characters outside CP932 (including replacement/PUA characters from
        // two-byte pairs) use full-width cells in the default Japanese face.
        GlyphWidthClass::Full
    }
}

fn name_control(ch: char) -> bool {
    (ch as u32) < 0x20
}

fn push_name_glyphs(name: &str, out: &mut Vec<DisplayItem>) {
    // Bytes inside a name are not examined for further codes: a newline in a
    // name cannot start a new line and CR is ignored rather than acting as a
    // control code.
    for ch in name.chars() {
        if ch == '\0' {
            break;
        }
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            out.push(DisplayItem::Glyph(DisplayGlyph {
                ch,
                width_class: GlyphWidthClass::Half,
                zero_width: true,
                forced_missing_box: false,
            }));
            continue;
        }
        if name_control(ch) {
            out.push(DisplayItem::Glyph(DisplayGlyph {
                ch,
                width_class: GlyphWidthClass::Half,
                zero_width: true,
                forced_missing_box: false,
            }));
            continue;
        }
        out.push(DisplayItem::Glyph(DisplayGlyph {
            ch,
            width_class: glyph_width_class(ch),
            zero_width: false,
            forced_missing_box: false,
        }));
    }
}

fn decode_cp932_pair(pair: [u8; 2]) -> char {
    let (decoded, had_errors) = SHIFT_JIS.decode_without_bom_handling(&pair);
    if had_errors {
        return MISSING_GLYPH_CHAR;
    }
    let mut chars = decoded.chars();
    match (chars.next(), chars.next()) {
        (Some(ch), None) => ch,
        (Some(ch), Some(_)) => ch,
        _ => MISSING_GLYPH_CHAR,
    }
}

fn decode_cp932_single(byte: u8) -> char {
    let raw = [byte];
    let (decoded, had_errors) = SHIFT_JIS.decode_without_bom_handling(&raw);
    if had_errors {
        return MISSING_GLYPH_CHAR;
    }
    decoded.chars().next().unwrap_or(MISSING_GLYPH_CHAR)
}

fn extension_char(table: &[u16], lead: u8, trail: u8) -> Option<char> {
    if lead != 0x81 || trail == 0 || table.is_empty() {
        return None;
    }
    let index = usize::from(trail - 1);
    let unit = *table.get(index)?;
    Some(char::from_u32(u32::from(unit)).unwrap_or(MISSING_GLYPH_CHAR))
}

/// Parse a CP932 display byte string as glyphs: decode CP932 pairs, apply
/// control codes, expand name placeholders and handle optional patch bytes.
pub fn parse_display_bytes(
    raw: &[u8],
    given_name: &str,
    family_name: &str,
    extension_table: &[u16],
) -> Vec<DisplayItem> {
    // NUL ends the string; CR is ignored wherever it occurs (so CR LF and LF
    // are identical).
    let end = raw.iter().position(|b| *b == 0).unwrap_or(raw.len());
    let mut bytes = Vec::with_capacity(end);
    for &b in &raw[..end] {
        if b != 0x0D {
            bytes.push(b);
        }
    }
    let mut out = Vec::new();
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == 0x0A {
            out.push(DisplayItem::Newline);
            i += 1;
            continue;
        }
        if b == 0xF0 && i + 1 < bytes.len() && (bytes[i + 1] == 0x40 || bytes[i + 1] == 0x41) {
            if bytes[i + 1] == 0x40 {
                push_name_glyphs(given_name, &mut out);
            } else {
                push_name_glyphs(family_name, &mut out);
            }
            i += 2;
            continue;
        }
        if is_lead_byte(b) {
            if i + 1 >= bytes.len() {
                // A lead byte that is the last byte of a string: draw the
                // missing-glyph box and stop.
                out.push(DisplayItem::Glyph(DisplayGlyph {
                    ch: MISSING_GLYPH_CHAR,
                    width_class: GlyphWidthClass::Full,
                    zero_width: false,
                    forced_missing_box: true,
                }));
                break;
            }
            let next = bytes[i + 1];
            let ch = extension_char(extension_table, b, next)
                .unwrap_or_else(|| decode_cp932_pair([b, next]));
            out.push(DisplayItem::Glyph(DisplayGlyph {
                ch,
                width_class: GlyphWidthClass::Full,
                zero_width: false,
                forced_missing_box: false,
            }));
            i += 2;
            continue;
        }
        if b < 0x20 {
            out.push(DisplayItem::Glyph(DisplayGlyph {
                ch: char::from(b),
                width_class: GlyphWidthClass::Half,
                zero_width: true,
                forced_missing_box: false,
            }));
            i += 1;
            continue;
        }
        out.push(DisplayItem::Glyph(DisplayGlyph {
            ch: decode_cp932_single(b),
            width_class: GlyphWidthClass::Half,
            zero_width: false,
            forced_missing_box: false,
        }));
        i += 1;
    }
    out
}

/// Parse an already-decoded display string.  LF starts a new line, CR is
/// ignored, other C0 controls are zero-width glyphs, and every other scalar is
/// an ordinary glyph.
pub fn parse_display_string(text: &str) -> Vec<DisplayItem> {
    let mut out = Vec::new();
    for ch in text.chars() {
        if ch == '\0' {
            break;
        }
        if ch == '\r' {
            continue;
        }
        if ch == '\n' {
            out.push(DisplayItem::Newline);
            continue;
        }
        if ch == FORCED_MISSING_SENTINEL {
            out.push(DisplayItem::Glyph(DisplayGlyph {
                ch: MISSING_GLYPH_CHAR,
                width_class: GlyphWidthClass::Full,
                zero_width: false,
                forced_missing_box: true,
            }));
            continue;
        }
        if (ch as u32) < 0x20 {
            out.push(DisplayItem::Glyph(DisplayGlyph {
                ch,
                width_class: GlyphWidthClass::Half,
                zero_width: true,
                forced_missing_box: false,
            }));
            continue;
        }
        out.push(DisplayItem::Glyph(DisplayGlyph {
            ch,
            width_class: glyph_width_class(ch),
            zero_width: false,
            forced_missing_box: false,
        }));
    }
    out
}

/// Decode parsed display items back into a display string for state/JSON and
/// backlogs.  Newlines survive; zero-width controls disappear.
pub fn display_items_to_string(items: &[DisplayItem]) -> String {
    let mut out = String::new();
    for item in items {
        match item {
            DisplayItem::Newline => out.push('\n'),
            DisplayItem::Glyph(glyph) if glyph.forced_missing_box => {
                out.push(FORCED_MISSING_SENTINEL)
            }
            DisplayItem::Glyph(glyph) if !glyph.zero_width => out.push(glyph.ch),
            DisplayItem::Glyph(_) => {}
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Metrics and layout

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CellMetrics {
    pub cx: i32,
    pub cy: i32,
}

/// Fallback integer cell metrics for a requested style height and weight.
pub fn fallback_cell_metrics(
    height: i32,
    weight: i32,
    class: GlyphWidthClass,
) -> CellMetrics {
    let h = height.max(1);
    if weight <= 500 {
        let cx = match class {
            GlyphWidthClass::Half => (h + 1) / 2,
            GlyphWidthClass::Full => h,
        };
        CellMetrics { cx, cy: h }
    } else {
        let cx = match class {
            GlyphWidthClass::Half => h / 2 + 1,
            GlyphWidthClass::Full => h + 1,
        };
        CellMetrics { cx, cy: h }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlyphBitmap {
    pub width: i32,
    pub height: i32,
    pub bits: Vec<bool>,
}

impl GlyphBitmap {
    pub fn new(width: i32, height: i32) -> Self {
        let width = width.max(0);
        let height = height.max(0);
        Self {
            width,
            height,
            bits: vec![false; (width as usize) * (height as usize)],
        }
    }

    pub fn from_rows(rows: &[&str]) -> Self {
        let height = rows.len() as i32;
        let width = rows.iter().map(|row| row.chars().count()).max().unwrap_or(0) as i32;
        let mut bitmap = Self::new(width, height);
        for (y, row) in rows.iter().enumerate() {
            for (x, ch) in row.chars().enumerate() {
                if ch == '#' || ch == '1' || ch == '*' {
                    bitmap.set(x as i32, y as i32, true);
                }
            }
        }
        bitmap
    }

    pub fn from_single_rows(rows: &[&str]) -> Self {
        Self::from_rows(rows)
    }

    pub fn get(&self, x: i32, y: i32) -> bool {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return false;
        }
        self.bits[(y as usize) * (self.width as usize) + (x as usize)]
    }

    pub fn set(&mut self, x: i32, y: i32, value: bool) {
        if x < 0 || y < 0 || x >= self.width || y >= self.height {
            return;
        }
        self.bits[(y as usize) * (self.width as usize) + (x as usize)] = value;
    }
}

pub trait TextGlyphProvider {
    fn cell_metrics(
        &mut self,
        ch: char,
        height: i32,
        weight: i32,
        class: GlyphWidthClass,
    ) -> CellMetrics;

    /// Return the bitmap for one glyph cell.  `raster_height` is `height` for
    /// mode 1 and `height * factor` for modes 2 and 3; the bitmap is
    /// `cell_width` x `cell_height` (already enlarged by `factor` in modes
    /// 2/3).  `missing` requests the hollow missing-glyph box.
    #[allow(clippy::too_many_arguments)]
    fn glyph_bitmap(
        &mut self,
        ch: char,
        raster_height: i32,
        weight: i32,
        cell_width: i32,
        cell_height: i32,
        factor: i32,
        missing: bool,
    ) -> GlyphBitmap;

    fn has_glyph(&mut self, _ch: char) -> bool {
        true
    }

    fn note_missing_glyph(&mut self, _ch: char) {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextLayoutStyle {
    pub height: i32,
    pub weight: i32,
    pub letter_spacing: i32,
    pub line_gap: i32,
    pub vertical: bool,
}

impl TextLayoutStyle {
    pub fn horizontal(height: i32, weight: i32, letter_spacing: i32, line_gap: i32) -> Self {
        Self {
            height,
            weight,
            letter_spacing,
            line_gap,
            vertical: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DrawRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl DrawRect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn is_empty(&self) -> bool {
        self.width() <= 0 || self.height() <= 0
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PositionedGlyph {
    pub glyph: DisplayGlyph,
    pub cell_x: i32,
    pub cell_y: i32,
    pub cell_w: i32,
    pub cell_h: i32,
    pub missing: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextLayout {
    pub glyphs: Vec<PositionedGlyph>,
    pub draw_rect: Option<DrawRect>,
}

impl TextLayout {
    pub fn width(&self) -> i32 {
        self.draw_rect.map(|r| r.width()).unwrap_or(0)
    }
    pub fn height(&self) -> i32 {
        self.draw_rect.map(|r| r.height()).unwrap_or(0)
    }
}

fn union_cell(bounds: &mut Option<DrawRect>, left: i32, top: i32, right: i32, bottom: i32) {
    if right <= left || bottom <= top {
        return;
    }
    match bounds {
        Some(rect) => {
            rect.left = rect.left.min(left);
            rect.top = rect.top.min(top);
            rect.right = rect.right.max(right);
            rect.bottom = rect.bottom.max(bottom);
        }
        None => {
            *bounds = Some(DrawRect {
                left,
                top,
                right,
                bottom,
            })
        }
    }
}

pub fn layout_display<G: TextGlyphProvider>(
    items: &[DisplayItem],
    provider: &mut G,
    style: &TextLayoutStyle,
) -> TextLayout {
    let h = style.height.max(1);
    let letter_spacing = style.letter_spacing;
    let line_gap = style.line_gap;
    let mut glyphs = Vec::new();
    let mut bounds: Option<DrawRect> = None;
    if !style.vertical {
        let mut line = 0i32;
        let mut pen_x = 0i32;
        for item in items {
            match item {
                DisplayItem::Newline => {
                    line += 1;
                    pen_x = 0;
                }
                DisplayItem::Glyph(glyph) => {
                    if glyph.zero_width {
                        continue;
                    }
                    let metrics = provider.cell_metrics(
                        glyph.ch,
                        h,
                        style.weight,
                        glyph.width_class,
                    );
                    let missing = glyph.forced_missing_box || !provider.has_glyph(glyph.ch);
                    if missing {
                        provider.note_missing_glyph(glyph.ch);
                    }
                    let cx = metrics.cx.max(0);
                    let cy = metrics.cy.max(0);
                    // Layout offsets are relative to the base point here; the
                    // caller places the result at (base_x, base_y).
                    let left = pen_x;
                    let top = line * (h + line_gap);
                    let positioned = PositionedGlyph {
                        glyph: glyph.clone(),
                        cell_x: left,
                        cell_y: top,
                        cell_w: cx,
                        cell_h: cy,
                        missing,
                    };
                    if cx > 0 && cy > 0 {
                        union_cell(&mut bounds, left, top, left + cx, top + cy);
                    }
                    glyphs.push(positioned);
                    pen_x += cx + letter_spacing;
                }
            }
        }
    } else {
        // Vertical writing: cell width/height exchanged relative to horizontal
        // measurement; new columns move left by h + line_gap.
        let mut first_column_width: Option<i32> = None;
        let mut column_index = 0i32;
        let mut cursor_y = 0i32;
        for item in items {
            match item {
                DisplayItem::Newline => {
                    column_index += 1;
                    cursor_y = 0;
                }
                DisplayItem::Glyph(glyph) => {
                    if glyph.zero_width {
                        continue;
                    }
                    let metrics = provider.cell_metrics(
                        glyph.ch,
                        h,
                        style.weight,
                        glyph.width_class,
                    );
                    let missing = glyph.forced_missing_box || !provider.has_glyph(glyph.ch);
                    if missing {
                        provider.note_missing_glyph(glyph.ch);
                    }
                    let cell_w = metrics.cy.max(0);
                    let cell_h = metrics.cx.max(0);
                    if first_column_width.is_none() {
                        first_column_width = Some(cell_w);
                    }
                    let column_x = -first_column_width.unwrap_or(cell_w)
                        - column_index * (h + line_gap);
                    let positioned = PositionedGlyph {
                        glyph: glyph.clone(),
                        cell_x: column_x,
                        cell_y: cursor_y,
                        cell_w,
                        cell_h,
                        missing,
                    };
                    if cell_w > 0 && cell_h > 0 {
                        union_cell(
                            &mut bounds,
                            column_x,
                            cursor_y,
                            column_x + cell_w,
                            cursor_y + cell_h,
                        );
                    }
                    glyphs.push(positioned);
                    cursor_y += cell_h + letter_spacing;
                }
            }
        }
    }
    TextLayout {
        glyphs,
        draw_rect: bounds,
    }
}

/// Layout and then translate by an absolute base point.
pub fn layout_at<G: TextGlyphProvider>(
    items: &[DisplayItem],
    provider: &mut G,
    style: &TextLayoutStyle,
    base_x: i32,
    base_y: i32,
) -> TextLayout {
    let mut layout = layout_display(items, provider, style);
    for glyph in &mut layout.glyphs {
        glyph.cell_x += base_x;
        glyph.cell_y += base_y;
    }
    if let Some(rect) = &mut layout.draw_rect {
        rect.left += base_x;
        rect.top += base_y;
        rect.right += base_x;
        rect.bottom += base_y;
    }
    layout
}

/// Centring helpers: floor division toward negative infinity.
pub fn center_x(base_x: i32, width: i32) -> i32 {
    base_x - width.div_euclid(2)
}

pub fn place_centered_in_rect(
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    draw_width: i32,
    draw_height: i32,
) -> (i32, i32) {
    (
        left + (width - draw_width).div_euclid(2),
        top + (height - draw_height).div_euclid(2),
    )
}

// ---------------------------------------------------------------------------
// Effect modes

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShadowSpec {
    pub color: [u8; 3],
    pub offset_x: i32,
    pub offset_y: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OutlineSpec {
    pub color: [u8; 3],
    pub radius: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectSpec {
    /// 1 = plain 1x, 2 = 2x coverage, 3 = 4x coverage.
    pub mode: u8,
    pub main: [u8; 3],
    pub shadow: Option<ShadowSpec>,
    pub outline: Option<OutlineSpec>,
}

impl Default for EffectSpec {
    fn default() -> Self {
        Self {
            mode: 1,
            main: [255, 255, 255],
            shadow: None,
            outline: None,
        }
    }
}

impl EffectSpec {
    pub fn plain(main: [u8; 3]) -> Self {
        Self {
            mode: 1,
            main,
            shadow: None,
            outline: None,
        }
    }

    pub fn with_mode(mut self, mode: u8) -> Self {
        self.mode = mode;
        self
    }

    pub fn with_shadow(mut self, color: [u8; 3], offset_x: i32, offset_y: i32) -> Self {
        self.shadow = Some(ShadowSpec {
            color,
            offset_x,
            offset_y,
        });
        self
    }

    pub fn with_outline(mut self, color: [u8; 3], radius: i32) -> Self {
        self.outline = Some(OutlineSpec { color, radius });
        self
    }

    pub fn factor(&self) -> i32 {
        match self.mode {
            2 => 2,
            3 => 4,
            _ => 1,
        }
    }

    fn uses_shadow(&self) -> Option<ShadowSpec> {
        self.shadow.map(|mut shadow| {
            // Negative offsets are undefined; treat them as 0.
            shadow.offset_x = shadow.offset_x.max(0);
            shadow.offset_y = shadow.offset_y.max(0);
            shadow
        })
    }

    fn uses_outline(&self) -> Option<OutlineSpec> {
        if self.shadow.is_some() {
            return None;
        }
        self.outline.map(|mut outline| {
            outline.radius = outline.radius.clamp(0, 255);
            outline
        })
    }
}

/// Layer composition: main pixel over a lower shadow/outline pixel.
pub fn compose_layers(main_rgb: [u8; 3], main_alpha: u8, lower_rgb: [u8; 3], lower_alpha: u8) -> [u8; 4] {
    if main_alpha == 0 {
        return [lower_rgb[0], lower_rgb[1], lower_rgb[2], lower_alpha];
    }
    if lower_alpha == 0 {
        return [main_rgb[0], main_rgb[1], main_rgb[2], main_alpha];
    }
    let am = u32::from(main_alpha);
    let al = u32::from(lower_alpha);
    let e = (al * (255 - am)) / 255;
    if e == 0 {
        return [main_rgb[0], main_rgb[1], main_rgb[2], main_alpha];
    }
    let alpha = am + e;
    let channel = |cm: u8, cl: u8| -> u8 {
        (((u32::from(cm) * am) + (u32::from(cl) * e)) / alpha) as u8
    };
    [
        channel(main_rgb[0], lower_rgb[0]),
        channel(main_rgb[1], lower_rgb[1]),
        channel(main_rgb[2], lower_rgb[2]),
        alpha as u8,
    ]
}

/// Screen/surface composition with straight alpha. The two floor terms are
/// evaluated separately.
pub fn compose_over_surface(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    let a = u32::from(src[3]);
    if a == 0 {
        return dst;
    }
    if dst[3] == 0 {
        return src;
    }
    if src[0..3] == dst[0..3] {
        return dst;
    }
    let inv = 255 - a;
    let blend = |s: u8, d: u8| -> u8 {
        (((a * u32::from(s)) / 255) + ((inv * u32::from(d)) / 255)) as u8
    };
    [
        blend(src[0], dst[0]),
        blend(src[1], dst[1]),
        blend(src[2], dst[2]),
        dst[3],
    ]
}

/// Mode 1 pixel variant evaluation: shifted solid shadow/outline variants and
/// the main glyph pixel.
fn mode1_pixel(
    bitmap: &GlyphBitmap,
    x: i32,
    y: i32,
    effect: &EffectSpec,
) -> [u8; 4] {
    let g = |px: i32, py: i32| bitmap.get(px, py);
    if g(x, y) {
        return [effect.main[0], effect.main[1], effect.main[2], 255];
    }
    if let Some(shadow) = effect.uses_shadow() {
        if g(x - shadow.offset_x, y - shadow.offset_y) {
            return [shadow.color[0], shadow.color[1], shadow.color[2], 255];
        }
        return [0, 0, 0, 0];
    }
    if let Some(outline) = effect.uses_outline() {
        let e = outline.radius;
        if g(x + e, y) || g(x - e, y) || g(x, y + e) || g(x, y - e) {
            return [outline.color[0], outline.color[1], outline.color[2], 255];
        }
        return [0, 0, 0, 0];
    }
    [0, 0, 0, 0]
}

/// Render a mode-1 glyph cell.  `cell_w`/`cell_h` crop the bitmap to the cell.
pub fn render_mode1_cell(
    bitmap: &GlyphBitmap,
    cell_w: i32,
    cell_h: i32,
    effect: &EffectSpec,
) -> Vec<u8> {
    let cell_w = cell_w.max(0);
    let cell_h = cell_h.max(0);
    let mut out = vec![0u8; (cell_w as usize) * (cell_h as usize) * 4];
    for y in 0..cell_h {
        for x in 0..cell_w {
            let pixel = mode1_pixel(bitmap, x, y, effect);
            let offset = ((y as usize) * (cell_w as usize) + (x as usize)) * 4;
            out[offset..offset + 4].copy_from_slice(&pixel);
        }
    }
    out
}

/// Main coverage grid for modes 2 and 3 from the enlarged bitmap `G`.
pub fn coverage_from_enlarged(
    enlarged: &GlyphBitmap,
    cell_w: i32,
    cell_h: i32,
    factor: i32,
) -> Vec<u8> {
    let f = factor.max(1);
    let cell_w = cell_w.max(0);
    let cell_h = cell_h.max(0);
    let mut coverage = vec![0u8; (cell_w as usize) * (cell_h as usize)];
    let total = (f * f) as u32;
    for y in 0..cell_h {
        for x in 0..cell_w {
            let mut k = 0u32;
            for j in 0..f {
                for i in 0..f {
                    if enlarged.get(x * f + i, y * f + j) {
                        k += 1;
                    }
                }
            }
            coverage[(y as usize) * (cell_w as usize) + (x as usize)] =
                ((255 * k) / total) as u8;
        }
    }
    coverage
}

fn coverage_at(coverage: &[u8], w: i32, h: i32, x: i32, y: i32) -> u8 {
    if x < 0 || y < 0 || x >= w || y >= h {
        return 0;
    }
    coverage[(y as usize) * (w as usize) + (x as usize)]
}

/// Lower shadow/outline alpha grid for modes 2 and 3.
pub fn lower_alpha_mode23(
    coverage: &[u8],
    cell_w: i32,
    cell_h: i32,
    effect: &EffectSpec,
) -> Option<Vec<u8>> {
    if let Some(shadow) = effect.uses_shadow() {
        let mut lower = vec![0u8; (cell_w.max(0) as usize) * (cell_h.max(0) as usize)];
        for y in 0..cell_h {
            for x in 0..cell_w {
                let sx = x - shadow.offset_x;
                let sy = y - shadow.offset_y;
                let alpha = if sx < 0 || sy < 0 {
                    0
                } else {
                    coverage_at(coverage, cell_w, cell_h, sx, sy)
                };
                lower[(y as usize) * (cell_w as usize) + (x as usize)] = alpha;
            }
        }
        return Some(lower);
    }
    if let Some(outline) = effect.uses_outline() {
        let e = outline.radius;
        let mut lower = vec![0u8; (cell_w.max(0) as usize) * (cell_h.max(0) as usize)];
        for y in 0..cell_h {
            for x in 0..cell_w {
                let candidates = [
                    coverage_at(coverage, cell_w, cell_h, x, y + e),
                    coverage_at(coverage, cell_w, cell_h, x + e, y),
                    coverage_at(coverage, cell_w, cell_h, x - e, y),
                    coverage_at(coverage, cell_w, cell_h, x, y - e),
                ];
                let alpha = candidates
                    .into_iter()
                    .find(|value| *value != 0)
                    .unwrap_or(0);
                lower[(y as usize) * (cell_w as usize) + (x as usize)] = alpha;
            }
        }
        return Some(lower);
    }
    None
}

/// Render a completed modes 2/3 cell from a precomputed main coverage grid.
pub fn render_mode23_cell_from_coverage(
    coverage: &[u8],
    cell_w: i32,
    cell_h: i32,
    effect: &EffectSpec,
) -> Vec<u8> {
    let cell_w = cell_w.max(0);
    let cell_h = cell_h.max(0);
    let lower = lower_alpha_mode23(coverage, cell_w, cell_h, effect);
    let lower_rgb = if let Some(shadow) = effect.uses_shadow() {
        shadow.color
    } else if let Some(outline) = effect.uses_outline() {
        outline.color
    } else {
        [0, 0, 0]
    };
    let mut out = vec![0u8; (cell_w as usize) * (cell_h as usize) * 4];
    for y in 0..cell_h {
        for x in 0..cell_w {
            let index = (y as usize) * (cell_w as usize) + (x as usize);
            let main_alpha = coverage[index];
            let pixel = match lower.as_ref() {
                Some(lower) => compose_layers(effect.main, main_alpha, lower_rgb, lower[index]),
                None => [effect.main[0], effect.main[1], effect.main[2], main_alpha],
            };
            let offset = index * 4;
            out[offset..offset + 4].copy_from_slice(&pixel);
        }
    }
    out
}

/// Render a modes 2/3 glyph cell from the enlarged bitmap.
pub fn render_mode23_cell(
    enlarged: &GlyphBitmap,
    cell_w: i32,
    cell_h: i32,
    factor: i32,
    effect: &EffectSpec,
) -> Vec<u8> {
    let coverage = coverage_from_enlarged(enlarged, cell_w, cell_h, factor);
    render_mode23_cell_from_coverage(&coverage, cell_w, cell_h, effect)
}

fn hollow_box_bitmap(cell_w: i32, cell_h: i32) -> GlyphBitmap {
    let cw = cell_w.max(1);
    let ch = cell_h.max(1);
    let mut bitmap = GlyphBitmap::new(cw, ch);
    for x in 0..cw {
        bitmap.set(x, 0, true);
        bitmap.set(x, ch - 1, true);
    }
    for y in 0..ch {
        bitmap.set(0, y, true);
        bitmap.set(cw - 1, y, true);
    }
    bitmap
}

pub fn hollow_box(cell_w: i32, cell_h: i32) -> GlyphBitmap {
    hollow_box_bitmap(cell_w, cell_h)
}

#[allow(clippy::too_many_arguments)]
fn render_positioned_glyph<G: TextGlyphProvider>(
    provider: &mut G,
    glyph: &PositionedGlyph,
    height: i32,
    weight: i32,
    effect: &EffectSpec,
) -> Vec<u8> {
    let factor = effect.factor();
    let ch = glyph.glyph.ch;
    let bitmap = provider.glyph_bitmap(
        ch,
        height * factor,
        weight,
        glyph.cell_w * factor,
        glyph.cell_h * factor,
        factor,
        glyph.missing,
    );
    if factor <= 1 {
        render_mode1_cell(&bitmap, glyph.cell_w, glyph.cell_h, effect)
    } else {
        render_mode23_cell(&bitmap, glyph.cell_w, glyph.cell_h, factor, effect)
    }
}

fn write_cell(
    frame: &mut FrameBuffer,
    cell_x: i32,
    cell_y: i32,
    cell_w: i32,
    cell_h: i32,
    rgba: &[u8],
) {
    if cell_w <= 0 || cell_h <= 0 {
        return;
    }
    for y in 0..cell_h {
        let py = cell_y + y;
        if py < 0 || py >= frame.height {
            continue;
        }
        for x in 0..cell_w {
            let px = cell_x + x;
            if px < 0 || px >= frame.width {
                continue;
            }
            let src_offset = ((y as usize) * (cell_w as usize) + (x as usize)) * 4;
            let src = [
                rgba[src_offset],
                rgba[src_offset + 1],
                rgba[src_offset + 2],
                rgba[src_offset + 3],
            ];
            if src[3] == 0 {
                continue;
            }
            let dst_offset = ((py as usize) * (frame.width as usize) + (px as usize)) * 4;
            let dst = [
                frame.rgba[dst_offset],
                frame.rgba[dst_offset + 1],
                frame.rgba[dst_offset + 2],
                frame.rgba[dst_offset + 3],
            ];
            let out = compose_over_surface(src, dst);
            frame.rgba[dst_offset..dst_offset + 4].copy_from_slice(&out);
        }
    }
}

/// Layout and draw display items at an absolute base point.  Returns the
/// absolute draw rectangle (None when there are no glyph cells).
#[allow(clippy::too_many_arguments)]
pub fn draw_display_items<G: TextGlyphProvider>(
    provider: &mut G,
    frame: &mut FrameBuffer,
    items: &[DisplayItem],
    base_x: i32,
    base_y: i32,
    style: &TextLayoutStyle,
    effect: &EffectSpec,
) -> Option<DrawRect> {
    let layout = layout_at(items, provider, style, base_x, base_y);
    let h = style.height.max(1);
    for glyph in &layout.glyphs {
        if glyph.cell_w <= 0 || glyph.cell_h <= 0 {
            continue;
        }
        let cell = render_positioned_glyph(provider, glyph, h, style.weight, effect);
        write_cell(
            frame,
            glyph.cell_x,
            glyph.cell_y,
            glyph.cell_w,
            glyph.cell_h,
            &cell,
        );
    }
    layout.draw_rect
}

/// Measure the absolute draw rectangle without drawing.
pub fn measure_display<G: TextGlyphProvider>(
    provider: &mut G,
    items: &[DisplayItem],
    base_x: i32,
    base_y: i32,
    style: &TextLayoutStyle,
) -> Option<DrawRect> {
    layout_at(items, provider, style, base_x, base_y).draw_rect
}

// ---------------------------------------------------------------------------
// Synthetic test provider

#[derive(Debug, Clone, Default)]
pub struct SyntheticGlyphProvider {
    /// Optional explicit cell metrics keyed by (char, style height).
    pub metrics: HashMap<(char, i32), CellMetrics>,
    /// Optional bitmaps keyed by (char, raster height).  For mode 2/3 the key
    /// is (char, style_height * factor); the bitmap dimensions are the
    /// enlarged cell dimensions.
    pub bitmaps: HashMap<(char, i32), GlyphBitmap>,
    /// Characters for which the provider should report a missing glyph.
    pub missing: HashSet<char>,
    /// Characters classified full-width for default fallback metrics.
    pub full_width: HashSet<char>,
    /// If true, default metrics use the provided Chinese/fullwidth set; when
    /// false CP932 byte-width classification is used.
    pub use_cp932_width_class: bool,
    /// Track missing glyph reports for tests.
    pub reported_missing: Vec<char>,
    pub reported_missing_set: HashSet<char>,
}

impl SyntheticGlyphProvider {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_metrics(&mut self, ch: char, height: i32, cx: i32, cy: i32) {
        self.metrics.insert((ch, height), CellMetrics { cx, cy });
    }

    pub fn set_bitmap(&mut self, ch: char, raster_height: i32, bitmap: GlyphBitmap) {
        self.bitmaps.insert((ch, raster_height), bitmap);
    }

    pub fn set_missing(&mut self, ch: char) {
        self.missing.insert(ch);
    }
}

impl TextGlyphProvider for SyntheticGlyphProvider {
    fn cell_metrics(
        &mut self,
        ch: char,
        height: i32,
        weight: i32,
        class: GlyphWidthClass,
    ) -> CellMetrics {
        if let Some(metrics) = self.metrics.get(&(ch, height)) {
            return *metrics;
        }
        if let Some(metrics) = self.metrics.get(&(ch, 0)) {
            return *metrics;
        }
        let class = if self.use_cp932_width_class {
            class
        } else if self.full_width.contains(&ch) {
            GlyphWidthClass::Full
        } else {
            class
        };
        fallback_cell_metrics(height, weight, class)
    }

    fn glyph_bitmap(
        &mut self,
        ch: char,
        raster_height: i32,
        _weight: i32,
        cell_width: i32,
        cell_height: i32,
        _factor: i32,
        missing: bool,
    ) -> GlyphBitmap {
        if !missing {
            if let Some(bitmap) = self.bitmaps.get(&(ch, raster_height)) {
                return bitmap.clone();
            }
        }
        if missing {
            return hollow_box_bitmap(cell_width, cell_height);
        }
        // A default visible block lets layout-only tests draw safely.
        let mut bitmap = GlyphBitmap::new(cell_width.max(1), cell_height.max(1));
        for y in 1..(cell_height.max(1) - 1) {
            for x in 1..(cell_width.max(1) - 1) {
                bitmap.set(x, y, true);
            }
        }
        bitmap
    }

    fn has_glyph(&mut self, ch: char) -> bool {
        !self.missing.contains(&ch)
    }

    fn note_missing_glyph(&mut self, ch: char) {
        if self.reported_missing_set.insert(ch) {
            self.reported_missing.push(ch);
        }
    }
}

// ---------------------------------------------------------------------------
// Built-in fallback provider (5x7 glyphs fitted to the fallback cell metrics)

#[derive(Debug, Clone, Default)]
pub struct FallbackGlyphProvider {
    pub reported_missing: Vec<char>,
    pub reported_missing_set: HashSet<char>,
}

impl FallbackGlyphProvider {
    pub fn new() -> Self {
        Self::default()
    }

    fn normal_bitmap(
        &self,
        ch: char,
        cell_w: i32,
        cell_h: i32,
        weight: i32,
        missing: bool,
    ) -> GlyphBitmap {
        let cw = cell_w.max(1);
        let ch_h = cell_h.max(1);
        if missing {
            return hollow_box_bitmap(cw, ch_h);
        }
        let bits = crate::render::glyph_bits(ch);
        let mut bitmap = GlyphBitmap::new(cw, ch_h);
        let scale_x = (cw / 5).max(1);
        let scale_y = (ch_h / 7).max(1);
        for (row, row_bits) in bits.iter().enumerate() {
            for col in 0..5 {
                if row_bits & (1 << (4 - col)) == 0 {
                    continue;
                }
                for dy in 0..scale_y {
                    for dx in 0..scale_x {
                        let px = col as i32 * scale_x + dx;
                        let py = row as i32 * scale_y + dy;
                        if px < cw && py < ch_h {
                            bitmap.set(px, py, true);
                        }
                    }
                }
            }
        }
        if weight >= 600 {
            for y in 0..ch_h {
                for x in (0..cw - 1).rev() {
                    if bitmap.get(x, y) {
                        bitmap.set(x + 1, y, true);
                    }
                }
            }
        }
        bitmap
    }
}

impl TextGlyphProvider for FallbackGlyphProvider {
    fn cell_metrics(
        &mut self,
        _ch: char,
        height: i32,
        weight: i32,
        class: GlyphWidthClass,
    ) -> CellMetrics {
        fallback_cell_metrics(height, weight, class)
    }

    fn glyph_bitmap(
        &mut self,
        ch: char,
        raster_height: i32,
        weight: i32,
        cell_width: i32,
        cell_height: i32,
        factor: i32,
        missing: bool,
    ) -> GlyphBitmap {
        let factor = factor.max(1);
        let _ = raster_height;
        if factor <= 1 {
            return self.normal_bitmap(ch, cell_width, cell_height, weight, missing);
        }
        let normal_w = (cell_width / factor).max(1);
        let normal_h = (cell_height / factor).max(1);
        let normal = self.normal_bitmap(ch, normal_w, normal_h, weight, missing);
        let mut enlarged = GlyphBitmap::new(cell_width, cell_height);
        for y in 0..cell_height {
            for x in 0..cell_width {
                if normal.get(x / factor, y / factor) {
                    enlarged.set(x, y, true);
                }
            }
        }
        enlarged
    }

    fn has_glyph(&mut self, _ch: char) -> bool {
        true
    }

    fn note_missing_glyph(&mut self, ch: char) {
        if self.reported_missing_set.insert(ch) {
            self.reported_missing.push(ch);
        }
    }
}

// ---------------------------------------------------------------------------
// Helper: diagnostics for missing glyphs

pub fn missing_glyph_diagnostics(chars: &[char]) -> Vec<Diagnostic> {
    chars
        .iter()
        .map(|ch| {
            warn(
                "render.missing_glyph",
                format!(
                    "missing glyph U+{:04X}; drew hollow box and continued",
                    *ch as u32
                ),
                None,
            )
        })
        .collect()
}
