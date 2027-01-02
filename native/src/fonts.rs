//! Pure-Rust TrueType/font rendering with glyph caching and fallback selection.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use encoding_rs::SHIFT_JIS;
use fontdue::{Font, FontSettings};

use crate::binary::{Diagnostic, info, warn};
use crate::render::FrameBuffer;
use crate::text::{
    CellMetrics, DisplayItem, EffectSpec, GlyphBitmap, GlyphWidthClass, TextGlyphProvider,
    TextLayoutStyle, compose_layers, fallback_cell_metrics, hollow_box, parse_display_string,
};

pub const FONT_ENV: &str = "KAGUYA_FONT";
pub const DEFAULT_FONT_SIZE: i32 = 12;
pub const FONT_EXTENSIONS: [&str; 3] = [".ttf", ".otf", ".ttc"];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextHorizontalAlign {
    Left,
    Center,
    Right,
}

impl TextHorizontalAlign {
    pub fn from_code(code: i32) -> Self {
        match code {
            1 => Self::Center,
            2 => Self::Right,
            _ => Self::Left,
        }
    }
    pub fn code(self) -> i32 {
        match self {
            Self::Left => 0,
            Self::Center => 1,
            Self::Right => 2,
        }
    }
}

/// Style defaults (title/build data may differ).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextStyle {
    pub name: &'static str,
    /// Font height in pixels.
    pub height: i32,
    pub weight: i32,
    pub letter_spacing: i32,
    pub line_gap: i32,
    pub base_x: i32,
    pub base_y: i32,
    pub align: TextHorizontalAlign,
    pub effect_mode: u8,
}

pub const MESSAGE_BODY_STYLE: TextStyle = TextStyle {
    name: "message_body",
    height: 26,
    weight: 700,
    letter_spacing: 0,
    line_gap: 18,
    base_x: 260,
    base_y: 562,
    align: TextHorizontalAlign::Left,
    effect_mode: 1,
};

pub const NAME_STYLE: TextStyle = TextStyle {
    name: "name",
    height: 28,
    weight: 700,
    letter_spacing: 0,
    line_gap: 0,
    base_x: 128,
    base_y: 562,
    align: TextHorizontalAlign::Center,
    effect_mode: 1,
};

pub const CHOICE_STYLE: TextStyle = TextStyle {
    name: "choice",
    height: 24,
    weight: 700,
    letter_spacing: 0,
    line_gap: 20,
    base_x: 0,
    base_y: 0,
    align: TextHorizontalAlign::Left,
    effect_mode: 2,
};

/// Name-field preprocessing and style defaults.
pub const NAME_NEWLINE_MODE_DEFAULT: i32 = 1;
pub const NAME_MIN_BOX_HEIGHT: i32 = 28;
pub const NAME_MIN_BOX_WIDTH_FACTOR: i32 = 10;
pub const NAME_BOX_WIDTH_STEP: i32 = 28;

/// Expand the minimum name box in `NAME_BOX_WIDTH_STEP` (28px) increments
/// until it covers the measured text width; initial width is
/// `(height/2)*factor = 140`.
pub fn name_min_box_width(measured_text_width: i32) -> i32 {
    let mut width = (NAME_MIN_BOX_HEIGHT / 2) * NAME_MIN_BOX_WIDTH_FACTOR;
    while width < measured_text_width {
        width += NAME_BOX_WIDTH_STEP;
    }
    width
}

/// Decode raw CP932 bytes with the `F0 40` / `F0 41` name-token
/// expansion and CR/LF rules (CR skipped, LF newline; replacement bytes are
/// appended verbatim without re-parsing).
pub fn decode_cp932_with_placeholders(
    raw: &[u8],
    first_name: &str,
    last_name: &str,
) -> String {
    let items = crate::text::parse_display_bytes(raw, first_name, last_name, &[]);
    crate::text::display_items_to_string(&items)
}

/// Decode text with the CP932 lead-byte rules, expanding the two
/// placeholder tokens with literal replacement text.
pub fn decode_gdi_text_bytes(raw: &[u8], first_name: &str, last_name: &str) -> String {
    let items = crate::text::parse_display_bytes(raw, first_name, last_name, &[]);
    crate::text::display_items_to_string(&items)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextEffectDraw {
    /// Effect mode: 0/1 simple, 2 -> 2x supersampled, 3 -> 4x supersampled.
    pub mode: u8,
    /// Shadow colour and its x and y offset from the text. With a shadow no
    /// outline is drawn.
    pub shadow: Option<([u8; 3], i32, i32)>,
    /// Outline colour and width `E`: the text is repeated `E` pixels to the
    /// right, left, top and bottom.
    pub outline: Option<([u8; 3], i32)>,
}

impl Default for TextEffectDraw {
    fn default() -> Self {
        Self {
            mode: 1,
            shadow: None,
            outline: None,
        }
    }
}

/// Bounds of one glyph or run (left/top/right/bottom).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextGlyphRect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl TextGlyphRect {
    pub fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
    pub fn fields_04_10(&self) -> (i32, i32, i32, i32) {
        (self.left, self.top, self.right, self.bottom)
    }
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn offset(&self, dx: i32, dy: i32) -> Self {
        Self {
            left: self.left + dx,
            top: self.top + dy,
            right: self.right + dx,
            bottom: self.bottom + dy,
        }
    }
    pub fn union(&self, other: &Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct TextBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl TextBounds {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }
    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
    pub fn is_empty(&self) -> bool {
        self.left == 0 && self.top == 0 && self.right == 0 && self.bottom == 0
    }
}

/// Text layout container; numeric glyph metrics and
/// wrapping rules are approximations.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TextLayoutContainer {
    pub glyph_rects: Vec<TextGlyphRect>,
    pub base_x: i32,
    pub base_y: i32,
}

impl TextLayoutContainer {
    pub fn new(base_x: i32, base_y: i32) -> Self {
        Self {
            glyph_rects: Vec::new(),
            base_x,
            base_y,
        }
    }

    pub fn push_glyph(&mut self, rect: TextGlyphRect) {
        self.glyph_rects.push(rect);
    }

    /// Number of glyphs in the layout.
    pub fn text_length(&self) -> usize {
        self.glyph_rects.len()
    }

    /// Bounds of all glyphs, offset by the base position.
    pub fn draw_rect(&self) -> Option<TextBounds> {
        let mut bounds: Option<TextGlyphRect> = None;
        for rect in &self.glyph_rects {
            let absolute = rect.offset(self.base_x, self.base_y);
            bounds = Some(match bounds {
                Some(current) => current.union(&absolute),
                None => absolute,
            });
        }
        bounds.map(|rect| TextBounds {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        })
    }
}

pub const COMMON_FONT_PATHS: [&str; 12] = [
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/ipafont/ipag.ttf",
    "/usr/share/fonts/truetype/ipaexg/ipaexg.ttf",
    "/usr/share/fonts/truetype/vlgothic/VL-Gothic-Regular.ttf",
    "/usr/share/fonts/truetype/droid/DroidSansFallbackFull.ttf",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
    "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    "/usr/share/fonts/TTF/DejaVuSans.ttf",
    "/usr/share/fonts/TTF/LiberationSans-Regular.ttf",
    "/usr/share/fonts/truetype/LiberationSans-Regular.ttf",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontMetrics {
    pub pixel_size: i32,
    pub ascent: i32,
    pub descent: i32,
    pub line_height: i32,
}

/// Glyph measurement inputs from any host font at normal size. Coordinates
/// follow fontdue/FreeType conventions relative to the pen origin and baseline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HostGlyphMeasurement {
    pub advance_width: f32,
    pub xmin: i32,
    pub ymin: i32,
    pub width: i32,
    pub height: i32,
}

