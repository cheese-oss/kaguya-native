//! Backlog / message-log screen.
//!
//! Implements the full-screen log composition (base, four row
//! frames, four clipped text surfaces, per-row voice buttons, scrollbar arrows
//! and cursor) plus deterministic `vrm.arc` discovery, optional UI-pack
//! selectors, pack layout overrides and clean-room fallbacks. No title-specific
//! stems, names, dialogue or artwork are embedded here.

use crate::screen_assets::{IMAGE_HEADER_BYTES, read_stored};
use std::collections::BTreeMap;

use serde_json::Value;

use crate::alp::{decode_image, Image};
use crate::binary::Diagnostic;
use crate::fonts::TextRenderer;
use crate::screen_assets::{ImageHeader, find_vrm_archive, parse_image_header};
use crate::screen_util::{info_diag, opt_string, warn_diag};
use crate::text::{
    EffectSpec, FallbackGlyphProvider, TextLayoutStyle, draw_display_items, parse_display_string,
};
use crate::game::Game;
use crate::render::{draw_text, FrameBuffer, MenuHitRegion};
use crate::ui::{scaled_rect, Rect, LOG_GEOMETRY};
use crate::ui_pack::AssetSelector;

// ---------------------------------------------------------------------------
// Geometry and optional pack layout

pub const BACKLOG_ROW_ANCHORS: [(i32, i32); 4] = [
    (285, 62),
    (285, 223),
    (285, 384),
    (285, 545),
];
pub const BACKLOG_ROW_FRAME_OFFSET: (i32, i32) = (-60, -20);
pub const BACKLOG_ROW_FRAME_SIZE: (i32, i32) = (831, 151);
pub const BACKLOG_ROW_TEXT_SIZE: (i32, i32) = (716, 112);
pub const BACKLOG_VOICE_OFFSET: (i32, i32) = (-39, -6);
pub const BACKLOG_VOICE_SIZE: (i32, i32) = (40, 32);
pub const BACKLOG_SCROLL_TRACK: Rect = Rect::new(1133, 99, 20, 520);
pub const BACKLOG_SCROLL_CURSOR_SIZE: (i32, i32) = (20, 65);

pub const BACKLOG_FONT_HEIGHT: i32 = 22;
pub const BACKLOG_NAME_LINE_GAP: i32 = 0;
pub const BACKLOG_BODY_LINE_GAP: i32 = 6;
pub const BACKLOG_NAME_ORIGIN: (i32, i32) = (0, 0);
pub const BACKLOG_BODY_ORIGIN_NAMED: (i32, i32) = (12, 34);
pub const BACKLOG_BODY_ORIGIN_NARRATIVE: (i32, i32) = (12, 17);
pub const BACKLOG_SHADOW_OFFSET: (i32, i32) = (1, 2);

/// Held repeat of the scrollbar buttons: 30 frames before the first repeat,
/// then one every 2 frames. The legacy fallback keeps the 30/15 timing of
/// `system.rs`.
pub const BACKLOG_VISUAL_REPEAT_INITIAL_DELAY_FRAMES: i32 = 30;
pub const BACKLOG_VISUAL_REPEAT_INTERVAL_FRAMES: i32 = 2;

pub const BACKLOG_HIT_SCROLL_UP: i32 = -2;
pub const BACKLOG_HIT_SCROLL_DOWN: i32 = -3;
pub const BACKLOG_HIT_VOICE_BASE: i32 = -100;