/// Integer glyph cell and placement inside that cell, measured from the host
/// font for the requested style height and weight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostGlyphCell {
    pub cell_width: i32,
    pub cell_height: i32,
    pub glyph_x: i32,
    pub glyph_y: i32,
    pub baseline: i32,
    pub bold_spread: i32,
}

/// Derive an integer cell and in-cell placement from measured host-font glyph
/// metrics. Unlike the fixed default-face fallback table, the
/// cell follows the chosen font's advance while still containing the full ink
/// box (including right-side bold synthesis spread) so pixels are never cut
/// off by the cell. A zero-width space still keeps its proportional advance.
pub fn derive_host_glyph_cell(
    style_height: i32,
    weight: i32,
    baseline: i32,
    measurement: HostGlyphMeasurement,
) -> HostGlyphCell {
    let height = style_height.max(1);
    let bold_spread = if weight >= 600 { 1 } else { 0 };
    let width = measurement.width.max(0);
    let glyph_height = measurement.height.max(0);
    let baseline = baseline.max(0);

    // Keep left overhang inside the cell; normal Latin glyphs keep xmin.
    let glyph_x = measurement.xmin.max(0);
    let ink_right = if width > 0 && glyph_height > 0 {
        glyph_x.saturating_add(width).saturating_add(bold_spread)
    } else {
        0
    };
    let advance = if measurement.advance_width.is_finite() {
        // Round fractional advances up so the same cell remains sufficient at
        // 2x/4x raster heights (effect modes 2/3) without widening all cells.
        let value = measurement.advance_width.max(0.0);
        let adjusted = if value > 0.0 {
            (value - 1e-4).ceil().max(0.0)
        } else {
            0.0
        };
        adjusted.min(i32::MAX as f32) as i32
    } else {
        0
    };
    let cell_width = advance.max(ink_right).max(0);

    let top = baseline
        .saturating_sub(measurement.ymin)
        .saturating_sub(glyph_height);
    let glyph_y = top.max(0);
    let ink_bottom = if glyph_height > 0 {
        glyph_y.saturating_add(glyph_height)
    } else {
        baseline
    };
    let cell_height = height.max(ink_bottom).max(1);

    HostGlyphCell {
        cell_width,
        cell_height,
        glyph_x,
        glyph_y,
        baseline,
        bold_spread,
    }
}

fn ceil_div_nonnegative(value: i32, divisor: i32) -> i32 {
    if value <= 0 {
        return 0;
    }
    let divisor = divisor.max(1);
    (value.saturating_add(divisor - 1)) / divisor
}

/// Expand a normal-size host glyph cell if its enlarged raster metrics at
/// `factor` (modes 2/3) extend beyond the enlarged cell area because of
/// rounding or hinting differences between the style-height and enlarged
/// measurements. This keeps the complete main glyph, including descender
/// rows, inside the cell used by coverage sampling.
pub fn fit_host_glyph_cell_for_enlarged(
    mut cell: HostGlyphCell,
    weight: i32,
    factor: i32,
    enlarged: HostGlyphMeasurement,
) -> HostGlyphCell {
    let factor = factor.max(1);
    let glyph_w = enlarged.width.max(0);
    let glyph_h = enlarged.height.max(0);
    if glyph_w <= 0 || glyph_h <= 0 {
        return cell;
    }
    let spread = if weight >= 600 { factor } else { 0 };
    let glyph_x = enlarged.xmin.max(0);
    let right = glyph_x
        .saturating_add(glyph_w)
        .saturating_add(spread);
    let needed_width = ceil_div_nonnegative(right, factor);
    if needed_width > cell.cell_width {
        cell.cell_width = needed_width;
    }

    let baseline = cell.baseline.max(0).saturating_mul(factor);
    let mut glyph_y = baseline
        .saturating_sub(enlarged.ymin)
        .saturating_sub(glyph_h);
    if glyph_y < 0 {
        glyph_y = 0;
    }
    let bottom = glyph_y.saturating_add(glyph_h);
    let needed_height = ceil_div_nonnegative(bottom, factor);
    if needed_height > cell.cell_height {
        cell.cell_height = needed_height;
    }
    cell
}

#[derive(Debug, Clone)]
pub struct CachedGlyph {
    pub codepoint: u32,
    pub glyph_index: u16,
    pub advance: f32,
    pub left: i32,
    pub top: i32,
    pub width: usize,
    pub rows: usize,
    pub coverage: Vec<u8>,
}

struct SpecTextState {
    fallback_fonts: Vec<Font>,
    spec_bitmap_cache: HashMap<(u32, i32, i32, i32, i32, i32, bool), GlyphBitmap>,
    missing_seen: std::collections::HashSet<char>,
    missing_reports: Vec<char>,
}

pub struct TextRenderer {
    font: Font,
    pub font_path: String,
    pub pixel_size: i32,
    pub line_spacing: Option<i32>,
    pub family_name: String,
    pub use_kerning: bool,
    glyph_cache: HashMap<(u32, i32), CachedGlyph>,
    metrics_cache: HashMap<i32, FontMetrics>,
    spec_state: Box<SpecTextState>,
}

fn py_round(value: f64) -> i32 {
    value.round_ties_even() as i32
}

impl TextRenderer {
    pub fn load(
        font_path: impl AsRef<Path>,
        pixel_size: i32,
        line_spacing: Option<i32>,
    ) -> Result<Self, String> {
        if pixel_size <= 0 {
            return Err("pixel_size must be positive".into());
        }
        let path = font_path.as_ref();
        let data = fs::read(path)
            .map_err(|exc| format!("could not read font {:?}: {exc}", path.display()))?;
        let font = Font::from_bytes(data, FontSettings::default())
            .map_err(|exc| format!("could not parse font {:?}: {exc}", path.display()))?;
        let family_name = font.name().unwrap_or("unknown family").to_string();
        let canonical = path.canonicalize().ok();
        let mut fallback_fonts = Vec::new();
        let mut seen_paths = std::collections::HashSet::new();
        if let Some(c) = &canonical {
            seen_paths.insert(c.clone());
        }
        for candidate in COMMON_FONT_PATHS {
            let candidate_path = Path::new(candidate);
            if !candidate_path.is_file() {
                continue;
            }
            let candidate_canonical = candidate_path.canonicalize().unwrap_or_else(|_| candidate_path.to_path_buf());
            if !seen_paths.insert(candidate_canonical) {
                continue;
            }
            let Ok(bytes) = fs::read(candidate_path) else {
                continue;
            };
            if let Ok(extra) = Font::from_bytes(bytes, FontSettings::default()) {
                fallback_fonts.push(extra);
            }
        }
        Ok(Self {
            font,
            font_path: path.to_string_lossy().into_owned(),
            pixel_size,
            line_spacing,
            family_name,
            use_kerning: true,
            glyph_cache: HashMap::new(),
            metrics_cache: HashMap::new(),
            spec_state: Box::new(SpecTextState {
                fallback_fonts,
                spec_bitmap_cache: HashMap::new(),
                missing_seen: std::collections::HashSet::new(),
                missing_reports: Vec::new(),
            }),
        })
    }

    pub fn add_fallback_font_file(&mut self, path: &Path) {
        let canonical = path.canonicalize().ok();
        if let Some(canonical) = &canonical {
            let primary = Path::new(&self.font_path).canonicalize().ok();
            if primary.as_ref() == Some(canonical) {
                return;
            }
        }
        let Ok(bytes) = fs::read(path) else {
            return;
        };
        if let Ok(font) = Font::from_bytes(bytes, FontSettings::default()) {
            let duplicate = self
                .spec_state
                .fallback_fonts
                .iter()
                .any(|existing| existing.name() == font.name());
            if !duplicate {
                self.spec_state.fallback_fonts.push(font);
                self.spec_state.spec_bitmap_cache.clear();
            }
        }
    }

    /// Missing glyphs newly reported since the last call (each char once).
    pub fn take_missing_glyph_reports(&mut self) -> Vec<char> {
        std::mem::take(&mut self.spec_state.missing_reports)
    }

    pub fn draw_display_items(
        &mut self,
        frame: &mut FrameBuffer,
        items: &[DisplayItem],
        base_x: i32,
        base_y: i32,
        style: &TextLayoutStyle,
        effect: &EffectSpec,
    ) -> Option<crate::text::DrawRect> {
        crate::text::draw_display_items(self, frame, items, base_x, base_y, style, effect)
    }

    pub fn measure_display_items(
        &mut self,
        items: &[DisplayItem],
        base_x: i32,
        base_y: i32,
        style: &TextLayoutStyle,
    ) -> Option<crate::text::DrawRect> {
        crate::text::measure_display(self, items, base_x, base_y, style)
    }

    pub fn metrics(&mut self, scale: f32) -> FontMetrics {
        let size = (self.pixel_size as f64 * f64::from(scale))
            .round_ties_even()
            .max(1.0) as i32;
        if let Some(cached) = self.metrics_cache.get(&size) {
            return cached.clone();
        }
        let px = size as f32;
        let (ascent_units, descent_units, natural_units) =
            if let Some(line) = self.font.horizontal_line_metrics(px) {
                (
                    line.ascent.round() as i32,
                    (-line.descent).round().max(0.0) as i32,
                    line.new_line_size.round() as i32,
                )
            } else {
                (
                    py_round(f64::from(px) * 0.8),
                    py_round(f64::from(px) * 0.2),
                    px as i32,
                )
            };
        let ascent = ascent_units.max(1);
        let descent = descent_units.max(0);
        let natural = natural_units.max(1);
        let gap = match self.line_spacing {
            Some(spacing) => spacing.max(0),
            None => py_round(f64::from(size) * 0.1).max(1),
        };
        let line_height = natural.max(ascent + descent) + gap;
        let metrics = FontMetrics {
            pixel_size: size,
            ascent,
            descent,
            line_height,
        };
        self.metrics_cache.insert(size, metrics.clone());
        metrics
    }

    pub fn ascent(&mut self) -> i32 {
        self.metrics(1.0).ascent
    }
    pub fn descent(&mut self) -> i32 {
        self.metrics(1.0).descent
    }
    pub fn line_height(&mut self) -> i32 {
        self.metrics(1.0).line_height
    }

    fn get_glyph(&mut self, ch: char, size: i32) -> CachedGlyph {
        let codepoint = ch as u32;
        let key = (codepoint, size);
        if let Some(cached) = self.glyph_cache.get(&key) {
            return cached.clone();
        }
        let glyph_index = self.font.lookup_glyph_index(ch);
        let (metrics, coverage) = self.font.rasterize(ch, size as f32);
        let glyph = CachedGlyph {
            codepoint,
            glyph_index,
            advance: metrics.advance_width,
            left: metrics.xmin,
            top: metrics.ymin + metrics.height as i32,
            width: metrics.width,
            rows: metrics.height,
            coverage,
        };
        if self.glyph_cache.len() > 8192 {
            self.glyph_cache.clear();
        }
        self.glyph_cache.insert(key, glyph.clone());
        glyph
    }

    fn kerning(&self, left: u16, right: u16, size: i32) -> f32 {
        if !self.use_kerning || left == 0 || right == 0 {
            return 0.0;
        }
        self.font
            .horizontal_kern_indexed(left, right, size as f32)
            .unwrap_or(0.0)
    }

    pub fn glyph_cache_len(&self) -> usize {
        self.glyph_cache.len()
    }

    /// Decode CP932 bytes, falling back to lossy UTF-8 when not valid CP932.
    pub fn decode_text_bytes(raw: &[u8]) -> String {
        let (decoded, _, had_errors) = SHIFT_JIS.decode(raw);
        if had_errors {
            String::from_utf8_lossy(raw).into_owned()
        } else {
            decoded.into_owned()
        }
    }

    /// Parser behaviour: skip 0x0D, keep 0x0A; other C0 controls are ignored.
    pub fn normalize_text(text: &str) -> String {
        text.chars()
            .filter(|ch| *ch == '\n' || (*ch as u32) >= 0x20)
            .collect::<String>()
            .replace('\r', "")
    }