pub const BACKLOG_STATE_KEYS: [&str; 4] = ["off", "on", "target", "click"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacklogLayout {
    pub base: Rect,
    pub row_surfaces: [[i32; 2]; 4],
    pub row_frame_offset: [i32; 2],
    pub row_frame_size: [i32; 2],
    pub row_text_size: [i32; 2],
    pub voice_offset: [i32; 2],
    pub voice_size: [i32; 2],
    pub scroll_up: Rect,
    pub scroll_down: Rect,
    pub scroll_track: Rect,
    pub scroll_cursor_size: [i32; 2],
}

impl Default for BacklogLayout {
    fn default() -> Self {
        Self {
            base: LOG_GEOMETRY.base,
            row_surfaces: [
                [BACKLOG_ROW_ANCHORS[0].0, BACKLOG_ROW_ANCHORS[0].1],
                [BACKLOG_ROW_ANCHORS[1].0, BACKLOG_ROW_ANCHORS[1].1],
                [BACKLOG_ROW_ANCHORS[2].0, BACKLOG_ROW_ANCHORS[2].1],
                [BACKLOG_ROW_ANCHORS[3].0, BACKLOG_ROW_ANCHORS[3].1],
            ],
            row_frame_offset: [BACKLOG_ROW_FRAME_OFFSET.0, BACKLOG_ROW_FRAME_OFFSET.1],
            row_frame_size: [BACKLOG_ROW_FRAME_SIZE.0, BACKLOG_ROW_FRAME_SIZE.1],
            row_text_size: [BACKLOG_ROW_TEXT_SIZE.0, BACKLOG_ROW_TEXT_SIZE.1],
            voice_offset: [BACKLOG_VOICE_OFFSET.0, BACKLOG_VOICE_OFFSET.1],
            voice_size: [BACKLOG_VOICE_SIZE.0, BACKLOG_VOICE_SIZE.1],
            scroll_up: LOG_GEOMETRY.scroll_up,
            scroll_down: LOG_GEOMETRY.scroll_down,
            scroll_track: BACKLOG_SCROLL_TRACK,
            scroll_cursor_size: [
                BACKLOG_SCROLL_CURSOR_SIZE.0,
                BACKLOG_SCROLL_CURSOR_SIZE.1,
            ],
        }
    }
}

impl BacklogLayout {
    pub fn frame_rects(&self) -> [Rect; 4] {
        std::array::from_fn(|index| {
            let (x, y) = (self.row_surfaces[index][0], self.row_surfaces[index][1]);
            Rect::new(
                x + self.row_frame_offset[0],
                y + self.row_frame_offset[1],
                self.row_frame_size[0],
                self.row_frame_size[1],
            )
        })
    }

    pub fn text_rects(&self) -> [Rect; 4] {
        std::array::from_fn(|index| {
            Rect::new(
                self.row_surfaces[index][0],
                self.row_surfaces[index][1],
                self.row_text_size[0],
                self.row_text_size[1],
            )
        })
    }

    pub fn voice_rects(&self) -> [Rect; 4] {
        std::array::from_fn(|index| {
            let (x, y) = (self.row_surfaces[index][0], self.row_surfaces[index][1]);
            Rect::new(
                x + self.voice_offset[0],
                y + self.voice_offset[1],
                self.voice_size[0],
                self.voice_size[1],
            )
        })
    }

    pub fn scaled(&self, width: i32, height: i32) -> ScaledBacklogLayout {
        let width = width.max(1);
        let height = height.max(1);
        let frames = self.frame_rects();
        let texts = self.text_rects();
        let voices = self.voice_rects();
        let cursor_w = ((self.scroll_cursor_size[0] as i64 * width as i64) / 1280)
            .max(1) as i32;
        let cursor_h = ((self.scroll_cursor_size[1] as i64 * height as i64) / 720)
            .max(1) as i32;
        ScaledBacklogLayout {
            base: scaled_rect(self.base, width, height),
            row_frames: std::array::from_fn(|i| scaled_rect(frames[i], width, height)),
            row_text_surfaces: std::array::from_fn(|i| scaled_rect(texts[i], width, height)),
            voice_buttons: std::array::from_fn(|i| scaled_rect(voices[i], width, height)),
            scroll_up: scaled_rect(self.scroll_up, width, height),
            scroll_down: scaled_rect(self.scroll_down, width, height),
            scroll_track: scaled_rect(self.scroll_track, width, height),
            scroll_cursor_size: (cursor_w, cursor_h),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScaledBacklogLayout {
    pub base: Rect,
    pub row_frames: [Rect; 4],
    pub row_text_surfaces: [Rect; 4],
    pub voice_buttons: [Rect; 4],
    pub scroll_up: Rect,
    pub scroll_down: Rect,
    pub scroll_track: Rect,
    pub scroll_cursor_size: (i32, i32),
}

impl ScaledBacklogLayout {
    pub fn cursor_y(&self, scroll: usize, max_scroll: usize) -> i32 {
        if max_scroll == 0 {
            return self.scroll_track.y;
        }
        let travel = (self.scroll_track.height - self.scroll_cursor_size.1).max(0);
        let ratio = (scroll.min(max_scroll) as f64) / (max_scroll as f64);
        let offset = (ratio * travel as f64).round() as i32;
        self.scroll_track
            .y
            .saturating_add(offset.clamp(0, travel))
    }

    pub fn cursor_rect(&self, scroll: usize, max_scroll: usize) -> Rect {
        Rect::new(
            self.scroll_track.x,
            self.cursor_y(scroll, max_scroll),
            self.scroll_cursor_size.0,
            self.scroll_cursor_size.1,
        )
    }

    /// Optional clean-room pointer mapping from pointer y on the track/cursor
    /// to the nearest scroll offset, clamped to `0..=max_scroll`.
    pub fn scroll_from_pointer_y(&self, y: i32, max_scroll: usize) -> usize {
        if max_scroll == 0 {
            return 0;
        }
        let travel = (self.scroll_track.height - self.scroll_cursor_size.1).max(1);
        let cursor_top = y - self.scroll_cursor_size.1 / 2;
        let ratio = ((cursor_top - self.scroll_track.y) as f64 / travel as f64).clamp(0.0, 1.0);
        ((ratio * max_scroll as f64).round() as usize).min(max_scroll)
    }
}

pub fn backlog_max_scroll(total: usize) -> usize {
    total.saturating_sub(4)
}

pub fn backlog_clamp_scroll(scroll: i32, total: usize) -> usize {
    scroll.clamp(0, backlog_max_scroll(total) as i32) as usize
}

// ---------------------------------------------------------------------------
// Optional UI-pack schema (`backlog` section, schema_version 1)

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BacklogAssetsPack {
    pub base: Option<String>,
    pub row_frame: Option<String>,
    pub voice: AssetSelector,
    pub scroll_up: AssetSelector,
    pub scroll_down: AssetSelector,
    pub scroll_cursor: Option<String>,
    /// Accepted for schema compatibility; backlog never draws an extra dim.
    pub dim: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BacklogPack {
    pub assets: BacklogAssetsPack,
    pub layout: BacklogLayout,
}

pub fn parse_backlog_pack(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> BacklogPack {
    let mut pack = BacklogPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return pack;
    };
    for key in obj.keys() {
        if key != "assets" && key != "layout" {
            warnings.push(format!("{path}.{key}: unknown key ignored"));
        }
    }
    if let Some(assets) = obj.get("assets") {
        parse_backlog_assets(assets, &format!("{path}.assets"), warnings, &mut pack.assets);
    }
    if let Some(layout) = obj.get("layout") {
        parse_backlog_layout(layout, &format!("{path}.layout"), warnings, &mut pack.layout);
    }
    pack
}

fn parse_backlog_assets(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
    out: &mut BacklogAssetsPack,
) {
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return;
    };
    for key in obj.keys() {
        if !matches!(
            key.as_str(),
            "base" | "row_frame" | "voice" | "scroll_up" | "scroll_down" | "scroll_cursor" | "dim"
        ) {
            warnings.push(format!("{path}.{key}: unknown key ignored"));
        }
    }
    out.base = opt_string(obj, "base", path, warnings);
    out.row_frame = opt_string(obj, "row_frame", path, warnings);
    out.scroll_cursor = opt_string(obj, "scroll_cursor", path, warnings);
    out.dim = opt_string(obj, "dim", path, warnings);
    for (key, slot) in [
        ("voice", &mut out.voice),
        ("scroll_up", &mut out.scroll_up),
        ("scroll_down", &mut out.scroll_down),
    ] {
        if let Some(selector) = value.get(key) {
            *slot = parse_backlog_selector(selector, &format!("{path}.{key}"), warnings);
        }
    }
}

fn parse_backlog_selector(value: &Value, path: &str, warnings: &mut Vec<String>) -> AssetSelector {
    let mut out = AssetSelector::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    for key in obj.keys() {
        if key != "stem" && key != "states" {
            warnings.push(format!("{path}.{key}: unknown key ignored"));
        }
    }
    out.stem = opt_string(obj, "stem", path, warnings);
    if let Some(states) = obj.get("states") {
        match states.as_object() {
            Some(map) => {
                for (state, item) in map {
                    if !BACKLOG_STATE_KEYS.contains(&state.as_str()) {
                        warnings.push(format!("{path}.states.{state}: unknown state ignored"));
                        continue;
                    }
                    match item.as_str() {
                        Some(text) if !text.is_empty() => {
                            out.states.insert(state.clone(), text.to_string());
                        }
                        Some(_) => {}
                        None => warnings
                            .push(format!("{path}.states.{state}: must be a string; ignored")),
                    }
                }
            }
            None => warnings.push(format!("{path}.states: must be a JSON object; ignored")),
        }
    }
    out
}

fn parse_layout_rect(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<Rect> {
    if value.is_null() {
        return None;
    }
    let Some(items) = value.as_array().filter(|items| items.len() == 4) else {
        warnings.push(format!("{path}: expected [x, y, width, height]; using default"));
        return None;
    };
    let mut nums = [0i32; 4];
    for (index, item) in items.iter().enumerate() {
        let Some(v) = item.as_i64().and_then(|v| i32::try_from(v).ok()) else {
            warnings.push(format!("{path}: expected integer values; using default"));
            return None;
        };
        nums[index] = v;
    }
    if nums[2] <= 0 || nums[3] <= 0 {
        warnings.push(format!("{path}: width/height must be positive; using default"));
        return None;
    }
    Some(Rect::new(nums[0], nums[1], nums[2], nums[3]))
}

fn parse_layout_pair(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
    positive: bool,
) -> Option<[i32; 2]> {
    if value.is_null() {
        return None;
    }
    let Some(items) = value.as_array().filter(|items| items.len() == 2) else {
        warnings.push(format!("{path}: expected [a, b]; using default"));
        return None;
    };
    let a = items[0].as_i64().and_then(|v| i32::try_from(v).ok());
    let b = items[1].as_i64().and_then(|v| i32::try_from(v).ok());
    let (Some(a), Some(b)) = (a, b) else {
        warnings.push(format!("{path}: expected integer pair; using default"));
        return None;
    };
    if positive && (a <= 0 || b <= 0) {
        warnings.push(format!("{path}: dimensions must be positive; using default"));
        return None;
    }
    Some([a, b])
}

fn parse_backlog_layout(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
    out: &mut BacklogLayout,
) {
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return;
    };
    let allowed = [
        "base",
        "row_surfaces",
        "row_frame_offset",
        "row_frame_size",
        "row_text_size",
        "voice_offset",
        "voice_size",
        "scroll_up",
        "scroll_down",
        "scroll_track",
        "scroll_cursor_size",
    ];
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            warnings.push(format!("{path}.{key}: unknown key ignored"));
        }
    }
    if let Some(v) = obj.get("base") {
        if let Some(rect) = parse_layout_rect(v, &format!("{path}.base"), warnings) {
            out.base = rect;
        }
    }
    if let Some(v) = obj.get("row_surfaces") {
        let parsed = v.as_array().and_then(|items| {
            if items.len() != 4 {
                return None;
            }
            let mut out_rows = [[0i32; 2]; 4];
            for (index, item) in items.iter().enumerate() {
                let pair = item.as_array()?;
                if pair.len() != 2 {
                    return None;
                }
                out_rows[index] = [
                    pair[0].as_i64().and_then(|x| i32::try_from(x).ok())?,
                    pair[1].as_i64().and_then(|y| i32::try_from(y).ok())?,
                ];
            }
            Some(out_rows)
        });
        match parsed {
            Some(rows) => out.row_surfaces = rows,
            None => warnings.push(format!(
                "{path}.row_surfaces: expected four [x,y] pairs; using default"
            )),
        }
    }
    for (key, positive, target) in [
        ("row_frame_offset", false, &mut out.row_frame_offset),
        ("row_frame_size", true, &mut out.row_frame_size),
        ("row_text_size", true, &mut out.row_text_size),
        ("voice_offset", false, &mut out.voice_offset),
        ("voice_size", true, &mut out.voice_size),
        ("scroll_cursor_size", true, &mut out.scroll_cursor_size),
    ] {
        if let Some(v) = obj.get(key) {
            if let Some(pair) = parse_layout_pair(v, &format!("{path}.{key}"), warnings, positive) {
                *target = pair;
            }
        }
    }
    for (key, target) in [
        ("scroll_up", &mut out.scroll_up),
        ("scroll_down", &mut out.scroll_down),
        ("scroll_track", &mut out.scroll_track),
    ] {
        if let Some(v) = obj.get(key) {
            if let Some(rect) = parse_layout_rect(v, &format!("{path}.{key}"), warnings) {
                *target = rect;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Asset discovery and resolution

#[derive(Debug, Clone)]
pub struct BacklogAssets {
    pub base: Option<Image>,
    pub row_frame: Option<Image>,
    pub voice: BTreeMap<String, Image>,
    pub scroll_up: BTreeMap<String, Image>,
    pub scroll_down: BTreeMap<String, Image>,
    pub scroll_cursor: Option<Image>,
    pub names: BTreeMap<String, String>,
    pub diagnostics: Vec<Diagnostic>,
    pub any_resolved: bool,
    pub pack_section_present: bool,
}

impl Default for BacklogAssets {
    fn default() -> Self {
        Self {
            base: None,
            row_frame: None,
            voice: BTreeMap::new(),
            scroll_up: BTreeMap::new(),
            scroll_down: BTreeMap::new(),
            scroll_cursor: None,
            names: BTreeMap::new(),
            diagnostics: Vec::new(),
            any_resolved: false,
            pack_section_present: false,
        }
    }
}

impl BacklogAssets {
    pub fn name(&self, key: &str) -> Option<&str> {
        self.names.get(key).map(String::as_str)
    }

    pub fn state_image<'a>(&'a self, role: &str, state: &str) -> Option<&'a Image> {
        match role {
            "voice" => self.voice.get(state),
            "scroll_up" => self.scroll_up.get(state),
            "scroll_down" => self.scroll_down.get(state),
            _ => None,
        }
    }

    fn mark_resolved(&mut self) {
        self.any_resolved = self.base.is_some()
            || self.row_frame.is_some()
            || self.scroll_cursor.is_some()
            || !self.voice.is_empty()
            || !self.scroll_up.is_empty()
            || !self.scroll_down.is_empty();
    }
}

/// The backlog does not accept AP-0 or AP-3 images.
fn parse_backlog_image_header(data: &[u8]) -> Option<ImageHeader> {
    parse_image_header(data).filter(|header| !matches!(header.format.as_str(), "AP-0" | "AP-3"))
}

#[derive(Debug, Clone)]
struct IndexedEntry {
    archive_index: usize,
    entry_index: usize,
    name: String,
    header: ImageHeader,
}

impl IndexedEntry {
    fn rect(&self) -> Rect {
        Rect::new(
            self.header.origin_x,
            self.header.origin_y,
            self.header.width as i32,
            self.header.height as i32,
        )
    }
}

fn extract_entry_bytes(
    game: &Game,
    archive_index: usize,
    entry_index: usize,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<Vec<u8>> {
    let source = game.archive_sources.get(archive_index)?;
    let entry = source.archive.entries.get(entry_index)?;
    if !entry.compressed() && !entry.encrypted() {
        return read_stored(entry, usize::MAX, diagnostics).map(|data| data.into_owned());
    }
    let mut local = Vec::new();
    match source.archive.extract_entry(
        entry_index,
        game.params.picture_key(),
        &mut local,
        128 * 1024 * 1024,
    ) {
        Ok(bytes) => Some(bytes),
        Err(exc) => {
            diagnostics.extend(local);
            diagnostics.push(warn_diag(
                "backlog.archive_extract_failed",
                format!(
                    "could not extract backlog archive entry {:?} for {context}: {exc}",
                    entry.name
                ),
            ));
            None
        }
    }
}

fn index_vrm_entries(game: &Game, diagnostics: &mut Vec<Diagnostic>) -> Vec<IndexedEntry> {
    let Some(archive_index) = find_vrm_archive(game) else {
        return Vec::new();
    };
    let source = &game.archive_sources[archive_index];
    let mut out = Vec::new();
    for entry in &source.archive.entries {
        let Some(head) = read_stored(entry, IMAGE_HEADER_BYTES, diagnostics) else {
            continue;
        };
        let mut header = parse_backlog_image_header(&head);
        if header.is_none() && (entry.compressed() || entry.encrypted()) {
            let mut local = Vec::new();
            if let Ok(bytes) = source.archive.extract_entry(
                entry.index,
                game.params.picture_key(),
                &mut local,
                64 * 1024 * 1024,
            ) {
                header = parse_backlog_image_header(&bytes);
            }
        }
        let Some(header) = header else {
            let looks_image = head.starts_with(b"AP") || head.starts_with(b"BM");
            if looks_image {
                diagnostics.push(warn_diag(
                    "backlog.image_header_malformed",
                    format!(
                        "archive entry {:?} has an image magic but a malformed/truncated header; ignored for backlog discovery",
                        entry.name
                    ),
                ));
            }
            continue;
        };
        out.push(IndexedEntry {
            archive_index,
            entry_index: entry.index,
            name: entry.name.clone(),
            header,
        });
    }
    out
}

fn decode_indexed(
    game: &Game,
    entry: &IndexedEntry,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<Image> {
    let bytes = extract_entry_bytes(
        game,
        entry.archive_index,
        entry.entry_index,
        diagnostics,
        context,
    )?;
    match decode_image(&bytes) {
        Ok(image) => Some(image),
        Err(exc) => {
            diagnostics.push(warn_diag(
                "backlog.image_decode_failed",
                format!(
                    "could not decode backlog candidate {:?} for {context}: {exc}",
                    entry.name
                ),
            ));
            None
        }
    }
}

fn alpha_histogram(image: &Image) -> [usize; 256] {
    let mut histogram = [0usize; 256];
    for px in image.rgba.chunks_exact(4) {
        histogram[px[3] as usize] += 1;
    }
    histogram
}

fn dominant_alpha(histogram: &[usize; 256]) -> (usize, usize) {
    let mut best_index = 0usize;
    let mut best_count = 0usize;
    for (alpha, count) in histogram.iter().enumerate() {
        if *count > best_count {
            best_index = alpha;
            best_count = *count;
        }
    }
    (best_index, best_count)
}

fn total_pixels(image: &Image) -> usize {
    image.width * image.height
}

fn mean_rgb_nonzero_alpha(image: &Image) -> (f64, f64, f64) {
    let mut sums = [0u64; 3];
    let mut count = 0u64;
    for px in image.rgba.chunks_exact(4) {
        if px[3] > 0 {
            sums[0] += u64::from(px[0]);
            sums[1] += u64::from(px[1]);
            sums[2] += u64::from(px[2]);
            count += 1;
        }
    }
    if count == 0 {
        return (0.0, 0.0, 0.0);
    }
    (
        sums[0] as f64 / count as f64,
        sums[1] as f64 / count as f64,
        sums[2] as f64 / count as f64,
    )
}

fn mean_luminance(image: &Image) -> f64 {
    let (r, g, b) = mean_rgb_nonzero_alpha(image);
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn alpha_mask(image: &Image) -> Vec<u8> {
    image.rgba.chunks_exact(4).map(|px| px[3]).collect()
}

fn content_hash(image: &Image) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in &image.rgba {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn base_signature(image: &Image) -> bool {
    if image.format != "AP-2" || !image.positioned || image.width != 1280 || image.height != 720 {
        return false;
    }
    if image.offset_x != 0 || image.offset_y != 0 {
        return false;
    }
    let histogram = alpha_histogram(image);
    let total = total_pixels(image);
    let (dom_alpha, dom_count) = dominant_alpha(&histogram);
    if !(150..=175).contains(&dom_alpha) {
        return false;
    }
    if dom_count * 100 < total * 95 {
        return false;
    }
    let opaque = histogram[255];
    let opaque_ratio = opaque as f64 / total as f64;
    if !(0.010..=0.018).contains(&opaque_ratio) {
        return false;
    }
    let (r, g, b) = mean_rgb_nonzero_alpha(image);
    if !(b > r + 15.0 && b >= g + 5.0) {
        return false;
    }
    // Baked bright cyan vertical track near x=1133..1152, y=99..618.
    let mut track_pixels = 0usize;
    let mut cyan_opaque = 0usize;
    let x0 = 1133usize.min(image.width);
    let x1 = 1153usize.min(image.width);
    let y0 = 99usize.min(image.height);
    let y1 = 619usize.min(image.height);
    for y in y0..y1 {
        for x in x0..x1 {
            let offset = (y * image.width + x) * 4;
            let px = &image.rgba[offset..offset + 4];
            track_pixels += 1;
            if px[3] > 200
                && px[1] >= 100
                && px[2] >= 100
                && i32::from(px[2]) > i32::from(px[0])
            {
                cyan_opaque += 1;
            }
        }
    }
    track_pixels > 0 && cyan_opaque * 100 >= track_pixels * 80
}

fn row_frame_signature(image: &Image) -> bool {
    if image.format != "AP-2" || !image.positioned || image.width != 831 || image.height != 151 {
        return false;
    }
    if image.offset_x != 0 || image.offset_y != 0 {
        return false;
    }
    let histogram = alpha_histogram(image);
    let (dom_alpha, _) = dominant_alpha(&histogram);
    if dom_alpha != 0 {
        return false;
    }
    let mut bright_border = 0usize;
    for px in image.rgba.chunks_exact(4) {
        if px[3] > 200
            && (i32::from(px[0]) - 178).abs() <= 45
            && (i32::from(px[1]) - 229).abs() <= 35
            && (i32::from(px[2]) - 255).abs() <= 35
        {
            bright_border += 1;
        }
    }
    bright_border >= 20
}

fn blue_white_family(image: &Image) -> bool {
    let (r, g, b) = mean_rgb_nonzero_alpha(image);
    b > r + 15.0 && b >= g + 5.0
}

fn cyan_family(image: &Image) -> bool {
    let (r, g, b) = mean_rgb_nonzero_alpha(image);
    g > r + 10.0 && b > r + 10.0
}

fn voice_signature(image: &Image) -> bool {
    image.format == "AP"
        && !image.positioned
        && image.width == 40
        && image.height == 32
        && blue_white_family(image)
}

fn scroll_button_signature(image: &Image, rect: Rect) -> bool {
    image.format == "AP-2"
        && image.positioned
        && image.width == rect.width as usize
        && image.height == rect.height as usize
        && image.offset_x == rect.x
        && image.offset_y == rect.y
        && cyan_family(image)
}

fn cursor_signature(image: &Image) -> bool {
    if image.format != "AP"
        || image.positioned
        || image.width != 20
        || image.height != 65
    {
        return false;
    }
    let histogram = alpha_histogram(image);
    let total = total_pixels(image);
    if histogram[255] * 2 < total || histogram[0] == 0 {
        return false;
    }
    let (r, g, b) = mean_rgb_nonzero_alpha(image);
    g > r + 15.0 && b > r + 15.0
}

fn choose_unique_candidate<T>(
    mut candidates: Vec<T>,
    diagnostics: &mut Vec<Diagnostic>,
    code: &str,
    role: &str,
    identity: impl Fn(&T) -> (u64, String),
) -> Option<T> {
    if candidates.is_empty() {
        return None;
    }
    candidates.sort_by_key(|item| {
        let (hash, name) = identity(item);
        (hash, name)
    });
    if candidates.len() > 1 {
        diagnostics.push(warn_diag(
            "backlog.role_ambiguous",
            format!(
                "multiple archive entries satisfy the {role} signature ({} matches, code {code}); selected deterministic content-hash match",
                candidates.len()
            ),
        ));
    }
    Some(candidates.remove(0))
}

fn discover_base(
    game: &Game,
    entries: &[IndexedEntry],
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<(String, Image)> {
    let mut candidates = Vec::new();
    for entry in entries {
        if entry.header.format != "AP-2"
            || !entry.header.positioned
            || entry.rect() != Rect::new(0, 0, 1280, 720)
        {
            continue;
        }
        let mut local = Vec::new();
        let image = decode_indexed(game, entry, &mut local, "backlog.base");
        diagnostics.extend(local);
        if let Some(image) = image {
            if base_signature(&image) {
                candidates.push((entry.name.clone(), image));
            }
        }
    }
    choose_unique_candidate(candidates, diagnostics, "backlog.base_ambiguous", "base", |(name, image)| {
        (content_hash(image), name.clone())
    })
    .map(|(name, image)| (name, image))
}

fn discover_row_frame(
    game: &Game,
    entries: &[IndexedEntry],
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<(String, Image)> {
    let mut candidates = Vec::new();
    for entry in entries {
        if entry.header.format != "AP-2"
            || !entry.header.positioned
            || entry.rect() != Rect::new(0, 0, 831, 151)
        {
            continue;
        }
        let mut local = Vec::new();
        let image = decode_indexed(game, entry, &mut local, "backlog.row_frame");
        diagnostics.extend(local);
        if let Some(image) = image {
            if row_frame_signature(&image) {
                candidates.push((entry.name.clone(), image));
            }
        }
    }
    choose_unique_candidate(
        candidates,
        diagnostics,
        "backlog.row_frame_ambiguous",
        "row_frame",
        |(name, image)| (content_hash(image), name.clone()),
    )
}

fn discover_state_family(
    game: &Game,
    entries: &[IndexedEntry],
    diagnostics: &mut Vec<Diagnostic>,
    role: &str,
    predicate: impl Fn(&Image) -> bool,
) -> BTreeMap<String, (String, Image)> {
    let mut groups: BTreeMap<Vec<u8>, Vec<(String, Image)>> = BTreeMap::new();
    for entry in entries {
        let format_ok = match role {
            "voice" => entry.header.format == "AP" && !entry.header.positioned,
            _ => entry.header.format == "AP-2" && entry.header.positioned,
        };
        if !format_ok {
            continue;
        }
        let expected = match role {
            "voice" => Rect::new(0, 0, 40, 32),
            _ => {
                let rect = entry.rect();
                if rect.width == 45 && rect.height == 38 {
                    rect
                } else {
                    continue;
                }
            }
        };
        if role == "voice" && (entry.header.width != 40 || entry.header.height != 32) {
            continue;
        }
        if role != "voice" && entry.rect() != expected {
            continue;
        }
        let mut local = Vec::new();
        let image = decode_indexed(game, entry, &mut local, &format!("backlog.{role}"));
        diagnostics.extend(local);
        let Some(image) = image else {
            continue;
        };
        if !predicate(&image) {
            continue;
        }
        let mask = alpha_mask(&image);
        groups.entry(mask).or_default().push((entry.name.clone(), image));
    }
    let mut matching_groups: Vec<(Vec<u8>, Vec<(String, Image)>)> = groups
        .into_iter()
        .filter(|(_, group)| group.len() == 4)
        .collect();
    if matching_groups.is_empty() {
        // Report ambiguity/unresolved at role level; caller reports missing.
        return BTreeMap::new();
    }
    matching_groups.sort_by_key(|(mask, _)| mask.clone());
    if matching_groups.len() > 1 {
        diagnostics.push(warn_diag(
            "backlog.state_family_ambiguous",
            format!(
                "multiple {role} state families share four archive entries with matching masks; selected deterministic mask-signature group"
            ),
        ));
    }
    let mut group = matching_groups.remove(0).1;
    group.sort_by(|a, b| {
        mean_luminance(&a.1)
            .total_cmp(&mean_luminance(&b.1))
            .then_with(|| content_hash(&a.1).cmp(&content_hash(&b.1)))
            .then_with(|| a.0.cmp(&b.0))
    });
    let mut out = BTreeMap::new();
    for (state, (name, image)) in BACKLOG_STATE_KEYS.iter().zip(group.into_iter()) {
        out.insert((*state).to_string(), (name, image));
    }
    out
}

fn discover_scroll_family(
    game: &Game,
    entries: &[IndexedEntry],
    diagnostics: &mut Vec<Diagnostic>,
    role: &str,
    rect: Rect,
) -> BTreeMap<String, (String, Image)> {
    let mut groups: BTreeMap<Vec<u8>, Vec<(String, Image)>> = BTreeMap::new();
    for entry in entries {
        if entry.header.format != "AP-2"
            || !entry.header.positioned
            || entry.rect() != rect
        {
            continue;
        }
        let mut local = Vec::new();
        let image = decode_indexed(game, entry, &mut local, &format!("backlog.{role}"));
        diagnostics.extend(local);
        let Some(image) = image else {
            continue;
        };
        if !scroll_button_signature(&image, rect) {
            continue;
        }
        let mask = alpha_mask(&image);
        groups.entry(mask).or_default().push((entry.name.clone(), image));
    }
    let mut matching_groups: Vec<(Vec<u8>, Vec<(String, Image)>)> = groups
        .into_iter()
        .filter(|(_, group)| group.len() == 4)
        .collect();
    if matching_groups.is_empty() {
        return BTreeMap::new();
    }
    matching_groups.sort_by_key(|(mask, _)| mask.clone());
    if matching_groups.len() > 1 {
        diagnostics.push(warn_diag(
            "backlog.state_family_ambiguous",
            format!(
                "multiple {role} state families share four archive entries with matching masks; selected deterministic mask-signature group"
            ),
        ));
    }
    let mut group = matching_groups.remove(0).1;
    group.sort_by(|a, b| {
        mean_luminance(&a.1)
            .total_cmp(&mean_luminance(&b.1))
            .then_with(|| content_hash(&a.1).cmp(&content_hash(&b.1)))
            .then_with(|| a.0.cmp(&b.0))
    });
    let mut out = BTreeMap::new();
    for (state, (name, image)) in BACKLOG_STATE_KEYS.iter().zip(group.into_iter()) {
        out.insert((*state).to_string(), (name, image));
    }
    out
}

fn discover_cursor(
    game: &Game,
    entries: &[IndexedEntry],
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<(String, Image)> {
    let mut candidates = Vec::new();
    for entry in entries {
        if entry.header.format != "AP"
            || entry.header.positioned
            || entry.header.width != 20
            || entry.header.height != 65
        {
            continue;
        }
        let mut local = Vec::new();
        let image = decode_indexed(game, entry, &mut local, "backlog.scroll_cursor");
        diagnostics.extend(local);
        if let Some(image) = image {
            if cursor_signature(&image) {
                candidates.push((entry.name.clone(), image));
            }
        }
    }
    choose_unique_candidate(
        candidates,
        diagnostics,
        "backlog.scroll_cursor_ambiguous",
        "scroll_cursor",
        |(name, image)| (content_hash(image), name.clone()),
    )
}

/// Deterministic clean-room discovery in `vrm.arc`, independent of archive
/// order or localized stems.
pub fn discover_backlog_assets(game: &Game) -> BacklogAssets {
    let mut assets = BacklogAssets::default();
    let mut diagnostics = Vec::new();
    if find_vrm_archive(game).is_none() {
        diagnostics.push(info_diag(
            "backlog.vrm_archive_missing",
            "no vrm.arc archive is installed; backlog deterministic asset discovery unavailable (clean-room fallback)",
        ));
        assets.diagnostics = diagnostics;
        return assets;
    }
    let entries = index_vrm_entries(game, &mut diagnostics);
    if let Some((name, image)) = discover_base(game, &entries, &mut diagnostics) {
        assets.names.insert("base".into(), name);
        assets.base = Some(image);
    } else {
        diagnostics.push(warn_diag(
            "backlog.base_unresolved",
            "no AP-2 1280x720 base matched the backlog base signature (dominant alpha 150..175, track, blue-dominant palette); using clean-room fallback",
        ));
    }
    if let Some((name, image)) = discover_row_frame(game, &entries, &mut diagnostics) {
        assets.names.insert("row_frame".into(), name);
        assets.row_frame = Some(image);
    } else {
        diagnostics.push(warn_diag(
            "backlog.row_frame_unresolved",
            "no AP-2 831x151 row frame matched the backlog frame signature; using clean-room fallback",
        ));
    }
    let voice = discover_state_family(game, &entries, &mut diagnostics, "voice", voice_signature);
    if voice.is_empty() {
        diagnostics.push(warn_diag(
            "backlog.voice_unresolved",
            "no four legacy AP 40x32 voice state images with shared mask and blue/white palette were found; using clean-room fallback",
        ));
    } else {
        for (state, (name, image)) in voice {
            assets.names.insert(format!("voice.{state}"), name);
            assets.voice.insert(state, image);
        }
    }
    let up = discover_scroll_family(
        game,
        &entries,
        &mut diagnostics,
        "scroll_up",
        Rect::new(1120, 38, 45, 38),
    );
    if up.is_empty() {
        diagnostics.push(warn_diag(
            "backlog.scroll_up_unresolved",
            "no four AP-2 45x38 @(1120,38) cyan scroll-up states with shared mask were found; using clean-room fallback",
        ));
    } else {
        for (state, (name, image)) in up {
            assets.names.insert(format!("scroll_up.{state}"), name);
            assets.scroll_up.insert(state, image);
        }
    }
    let down = discover_scroll_family(
        game,
        &entries,
        &mut diagnostics,
        "scroll_down",
        Rect::new(1120, 642, 45, 38),
    );
    if down.is_empty() {
        diagnostics.push(warn_diag(
            "backlog.scroll_down_unresolved",
            "no four AP-2 45x38 @(1120,642) cyan scroll-down states with shared mask were found; using clean-room fallback",
        ));
    } else {
        for (state, (name, image)) in down {
            assets.names.insert(format!("scroll_down.{state}"), name);
            assets.scroll_down.insert(state, image);
        }
    }
    if let Some((name, image)) = discover_cursor(game, &entries, &mut diagnostics) {
        assets.names.insert("scroll_cursor".into(), name);
        assets.scroll_cursor = Some(image);
    } else {
        diagnostics.push(warn_diag(
            "backlog.scroll_cursor_unresolved",
            "no legacy AP 20x65 turquoise/white cursor pill was found; using clean-room fallback",
        ));
    }
    assets.diagnostics = diagnostics;
    assets.mark_resolved();
    assets
}

fn expected_role_format(context: &str) -> Option<&'static str> {
    if context.starts_with("backlog.voice") || context.starts_with("backlog.scroll_cursor") {
        Some("AP")
    } else if context.starts_with("backlog.base")
        || context.starts_with("backlog.row_frame")
        || context.starts_with("backlog.scroll_up")
        || context.starts_with("backlog.scroll_down")
    {
        Some("AP-2")
    } else {
        None
    }
}

fn selector_format_accepted(context: &str, image: &Image) -> bool {
    match expected_role_format(context) {
        Some(expected) => image.format == expected,
        None => image.format == "AP" || image.format == "AP-2",
    }
}

fn resolve_selector_image(
    game: &Game,
    selector: &str,
    context: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<(String, Image)> {
    let selector = selector.trim();
    if selector.is_empty() {
        return None;
    }
    let vrm = find_vrm_archive(game);
    let mut exact: Vec<(usize, usize, String)> = Vec::new();
    for (archive_index, source) in game.archive_sources.iter().enumerate() {
        for entry in &source.archive.entries {
            let stem = entry
                .name
                .rfind('.')
                .map(|dot| &entry.name[..dot])
                .unwrap_or(&entry.name);
            if entry.name == selector || stem == selector {
                exact.push((archive_index, entry.index, entry.name.clone()));
            }
        }
    }
    exact.sort_by(|a, b| {
        (
            if Some(a.0) == vrm { 0 } else { 1 },
            a.2.clone(),
            a.0,
            a.1,
        )
            .cmp(&(
                if Some(b.0) == vrm { 0 } else { 1 },
                b.2.clone(),
                b.0,
                b.1,
            ))
    });
    exact.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    let mut candidates = Vec::new();
    if let Some((ai, ei, name)) = exact.first().cloned() {
        candidates.push((ai, ei, name));
    } else {
        let mut local = Vec::new();
        let resolved = game.resolve_name(selector, Some(&mut local));
        if resolved.kind == "loose" {
            if let Some(path) = resolved.path.as_ref() {
                match std::fs::read(path) {
                    Ok(bytes) => match decode_image(&bytes) {
                        Ok(image) if selector_format_accepted(context, &image) => {
                            return Some((resolved.name.clone(), image))
                        }
                        Ok(image) => diagnostics.push(warn_diag(
                            "backlog.selector_not_image",
                            format!(
                                "backlog selector {selector:?} for {context} resolved to unsupported format {:?}; expected {:?}; falling back",
                                image.format,
                                expected_role_format(context)
                            ),
                        )),
                        Err(exc) => diagnostics.push(warn_diag(
                            "backlog.selector_not_image",
                            format!(
                                "backlog selector {selector:?} for {context} resolved to a non-image loose file: {exc}"
                            ),
                        )),
                    },
                    Err(exc) => diagnostics.push(warn_diag(
                        "backlog.selector_unresolved",
                        format!(
                            "backlog selector {selector:?} for {context} loose file could not be read: {exc}"
                        ),
                    )),
                }
            }
        } else if let (Some(ai), Some(ei)) = (resolved.archive_index, resolved.entry_index) {
            let name = resolved
                .resolved_name
                .clone()
                .unwrap_or_else(|| resolved.name.clone());
            candidates.push((ai, ei, name));
        }
    }
    for (ai, ei, name) in candidates {
        let Some(bytes) = extract_entry_bytes(game, ai, ei, diagnostics, context) else {
            continue;
        };
        match decode_image(&bytes) {
            Ok(image) if selector_format_accepted(context, &image) => return Some((name, image)),
            Ok(image) => diagnostics.push(warn_diag(
                "backlog.selector_not_image",
                format!(
                    "backlog selector {selector:?} for {context} resolved to {name:?} with unsupported format {:?}; expected {:?}; falling back",
                    image.format,
                    expected_role_format(context)
                ),
            )),
            Err(exc) => diagnostics.push(warn_diag(
                "backlog.selector_not_image",
                format!(
                    "backlog selector {selector:?} for {context} resolved to {name:?}, which is not a supported image: {exc}"
                ),
            )),
        }
    }
    diagnostics.push(warn_diag(
        "backlog.selector_unresolved",
        format!(
            "backlog pack selector {selector:?} for {context} did not resolve to an image asset; falling back to discovery/clean-room"
        ),
    ));
    None
}

fn resolve_stem_state(
    game: &Game,
    stem: &str,
    state: &str,
    context: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<(String, Image)> {
    for separator in ["_", ""] {
        let candidate = format!("{stem}{separator}{state}");
        let before = diagnostics.len();
        let resolved = resolve_selector_image(game, &candidate, context, diagnostics);
        if resolved.is_some() {
            return resolved;
        }
        diagnostics.truncate(before);
    }
    diagnostics.push(warn_diag(
        "backlog.selector_unresolved",
        format!(
            "backlog pack stem {stem:?} + state token {state:?} for {context} did not resolve to an image asset; falling back to discovery/clean-room"
        ),
    ));
    None
}

fn resolve_selector_states(
    game: &Game,
    selector: &AssetSelector,
    role: &str,
    discovered: &BTreeMap<String, Image>,
    diagnostics: &mut Vec<Diagnostic>,
) -> (BTreeMap<String, Image>, Vec<(String, String)>) {
    let mut out = BTreeMap::new();
    let mut names = Vec::new();
    for state in BACKLOG_STATE_KEYS {
        let context = format!("backlog.{role}.{state}");
        let resolved = if let Some(explicit) = selector.states.get(state) {
            resolve_selector_image(game, explicit, &context, diagnostics)
        } else if let Some(stem) = selector.stem.as_deref().filter(|s| !s.is_empty()) {
            resolve_stem_state(game, stem, state, &context, diagnostics)
        } else {
            None
        };
        if let Some((name, image)) = resolved {
            out.insert(state.to_string(), image);
            names.push((format!("{role}.{state}"), name));
        } else if let Some(image) = discovered.get(state) {
            out.insert(state.to_string(), image.clone());
        }
    }
    (out, names)
}

/// Resolve backlog assets with priority: explicit pack selector > pack
/// stem/state token synthesis > deterministic discovery > clean-room fallback.
pub fn resolve_backlog_assets(game: &Game, pack: Option<&BacklogPack>) -> BacklogAssets {
    let mut assets = discover_backlog_assets(game);
    let Some(pack) = pack else {
        return assets;
    };
    assets.pack_section_present = true;
    let mut override_diags = Vec::new();
    let assets_pack = &pack.assets;
    if let Some(selector) = assets_pack.base.as_deref() {
        match resolve_selector_image(game, selector, "backlog.base", &mut override_diags) {
            Some((name, image)) => {
                assets.names.insert("base".into(), name);
                assets.base = Some(image);
            }
            None => {
                if let Some(existing) = assets.names.get("base").cloned() {
                    assets.names.insert("base".into(), existing);
                }
            }
        }
    }
    if let Some(selector) = assets_pack.row_frame.as_deref() {
        match resolve_selector_image(game, selector, "backlog.row_frame", &mut override_diags) {
            Some((name, image)) => {
                assets.names.insert("row_frame".into(), name);
                assets.row_frame = Some(image);
            }
            None => {}
        }
    }
    if let Some(selector) = assets_pack.scroll_cursor.as_deref() {
        match resolve_selector_image(game, selector, "backlog.scroll_cursor", &mut override_diags) {
            Some((name, image)) => {
                assets.names.insert("scroll_cursor".into(), name);
                assets.scroll_cursor = Some(image);
            }
            None => {}
        }
    }
    let discovered_voice = assets.voice.clone();
    let (voice, voice_names) = resolve_selector_states(
        game,
        &assets_pack.voice,
        "voice",
        &discovered_voice,
        &mut override_diags,
    );
    if !voice.is_empty() {
        assets.voice = voice;
    }
    for (key, name) in voice_names {
        assets.names.insert(key, name);
    }
    let discovered_up = assets.scroll_up.clone();
    let (up, up_names) = resolve_selector_states(
        game,
        &assets_pack.scroll_up,
        "scroll_up",
        &discovered_up,
        &mut override_diags,
    );
    if !up.is_empty() {
        assets.scroll_up = up;
    }
    for (key, name) in up_names {
        assets.names.insert(key, name);
    }
    let discovered_down = assets.scroll_down.clone();
    let (down, down_names) = resolve_selector_states(
        game,
        &assets_pack.scroll_down,
        "scroll_down",
        &discovered_down,
        &mut override_diags,
    );
    if !down.is_empty() {
        assets.scroll_down = down;
    }
    for (key, name) in down_names {
        assets.names.insert(key, name);
    }
    if assets_pack.dim.is_some() {
        override_diags.push(info_diag(
            "backlog.dim_ignored",
            "backlog assets.dim is accepted for schema compatibility but is never drawn (the base carries its own alpha 166, no separate dim layer)",
        ));
    }
    assets.diagnostics.extend(override_diags);
    assets.mark_resolved();
    assets
}

// ---------------------------------------------------------------------------
// Text formatting, layout and surface rendering

pub fn trim_backlog_name_spaces(name: &str) -> String {
    name.trim_matches(|ch| ch == ' ' || ch == '\u{3000}')
        .to_string()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacklogFormattedEntry {
    pub named: bool,
    pub name_line: Option<String>,
    pub name_origin: (i32, i32),
    pub name_line_gap: i32,
    pub body_text: String,
    pub body_lines: Vec<String>,
    pub body_origin: (i32, i32),
    pub body_line_gap: i32,
}

pub fn format_backlog_entry(speaker: Option<&str>, text: &str) -> BacklogFormattedEntry {
    let trimmed = speaker
        .map(trim_backlog_name_spaces)
        .filter(|name| !name.is_empty());
    let named = trimmed.is_some();
    let name_line = trimmed.map(|name| format!("【{name}】"));
    let body_text = text.replace('\r', "");
    let body_lines = body_text.split('\n').map(str::to_string).collect::<Vec<_>>();
    BacklogFormattedEntry {
        named,
        name_line,
        name_origin: BACKLOG_NAME_ORIGIN,
        name_line_gap: BACKLOG_NAME_LINE_GAP,
        body_text,
        body_lines,
        body_origin: if named {
            BACKLOG_BODY_ORIGIN_NAMED
        } else {
            BACKLOG_BODY_ORIGIN_NARRATIVE
        },
        body_line_gap: BACKLOG_BODY_LINE_GAP,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BacklogRenderEntry {
    pub speaker: Option<String>,
    pub text: String,
    pub has_voice: bool,
}

impl BacklogRenderEntry {
    pub fn new(speaker: Option<String>, text: String, has_voice: bool) -> Self {
        Self {
            speaker,
            text,
            has_voice,
        }
    }

    pub fn display_label(&self) -> String {
        match self.speaker.as_deref().filter(|s| !s.is_empty()) {
            Some(speaker) => format!("{speaker}: {}", self.text),
            None => self.text.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BacklogVisualTextStyle {
    pub shadow_enabled: bool,
    pub effect_mode: u8,
}

impl Default for BacklogVisualTextStyle {
    fn default() -> Self {
        Self {
            shadow_enabled: true,
            effect_mode: 1,
        }
    }
}

/// Render a single row entry into a transparent surface of the
/// `716x112` (or pack-overridden) text size. Lines are not wrapped; what
/// reaches past the surface is clipped.
pub fn render_backlog_text_surface(
    entry: &BacklogRenderEntry,
    renderer: Option<&mut TextRenderer>,
    style: &BacklogVisualTextStyle,
    width: i32,
    height: i32,
) -> FrameBuffer {
    render_text_surface(entry, renderer, style, width, height)
}

fn draw_surface_text(
    surface: &mut FrameBuffer,
    renderer: &mut Option<&mut TextRenderer>,
    text: &str,
    x: i32,
    y: i32,
    height: i32,
    weight: i32,
    line_gap: i32,
    effect: &EffectSpec,
) {
    let items = parse_display_string(text);
    let style = TextLayoutStyle::horizontal(height, weight, 0, line_gap);
    if let Some(renderer) = renderer.as_deref_mut() {
        draw_display_items(renderer, surface, &items, x, y, &style, effect);
    } else {
        let mut provider = FallbackGlyphProvider::new();
        draw_display_items(&mut provider, surface, &items, x, y, &style, effect);
    }
}

fn render_text_surface(
    entry: &BacklogRenderEntry,
    mut renderer: Option<&mut TextRenderer>,
    style: &BacklogVisualTextStyle,
    width: i32,
    height: i32,
) -> FrameBuffer {
    let width = width.max(1);
    let height = height.max(1);
    let mut surface = FrameBuffer::new(width, height).expect("valid backlog text surface");
    let formatted = format_backlog_entry(entry.speaker.as_deref(), &entry.text);
    let mut effect = EffectSpec::plain([255, 255, 255]).with_mode(style.effect_mode.clamp(1, 3));
    if style.shadow_enabled {
        effect = effect.with_shadow(
            [0, 0, 0],
            BACKLOG_SHADOW_OFFSET.0,
            BACKLOG_SHADOW_OFFSET.1,
        );
    }
    if let Some(name_line) = formatted.name_line.as_deref() {
        draw_surface_text(
            &mut surface,
            &mut renderer,
            name_line,
            formatted.name_origin.0,
            formatted.name_origin.1,
            BACKLOG_FONT_HEIGHT,
            700,
            formatted.name_line_gap,
            &effect,
        );
    }
    if !formatted.body_text.is_empty() {
        draw_surface_text(
            &mut surface,
            &mut renderer,
            &formatted.body_text,
            formatted.body_origin.0,
            formatted.body_origin.1,
            BACKLOG_FONT_HEIGHT,
            700,
            formatted.body_line_gap,
            &effect,
        );
    }
    surface
}

fn composite_surface(
    frame: &mut FrameBuffer,
    surface: &FrameBuffer,
    rect: Rect,
) {
    let image = Image {
        format: "RGBA".into(),
        width: surface.width as usize,
        height: surface.height as usize,
        rgba: surface.rgba.clone(),
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(32),
        diagnostics: Vec::new(),
    };
    if rect.width == surface.width && rect.height == surface.height {
        frame.draw_image(&image, rect.x, rect.y);
    } else {
        frame.draw_image_scaled(&image, rect.x, rect.y, rect.width, rect.height);
    }
}

// ---------------------------------------------------------------------------
// Clean-room fallback drawing helpers

fn fill_round_rect(
    frame: &mut FrameBuffer,
    rect: Rect,
    radius: i32,
    color: [u8; 4],
) {
    let r = radius.max(0).min(rect.width / 2).min(rect.height / 2);
    for y in 0..rect.height {
        for x in 0..rect.width {
            let dx = if x < r {
                r - x
            } else if x >= rect.width - r {
                x - (rect.width - r - 1)
            } else {
                0
            };
            let dy = if y < r {
                r - y
            } else if y >= rect.height - r {
                y - (rect.height - r - 1)
            } else {
                0
            };
            if r > 0 && dx * dx + dy * dy > r * r {
                continue;
            }
            frame.blend_pixel_at(
                rect.x + x,
                rect.y + y,
                color[0],
                color[1],
                color[2],
                color[3],
            );
        }
    }
}

fn outline_round_rect(
    frame: &mut FrameBuffer,
    rect: Rect,
    radius: i32,
    thickness: i32,
    color: [u8; 4],
) {
    let t = thickness.max(1);
    let inner = Rect::new(
        rect.x + t,
        rect.y + t,
        (rect.width - t * 2).max(0),
        (rect.height - t * 2).max(0),
    );
    let r = radius.max(0).min(rect.width / 2).min(rect.height / 2);
    for y in 0..rect.height {
        for x in 0..rect.width {
            if inner.width > 0
                && inner.height > 0
                && x >= inner.x - rect.x
                && x < inner.right() - rect.x
                && y >= inner.y - rect.y
                && y < inner.bottom() - rect.y
            {
                continue;
            }
            let dx = if x < r {
                r - x
            } else if x >= rect.width - r {
                x - (rect.width - r - 1)
            } else {
                0
            };
            let dy = if y < r {
                r - y
            } else if y >= rect.height - r {
                y - (rect.height - r - 1)
            } else {
                0
            };
            if r > 0 && dx * dx + dy * dy > r * r {
                continue;
            }
            frame.blend_pixel_at(
                rect.x + x,
                rect.y + y,
                color[0],
                color[1],
                color[2],
                color[3],
            );
        }
    }
}

fn draw_fallback_base(frame: &mut FrameBuffer, layout: &ScaledBacklogLayout) {
    let base = layout.base;
    frame.fill_rect(base.x, base.y, base.width, base.height, [33, 72, 114, 166]);
    // Clean-room top-left title label (generic engine label).
    draw_text(frame, "Backlog", base.x + 18, base.y + 14, [0, 0, 0, 255], 3, 0);
    draw_text(frame, "Backlog", base.x + 17, base.y + 12, [255, 255, 255, 255], 3, 0);
    // Clean-room scrollbar track at the track rect.
    let track = layout.scroll_track;
    fill_round_rect(frame, track, (track.width / 2).max(1), [65, 110, 115, 235]);
    let inner = Rect::new(
        track.x + 2,
        track.y + 2,
        (track.width - 4).max(1),
        (track.height - 4).max(1),
    );
    fill_round_rect(frame, inner, (inner.width / 2).max(1), [165, 205, 211, 255]);
}

fn draw_fallback_frame(frame: &mut FrameBuffer, rect: Rect) {
    fill_round_rect(frame, rect, 10, [80, 200, 220, 22]);
    outline_round_rect(frame, rect, 10, 2, [178, 229, 255, 210]);
}

fn draw_fallback_voice(frame: &mut FrameBuffer, rect: Rect, state: &str) {
    let (fill, icon) = match state {
        "off" => ([69, 98, 126, 245], [89, 113, 131, 255]),
        "target" => ([235, 238, 248, 245], [150, 164, 230, 255]),
        "click" => ([208, 227, 254, 255], [255, 255, 255, 255]),
        _ => ([132, 157, 224, 255], [255, 255, 255, 255]),
    };
    fill_round_rect(frame, rect, 6, fill);
    outline_round_rect(frame, rect, 6, 1, [255, 255, 255, 230]);
    // Simple speaker glyph built from clean-room rectangles/triangles.
    let cx = rect.x + rect.width / 2;
    let cy = rect.y + rect.height / 2;
    frame.fill_rect(cx - 8, cy - 4, 5, 8, icon);
    for i in 0..4 {
        frame.fill_rect(cx - 3 + i, cy - 4 - i, 1, 8 + i * 2, icon);
    }
    frame.fill_rect(cx + 2, cy - 2, 2, 4, icon);
    frame.fill_rect(cx + 5, cy - 4, 1, 8, icon);
}

fn draw_fallback_scroll_button(frame: &mut FrameBuffer, rect: Rect, down: bool, state: &str) {
    let fill = match state {
        "off" => [44, 91, 124, 240],
        "target" => [97, 229, 247, 245],
        "click" => [213, 251, 255, 255],
        _ => [55, 164, 179, 245],
    };
    fill_round_rect(frame, rect, 8, fill);
    outline_round_rect(frame, rect, 8, 2, [165, 205, 211, 255]);
    let glyph = if down { "v" } else { "^" };
    let gx = rect.x + (rect.width - 18) / 2;
    let gy = rect.y + (rect.height - 21) / 2;
    draw_text(frame, glyph, gx, gy, [255, 255, 255, 255], 3, 0);
}

fn draw_fallback_cursor(frame: &mut FrameBuffer, rect: Rect) {
    fill_round_rect(frame, rect, (rect.width / 2).max(1), [170, 224, 233, 255]);
    outline_round_rect(
        frame,
        rect,
        (rect.width / 2).max(1),
        2,
        [32, 135, 147, 255],
    );
    let highlight = Rect::new(
        rect.x + 3,
        rect.y + 5,
        (rect.width - 6).max(1),
        (rect.height / 2).max(1),
    );
    fill_round_rect(
        frame,
        highlight,
        (highlight.width / 2).max(1),
        [240, 255, 255, 220],
    );
}

// ---------------------------------------------------------------------------
// Visual-parity renderer

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BacklogVisualControls {
    pub scroll: usize,
    pub max_scroll: usize,
    pub hover_voice_row: Option<usize>,
    pub pressed_voice_row: Option<usize>,
    pub hover_scroll_up: bool,
    pub hover_scroll_down: bool,
    pub pressed_scroll_up: bool,
    pub pressed_scroll_down: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacklogVisualFrame {
    pub hits: Vec<MenuHitRegion>,
    pub layout: ScaledBacklogLayout,
    pub scroll: usize,
    pub max_scroll: usize,
    pub visible_entries: [Option<usize>; 4],
    pub frame_rects: [Rect; 4],
    pub text_rects: [Rect; 4],
    pub voice_rects: [Rect; 4],
    pub voice_visible: [bool; 4],
    pub voice_states: [Option<String>; 4],
    pub cursor_rect: Rect,
    pub scroll_up_state: String,
    pub scroll_down_state: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BacklogScrollButtonRole {
    Up,
    Down,
}

pub fn backlog_scroll_button_state(
    max_scroll: usize,
    hovered: bool,
    pressed: bool,
) -> &'static str {
    if max_scroll == 0 {
        "off"
    } else if pressed {
        "click"
    } else if hovered {
        "target"
    } else {
        "on"
    }
}

pub fn backlog_voice_button_state(pressed: bool, hovered: bool) -> &'static str {
    if pressed {
        "click"
    } else if hovered {
        "target"
    } else {
        "on"
    }
}

#[allow(clippy::too_many_arguments)]
pub fn render_backlog_visual(
    frame: &mut FrameBuffer,
    assets: &BacklogAssets,
    layout: &BacklogLayout,
    entries: &[BacklogRenderEntry],
    controls: &BacklogVisualControls,
    renderer: Option<&mut TextRenderer>,
    text_style: &BacklogVisualTextStyle,
) -> BacklogVisualFrame {
    let scaled = layout.scaled(frame.width, frame.height);
    let total = entries.len();
    let max_scroll = backlog_max_scroll(total);
    let scroll = controls.scroll.min(max_scroll);
    let visible_entries: [Option<usize>; 4] = std::array::from_fn(|row| {
        let index = scroll + row;
        (index < total).then_some(index)
    });

    // 1/2. Frozen scene is already in `frame`; draw base (or clean-room fill).
    if let Some(base) = assets.base.as_ref() {
        frame.draw_image_scaled(
            base,
            scaled.base.x,
            scaled.base.y,
            scaled.base.width,
            scaled.base.height,
        );
    } else {
        draw_fallback_base(frame, &scaled);
    }

    // 3. Four row frames.
    for row in 0..4 {
        let rect = scaled.row_frames[row];
        if let Some(image) = assets.row_frame.as_ref() {
            frame.draw_image_scaled(image, rect.x, rect.y, rect.width, rect.height);
        } else {
            draw_fallback_frame(frame, rect);
        }
    }

    // 4. Four clipped row text surfaces.
    let design_text_size = layout.row_text_size;
    let mut renderer = renderer;
    for row in 0..4 {
        let Some(entry_index) = visible_entries[row] else {
            continue;
        };
        let surface = render_text_surface(
            &entries[entry_index],
            renderer.as_deref_mut(),
            text_style,
            design_text_size[0],
            design_text_size[1],
        );
        composite_surface(frame, &surface, scaled.row_text_surfaces[row]);
    }

    // 5. Per-row voice replay buttons (only for entries with voice data).
    let mut voice_visible = [false; 4];
    let mut voice_states: [Option<String>; 4] = std::array::from_fn(|_| None);
    for row in 0..4 {
        let Some(entry_index) = visible_entries[row] else {
            continue;
        };
        if !entries[entry_index].has_voice {
            continue;
        }
        voice_visible[row] = true;
        let state = backlog_voice_button_state(
            controls.pressed_voice_row == Some(row),
            controls.hover_voice_row == Some(row),
        );
        voice_states[row] = Some(state.to_string());
        let rect = scaled.voice_buttons[row];
        if let Some(image) = assets.voice.get(state) {
            frame.draw_image_scaled(image, rect.x, rect.y, rect.width, rect.height);
        } else {
            draw_fallback_voice(frame, rect, state);
        }
    }

    // 6. Scrollbar up/down buttons.
    let up_state =
        backlog_scroll_button_state(max_scroll, controls.hover_scroll_up, controls.pressed_scroll_up);
    let down_state = backlog_scroll_button_state(
        max_scroll,
        controls.hover_scroll_down,
        controls.pressed_scroll_down,
    );
    for (rect, states, state, down) in [
        (
            scaled.scroll_up,
            &assets.scroll_up,
            up_state,
            false,
        ),
        (
            scaled.scroll_down,
            &assets.scroll_down,
            down_state,
            true,
        ),
    ] {
        if let Some(image) = states.get(state) {
            frame.draw_image_scaled(image, rect.x, rect.y, rect.width, rect.height);
        } else {
            draw_fallback_scroll_button(frame, rect, down, state);
        }
    }

    // 7. Scrollbar cursor over the baked track (unflipped pill).
    let cursor_rect = scaled.cursor_rect(scroll, max_scroll);
    if let Some(image) = assets.scroll_cursor.as_ref() {
        frame.draw_image_scaled(
            image,
            cursor_rect.x,
            cursor_rect.y,
            cursor_rect.width,
            cursor_rect.height,
        );
    } else {
        draw_fallback_cursor(frame, cursor_rect);
    }

    // Hit regions: scroll buttons, visible voice buttons, then visible rows.
    let mut hits = Vec::new();
    hits.push(MenuHitRegion {
        index: BACKLOG_HIT_SCROLL_UP,
        label: "[Scroll Up]".into(),
        rect: scaled.scroll_up,
    });
    hits.push(MenuHitRegion {
        index: BACKLOG_HIT_SCROLL_DOWN,
        label: "[Scroll Down]".into(),
        rect: scaled.scroll_down,
    });
    for row in 0..4 {
        if !voice_visible[row] {
            continue;
        }
        let Some(entry_index) = visible_entries[row] else {
            continue;
        };
        hits.push(MenuHitRegion {
            index: BACKLOG_HIT_VOICE_BASE - entry_index as i32,
            label: "[Voice]".into(),
            rect: scaled.voice_buttons[row],
        });
    }
    for row in 0..4 {
        let Some(entry_index) = visible_entries[row] else {
            continue;
        };
        hits.push(MenuHitRegion {
            index: entry_index as i32,
            label: entries[entry_index].display_label(),
            rect: scaled.row_frames[row],
        });
    }

    let frame_rects = scaled.row_frames;
    let text_rects = scaled.row_text_surfaces;
    let voice_rects = scaled.voice_buttons;
    BacklogVisualFrame {
        hits,
        layout: scaled,
        scroll,
        max_scroll,
        visible_entries,
        frame_rects,
        text_rects,
        voice_rects,
        voice_visible,
        voice_states,
        cursor_rect,
        scroll_up_state: up_state.into(),
        scroll_down_state: down_state.into(),
    }
}