    fn iter_drawable_chars(line: &str) -> impl Iterator<Item = char> + '_ {
        line.chars()
            .filter(|ch| *ch != '\r' && (*ch as u32) >= 0x20)
    }

    fn line_width(&mut self, line: &str, size: i32) -> f32 {
        let chars: Vec<char> = Self::iter_drawable_chars(line).collect();
        let mut pen = 0.0f32;
        let mut previous: Option<u16> = None;
        for ch in chars {
            let glyph = self.get_glyph(ch, size);
            if let Some(prev) = previous {
                pen += self.kerning(prev, glyph.glyph_index, size);
            }
            pen += glyph.advance;
            previous = Some(glyph.glyph_index);
        }
        pen
    }

    /// Return `(max_line_width_px, total_height_px)`.
    pub fn measure(&mut self, text: &str, scale: f32) -> (i32, i32) {
        let normalized = Self::normalize_text(text);
        if normalized.is_empty() {
            return (0, 0);
        }
        let metrics = self.metrics(scale);
        let lines: Vec<&str> = normalized.split('\n').collect();
        let mut max_width = 0i32;
        for line in &lines {
            let width = py_round(f64::from(self.line_width(line, metrics.pixel_size)));
            if width > max_width {
                max_width = width;
            }
        }
        let height = lines.len().max(1) as i32 * metrics.line_height;
        (max_width, height)
    }

    /// Greedy pixel-width wrapping preserving explicit newlines.
    pub fn wrap(&mut self, text: &str, max_width: i32, scale: f32) -> Vec<String> {
        let normalized = Self::normalize_text(text);
        if max_width <= 0 {
            return normalized.split('\n').map(|s| s.to_string()).collect();
        }
        let metrics = self.metrics(scale);
        let size = metrics.pixel_size;
        let mut lines: Vec<String> = Vec::new();
        for raw_line in normalized.split('\n') {
            if raw_line.is_empty() {
                lines.push(String::new());
                continue;
            }
            let mut current = String::new();
            let mut current_width = 0.0f32;
            let mut previous_index: Option<u16> = None;
            for ch in raw_line.chars() {
                let glyph = self.get_glyph(ch, size);
                let mut ch_width = glyph.advance;
                if let Some(prev) = previous_index {
                    ch_width += self.kerning(prev, glyph.glyph_index, size);
                }
                if !current.is_empty() && current_width + ch_width > max_width as f32 + 0.5 {
                    if let Some(break_at) = current.rfind(' ') {
                        if break_at > 0 && ch != ' ' {
                            let head = current[..break_at].to_string();
                            let tail = current[break_at + 1..].to_string();
                            lines.push(head);
                            current = tail;
                            current.push(ch);
                            current_width = self.line_width(&current, size);
                        } else {
                            lines.push(current.clone());
                            current = if ch == ' ' {
                                String::new()
                            } else {
                                ch.to_string()
                            };
                            current_width = self.line_width(&current, size);
                        }
                    } else {
                        lines.push(current.clone());
                        current = if ch == ' ' {
                            String::new()
                        } else {
                            ch.to_string()
                        };
                        current_width = self.line_width(&current, size);
                    }
                    previous_index = current
                        .chars()
                        .last()
                        .map(|last| self.get_glyph(last, size).glyph_index);
                } else {
                    current.push(ch);
                    current_width += ch_width;
                    previous_index = Some(glyph.glyph_index);
                }
            }
            lines.push(current);
        }
        lines
    }

    /// Build the layout container (glyph bounds and
    /// glyph/run rects) for `text` at base `(x, y)`. Glyph metrics/wrapping use
    /// the font measurements; both are approximations.
    pub fn layout(
        &mut self,
        text: &str,
        x: i32,
        y: i32,
        scale: f32,
        max_width: Option<i32>,
        wrap: bool,
    ) -> TextLayoutContainer {
        let normalized = Self::normalize_text(text);
        let lines: Vec<String> = if wrap {
            match max_width {
                Some(limit) => self.wrap(&normalized, limit, scale),
                None => normalized.split('\n').map(|s| s.to_string()).collect(),
            }
        } else {
            normalized.split('\n').map(|s| s.to_string()).collect()
        };
        let metrics = self.metrics(scale);
        let size = metrics.pixel_size;
        let mut container = TextLayoutContainer::new(x, y);
        let mut cursor_y = 0i32;
        for line in &lines {
            let mut pen = 0.0f32;
            let mut previous: Option<u16> = None;
            let baseline = cursor_y + metrics.ascent;
            for ch in Self::iter_drawable_chars(line) {
                let glyph = self.get_glyph(ch, size);
                if let Some(prev) = previous {
                    pen += self.kerning(prev, glyph.glyph_index, size);
                }
                let gx = py_round(f64::from(pen)) + glyph.left;
                let gy = baseline - glyph.top;
                let rect = if glyph.width > 0 && glyph.rows > 0 {
                    TextGlyphRect {
                        left: gx,
                        top: gy,
                        right: gx + glyph.width as i32,
                        bottom: gy + glyph.rows as i32,
                    }
                } else {
                    let advance = glyph.advance.round() as i32;
                    TextGlyphRect {
                        left: gx,
                        top: gy,
                        right: gx + advance.max(0),
                        bottom: gy + metrics.line_height,
                    }
                };
                container.push_glyph(rect);
                pen += glyph.advance;
                previous = Some(glyph.glyph_index);
            }
            cursor_y += metrics.line_height;
        }
        container
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        frame: &mut FrameBuffer,
        text: &str,
        x: i32,
        y: i32,
        color: [u8; 4],
        scale: f32,
        max_width: Option<i32>,
        align: &str,
        wrap: bool,
    ) -> (i32, i32, i32, i32) {
        let normalized = Self::normalize_text(text);
        let lines: Vec<String> = if wrap {
            match max_width {
                Some(limit) => self.wrap(&normalized, limit, scale),
                None => normalized.split('\n').map(|s| s.to_string()).collect(),
            }
        } else {
            normalized.split('\n').map(|s| s.to_string()).collect()
        };
        if normalized.is_empty() {
            return (x, y, x, y);
        }
        let metrics = self.metrics(scale);
        let size = metrics.pixel_size;
        let r = color[0];
        let g = color[1];
        let b = color[2];
        let a = color[3];
        if a == 0 {
            return (x, y, x, y);
        }
        let mut min_x: Option<i32> = None;
        let mut max_x = x;
        let mut cursor_y = y;
        for line in &lines {
            let line_width = self.line_width(line, size);
            let line_width_i = py_round(f64::from(line_width));
            let line_x = if let Some(limit) = max_width {
                if align == "center" {
                    x + (limit - line_width_i).div_euclid(2)
                } else if align == "right" {
                    x + limit - line_width_i
                } else {
                    x
                }
            } else {
                x
            };
            let mut pen = line_x as f32;
            let mut previous: Option<u16> = None;
            let baseline = cursor_y + metrics.ascent;
            for ch in Self::iter_drawable_chars(line) {
                let glyph = self.get_glyph(ch, size);
                if let Some(prev) = previous {
                    pen += self.kerning(prev, glyph.glyph_index, size);
                }
                let gx = py_round(f64::from(pen)) + glyph.left;
                let gy = baseline - glyph.top;
                if !glyph.coverage.is_empty() && glyph.width > 0 && glyph.rows > 0 {
                    for row in 0..glyph.rows {
                        let py = gy + row as i32;
                        if py < 0 || py >= frame.height {
                            continue;
                        }
                        let row_offset = row * glyph.width;
                        for col in 0..glyph.width {
                            let px = gx + col as i32;
                            if px < 0 || px >= frame.width {
                                continue;
                            }
                            let cov = glyph.coverage[row_offset + col];
                            if cov == 0 {
                                continue;
                            }
                            let sa = if a == 255 && cov == 255 {
                                255
                            } else {
                                (i32::from(cov) * i32::from(a) + 127) / 255
                            };
                            if sa <= 0 {
                                continue;
                            }
                            frame.blend_pixel_at(px, py, r, g, b, sa as u8);
                        }
                    }
                }
                pen += glyph.advance;
                previous = Some(glyph.glyph_index);
            }
            if min_x.is_none() || line_x < min_x.unwrap() {
                min_x = Some(line_x);
            }
            max_x = max_x.max(line_x + line_width_i);
            cursor_y += metrics.line_height;
        }
        (min_x.unwrap_or(x), y, max_x, cursor_y)
    }

    fn iter_styled_chars(line: &str) -> impl Iterator<Item = char> + '_ {
        line.chars()
            .filter(|ch| *ch != '\r' && (*ch as u32) >= 0x20)
    }

    /// Advance width of one line at `height_px`, as the weighted antialiased
    /// draw places it.
    pub fn styled_advance_width(&mut self, text: &str, height_px: i32, weight: i32) -> i32 {
        let height_px = height_px.max(1);
        let normalized = Self::normalize_text(text);
        let line = normalized.split('\n').next().unwrap_or("");
        let width: i32 = Self::iter_styled_chars(line)
            .map(|ch| py_round(f64::from(self.get_glyph(ch, height_px).advance)))
            .sum();
        width + i32::from(weight >= 600 && width > 0)
    }

    /// Where the baseline puts a `height_px` line so it sits centred in a box
    /// of `box_height` pixels, as an offset for the styled draw.
    pub fn styled_center_offset(&mut self, height_px: i32, box_height: i32) -> i32 {
        let metrics = self.metrics_at_size(height_px.max(1));
        (box_height - (metrics.ascent + metrics.descent)).div_euclid(2)
    }

    /// Text metrics: explicit-LF-only cells, no wrapping or kerning.
    pub fn measure_styled(
        &mut self,
        text: &str,
        height_px: i32,
        line_gap_px: i32,
        letter_spacing_px: i32,
    ) -> (i32, i32) {
        let items = parse_display_string(text);
        let style = TextLayoutStyle::horizontal(height_px, 700, letter_spacing_px, line_gap_px);
        let mut provider = crate::text::SyntheticGlyphProvider::new();
        let layout = crate::text::layout_display(&items, &mut provider, &style);
        (layout.width(), layout.height())
    }

    /// Text layout: cell rectangles and draw rectangle.
    pub fn layout_styled(
        &mut self,
        text: &str,
        base_x: i32,
        base_y: i32,
        height_px: i32,
        line_gap_px: i32,
        letter_spacing_px: i32,
    ) -> TextLayoutContainer {
        let items = parse_display_string(text);
        let style = TextLayoutStyle::horizontal(height_px, 700, letter_spacing_px, line_gap_px);
        let mut provider = crate::text::SyntheticGlyphProvider::new();
        let layout = crate::text::layout_display(&items, &mut provider, &style);
        let mut container = TextLayoutContainer::new(base_x, base_y);
        for glyph in &layout.glyphs {
            container.push_glyph(TextGlyphRect {
                left: glyph.cell_x,
                top: glyph.cell_y,
                right: glyph.cell_x + glyph.cell_w,
                bottom: glyph.cell_y + glyph.cell_h,
            });
        }
        container
    }

    fn draw_styled_glyph_mask(
        &mut self,
        frame: &mut FrameBuffer,
        ch: char,
        pen_x: i32,
        line_top: i32,
        height_px: i32,
        mode: u8,
        color: [u8; 3],
        dx: i32,
        dy: i32,
    ) {
        let factor = match mode {
            2 => 2,
            3 => 4,
            _ => 1,
        };
        let raster_size = height_px.max(1) * factor;
        let glyph = self.get_glyph(ch, raster_size);
        let metrics = self.metrics_at_size(raster_size);
        let baseline = line_top + metrics.ascent / factor.max(1);
        let gx = pen_x + glyph.left / factor.max(1);
        let gy = baseline - glyph.top / factor.max(1);
        if glyph.width == 0 || glyph.rows == 0 || glyph.coverage.is_empty() {
            return;
        }
        if factor == 1 {
            for row in 0..glyph.rows {
                let py = gy + row as i32 + dy;
                if py < 0 || py >= frame.height {
                    continue;
                }
                for col in 0..glyph.width {
                    let px = gx + col as i32 + dx;
                    if px < 0 || px >= frame.width {
                        continue;
                    }
                    let cov = glyph.coverage[row * glyph.width + col];
                    // Without antialiasing a pixel is either covered or not.
                    if cov >= 128 {
                        frame.blend_pixel_at(px, py, color[0], color[1], color[2], 255);
                    }
                }
            }
        } else {
            let f = factor as usize;
            let out_w = (glyph.width + f - 1) / f;
            let out_h = (glyph.rows + f - 1) / f;
            for out_row in 0..out_h {
                for out_col in 0..out_w {
                    let mut sum = 0u32;
                    let mut count = 0u32;
                    for sy in 0..f {
                        for sx in 0..f {
                            let row = out_row * f + sy;
                            let col = out_col * f + sx;
                            if row < glyph.rows && col < glyph.width {
                                sum += u32::from(glyph.coverage[row * glyph.width + col]);
                                count += 1;
                            }
                        }
                    }
                    if count == 0 {
                        continue;
                    }
                    let alpha = ((sum + count / 2) / count).min(255) as u8;
                    if alpha == 0 {
                        continue;
                    }
                    let px = gx + out_col as i32 + dx;
                    let py = gy + out_row as i32 + dy;
                    frame.blend_pixel_at(px, py, color[0], color[1], color[2], alpha);
                }
            }
        }
    }

    fn draw_styled_glyph_aa(
        &mut self,
        frame: &mut FrameBuffer,
        ch: char,
        pen_x: i32,
        line_top: i32,
        height_px: i32,
        color: [u8; 4],
        dx: i32,
        dy: i32,
    ) {
        let height_px = height_px.max(1);
        let glyph = self.get_glyph(ch, height_px);
        if glyph.width == 0 || glyph.rows == 0 || glyph.coverage.is_empty() || color[3] == 0 {
            return;
        }
        let metrics = self.metrics_at_size(height_px);
        let baseline = line_top + metrics.ascent;
        let gx = pen_x + glyph.left;
        let gy = baseline - glyph.top;
        for row in 0..glyph.rows {
            let py = gy + row as i32 + dy;
            if py < 0 || py >= frame.height {
                continue;
            }
            for col in 0..glyph.width {
                let px = gx + col as i32 + dx;
                if px < 0 || px >= frame.width {
                    continue;
                }
                let cov = u32::from(glyph.coverage[row * glyph.width + col]);
                if cov == 0 {
                    continue;
                }
                let alpha = if color[3] == 255 {
                    cov as u8
                } else {
                    ((cov * u32::from(color[3]) + 127) / 255) as u8
                };
                if alpha == 0 {
                    continue;
                }
                frame.blend_pixel_at(px, py, color[0], color[1], color[2], alpha);
            }
        }
    }

    /// Measure actual ink bounds (including outline) relative to base (0, 0).
    /// Returns `(left, top, right, bottom)` in exclusive-right/bottom form.
    pub fn styled_ink_bounds(
        &mut self,
        text: &str,
        base_x: i32,
        base_y: i32,
        height_px: i32,
        line_gap_px: i32,
        letter_spacing_px: i32,
        outline_px: i32,
    ) -> (i32, i32, i32, i32) {
        self.styled_ink_bounds_weighted(
            text,
            base_x,
            base_y,
            height_px,
            line_gap_px,
            letter_spacing_px,
            outline_px,
            400,
        )
    }

    /// Ink bounds including synthetic bold right-spread when `weight >= 600`.
    #[allow(clippy::too_many_arguments)]
    pub fn styled_ink_bounds_weighted(
        &mut self,
        text: &str,
        base_x: i32,
        base_y: i32,
        height_px: i32,
        line_gap_px: i32,
        letter_spacing_px: i32,
        outline_px: i32,
        weight: i32,
    ) -> (i32, i32, i32, i32) {
        let normalized = Self::normalize_text(text);
        if normalized.is_empty() {
            return (base_x, base_y, base_x, base_y);
        }
        let height_px = height_px.max(1);
        let metrics = self.metrics_at_size(height_px);
        let radius = outline_px.max(0).min(16);
        let bold_spread = if weight >= 600 { 1 } else { 0 };
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        let mut cursor_y = base_y;
        let mut any = false;
        for line in normalized.split('\n') {
            let mut pen = base_x;
            let baseline = cursor_y + metrics.ascent;
            for ch in Self::iter_styled_chars(line) {
                let glyph = self.get_glyph(ch, height_px);
                let gx = pen + glyph.left;
                let gy = baseline - glyph.top;
                if glyph.width > 0 && glyph.rows > 0 {
                    any = true;
                    min_x = min_x.min(gx - radius);
                    min_y = min_y.min(gy - radius);
                    max_x = max_x.max(
                        gx + glyph.width as i32 + bold_spread + radius,
                    );
                    max_y = max_y.max(gy + glyph.rows as i32 + radius);
                }
                let advance = py_round(f64::from(glyph.advance));
                pen += advance + letter_spacing_px;
            }
            cursor_y += height_px + line_gap_px.max(0);
        }
        if !any {
            return (base_x, base_y, base_x, base_y);
        }
        (min_x, min_y, max_x, max_y)
    }

    /// Antialiased/coverage-blended styled outlined text. Preserves partial
    /// glyph coverage (no binary threshold) so thin stems remain complete.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_styled_antialiased_outlined(
        &mut self,
        frame: &mut FrameBuffer,
        text: &str,
        base_x: i32,
        base_y: i32,
        height_px: i32,
        fill: [u8; 4],
        outline: [u8; 4],
        outline_px: i32,
    ) -> (i32, i32, i32, i32) {
        let normalized = Self::normalize_text(text);
        if normalized.is_empty() {
            return (base_x, base_y, base_x, base_y);
        }
        let height_px = height_px.max(1);
        let radius = outline_px.max(0).min(16);
        let mut cursor_y = base_y;
        for line in normalized.split('\n') {
            let mut pen = base_x;
            for ch in Self::iter_styled_chars(line) {
                if radius > 0 && outline[3] != 0 {
                    for dy in -radius..=radius {
                        for dx in -radius..=radius {
                            if dx == 0 && dy == 0 {
                                continue;
                            }
                            if dx * dx + dy * dy > radius * radius + radius {
                                continue;
                            }
                            self.draw_styled_glyph_aa(
                                frame, ch, pen, cursor_y, height_px, outline, dx, dy,
                            );
                        }
                    }
                }
                if fill[3] != 0 {
                    self.draw_styled_glyph_aa(frame, ch, pen, cursor_y, height_px, fill, 0, 0);
                }
                let glyph = self.get_glyph(ch, height_px);
                pen += py_round(f64::from(glyph.advance));
            }
            cursor_y += height_px;
        }
        self.styled_ink_bounds(
            &normalized,
            base_x,
            base_y,
            height_px,
            0,
            0,
            radius,
        )
    }

    /// Crisp antialiased outlined text with optional synthetic bold spread
    /// (weight >= 600). Outline halo uses a single max-coverage dilation layer
    /// so repeated copies do not accumulate into a heavy box-like halo.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_styled_antialiased_outlined_weighted(
        &mut self,
        frame: &mut FrameBuffer,
        text: &str,
        base_x: i32,
        base_y: i32,
        height_px: i32,
        weight: i32,
        fill: [u8; 4],
        outline: [u8; 4],
        outline_px: i32,
    ) -> (i32, i32, i32, i32) {
        let normalized = Self::normalize_text(text);
        if normalized.is_empty() {
            return (base_x, base_y, base_x, base_y);
        }
        let height_px = height_px.max(1);
        let radius = outline_px.max(0).min(16);
        let bold = weight >= 600;
        let metrics = self.metrics_at_size(height_px);
        struct Placement {
            glyph: CachedGlyph,
            gx: i32,
            gy: i32,
        }
        let mut placements: Vec<Placement> = Vec::new();
        let mut cursor_y = base_y;
        for line in normalized.split('\n') {
            let mut pen = base_x;
            let baseline = cursor_y + metrics.ascent;
            for ch in Self::iter_styled_chars(line) {
                let glyph = self.get_glyph(ch, height_px);
                let advance = py_round(f64::from(glyph.advance));
                if glyph.width > 0 && glyph.rows > 0 && !glyph.coverage.is_empty() {
                    let gx = pen + glyph.left;
                    let gy = baseline - glyph.top;
                    placements.push(Placement { glyph, gx, gy });
                }
                pen += advance;
            }
            cursor_y += height_px;
        }
        if placements.is_empty() {
            return (base_x, base_y, base_x, base_y);
        }
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for placement in &placements {
            let bold_extra = if bold { 1 } else { 0 };
            min_x = min_x.min(placement.gx - radius);
            min_y = min_y.min(placement.gy - radius);
            max_x = max_x.max(
                placement.gx + placement.glyph.width as i32 + bold_extra + radius,
            );
            max_y = max_y.max(
                placement.gy + placement.glyph.rows as i32 + radius,
            );
        }
        let layer_w = (max_x - min_x).max(1) as usize;
        let layer_h = (max_y - min_y).max(1) as usize;
        let mut fill_mask = vec![0u8; layer_w * layer_h];
        let mut outline_mask = vec![0u8; layer_w * layer_h];
        let mut offsets: Vec<(i32, i32)> = Vec::new();
        if radius > 0 && outline[3] != 0 {
            for dy in -radius..=radius {
                for dx in -radius..=radius {
                    if dx == 0 && dy == 0 {
                        continue;
                    }
                    if dx * dx + dy * dy <= radius * radius + radius {
                        offsets.push((dx, dy));
                    }
                }
            }
        }
        for placement in &placements {
            let glyph = &placement.glyph;
            let gw = glyph.width as i32;
            let gh = glyph.rows as i32;
            let bold_w = gw + if bold { 1 } else { 0 };
            let coverage = |col: i32, row: i32| -> u8 {
                if row < 0 || row >= gh || col < 0 {
                    return 0;
                }
                let mut cov = if col < gw {
                    glyph.coverage[(row as usize) * glyph.width + (col as usize)]
                } else {
                    0
                };
                if bold && col >= 1 && col - 1 < gw {
                    let left = glyph.coverage
                        [(row as usize) * glyph.width + ((col - 1) as usize)];
                    if left > cov {
                        cov = left;
                    }
                }
                cov
            };
            for row in 0..gh {
                for col in 0..bold_w {
                    let cov = coverage(col, row);
                    if cov == 0 {
                        continue;
                    }
                    let lx = placement.gx + col - min_x;
                    let ly = placement.gy + row - min_y;
                    if lx < 0 || ly < 0 {
                        continue;
                    }
                    let lx = lx as usize;
                    let ly = ly as usize;
                    if lx < layer_w && ly < layer_h {
                        let index = ly * layer_w + lx;
                        if cov > fill_mask[index] {
                            fill_mask[index] = cov;
                        }
                    }
                }
            }
            if !offsets.is_empty() {
                let x0 = placement.gx - radius;
                let y0 = placement.gy - radius;
                let x1 = placement.gx + bold_w - 1 + radius;
                let y1 = placement.gy + gh - 1 + radius;
                for y in y0..=y1 {
                    for x in x0..=x1 {
                        let mut best = 0u8;
                        for (ox, oy) in &offsets {
                            let cov = coverage(x + ox - placement.gx, y + oy - placement.gy);
                            if cov > best {
                                best = cov;
                                if best == 255 {
                                    break;
                                }
                            }
                        }
                        if best == 0 {
                            continue;
                        }
                        let lx = x - min_x;
                        let ly = y - min_y;
                        if lx < 0 || ly < 0 || lx >= layer_w as i32 || ly >= layer_h as i32 {
                            continue;
                        }
                        let index = ly as usize * layer_w + lx as usize;
                        if best > outline_mask[index] {
                            outline_mask[index] = best;
                        }
                    }
                }
            }
        }
        for y in 0..layer_h {
            for x in 0..layer_w {
                let index = y * layer_w + x;
                let fc = fill_mask[index];
                let oc = outline_mask[index];
                if fc == 0 && oc == 0 {
                    continue;
                }
                let fa = ((u32::from(fill[3]) * u32::from(fc) + 127) / 255) as u8;
                let oa = ((u32::from(outline[3]) * u32::from(oc) + 127) / 255) as u8;
                let px = min_x + x as i32;
                let py = min_y + y as i32;
                if fc > 0 {
                    if oa > 0 && fa < 255 {
                        let pixel = compose_layers(
                            [fill[0], fill[1], fill[2]],
                            fa,
                            [outline[0], outline[1], outline[2]],
                            oa,
                        );
                        frame.blend_pixel_at(px, py, pixel[0], pixel[1], pixel[2], pixel[3]);
                    } else if fa > 0 {
                        frame.blend_pixel_at(px, py, fill[0], fill[1], fill[2], fa);
                    }
                } else if oa > 0 {
                    frame.blend_pixel_at(
                        px, py, outline[0], outline[1], outline[2], oa,
                    );
                }
            }
        }
        (min_x, min_y, max_x, max_y)
    }

    fn metrics_at_size(&mut self, size: i32) -> FontMetrics {
        let fake_scale = size as f32 / self.pixel_size.max(1) as f32;
        self.metrics(fake_scale)
    }

    /// Draw styled text using the text layout, effect and composition rules.
    /// The weight defaults to 700 (message/name/choice/history styles).
    #[allow(clippy::too_many_arguments)]
    pub fn draw_styled(
        &mut self,
        frame: &mut FrameBuffer,
        text: &str,
        base_x: i32,
        base_y: i32,
        height_px: i32,
        line_gap_px: i32,
        letter_spacing_px: i32,
        color: [u8; 4],
        effect: &TextEffectDraw,
    ) -> (i32, i32, i32, i32) {
        self.draw_styled_weighted(
            frame,
            text,
            base_x,
            base_y,
            height_px,
            700,
            line_gap_px,
            letter_spacing_px,
            color,
            effect,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_styled_weighted(
        &mut self,
        frame: &mut FrameBuffer,
        text: &str,
        base_x: i32,
        base_y: i32,
        height_px: i32,
        weight: i32,
        line_gap_px: i32,
        letter_spacing_px: i32,
        color: [u8; 4],
        effect: &TextEffectDraw,
    ) -> (i32, i32, i32, i32) {
        let items = parse_display_string(text);
        let style = TextLayoutStyle::horizontal(height_px, weight, letter_spacing_px, line_gap_px);
        let mut spec = EffectSpec::plain([color[0], color[1], color[2]]).with_mode(effect.mode);
        if let Some((rgb, ox, oy)) = effect.shadow {
            spec = spec.with_shadow(rgb, ox, oy);
        } else if let Some((rgb, radius)) = effect.outline {
            spec = spec.with_outline(rgb, radius);
        }
        let rect = crate::text::draw_display_items(self, frame, &items, base_x, base_y, &style, &spec);
        match rect {
            Some(rect) => (rect.left, rect.top, rect.right, rect.bottom),
            None => (base_x, base_y, base_x, base_y),
        }
    }

    /// Draw single-line/multi-line styled text with a full 2D outline ring of
    /// `outline_px` around each glyph and a single fill pass. Uses binary
    /// coverage mode 1 (no antialiasing) by default; no wrapping is performed.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_styled_outlined(
        &mut self,
        frame: &mut FrameBuffer,
        text: &str,
        base_x: i32,
        base_y: i32,
        height_px: i32,
        fill: [u8; 4],
        outline: [u8; 4],
        outline_px: i32,
        mode: u8,
    ) -> (i32, i32, i32, i32) {
        let normalized = Self::normalize_text(text);
        if normalized.is_empty() {
            return (base_x, base_y, base_x, base_y);
        }
        let height_px = height_px.max(1);
        let radius = outline_px.max(0).min(16);
        let fill_rgb = [fill[0], fill[1], fill[2]];
        let outline_rgb = [outline[0], outline[1], outline[2]];
        let mut cursor_y = base_y;
        let mut min_x: Option<i32> = None;
        let mut max_x = base_x;
        for line in normalized.split('\n') {
            let mut pen = base_x;
            for ch in Self::iter_styled_chars(line) {
                if radius > 0 && outline[3] != 0 {
                    for dy in -radius..=radius {
                        for dx in -radius..=radius {
                            if dx == 0 && dy == 0 {
                                continue;
                            }
                            if dx * dx + dy * dy > radius * radius + radius {
                                continue;
                            }
                            self.draw_styled_glyph_mask(
                                frame,
                                ch,
                                pen,
                                cursor_y,
                                height_px,
                                mode,
                                outline_rgb,
                                dx,
                                dy,
                            );
                        }
                    }
                }
                if fill[3] != 0 {
                    self.draw_styled_glyph_mask(
                        frame,
                        ch,
                        pen,
                        cursor_y,
                        height_px,
                        mode,
                        fill_rgb,
                        0,
                        0,
                    );
                }
                let glyph = self.get_glyph(ch, height_px);
                let advance = py_round(f64::from(glyph.advance));
                max_x = max_x.max(pen + advance);
                if min_x.is_none() {
                    min_x = Some(pen);
                }
                pen += advance;
            }
            cursor_y += height_px;
        }
        (min_x.unwrap_or(base_x), base_y, max_x, cursor_y)
    }
}

impl TextRenderer {
    /// Capital height of the primary font per pixel of raster size.
    pub(crate) fn cap_height_ratio(&self) -> f32 {
        let height = self.font.metrics('H', 100.0).bounds.height / 100.0;
        if self.font.lookup_glyph_index('H') != 0 && height > 0.0 {
            height
        } else {
            0.72
        }
    }

    /// Antialiased glyph at an exact raster size from the font chain. A missing
    /// glyph draws the primary font's box and is reported once.
    pub(crate) fn raster_glyph(&mut self, ch: char, px: f32) -> (fontdue::Metrics, Vec<u8>) {
        match self.select_font_for_char(ch) {
            Some((false, index)) => self.spec_state.fallback_fonts[index].rasterize(ch, px),
            found => {
                if found.is_none() && !ch.is_whitespace() {
                    self.note_missing_glyph(ch);
                }
                self.font.rasterize(ch, px)
            }
        }
    }

    fn select_font_for_char(&self, ch: char) -> Option<(bool, usize)> {
        if self.font.lookup_glyph_index(ch) != 0 {
            return Some((true, 0));
        }
        self.spec_state
            .fallback_fonts
            .iter()
            .enumerate()
            .find(|(_, font)| font.lookup_glyph_index(ch) != 0)
            .map(|(index, _)| (false, index))
    }

    fn host_font_baseline(font: &Font, style_height: i32) -> i32 {
        let px = style_height.max(1) as f32;
        font.horizontal_line_metrics(px)
            .map(|line| line.ascent.ceil().max(0.0) as i32)
            .unwrap_or_else(|| ((px as f64) * 0.8).round().max(0.0) as i32)
    }

    fn host_measurement(font: &Font, ch: char, style_height: i32) -> HostGlyphMeasurement {
        let metrics = font.metrics(ch, style_height.max(1) as f32);
        HostGlyphMeasurement {
            advance_width: metrics.advance_width,
            xmin: metrics.xmin,
            ymin: metrics.ymin,
            width: metrics.width.min(i32::MAX as usize) as i32,
            height: metrics.height.min(i32::MAX as usize) as i32,
        }
    }

    fn host_cell_for_char(
        &self,
        ch: char,
        style_height: i32,
        weight: i32,
    ) -> Option<HostGlyphCell> {
        let (primary, index) = self.select_font_for_char(ch)?;
        let font = if primary {
            &self.font
        } else {
            &self.spec_state.fallback_fonts[index]
        };
        let measurement = Self::host_measurement(font, ch, style_height);
        let baseline = Self::host_font_baseline(font, style_height);
        let mut cell = derive_host_glyph_cell(
            style_height,
            weight,
            baseline,
            measurement,
        );
        // A cell is measured at the style height, but modes 2/3 rasterize the
        // glyph at 2x/4x size. Rounding/hinting differences can put the
        // enlarged glyph a pixel below the scaled normal-size cell; include
        // those enlarged bounds so descender rows are never cropped.
        for factor in [2, 3, 4] {
            let enlarged = Self::host_measurement(font, ch, style_height * factor);
            cell = fit_host_glyph_cell_for_enlarged(cell, weight, factor, enlarged);
        }
        Some(cell)
    }
}

impl TextGlyphProvider for TextRenderer {
    fn cell_metrics(
        &mut self,
        ch: char,
        height: i32,
        weight: i32,
        class: GlyphWidthClass,
    ) -> CellMetrics {
        let height = height.max(1);
        let Some(cell) = self.host_cell_for_char(ch, height, weight) else {
            return fallback_cell_metrics(height, weight, class);
        };
        CellMetrics {
            cx: cell.cell_width,
            cy: cell.cell_height,
        }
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
        let key = (
            ch as u32,
            raster_height,
            weight,
            cell_width,
            cell_height,
            factor,
            missing,
        );
        if let Some(cached) = self.spec_state.spec_bitmap_cache.get(&key) {
            return cached.clone();
        }
        let bitmap = if missing {
            hollow_box(cell_width, cell_height)
        } else {
            let Some((primary, index)) = self.select_font_for_char(ch) else {
                return hollow_box(cell_width, cell_height);
            };
            let font = if primary {
                &self.font
            } else {
                &self.spec_state.fallback_fonts[index]
            };
            let style_height = (raster_height / factor).max(1);
            let baseline = Self::host_font_baseline(font, style_height) * factor;
            let (metrics, coverage) = font.rasterize(ch, raster_height.max(1) as f32);
            let spread = if weight >= 600 { factor } else { 0 };
            let glyph_w = metrics.width.min(i32::MAX as usize) as i32;
            let glyph_h = metrics.height.min(i32::MAX as usize) as i32;
            let mut x0 = metrics.xmin.max(0);
            let mut y0 = baseline - (metrics.ymin + glyph_h);
            let max_x = cell_width.max(0);
            let max_y = cell_height.max(0);
            if glyph_w > 0 && glyph_h > 0 {
                let right = x0.saturating_add(glyph_w).saturating_add(spread);
                if right > max_x {
                    let overflow = right - max_x;
                    x0 = if x0 >= overflow { x0 - overflow } else { 0 };
                }
                // First keep the top inside the cell if the raster starts
                // above line top. Then, if the bottom still overflows a
                // caller-supplied undersized cell, shift upward (possibly
                // allowing negative rows to be skipped) so the lowest
                // descender rows remain inside the cell rather than being
                // cropped at the bottom.
                if y0 < 0 {
                    y0 = 0;
                }
                let bottom = y0.saturating_add(glyph_h);
                if bottom > max_y {
                    y0 = y0.saturating_sub(bottom - max_y);
                }
            }
            let mut bitmap = GlyphBitmap::new(max_x, max_y);
            if glyph_w > 0 && glyph_h > 0 && !coverage.is_empty() {
                for row in 0..metrics.height {
                    for col in 0..metrics.width {
                        if coverage[row * metrics.width + col] >= 128 {
                            let px = x0 + col as i32;
                            let py = y0 + row as i32;
                            bitmap.set(px, py, true);
                        }
                    }
                }
                if spread > 0 {
                    let base = bitmap.clone();
                    for y in 0..bitmap.height {
                        for x in 0..bitmap.width {
                            if base.get(x, y) {
                                bitmap.set(x + spread, y, true);
                            }
                        }
                    }
                }
            }
            bitmap
        };
        if self.spec_state.spec_bitmap_cache.len() > 4096 {
            self.spec_state.spec_bitmap_cache.clear();
        }
        self.spec_state.spec_bitmap_cache.insert(key, bitmap.clone());
        bitmap
    }

    fn has_glyph(&mut self, ch: char) -> bool {
        if self.font.lookup_glyph_index(ch) != 0 {
            return true;
        }
        self.spec_state
            .fallback_fonts
            .iter()
            .any(|font| font.lookup_glyph_index(ch) != 0)
    }

    fn note_missing_glyph(&mut self, ch: char) {
        if self.spec_state.missing_seen.insert(ch) {
            self.spec_state.missing_reports.push(ch);
        }
    }
}

// -- font discovery ---------------------------------------------------------

fn configured_font(explicit: Option<&str>) -> (Option<String>, Option<&'static str>) {
    if let Some(path) = explicit.filter(|s| !s.is_empty()) {
        return (Some(path.to_string()), Some("--font"));
    }
    if let Ok(env_value) = std::env::var(FONT_ENV) {
        if !env_value.is_empty() {
            return (Some(env_value), Some(FONT_ENV));
        }
    }
    (None, None)
}

fn walk_fonts(root: &Path, directory: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if path.is_dir() {
            if !name.starts_with('.') {
                dirs.push(path);
            }
        } else if path.is_file() {
            let lower = name.to_lowercase();
            if FONT_EXTENSIONS.iter().any(|ext| lower.ends_with(ext)) {
                files.push(path);
            }
        }
    }
    dirs.sort();
    files.sort();
    out.extend(files);
    if depth >= 2 {
        return;
    }
    for dir in dirs {
        walk_fonts(root, &dir, depth + 1, out);
    }
}

pub fn find_font(
    game_dir: Option<&Path>,
    explicit: Option<&str>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<String> {
    let (configured, source) = configured_font(explicit);
    if let Some(configured) = configured {
        let path = Path::new(&configured);
        if path.is_file() {
            return Some(path.to_string_lossy().into_owned());
        }
        diagnostics.push(warn(
            "font.configured_missing",
            format!(
                "configured font {configured:?} from {} does not exist; falling back to automatic font discovery",
                source.unwrap_or("configuration")
            ),
            None,
        ));
    }
    if let Some(root) = game_dir.filter(|p| p.is_dir()) {
        let mut found = Vec::new();
        walk_fonts(root, root, 0, &mut found);
        if !found.is_empty() {
            found.sort_by(|a, b| {
                let depth_a = a
                    .strip_prefix(root)
                    .map(|p| p.components().count())
                    .unwrap_or(0);
                let depth_b = b
                    .strip_prefix(root)
                    .map(|p| p.components().count())
                    .unwrap_or(0);
                depth_a.cmp(&depth_b).then_with(|| a.cmp(b))
            });
            if let Some(first) = found.first() {
                let chosen = first.to_string_lossy().into_owned();
                diagnostics.push(info(
                    "font.game_patch_artifact",
                    format!(
                        "using local font file {chosen:?} found beside game data; such files are external patch/string replacement artifacts, not engine-referenced formats (runtime convenience only)"
                    ),
                    None,
                ));
                return Some(chosen);
            }
        }
    }
    if let Ok(output) = Command::new("fc-match")
        .args(["-f", "%{file}\n", "sans-serif:lang=ja"])
        .output()
    {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                let candidate = line.trim();
                if !candidate.is_empty() && Path::new(candidate).is_file() {
                    return Some(candidate.to_string());
                }
            }
        }
    }
    if let Ok(output) = Command::new("fc-match")
        .args(["-f", "%{file}\n", "sans-serif"])
        .output()
    {
        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout);
            for line in text.lines() {
                let candidate = line.trim();
                if !candidate.is_empty() && Path::new(candidate).is_file() {
                    return Some(candidate.to_string());
                }
            }
        }
    }
    for candidate in COMMON_FONT_PATHS {
        if Path::new(candidate).is_file() {
            return Some(candidate.to_string());
        }
    }
    diagnostics.push(warn(
        "font.not_found",
        "no TrueType/fontconfig font found; keeping the 5x7 fallback font",
        None,
    ));
    None
}

pub fn create_text_renderer(
    game_dir: Option<&Path>,
    font_path: Option<&str>,
    pixel_size: i32,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<TextRenderer> {
    if pixel_size <= 0 {
        diagnostics.push(warn(
            "font.invalid_size",
            format!("invalid TrueType pixel size {pixel_size}; keeping the 5x7 fallback font"),
            None,
        ));
        return None;
    }
    let found = find_font(game_dir, font_path, diagnostics)?;
    match TextRenderer::load(&found, pixel_size, None) {
        Ok(mut renderer) => {
            if let Some(root) = game_dir.filter(|p| p.is_dir()) {
                let mut extra_paths = Vec::new();
                walk_fonts(root, root, 0, &mut extra_paths);
                extra_paths.sort();
                for path in extra_paths {
                    renderer.add_fallback_font_file(&path);
                }
            }
            diagnostics.push(info(
                "font.loaded",
                format!(
                    "TrueType font loaded: {} ({}, {}px base)",
                    found, renderer.family_name, pixel_size
                ),
                None,
            ));
            Some(renderer)
        }
        Err(exc) => {
            diagnostics.push(warn(
                "font.load_failed",
                format!("could not load font {found:?}: {exc}; keeping the 5x7 fallback font"),
                None,
            ));
            None
        }
    }
}
