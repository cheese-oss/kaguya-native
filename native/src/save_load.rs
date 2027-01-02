//! Stylized build-D/v5.8 save/load overlay screen.
//!
//! Implements the save/load screen: generic
//! UI-pack asset selectors, deterministic `vrm.arc` header/geometry/alpha
//! discovery, load-twin prefix detection, v5.8 page/slot mapping helpers and
//! z-ordered rendering/hit regions with fallbacks. No title-specific
//! stems, labels, artwork or saves live here.

use crate::screen_assets::{IMAGE_HEADER_BYTES, read_stored};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use encoding_rs::SHIFT_JIS;
use serde_json::{Map, Value};

use crate::alp::{Image, decode_image};
use crate::binary::{Diagnostic, KaguyaError};
use crate::fonts::TextRenderer;
use crate::screen_assets::{
    IndexedImage, draw_in_design_rect, entry_stem, find_vrm_archive, index_vrm_images, parse_image_header,
};
use crate::screen_util::push_diag;
use crate::text::{
    EffectSpec, FallbackGlyphProvider, TextLayoutStyle, draw_display_items, parse_display_string,
};
use crate::game::Game;
use crate::persistence::SlotFamily;
use crate::render::{FrameBuffer, MenuHitRegion, draw_text};
use crate::system::{SaveLoadMode, SaveLoadTab};
use crate::title::resolve_ui_pack_overlay;
use crate::ui::{Rect, scaled_rect};
use crate::ui_labels::{
    clean_save_load_asset_image, draw_save_load_label, resolve_save_load_label_style,
    save_load_asset_roles, save_load_asset_state, save_load_role_safe_box,
    save_load_state_shadow, ResolvedUiLabelOverlay,
    SaveLoadLabelDrawSpec, UiLabelAlignX, UiLabelAlignY, UiLabelRuntimeSources,
};
use crate::ui_pack::{
    AssetSelector, PrefixOverride, SaveLoadConfigPack, SaveLoadGeneration, SaveLoadPack,
    StatePosition, UiPack,
};

mod page_list;
pub use page_list::{
    NEWER_LIST_ROWS, PAGE_LIST_DIM_ALPHA, PageList, SAVE_LOAD_HIT_POPUP_BAR, SaveLoadPagePopup,
};

mod older;
pub use older::{
    OLDER_POPUP_ROWS, OlderPageView, SAVE_LOAD_HIT_PAGE_ADD, SAVE_LOAD_HIT_PAGE_TAB_BASE,
    SAVE_LOAD_HIT_PAGE_TAB_DELETE_BASE,
};

/// The screen a game gets, decided by its engine generation alone.
pub fn save_load_generation(game: &Game) -> SaveLoadGeneration {
    if game.params.version >= (5, 8) || matches!(game.build_profile.as_str(), "C" | "D" | "C/D") {
        SaveLoadGeneration::Newer
    } else {
        SaveLoadGeneration::Older
    }
}

pub const SAVE_LOAD_SCHEMA_VERSION: u64 = 1;
pub const SAVE_LOAD_GRID_SLOTS: usize = 8;
pub const SAVE_LOAD_DEFAULT_PAGE_COUNT: usize = 50;

pub const SAVE_LOAD_TAB_RECTS: [(Rect, &str); 3] = [
    (Rect::new(0, 166, 131, 105), "normal"),
    (Rect::new(0, 289, 131, 105), "quick"),
    (Rect::new(0, 412, 131, 105), "auto"),
];
pub const SAVE_LOAD_PAGE_PREV_RECT: Rect = Rect::new(351, 125, 56, 56);
pub const SAVE_LOAD_PAGE_NEXT_RECT: Rect = Rect::new(766, 125, 56, 56);
pub const SAVE_LOAD_PAGE_DISPLAY_RECT: Rect = Rect::new(1036, 114, 170, 67);
pub const SAVE_LOAD_SWITCH_RECT: Rect = Rect::new(12, 634, 263, 77);
pub const SAVE_LOAD_TITLE_RECT: Rect = Rect::new(489, 634, 227, 77);
pub const SAVE_LOAD_CANCEL_RECT: Rect = Rect::new(745, 634, 190, 77);
pub const SAVE_LOAD_BULK_DELETE_RECT: Rect = Rect::new(1046, 664, 154, 48);
pub const SAVE_LOAD_DELETE_X_RECT: Rect = Rect::new(12, 141, 24, 21);
pub const SAVE_LOAD_TITLE_FIELD_RECT: Rect = Rect::new(42, 140, 205, 20);
pub const SAVE_LOAD_CONFIRM_FRAME_RECT: Rect = Rect::new(378, 116, 556, 413);
pub const SAVE_LOAD_CONFIRM_ACCEPT_RECT: Rect = Rect::new(434, 458, 200, 47);
pub const SAVE_LOAD_CONFIRM_CANCEL_RECT: Rect = Rect::new(666, 458, 200, 47);
pub const SAVE_LOAD_YES_RECT: Rect = Rect::new(473, 360, 153, 48);
pub const SAVE_LOAD_NO_RECT: Rect = Rect::new(654, 360, 153, 48);
pub const SAVE_LOAD_SMALL_FRAME_RECT: Rect = Rect::new(399, 298, 491, 122);
pub const SAVE_LOAD_LARGE_FRAME_RECT: Rect = Rect::new(289, 253, 701, 173);
pub const SAVE_LOAD_QUICK_BADGE_RECT: Rect = Rect::new(501, 189, 100, 37);
pub const SAVE_LOAD_CONFIRM_PREVIEW_RECT: Rect = Rect::new(615, 200, 294, 166);
pub const SAVE_LOAD_CONFIRM_CAPTION_ORIGIN: (i32, i32) = (435, 393);
pub const SAVE_LOAD_CONFIRM_CAPTION_CLIP_RECT: Rect = Rect::new(406, 386, 495, 58);
pub const SAVE_LOAD_CONFIRM_CAPTION_MAX_COLUMNS: usize = 40;
pub const SAVE_LOAD_CONFIRM_CAPTION_MAX_LINES: usize = 2;
pub const SAVE_LOAD_CONFIRM_CAPTION_FONT_HEIGHT: i32 = 21;
pub const SAVE_LOAD_CONFIRM_CAPTION_LINE_PITCH: i32 = 21;
pub const SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR: [u8; 4] = [229, 16, 110, 255];
pub const SAVE_LOAD_CONFIRM_CAPTION_LOAD_COLOR: [u8; 4] = [110, 16, 229, 255];
pub const SAVE_LOAD_CONFIRM_PAGE_POSITIONS: [[i32; 2]; 3] = [
    [512, 193],
    [539, 193],
    [566, 193],
];
pub const SAVE_LOAD_CONFIRM_DATE_POSITIONS: [[i32; 2]; 8] = [
    [491, 255],
    [507, 255],
    [523, 253],
    [536, 255],
    [552, 255],
    [568, 253],
    [581, 255],
    [597, 255],
];
pub const SAVE_LOAD_CONFIRM_TIME_POSITIONS: [[i32; 2]; 5] = [
    [496, 294],
    [519, 294],
    [548, 298],
    [563, 294],
    [586, 294],
];
pub const SAVE_LOAD_CONFIRM_SLOT_POSITION: [i32; 2] = [538, 342];

// Hit-region IDs. Card hits are 0..7; delete-X hits are 10..17.
pub const SAVE_LOAD_HIT_CARD_BASE: i32 = 0;
pub const SAVE_LOAD_HIT_DELETE_X_BASE: i32 = 10;
pub const SAVE_LOAD_HIT_TAB_NORMAL: i32 = 20;
pub const SAVE_LOAD_HIT_TAB_QUICK: i32 = 21;
pub const SAVE_LOAD_HIT_TAB_AUTO: i32 = 22;
pub const SAVE_LOAD_HIT_PAGE_PREV: i32 = 30;
pub const SAVE_LOAD_HIT_PAGE_NEXT: i32 = 31;
pub const SAVE_LOAD_HIT_PAGE_DISPLAY: i32 = 32;
pub const SAVE_LOAD_HIT_SWITCH: i32 = 40;
pub const SAVE_LOAD_HIT_TITLE: i32 = 41;
pub const SAVE_LOAD_HIT_CANCEL: i32 = 42;
pub const SAVE_LOAD_HIT_BULK_DELETE: i32 = 43;
pub const SAVE_LOAD_HIT_POPUP_UP: i32 = 50;
pub const SAVE_LOAD_HIT_POPUP_DOWN: i32 = 51;
pub const SAVE_LOAD_HIT_POPUP_ROW_BASE: i32 = 100; // 100..=110
pub const SAVE_LOAD_HIT_DIALOG_ACCEPT: i32 = 70;
pub const SAVE_LOAD_HIT_DIALOG_CANCEL: i32 = 71;
pub const SAVE_LOAD_HIT_DIALOG_YES: i32 = 72;
pub const SAVE_LOAD_HIT_DIALOG_NO: i32 = 73;
pub const SAVE_LOAD_HIT_DIALOG_OK: i32 = 74;

pub const SAVE_LOAD_CONFIRM_BUTTON_KEYS: [&str; 4] = [
    "save_confirm",
    "save_cancel",
    "load_confirm",
    "load_cancel",
];

pub fn tab_role_key(family: &str, state: &str) -> String {
    format!("tab.{family}.{state}")
}
pub fn page_role_key(widget: &str, state: &str) -> String {
    format!("page.{widget}.{state}")
}
pub fn card_role_key(variant: &str, state: &str) -> String {
    format!("card.{variant}.{state}")
}
pub fn switch_role_key(role: &str, state: &str) -> String {
    format!("switch.{role}.{state}")
}
pub fn title_role_key(variant: &str, state: &str) -> String {
    format!("title.{variant}.{state}")
}
pub fn cancel_role_key(variant: &str, state: &str) -> String {
    format!("cancel.{variant}.{state}")
}
pub fn bulk_role_key(variant: &str, state: &str) -> String {
    format!("bulk_delete.{variant}.{state}")
}
pub fn confirm_button_role_key(role: &str, state: &str) -> String {
    format!("confirm.button.{role}.{state}")
}
pub fn confirm_glyph_role_key(kind: &str, variant: &str, digit: &str) -> String {
    format!("confirm.{kind}.{variant}.{digit}")
}

pub use crate::screen_assets::AssetRef as SaveLoadAssetRef;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedSaveLoadAssets {
    pub assets: BTreeMap<String, SaveLoadAssetRef>,
    pub stems: BTreeMap<String, String>,
    pub load_prefix: Option<String>,
    pub load_prefix_disabled: bool,
    pub override_roles: Vec<String>,
    pub discovered_roles: Vec<String>,
    pub unresolved_roles: Vec<String>,
    pub ambiguous_roles: Vec<String>,
}

impl ResolvedSaveLoadAssets {
    pub fn get(&self, key: &str) -> Option<&SaveLoadAssetRef> {
        self.assets.get(key)
    }

    pub fn get_any(&self, keys: &[&str]) -> Option<&SaveLoadAssetRef> {
        for key in keys {
            if let Some(asset) = self.assets.get(*key) {
                return Some(asset);
            }
        }
        None
    }

    pub fn card_variant_key(variant: &str, kind: &str) -> String {
        format!("card.{kind}.{variant}")
    }

    pub fn asset_for_card(&self, variant: &str, kind: &str) -> Option<&SaveLoadAssetRef> {
        let primary = format!("card.{kind}.{variant}");
        if let Some(asset) = self.assets.get(&primary) {
            return Some(asset);
        }
        if variant == "load" {
            return self.assets.get(&format!("card.{kind}.save"));
        }
        None
    }

    pub fn asset_for_control(&self, family: &str, variant: &str, state: &str) -> Option<&SaveLoadAssetRef> {
        let primary = format!("{family}.{variant}.{state}");
        if let Some(asset) = self.assets.get(&primary) {
            return Some(asset);
        }
        if variant == "load" {
            return self.assets.get(&format!("{family}.save.{state}"));
        }
        None
    }
}

fn entry_payload_for_header<'a>(
    game: &'a Game,
    archive_index: usize,
    entry_index: usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Vec<u8>> {
    let source = game.archive_sources.get(archive_index)?;
    let entry = source.archive.entries.get(entry_index)?;
    if entry.compressed() || entry.encrypted() {
        let mut local = Vec::new();
        match source.archive.extract_entry(
            entry_index,
            game.params.picture_key(),
            &mut local,
            64 * 1024 * 1024,
        ) {
            Ok(bytes) => Some(bytes),
            Err(exc) => {
                diagnostics.extend(local);
                push_diag(
                    diagnostics,
                    "warning",
                    "save_load.asset_extract_failed",
                    format!("could not extract archive entry {:?}: {exc}", entry.name),
                );
                None
            }
        }
    } else {
        read_stored(entry, usize::MAX, diagnostics).map(|data| data.into_owned())
    }
}

fn validate_image_ref(
    game: &Game,
    archive_index: usize,
    entry_index: usize,
    entry_name: String,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<SaveLoadAssetRef> {
    let source = game.archive_sources.get(archive_index)?;
    let entry = source.archive.entries.get(entry_index)?;
    let bytes = if entry.compressed() || entry.encrypted() {
        entry_payload_for_header(game, archive_index, entry_index, diagnostics)?.into()
    } else {
        read_stored(entry, IMAGE_HEADER_BYTES, diagnostics)?
    };
    if parse_image_header(&bytes).is_none() {
        push_diag(
            diagnostics,
            "warning",
            "save_load.selector_not_image",
            format!(
                "save/load selector for {context} resolved to {entry_name:?}, which is not an AP/AP-2/BMP image; falling back"
            ),
        );
        return None;
    }
    Some(SaveLoadAssetRef::Archive {
        archive_index,
        entry_index,
        entry_name,
    })
}

fn resolve_selector(
    game: &Game,
    selector: &str,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<SaveLoadAssetRef> {
    let selector = selector.trim();
    if selector.is_empty() {
        return None;
    }
    let vrm = find_vrm_archive(game);
    // 1. Exact full entry name (or stem name for logical .vrm-style selectors).
    let mut exact: Vec<(usize, usize, String)> = Vec::new();
    for (index, source) in game.archive_sources.iter().enumerate() {
        for entry in &source.archive.entries {
            if entry.name == selector || entry_stem(&entry.name) == selector {
                exact.push((index, entry.index, entry.name.clone()));
            }
        }
    }
    exact.sort_by(|a, b| {
        let source_key = |ai: usize| -> (String, String) {
            game.archive_sources
                .get(ai)
                .map(|source| {
                    (
                        source.name.to_ascii_lowercase(),
                        source.path.to_string_lossy().into_owned(),
                    )
                })
                .unwrap_or_default()
        };
        (
            if Some(a.0) == vrm { 0 } else { 1 },
            source_key(a.0),
            a.2.clone(),
        )
            .cmp(&(
                if Some(b.0) == vrm { 0 } else { 1 },
                source_key(b.0),
                b.2.clone(),
            ))
    });
    exact.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    if !exact.is_empty() {
        if exact.len() > 1 {
            push_diag(
                diagnostics,
                "warning",
                "save_load.selector_ambiguous",
                format!(
                    "save/load selector {selector:?} for {context} matches {} archive entries; using deterministic vrm-preferred match",
                    exact.len()
                ),
            );
        }
        let (ai, ei, name) = exact.remove(0);
        if let Some(found) = validate_image_ref(game, ai, ei, name, diagnostics, context) {
            return Some(found);
        }
    }
    // 2. Logical name resolution through the game archive/loose resolver.
    let remote_diags = game.resolve_name(selector, None);
    match remote_diags.kind.as_str() {
        "archive" => {
            if let (Some(ai), Some(ei)) = (remote_diags.archive_index, remote_diags.entry_index) {
                let name = remote_diags
                    .resolved_name
                    .clone()
                    .unwrap_or_else(|| selector.to_string());
                if let Some(found) = validate_image_ref(game, ai, ei, name, diagnostics, context) {
                    return Some(found);
                }
            }
        }
        "loose" => {
            if let Some(path) = remote_diags.path {
                match std::fs::read(&path) {
                    Ok(bytes) if parse_image_header(&bytes).is_some() => {
                        return Some(SaveLoadAssetRef::Loose {
                            name: selector.to_string(),
                            path,
                        });
                    }
                    Ok(_) => push_diag(
                        diagnostics,
                        "warning",
                        "save_load.selector_not_image",
                        format!(
                            "save/load selector {selector:?} for {context} resolved to non-image loose file {}; falling back",
                            path.display()
                        ),
                    ),
                    Err(exc) => push_diag(
                        diagnostics,
                        "warning",
                        "save_load.selector_unreadable",
                        format!(
                            "save/load selector {selector:?} for {context} loose file {} is unreadable: {exc}; falling back",
                            path.display()
                        ),
                    ),
                }
            }
        }
        _ => {}
    }
    if !selector.contains(':') {
        if let Some(ai) = vrm {
            let source = &game.archive_sources[ai];
            if let Some(entry) = source.archive.entries.iter().find(|e| e.name == selector) {
                if let Some(found) =
                    validate_image_ref(game, ai, entry.index, entry.name.clone(), diagnostics, context)
                {
                    return Some(found);
                }
            }
        }
    }
    push_diag(
        diagnostics,
        "warning",
        "save_load.selector_unresolved",
        format!(
            "save/load pack selector {selector:?} for {context} did not resolve to an image asset; falling back to discovery/clean-room"
        ),
    );
    None
}

struct TokenScheme {
    position: StatePosition,
    separator: String,
    tokens: BTreeMap<String, String>,
}

impl TokenScheme {
    fn from_pack(assets: &crate::ui_pack::SaveLoadPackAssets) -> Self {
        let defaults: BTreeMap<String, String> = [
            "normal",
            "off",
            "on",
            "lock",
            "target",
            "hover",
            "click",
            "pressed",
            "play",
            "range",
            "cursor",
            "disabled",
            "selected",
            "active",
            "inactive",
        ]
        .into_iter()
        .map(|token| (token.to_string(), token.to_string()))
        .collect();
        let mut tokens = defaults;
        for (role, token) in &assets.state_tokens {
            if !token.is_empty() {
                tokens.insert(role.clone(), token.clone());
            }
        }
        Self {
            position: assets.state_position,
            separator: assets.state_separator.clone(),
            tokens,
        }
    }


    fn token_candidates(&self, role: &str) -> Vec<String> {
        let aliases: Vec<&str> = match role {
            "hover" => vec!["hover", "target", "cursor"],
            "target" => vec!["target", "hover", "cursor"],
            "click" => vec!["click", "pressed"],
            "normal" => vec!["normal", "on"],
            _ => vec![role],
        };
        let mut out = Vec::new();
        for alias in aliases {
            if let Some(token) = self.tokens.get(alias) {
                if !token.is_empty() && !out.contains(token) {
                    out.push(token.clone());
                }
            }
        }
        out
    }

    fn synthesize(&self, stem: &str, role: &str) -> Option<String> {
        let tokens = self.token_candidates(role);
        let token = tokens.first()?;
        let synthesized = match self.position {
            StatePosition::Suffix => format!("{stem}{}{token}", self.separator),
            StatePosition::Prefix => format!("{token}{}{stem}", self.separator),
        };
        Some(synthesized)
    }

    fn split_state(&self, stem: &str, allowed_states: &[&str]) -> Option<(String, String)> {
        let mut best: Option<(usize, String, String)> = None;
        for state in allowed_states {
            for token in self.token_candidates(state) {
                if token.is_empty() {
                    continue;
                }
                let base = match self.position {
                    StatePosition::Suffix => {
                        let suffix = if self.separator.is_empty() {
                            token.clone()
                        } else {
                            format!("{}{token}", self.separator)
                        };
                        stem.strip_suffix(&suffix).filter(|rest| !rest.is_empty())
                    }
                    StatePosition::Prefix => {
                        let prefix = if self.separator.is_empty() {
                            token.clone()
                        } else {
                            format!("{token}{}", self.separator)
                        };
                        stem.strip_prefix(&prefix).filter(|rest| !rest.is_empty())
                    }
                };
                if let Some(base) = base {
                    let better = match &best {
                        None => true,
                        Some((length, _, _)) => token.chars().count() > *length,
                    };
                    if better {
                        best = Some((
                            token.chars().count(),
                            state.to_string(),
                            base.to_string(),
                        ));
                    }
                }
            }
        }
        best.map(|(_, state, base)| (base, state))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FamilyVariant {
    Save,
    Load,
    Any,
}

fn matches_variant(entry: &IndexedImage, prefix: Option<&str>, variant: FamilyVariant) -> bool {
    match variant {
        FamilyVariant::Any => true,
        FamilyVariant::Save => match prefix {
            Some(prefix) => !entry.stem.starts_with(prefix),
            None => true,
        },
        FamilyVariant::Load => match prefix {
            Some(prefix) => entry.stem.starts_with(prefix),
            None => false,
        },
    }
}

#[derive(Debug, Clone, Copy)]
struct Geometry {
    format: &'static str,
    positioned: bool,
    rect: Rect,
}

impl Geometry {
    fn ap2(rect: Rect) -> Self {
        Self {
            format: "AP-2",
            positioned: true,
            rect,
        }
    }
    fn ap(w: i32, h: i32) -> Self {
        Self {
            format: "AP",
            positioned: false,
            rect: Rect::new(0, 0, w, h),
        }
    }
    fn bmp(w: i32, h: i32) -> Self {
        Self {
            format: "BMP",
            positioned: false,
            rect: Rect::new(0, 0, w, h),
        }
    }
    fn matches(&self, entry: &IndexedImage) -> bool {
        if entry.format != self.format || entry.positioned != self.positioned {
            return false;
        }
        if self.positioned {
            entry.rect() == self.rect
        } else {
            entry.width as i32 == self.rect.width && entry.height as i32 == self.rect.height
        }
    }
}

fn detect_load_prefix(entries: &[IndexedImage], diagnostics: &mut Vec<Diagnostic>) -> Option<String> {
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for base in entries {
        if base.stem.is_empty() {
            continue;
        }
        for twin in entries {
            if base.archive_index == twin.archive_index && base.entry_index == twin.entry_index {
                continue;
            }
            if twin.format != base.format
                || twin.positioned != base.positioned
                || twin.origin_x != base.origin_x
                || twin.origin_y != base.origin_y
                || twin.width != base.width
                || twin.height != base.height
            {
                continue;
            }
            if twin.stem.len() > base.stem.len() && twin.stem.ends_with(&base.stem) {
                let prefix = &twin.stem[..twin.stem.len() - base.stem.len()];
                if !prefix.is_empty() && prefix.chars().count() <= 4 && !prefix.trim().is_empty() {
                    *counts.entry(prefix.to_string()).or_insert(0) += 1;
                }
            }
        }
    }
    if counts.is_empty() {
        return None;
    }
    let max = *counts.values().max().unwrap_or(&0);
    let top: Vec<&String> = counts
        .iter()
        .filter(|(_, count)| **count == max)
        .map(|(prefix, _)| prefix)
        .collect();
    if top.len() > 1 {
        push_diag(
            diagnostics,
            "warning",
            "save_load.load_prefix_ambiguous",
            format!(
                "competing load-variant prefixes share twin count {max} ({}); twin synthesis disabled until pack override",
                top.iter().map(|s| format!("{s:?}")).collect::<Vec<_>>().join(", ")
            ),
        );
        return None;
    }
    Some(top[0].clone())
}

fn lcs_len(a: &str, b: &str) -> usize {
    let ac: Vec<char> = a.chars().collect();
    let bc: Vec<char> = b.chars().collect();
    if ac.is_empty() || bc.is_empty() {
        return 0;
    }
    let mut prev = vec![0usize; bc.len() + 1];
    let mut cur = vec![0usize; bc.len() + 1];
    let mut best = 0usize;
    for i in 1..=ac.len() {
        for j in 1..=bc.len() {
            if ac[i - 1] == bc[j - 1] {
                cur[j] = prev[j - 1] + 1;
                best = best.max(cur[j]);
            } else {
                cur[j] = 0;
            }
        }
        std::mem::swap(&mut prev, &mut cur);
        cur.fill(0);
    }
    best
}

fn alpha_stats(game: &Game, entry: &IndexedImage) -> Option<(u8, f64, f64, usize)> {
    let source = game.archive_sources.get(entry.archive_index)?;
    let archive_entry = source.archive.entries.get(entry.entry_index)?;
    let extracted: Vec<u8>;
    let stored;
    let bytes: &[u8] = if archive_entry.compressed() || archive_entry.encrypted() {
        let mut diags = Vec::new();
        extracted = source
            .archive
            .extract_entry(
                entry.entry_index,
                game.params.picture_key(),
                &mut diags,
                64 * 1024 * 1024,
            )
            .ok()?;
        &extracted
    } else {
        stored = archive_entry.read().ok()?;
        &stored
    };
    let image = decode_image(bytes).ok()?;
    let mut hist: BTreeMap<u8, usize> = BTreeMap::new();
    let total = image.width * image.height;
    for pixel in image.rgba.chunks_exact(4) {
        *hist.entry(pixel[3]).or_insert(0) += 1;
    }
    let (dominant, count) = hist
        .iter()
        .max_by_key(|(_, count)| **count)
        .map(|(alpha, count)| (*alpha, *count))?;
    let opaque = *hist.get(&255).unwrap_or(&0);
    Some((
        dominant,
        count as f64 / total.max(1) as f64,
        opaque as f64 / total.max(1) as f64,
        hist.len(),
    ))
}

fn discover_state_family(
    entries: &[IndexedImage],
    geometries: &[(Geometry, &str)],
    allowed_states: &[&str],
    variant: FamilyVariant,
    prefix: Option<&str>,
    scheme: &TokenScheme,
    diagnostics: &mut Vec<Diagnostic>,
    role: &str,
) -> (BTreeMap<String, IndexedImage>, Option<String>) {
    let candidates: Vec<&IndexedImage> = entries
        .iter()
        .filter(|entry| {
            matches_variant(entry, prefix, variant)
                && geometries.iter().any(|(geom, _)| geom.matches(entry))
        })
        .collect();
    if candidates.is_empty() {
        return (BTreeMap::new(), None);
    }
    let mut states: BTreeMap<String, IndexedImage> = BTreeMap::new();
    // Direct geometry-to-state matches (unique state-size shifts).
    for (state_index, state) in allowed_states.iter().enumerate() {
        let matching_geom: Vec<Geometry> = geometries
            .iter()
            .filter(|(_, s)| s == state)
            .map(|(g, _)| *g)
            .collect();
        if matching_geom.is_empty() {
            continue;
        }
        let direct: Vec<&IndexedImage> = candidates
            .iter()
            .copied()
            .filter(|entry| matching_geom.iter().any(|g| g.matches(entry)))
            .collect();
        if direct.len() == 1 {
            states.insert((*state).to_string(), direct[0].clone());
        } else if direct.len() > 1 {
            let matching_states: Vec<&&IndexedImage> = direct
                .iter()
                .filter(|entry| {
                    scheme
                        .split_state(&entry.stem, allowed_states)
                        .is_some_and(|(_, token_state)| token_state == *state)
                })
                .collect();
            if matching_states.len() == 1 {
                states.insert((*state).to_string(), (*matching_states[0]).clone());
            } else {
                let _ = state_index;
            }
        }
    }
    // Token-suffix/prefix grouping for same-geometry state families.
    let mut groups: BTreeMap<String, BTreeMap<String, IndexedImage>> = BTreeMap::new();
    for entry in &candidates {
        if let Some((base, state)) = scheme.split_state(&entry.stem, allowed_states) {
            if allowed_states.contains(&state.as_str()) {
                groups
                    .entry(base)
                    .or_default()
                    .entry(state)
                    .or_insert_with(|| (*entry).clone());
            }
        }
    }
    let best_group = {
        let mut ranked: Vec<(&String, &BTreeMap<String, IndexedImage>)> = groups
            .iter()
            .filter(|(_, map)| !map.is_empty())
            .collect();
        ranked.sort_by(|a, b| {
            b.1.len()
                .cmp(&a.1.len())
                .then_with(|| a.0.cmp(b.0))
        });
        if ranked.is_empty() {
            None
        } else {
            let best_len = ranked[0].1.len();
            let tied: Vec<&String> = ranked
                .iter()
                .filter(|(_, map)| map.len() == best_len)
                .map(|(base, _)| *base)
                .collect();
            if tied.len() > 1 && best_len > 0 {
                push_diag(
                    diagnostics,
                    "warning",
                    "save_load.family_ambiguous",
                    format!(
                        "role {role:?}: {} state-family candidates share {} state(s) (bases {}); unresolved",
                        tied.len(),
                        best_len,
                        tied.iter().map(|s| format!("{s:?}")).collect::<Vec<_>>().join(", ")
                    ),
                );
                None
            } else {
                Some(ranked[0].0.clone())
            }
        }
    };
    let mut base_stem = None;
    if let Some(base) = best_group {
        base_stem = Some(base.clone());
        if let Some(map) = groups.get(&base) {
            for (state, entry) in map {
                states.entry(state.clone()).or_insert_with(|| entry.clone());
            }
        }
    }
    if states.is_empty() {
        push_diag(
            diagnostics,
            "warning",
            "save_load.family_unresolved",
            format!(
                "role {role:?}: {} geometry-matching image(s) exist but no state tokens matched the available vocabulary (pack state_tokens may be required)",
                candidates.len()
            ),
        );
    }
    (states, base_stem)
}

fn insert_state_family(
    resolved: &mut ResolvedSaveLoadAssets,
    family_key: &str,
    states: BTreeMap<String, IndexedImage>,
    base_stem: Option<String>,
    diagnostics: &mut Vec<Diagnostic>,
    role: &str,
) {
    if states.is_empty() {
        return;
    }
    if let Some(stem) = base_stem {
        resolved
            .stems
            .insert(family_key.to_string(), stem);
    }
    for (state, entry) in states {
        resolved
            .assets
            .insert(format!("{family_key}.{state}"), entry.asset_ref());
        resolved.discovered_roles.push(format!("{family_key}.{state}"));
    }
    let _ = (diagnostics, role);
}

fn discover_single_variant(
    entries: &[IndexedImage],
    geometry: Geometry,
    variant: FamilyVariant,
    prefix: Option<&str>,
    diagnostics: &mut Vec<Diagnostic>,
    role: &str,
) -> Option<(IndexedImage, String)> {
    let candidates: Vec<&IndexedImage> = entries
        .iter()
        .filter(|entry| geometry.matches(entry) && matches_variant(entry, prefix, variant))
        .collect();
    if candidates.is_empty() {
        return None;
    }
    if candidates.len() == 1 {
        let entry = candidates[0];
        return Some((entry.clone(), entry.stem.clone()));
    }
    push_diag(
        diagnostics,
        "warning",
        "save_load.asset_ambiguous",
        format!(
            "role {role:?}: {} geometry-matching entries ({}); unresolved without a pack selector",
            candidates.len(),
            candidates
                .iter()
                .map(|e| format!("{:?}", e.stem))
                .collect::<Vec<_>>()
                .join(", ")
        ),
    );
    None
}

fn discover_digit_family(
    entries: &[IndexedImage],
    geometry: Geometry,
    digits: &[char],
    states: &[&str],
    variant: FamilyVariant,
    prefix: Option<&str>,
    scheme: &TokenScheme,
    diagnostics: &mut Vec<Diagnostic>,
    role: &str,
) -> Option<(String, BTreeMap<char, BTreeMap<String, IndexedImage>>)> {
    let mut families: BTreeMap<String, BTreeMap<char, BTreeMap<String, IndexedImage>>> =
        BTreeMap::new();
    for entry in entries {
        if !geometry.matches(entry) || !matches_variant(entry, prefix, variant) {
            continue;
        }
        let (base_part, state) = if states.is_empty() {
            (entry.stem.clone(), String::new())
        } else if let Some((base, state)) = scheme.split_state(&entry.stem, states) {
            (base, state)
        } else if states.len() == 1 {
            (entry.stem.clone(), states[0].to_string())
        } else {
            (entry.stem.clone(), String::new())
        };
        let Some(last) = base_part.chars().last() else {
            continue;
        };
        if !digits.contains(&last) || base_part.chars().count() <= 1 {
            continue;
        }
        let family = base_part[..base_part.len() - last.len_utf8()].to_string();
        families
            .entry(family)
            .or_default()
            .entry(last)
            .or_default()
            .entry(state)
            .or_insert_with(|| entry.clone());
    }
    if families.is_empty() {
        return None;
    }
    let best = {
        let mut ranked: Vec<(&String, &BTreeMap<char, BTreeMap<String, IndexedImage>>)> = families
            .iter()
            .filter(|(_, map)| map.keys().any(|d| digits.contains(d)))
            .collect();
        ranked.sort_by(|a, b| {
            let count_a = a.1.keys().filter(|d| digits.contains(d)).count();
            let count_b = b.1.keys().filter(|d| digits.contains(d)).count();
            count_b.cmp(&count_a).then_with(|| a.0.cmp(b.0))
        });
        if ranked.is_empty() {
            None
        } else {
            let max_count = ranked[0]
                .1
                .keys()
                .filter(|d| digits.contains(d))
                .count();
            let tied: Vec<&String> = ranked
                .iter()
                .filter(|(_, map)| {
                    map.keys().filter(|d| digits.contains(d)).count() == max_count
                })
                .map(|(base, _)| *base)
                .collect();
            if tied.len() > 1 {
                push_diag(
                    diagnostics,
                    "warning",
                    "save_load.digit_family_ambiguous",
                    format!(
                        "role {role:?}: {} digit families match geometry ({}); unresolved without pack selectors",
                        tied.len(),
                        tied
                            .iter()
                            .map(|s| format!("{s:?}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                );
                None
            } else {
                Some(ranked[0].0.clone())
            }
        }
    }?;
    let map = families.remove(&best)?;
    Some((best, map))
}

fn insert_digit_family(
    resolved: &mut ResolvedSaveLoadAssets,
    prefix_key: &str,
    digits: &[char],
    family: &(String, BTreeMap<char, BTreeMap<String, IndexedImage>>),
) {
    resolved.stems.insert(prefix_key.to_string(), family.0.clone());
    for digit in digits {
        if let Some(by_state) = family.1.get(digit) {
            for (state, entry) in by_state {
                let key = if state.is_empty() {
                    format!("{prefix_key}.{digit}")
                } else {
                    format!("{prefix_key}.{state}.{digit}")
                };
                resolved.assets.insert(key, entry.asset_ref());
                resolved.discovered_roles.push(prefix_key.to_string());
            }
        }
    }
}

fn resolve_optional_string(
    game: &Game,
    selector: Option<&String>,
    resolved: &mut ResolvedSaveLoadAssets,
    diagnostics: &mut Vec<Diagnostic>,
    key: &str,
) {
    if let Some(selector) = selector {
        if let Some(asset) = resolve_selector(game, selector, diagnostics, key) {
            resolved.assets.insert(key.to_string(), asset);
            resolved.override_roles.push(key.to_string());
        }
    }
}

/// The Load screen's twins of the newer page list's pictures, by name prefix.
fn add_page_list_twins(game: &Game, resolved: &mut ResolvedSaveLoadAssets) {
    let Some(prefix) = resolved.load_prefix.clone() else {
        return;
    };
    let mut twins = Vec::new();
    for (key, asset) in &resolved.assets {
        if !(key.starts_with("page.popup_") || key.starts_with("page.slide.")) {
            continue;
        }
        let SaveLoadAssetRef::Archive {
            archive_index,
            entry_name,
            ..
        } = asset
        else {
            continue;
        };
        let name = format!("{prefix}{entry_name}");
        if let Some(entry) = game.archive_sources[*archive_index]
            .archive
            .entries
            .iter()
            .find(|entry| entry.name == name)
        {
            twins.push((
                format!("load:{key}"),
                SaveLoadAssetRef::Archive {
                    archive_index: *archive_index,
                    entry_index: entry.index,
                    entry_name: name,
                },
            ));
        }
    }
    resolved.assets.extend(twins);
}

fn apply_pack_family(
    game: &Game,
    resolved: &mut ResolvedSaveLoadAssets,
    diagnostics: &mut Vec<Diagnostic>,
    scheme: &TokenScheme,
    selector: &AssetSelector,
    family_key: &str,
    states: &[&str],
) {
    if let Some(stem) = selector.stem.as_deref() {
        resolved
            .stems
            .insert(family_key.to_string(), stem.to_string());
    }
    let mut all_keys: BTreeSet<String> = states.iter().map(|s| (*s).to_string()).collect();
    for key in selector.states.keys() {
        all_keys.insert(key.clone());
    }
    for state in all_keys {
        let typed_key = format!("{family_key}.{state}");
        if let Some(selector_value) = selector.states.get(&state).filter(|s| !s.is_empty()) {
            if let Some(asset) =
                resolve_selector(game, selector_value, diagnostics, &typed_key)
            {
                resolved.assets.insert(typed_key.clone(), asset);
                resolved.override_roles.push(typed_key);
            }
            continue;
        }
        if let Some(stem) = selector.stem.as_deref() {
            if let Some(synthesized) = scheme.synthesize(stem, &state) {
                if let Some(asset) =
                    resolve_selector(game, &synthesized, diagnostics, &typed_key)
                {
                    resolved.assets.insert(typed_key.clone(), asset);
                    resolved.override_roles.push(typed_key);
                }
            }
        }
    }
}

fn apply_digit_array(
    game: &Game,
    resolved: &mut ResolvedSaveLoadAssets,
    diagnostics: &mut Vec<Diagnostic>,
    digits: &[Option<String>],
    prefix_key: &str,
    first_index: usize,
) {
    for (offset, selector) in digits.iter().enumerate() {
        if let Some(selector) = selector {
            let digit = first_index + offset;
            let key = format!("{prefix_key}.{digit}");
            if let Some(asset) = resolve_selector(game, selector, diagnostics, &key) {
                resolved.assets.insert(key.clone(), asset);
                resolved.override_roles.push(key);
            }
        }
    }
}

fn alpha_classify_chrome_bases<'a>(
    game: &Game,
    entries: &'a [IndexedImage],
) -> Vec<&'a IndexedImage> {
    entries
        .iter()
        .filter(|entry| {
            entry.format == "AP-2"
                && entry.positioned
                && entry.origin_x == 0
                && entry.origin_y == 0
                && entry.width == 1280
                && entry.height == 720
        })
        .filter(|entry| {
            if let Some((dominant, dom_cov, opaque_cov, distinct)) = alpha_stats(game, entry) {
                distinct >= 2
                    && (150..=220).contains(&dominant)
                    && dom_cov >= 0.60
                    && opaque_cov >= 0.05
            } else {
                false
            }
        })
        .collect()
}

fn assign_chrome_bases(
    game: &Game,
    entries: &[&IndexedImage],
    resolved: &mut ResolvedSaveLoadAssets,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let missing: Vec<&str> = ["save", "load_normal", "load_quick", "load_auto"]
        .into_iter()
        .filter(|role| !resolved.assets.contains_key(&format!("base.{role}")))
        .collect();
    if missing.is_empty() {
        return;
    }
    if entries.is_empty() {
        for role in missing {
            resolved.unresolved_roles.push(format!("base.{role}"));
        }
        return;
    }
    let mut remaining: Vec<&IndexedImage> = entries.to_vec();

    // Quick/auto bases matched by name affinity with their category tab
    // families (geometry anchors do not separate the four full-screen bases).
    for role in ["load_quick", "load_auto"] {
        if resolved.assets.contains_key(&format!("base.{role}")) {
            continue;
        }
        let tab_key = if role == "load_quick" { "tab.quick" } else { "tab.auto" };
        let Some(anchor) = resolved.stems.get(tab_key).cloned() else {
            continue;
        };
        let scored: Vec<(usize, &IndexedImage)> = remaining
            .iter()
            .map(|entry| (lcs_len(&entry.stem, &anchor), *entry))
            .collect();
        let max = scored.iter().map(|(score, _)| *score).max().unwrap_or(0);
        if max >= 2 {
            let top: Vec<&IndexedImage> = scored
                .iter()
                .filter(|(score, _)| *score == max)
                .map(|(_, entry)| *entry)
                .collect();
            if top.len() == 1 {
                resolved
                    .assets
                    .insert(format!("base.{role}"), top[0].asset_ref());
                resolved.discovered_roles.push(format!("base.{role}"));
                remaining.retain(|e| {
                    !(e.archive_index == top[0].archive_index
                        && e.entry_index == top[0].entry_index)
                });
            } else {
                resolved.ambiguous_roles.push(format!("base.{role}"));
                push_diag(
                    diagnostics,
                    "warning",
                    "save_load.base_ambiguous",
                    format!(
                        "role base.{role}: {} chrome-base candidates tie name affinity {max} with {tab_key:?}",
                        top.len()
                    ),
                );
            }
        }
    }

    // Save vs load-normal: name affinity against already identified controls
    // and confirm frames/buttons. Shared substrings shorter than 2 are not
    // counted.
    let save_pool: Vec<String> = resolved
        .stems
        .iter()
        .filter(|(key, _)| {
            key.starts_with("tab.normal")
                || key.starts_with("card.save")
                || key.starts_with("title.save")
                || key.starts_with("cancel.save")
                || key.starts_with("bulk_delete.save")
                || key.starts_with("switch.to_save")
                || key.starts_with("confirm.button.save")
                || key.starts_with("confirm.frame.save")
        })
        .map(|(_, stem)| stem.clone())
        .collect();
    let load_pool: Vec<String> = resolved
        .stems
        .iter()
        .filter(|(key, _)| {
            key.starts_with("card.load")
                || key.starts_with("title.load")
                || key.starts_with("cancel.load")
                || key.starts_with("bulk_delete.load")
                || key.starts_with("switch.to_load")
                || key.starts_with("confirm.button.load")
                || key.starts_with("confirm.frame.load")
        })
        .map(|(_, stem)| stem.clone())
        .collect();
    for role in ["save", "load_normal"] {
        if resolved.assets.contains_key(&format!("base.{role}")) {
            continue;
        }
        let pool = if role == "save" { &save_pool } else { &load_pool };
        let scored: Vec<(usize, &IndexedImage)> = remaining
            .iter()
            .map(|entry| {
                let score = pool
                    .iter()
                    .map(|anchor| lcs_len(&entry.stem, anchor))
                    .max()
                    .unwrap_or(0);
                (score, *entry)
            })
            .collect();
        let max = scored.iter().map(|(score, _)| *score).max().unwrap_or(0);
        if max < 2 {
            resolved.unresolved_roles.push(format!("base.{role}"));
            continue;
        }
        let top: Vec<&IndexedImage> = scored
            .iter()
            .filter(|(score, _)| *score == max)
            .map(|(_, entry)| *entry)
            .collect();
        if top.len() == 1 {
            resolved
                .assets
                .insert(format!("base.{role}"), top[0].asset_ref());
            resolved.discovered_roles.push(format!("base.{role}"));
            remaining.retain(|e| {
                !(e.archive_index == top[0].archive_index
                    && e.entry_index == top[0].entry_index)
            });
        } else {
            resolved.ambiguous_roles.push(format!("base.{role}"));
            push_diag(
                diagnostics,
                "warning",
                "save_load.base_ambiguous",
                format!(
                    "role base.{role}: {} chrome-base candidates tie name affinity {max}; unresolved without pack selector",
                    top.len()
                ),
            );
        }
    }
    for role in ["save", "load_normal", "load_quick", "load_auto"] {
        let key = format!("base.{role}");
        if !resolved.assets.contains_key(&key)
            && !resolved.unresolved_roles.contains(&key)
            && !resolved.ambiguous_roles.contains(&key)
        {
            resolved.unresolved_roles.push(key);
        }
    }
    let _ = game;
}

fn discover_state_groups(
    entries: &[IndexedImage],
    geometries: &[(Geometry, &str)],
    allowed_states: &[&str],
    prefix: Option<&str>,
    variant: FamilyVariant,
    scheme: &TokenScheme,
) -> BTreeMap<String, BTreeMap<String, IndexedImage>> {
    let mut groups: BTreeMap<String, BTreeMap<String, IndexedImage>> = BTreeMap::new();
    for entry in entries {
        if !matches_variant(entry, prefix, variant) {
            continue;
        }
        if !geometries.iter().any(|(geom, _)| geom.matches(entry)) {
            continue;
        }
        if let Some((base, state)) = scheme.split_state(&entry.stem, allowed_states) {
            if allowed_states.contains(&state.as_str()) {
                groups
                    .entry(base)
                    .or_default()
                    .entry(state)
                    .or_insert_with(|| entry.clone());
            }
        }
    }
    groups
}


fn discover_single_into_variant(
    entries: &[IndexedImage],
    resolved: &mut ResolvedSaveLoadAssets,
    diagnostics: &mut Vec<Diagnostic>,
    geometry: Geometry,
    variant: FamilyVariant,
    prefix: Option<&str>,
    key: &str,
    role: &str,
) {
    if resolved.assets.contains_key(key) {
        return;
    }
    if let Some((entry, stem)) =
        discover_single_variant(entries, geometry, variant, prefix, diagnostics, role)
    {
        resolved.assets.insert(key.to_string(), entry.asset_ref());
        resolved.stems.insert(key.to_string(), stem);
        resolved.discovered_roles.push(key.to_string());
    }
}

pub fn resolve_save_load_assets(
    game: &Game,
    ui_pack: Option<&UiPack>,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedSaveLoadAssets {
    let default_pack = SaveLoadPack::default();
    let pack = ui_pack
        .map(|pack| &pack.save_load)
        .unwrap_or(&default_pack);
    let pack_assets = &pack.assets;
    let scheme = TokenScheme::from_pack(pack_assets);
    let mut resolved = ResolvedSaveLoadAssets::default();

    // 1. Explicit title-pack selectors and stem+state-token synthesis.
    resolve_optional_string(
        game,
        pack_assets.bases.save.as_ref(),
        &mut resolved,
        diagnostics,
        "base.save",
    );
    resolve_optional_string(
        game,
        pack_assets.bases.load_normal.as_ref(),
        &mut resolved,
        diagnostics,
        "base.load_normal",
    );
    resolve_optional_string(
        game,
        pack_assets.bases.load_quick.as_ref(),
        &mut resolved,
        diagnostics,
        "base.load_quick",
    );
    resolve_optional_string(
        game,
        pack_assets.bases.load_auto.as_ref(),
        &mut resolved,
        diagnostics,
        "base.load_auto",
    );
    resolve_optional_string(
        game,
        pack_assets.dim_layer.primary.as_ref(),
        &mut resolved,
        diagnostics,
        "dim.primary",
    );
    resolve_optional_string(
        game,
        pack_assets.dim_layer.fallback.as_ref(),
        &mut resolved,
        diagnostics,
        "dim.fallback",
    );
    for (key, format) in [("dim.primary", "AP-2"), ("dim.fallback", "AP")] {
        older::keep_exact(game, &mut resolved, diagnostics, key, (format, 1280, 720));
    }
    for (family, selector) in [
        ("tab.normal", &pack_assets.tabs.normal),
        ("tab.quick", &pack_assets.tabs.quick),
        ("tab.auto", &pack_assets.tabs.auto),
    ] {
        apply_pack_family(
            game,
            &mut resolved,
            diagnostics,
            &scheme,
            selector,
            family,
            &["normal", "selected", "hover", "click"],
        );
    }
    for (widget, selector) in [
        ("prev", &pack_assets.page.prev),
        ("next", &pack_assets.page.next),
        ("display_button", &pack_assets.page.display_button),
        ("popup_button", &pack_assets.page.popup_button),
        ("popup_up", &pack_assets.page.popup_up),
        ("popup_down", &pack_assets.page.popup_down),
        ("slide", &pack_assets.page.slide),
    ] {
        let states: &[&str] = match widget {
            "prev" | "next" | "display_button" | "popup_up" | "popup_down" => {
                &["normal", "off", "hover", "click"]
            }
            "popup_button" => &["normal", "off", "hover", "click"],
            "slide" => &["normal", "click"],
            _ => &[],
        };
        apply_pack_family(
            game,
            &mut resolved,
            diagnostics,
            &scheme,
            selector,
            &format!("page.{widget}"),
            states,
        );
    }
    // The pointed-at disabled row is optional: a stem without it is silent.
    if let Some(stem) = pack_assets.page.popup_button.stem.as_deref()
        && !pack_assets.page.popup_button.states.contains_key("off_hover")
        && let Some(name) = scheme.synthesize(stem, "off_hover")
        && let Some(asset) =
            resolve_selector(game, &name, &mut Vec::new(), "page.popup_button.off_hover")
    {
        let key = "page.popup_button.off_hover".to_string();
        resolved.assets.insert(key.clone(), asset);
        resolved.override_roles.push(key);
    }
    for (name, selector) in &pack_assets.page.popup_saved_mark {
        resolve_optional_string(
            game,
            Some(selector),
            &mut resolved,
            diagnostics,
            &format!("page.popup_saved_mark.{name}"),
        );
    }
    resolve_optional_string(
        game,
        pack_assets.page.popup_bar.as_ref(),
        &mut resolved,
        diagnostics,
        "page.popup_bar",
    );
    resolve_optional_string(
        game,
        pack_assets.page.popup_new.as_ref(),
        &mut resolved,
        diagnostics,
        "page.popup_new",
    );
    for (digit, states) in &pack_assets.page.popup_digits {
        for (state, selector) in states {
            if let Some(asset) = resolve_selector(
                game,
                selector,
                diagnostics,
                &format!("page.popup_digits.{digit}.{state}"),
            ) {
                let key = format!("page.popup_digits.{digit}.{state}");
                resolved.assets.insert(key.clone(), asset);
                resolved.override_roles.push(key);
            }
        }
    }
    for (variant, selector) in [
        ("save", &pack_assets.card.save),
        ("load", &pack_assets.card.load),
    ] {
        apply_pack_family(
            game,
            &mut resolved,
            diagnostics,
            &scheme,
            selector,
            &format!("card.{variant}"),
            &["normal", "hover"],
        );
    }
    for (kind, variant_strings) in [
        ("nodata", &pack_assets.card.nodata),
        ("blank_thumbnail", &pack_assets.card.blank_thumbnail),
        ("new_badge", &pack_assets.card.new_badge),
        ("colon", &pack_assets.card.colon),
        ("slash", &pack_assets.card.slash),
    ] {
        resolve_optional_string(
            game,
            variant_strings.save.as_ref(),
            &mut resolved,
            diagnostics,
            &format!("card.{kind}.save"),
        );
        resolve_optional_string(
            game,
            variant_strings.load.as_ref(),
            &mut resolved,
            diagnostics,
            &format!("card.{kind}.load"),
        );
    }
    for (variant, digits) in [
        ("save", &pack_assets.card.slot_digits.save),
        ("load", &pack_assets.card.slot_digits.load),
    ] {
        apply_digit_array(
            game,
            &mut resolved,
            diagnostics,
            digits,
            &format!("card.slot_digits.{variant}"),
            1,
        );
    }
    for (variant, digits) in [
        ("save", &pack_assets.card.timestamp_digits.save),
        ("load", &pack_assets.card.timestamp_digits.load),
    ] {
        apply_digit_array(
            game,
            &mut resolved,
            diagnostics,
            digits,
            &format!("card.timestamp_digits.{variant}"),
            0,
        );
    }
    for (variant, selector) in [
        ("save", &pack_assets.card.delete_x.save),
        ("load", &pack_assets.card.delete_x.load),
    ] {
        apply_pack_family(
            game,
            &mut resolved,
            diagnostics,
            &scheme,
            selector,
            &format!("card.delete_x.{variant}"),
            &["normal", "off", "hover", "click"],
        );
    }
    apply_pack_family(
        game,
        &mut resolved,
        diagnostics,
        &scheme,
        &pack_assets.switch_buttons.to_save,
        "switch.to_save",
        &["normal", "off", "hover", "click"],
    );
    apply_pack_family(
        game,
        &mut resolved,
        diagnostics,
        &scheme,
        &pack_assets.switch_buttons.to_load,
        "switch.to_load",
        &["normal", "hover", "click"],
    );
    // Only the states a title has are asked for: the Save side's button has
    // no disabled one.
    for (role, selector, states) in [
        (
            "title.save",
            &pack_assets.title_button.save,
            &["normal", "hover", "click"][..],
        ),
        (
            "title.load",
            &pack_assets.title_button.load,
            &["normal", "off", "hover", "click"][..],
        ),
    ] {
        apply_pack_family(
            game,
            &mut resolved,
            diagnostics,
            &scheme,
            selector,
            role,
            states,
        );
    }
    for (role, selector) in [
        ("cancel.save", &pack_assets.cancel_button.save),
        ("cancel.load", &pack_assets.cancel_button.load),
    ] {
        apply_pack_family(
            game,
            &mut resolved,
            diagnostics,
            &scheme,
            selector,
            role,
            &["normal", "hover", "click"],
        );
    }
    for (role, selector) in [
        ("bulk_delete.save", &pack_assets.bulk_delete_button.save),
        ("bulk_delete.load", &pack_assets.bulk_delete_button.load),
    ] {
        apply_pack_family(
            game,
            &mut resolved,
            diagnostics,
            &scheme,
            selector,
            role,
            &["normal", "off", "hover", "click"],
        );
    }
    resolve_optional_string(
        game,
        pack_assets.confirm.frames.save.as_ref(),
        &mut resolved,
        diagnostics,
        "confirm.frame.save",
    );
    resolve_optional_string(
        game,
        pack_assets.confirm.frames.overwrite.as_ref(),
        &mut resolved,
        diagnostics,
        "confirm.frame.overwrite",
    );
    resolve_optional_string(
        game,
        pack_assets.confirm.frames.load.as_ref(),
        &mut resolved,
        diagnostics,
        "confirm.frame.load",
    );
    for role in crate::save_load::SAVE_LOAD_CONFIRM_BUTTON_KEYS {
        if let Some(selector) = pack_assets.confirm.buttons.get(role) {
            apply_pack_family(
                game,
                &mut resolved,
                diagnostics,
                &scheme,
                selector,
                &format!("confirm.button.{role}"),
                &["normal", "hover", "click"],
            );
        }
    }
    apply_digit_array(
        game,
        &mut resolved,
        diagnostics,
        &pack_assets.confirm.page_digits,
        "confirm.page_digits",
        0,
    );
    for (kind, digits) in [
        ("file_index_digits", &pack_assets.confirm.file_index_digits),
        ("file_page_digits", &pack_assets.confirm.file_page_digits),
        ("file_date_digits", &pack_assets.confirm.file_date_digits),
        ("file_time_digits", &pack_assets.confirm.file_time_digits),
    ] {
        let first = if kind == "file_index_digits" { 1 } else { 0 };
        for (variant, items) in [("save", &digits.save), ("load", &digits.load)] {
            apply_digit_array(
                game,
                &mut resolved,
                diagnostics,
                items,
                &format!("confirm.{kind}.{variant}"),
                first,
            );
        }
    }
    for variant in ["save", "load"] {
        for digit in 0..10 {
            let key = format!("confirm.file_date_digits.{variant}.{digit}");
            older::keep_exact(game, &mut resolved, diagnostics, &key, ("AP", 12, 17));
        }
    }
    for (kind, strings) in [
        ("slash", &pack_assets.confirm.slash),
        ("colon", &pack_assets.confirm.colon),
    ] {
        resolve_optional_string(
            game,
            strings.save.as_ref(),
            &mut resolved,
            diagnostics,
            &format!("confirm.{kind}.save"),
        );
        resolve_optional_string(
            game,
            strings.load.as_ref(),
            &mut resolved,
            diagnostics,
            &format!("confirm.{kind}.load"),
        );
    }
    resolve_optional_string(
        game,
        pack_assets.confirm.quick_badge.as_ref(),
        &mut resolved,
        diagnostics,
        "confirm.quick_badge",
    );
    resolve_optional_string(
        game,
        pack_assets.confirm.auto_badge.as_ref(),
        &mut resolved,
        diagnostics,
        "confirm.auto_badge",
    );
    for (role, selector) in &pack_assets.confirm.message_strips {
        resolve_optional_string(
            game,
            selector.as_ref(),
            &mut resolved,
            diagnostics,
            &format!("confirm.message_strip.{role}"),
        );
    }
    for (role, selector) in &pack_assets.confirm.delete_prompts {
        resolve_optional_string(
            game,
            selector.as_ref(),
            &mut resolved,
            diagnostics,
            &format!("confirm.delete_prompt.{role}"),
        );
    }
    resolve_optional_string(
        game,
        pack_assets.confirm.small_frame.as_ref(),
        &mut resolved,
        diagnostics,
        "confirm.small_frame",
    );
    resolve_optional_string(
        game,
        pack_assets.confirm.large_frame.as_ref(),
        &mut resolved,
        diagnostics,
        "confirm.large_frame",
    );
    for (role, selector) in [
        ("confirm.yes", &pack_assets.confirm.yes),
        ("confirm.no", &pack_assets.confirm.no),
    ] {
        apply_pack_family(
            game,
            &mut resolved,
            diagnostics,
            &scheme,
            selector,
            role,
            &["normal", "hover", "click"],
        );
    }

    // 2. Deterministic vrm.arc geometry/alpha/state-cluster discovery.
    let entries = index_vrm_images(
        game,
        diagnostics,
        // Save/load UI assets are plain entries; encrypted entries (gallery
        // thumbnails etc.) are not silently treated as UI art.
        true,
        "save_load.compressed_header_extract_failed",
        "save/load",
    );
    let prefix = match &pack_assets.load_variant_prefix {
        PrefixOverride::Discover => detect_load_prefix(&entries, diagnostics),
        PrefixOverride::Disabled => {
            resolved.load_prefix_disabled = true;
            None
        }
        PrefixOverride::Explicit(prefix) => Some(prefix.clone()),
    };
    resolved.load_prefix = prefix.clone();
    let prefix_ref = prefix.as_deref();

    // Dim layer: uniform-alpha full-screen AP-2 (preferred) / legacy AP.
    if !resolved.assets.contains_key("dim.primary") {
        let mut uniform: Vec<&IndexedImage> = Vec::new();
        for entry in &entries {
            if entry.format == "AP-2"
                && entry.positioned
                && entry.origin_x == 0
                && entry.origin_y == 0
                && entry.width == 1280
                && entry.height == 720
            {
                if let Some((_, _, _, distinct)) = alpha_stats(game, entry) {
                    if distinct == 1 {
                        uniform.push(entry);
                    }
                }
            }
        }
        if uniform.len() == 1 {
            resolved
                .assets
                .insert("dim.primary".into(), uniform[0].asset_ref());
            resolved.discovered_roles.push("dim.primary".into());
        } else if uniform.len() > 1 {
            // Prefer uniform alpha 161 when uniquely present.
            let preferred: Vec<&IndexedImage> = uniform
                .iter()
                .copied()
                .filter(|entry| {
                    alpha_stats(game, entry)
                        .is_some_and(|(dominant, _, _, _)| dominant == 161)
                })
                .collect();
            if preferred.len() == 1 {
                resolved
                    .assets
                    .insert("dim.primary".into(), preferred[0].asset_ref());
                resolved.discovered_roles.push("dim.primary".into());
            } else {
                resolved.ambiguous_roles.push("dim.primary".into());
                push_diag(
                    diagnostics,
                    "warning",
                    "save_load.dim_layer_ambiguous",
                    format!(
                        "role dim.primary: {} uniform-alpha AP-2 full-screen candidates; unresolved without pack selector",
                        uniform.len()
                    ),
                );
            }
        }
    }
    if !resolved.assets.contains_key("dim.fallback") {
        let fallback_candidates: Vec<&IndexedImage> = entries
            .iter()
            .filter(|entry| {
                entry.format == "AP" && !entry.positioned && entry.width == 1280 && entry.height == 720
            })
            .collect();
        if fallback_candidates.len() == 1 {
            resolved.assets.insert(
                "dim.fallback".into(),
                fallback_candidates[0].asset_ref(),
            );
            resolved.discovered_roles.push("dim.fallback".into());
        }
    }

    // Tabs (Load only). Unique geometry-to-state mapping.
    let tab_rows: [(&str, i32, i32, i32, i32); 3] = [
        ("tab.normal", 176, 166, 169, 169),
        ("tab.quick", 299, 289, 292, 292),
        ("tab.auto", 422, 412, 415, 415),
    ];
    for (family_key, normal_y, selected_y, hover_y, click_y) in tab_rows {
        let geom: Vec<(Geometry, &str)> = vec![
            (Geometry::ap2(Rect::new(0, normal_y, 119, 85)), "normal"),
            (Geometry::ap2(Rect::new(0, selected_y, 131, 105)), "selected"),
            (Geometry::ap2(Rect::new(0, hover_y, 128, 99)), "hover"),
            (Geometry::ap2(Rect::new(0, click_y, 128, 96)), "click"),
        ];
        let states = ["normal", "selected", "hover", "click"];
        if states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("{family_key}.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &geom,
                &states,
                FamilyVariant::Save,
                prefix_ref,
                &scheme,
                diagnostics,
                family_key,
            );
            let (found, base) = if found.is_empty() {
                discover_state_family(
                    &entries,
                    &geom,
                    &states,
                    FamilyVariant::Load,
                    prefix_ref,
                    &scheme,
                    diagnostics,
                    family_key,
                )
            } else {
                (found, base)
            };
            insert_state_family(&mut resolved, family_key, found, base, diagnostics, family_key);
        }
    }

    // Page prev/next and display button.
    for (key, rect) in [
        ("page.prev", SAVE_LOAD_PAGE_PREV_RECT),
        ("page.next", SAVE_LOAD_PAGE_NEXT_RECT),
    ] {
        let geom = vec![
            (Geometry::ap2(rect), "normal"),
            (Geometry::ap2(rect), "off"),
            (Geometry::ap2(rect), "hover"),
            (Geometry::ap2(rect), "click"),
        ];
        let states = ["normal", "off", "hover", "click"];
        if states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("{key}.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &geom,
                &states,
                FamilyVariant::Save,
                prefix_ref,
                &scheme,
                diagnostics,
                key,
            );
            let (found, base) = if found.is_empty() {
                discover_state_family(
                    &entries,
                    &geom,
                    &states,
                    FamilyVariant::Load,
                    prefix_ref,
                    &scheme,
                    diagnostics,
                    key,
                )
            } else {
                (found, base)
            };
            insert_state_family(&mut resolved, key, found, base, diagnostics, key);
        }
    }
    {
        let geom = vec![
            (Geometry::ap2(Rect::new(1036, 114, 170, 67)), "normal"),
            (Geometry::ap2(Rect::new(1036, 114, 170, 66)), "off"),
            (Geometry::ap2(Rect::new(1033, 111, 176, 73)), "hover"),
            (Geometry::ap2(Rect::new(1031, 110, 179, 72)), "click"),
        ];
        let states = ["normal", "off", "hover", "click"];
        if states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("page.display_button.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &geom,
                &states,
                FamilyVariant::Save,
                prefix_ref,
                &scheme,
                diagnostics,
                "page.display_button",
            );
            let (found, base) = if found.is_empty() {
                discover_state_family(
                    &entries,
                    &geom,
                    &states,
                    FamilyVariant::Load,
                    prefix_ref,
                    &scheme,
                    diagnostics,
                    "page.display_button",
                )
            } else {
                (found, base)
            };
            insert_state_family(
                &mut resolved,
                "page.display_button",
                found,
                base,
                diagnostics,
                "page.display_button",
            );
        }
    }

    // Popup assets (legacy AP). A role the pack filled is not searched for,
    // so it cannot be reported as ambiguous.
    for (role, geometry) in [
        ("page.popup_bar", Geometry::ap(25, 398)),
        ("page.popup_new", Geometry::ap(41, 30)),
    ] {
        discover_single_into_variant(
            &entries,
            &mut resolved,
            diagnostics,
            geometry,
            FamilyVariant::Any,
            prefix_ref,
            role,
            role,
        );
    }
    // The saved-page marks go by name; a title without them is not reported.
    for (name, stem) in [("normal", "ノーマル＊"), ("current", "タゲ＊")] {
        let key = format!("page.popup_saved_mark.{name}");
        if resolved.assets.contains_key(&key) {
            continue;
        }
        if let Some(entry) = entries.iter().find(|entry| entry.stem == stem) {
            resolved.assets.insert(key.clone(), entry.asset_ref());
            resolved.stems.insert(key.clone(), stem.to_string());
            resolved.discovered_roles.push(key);
        }
    }
    {
        let geom = vec![
            (Geometry::ap(25, 51), "normal"),
            (Geometry::ap(25, 51), "click"),
        ];
        let states = ["normal", "click"];
        if states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("page.slide.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &geom,
                &states,
                FamilyVariant::Any,
                prefix_ref,
                &scheme,
                diagnostics,
                "page.slide",
            );
            insert_state_family(&mut resolved, "page.slide", found, base, diagnostics, "page.slide");
        }
    }
    {
        let geom: Vec<(Geometry, &str)> = ["normal", "off", "hover", "click", "off_hover"]
            .into_iter()
            .map(|s| (Geometry::ap(170, 33), s))
            .collect();
        let states = ["normal", "off", "hover", "click", "off_hover"];
        if states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("page.popup_button.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &geom,
                &states,
                FamilyVariant::Any,
                prefix_ref,
                &scheme,
                diagnostics,
                "page.popup_button",
            );
            insert_state_family(
                &mut resolved,
                "page.popup_button",
                found,
                base,
                diagnostics,
                "page.popup_button",
            );
        }
    }
    for (role, hint) in [("page.popup_up", "up"), ("page.popup_down", "down")] {
        let states = ["normal", "off", "hover", "click"];
        let geom: Vec<(Geometry, &str)> = states
            .iter()
            .map(|state| (Geometry::ap(170, 35), *state))
            .collect();
        if states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("{role}.{state}")))
        {
            let _ = hint;
            let (found, base) = discover_state_family(
                &entries,
                &geom,
                &states,
                FamilyVariant::Any,
                prefix_ref,
                &scheme,
                diagnostics,
                role,
            );
            if found.is_empty() {
                resolved.unresolved_roles.push(role.to_string());
            }
            insert_state_family(&mut resolved, role, found, base, diagnostics, role);
        }
    }
    let popup_digits_missing = ('0'..='9').any(|digit| {
        ["normal", "hover", "click"].iter().any(|state| {
            !resolved
                .assets
                .contains_key(&format!("page.popup_digits.{digit}.{state}"))
        })
    });
    if popup_digits_missing
        && let Some((_, digits)) = discover_digit_family(
            &entries,
            Geometry::ap(13, 24),
            &['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'],
            &["normal", "hover", "click"],
            FamilyVariant::Any,
            prefix_ref,
            &scheme,
            diagnostics,
            "page.popup_digits",
        )
    {
        for (digit, by_state) in digits {
            for (state, entry) in by_state {
                let key = format!("page.popup_digits.{digit}.{state}");
                resolved.assets.entry(key).or_insert_with(|| {
                    resolved.discovered_roles.push("page.popup_digits".into());
                    entry.asset_ref()
                });
            }
        }
    }

    // Card frame and legacy card art save/load variant pairs.
    for (variant, fam_variant, family_key) in [
        ("save", FamilyVariant::Save, "card.save"),
        ("load", FamilyVariant::Load, "card.load"),
    ] {
        let geom = vec![
            (Geometry::ap(259, 194), "normal"),
            (Geometry::ap(259, 194), "hover"),
        ];
        let states = ["normal", "hover"];
        if states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("{family_key}.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &geom,
                &states,
                fam_variant,
                prefix_ref,
                &scheme,
                diagnostics,
                family_key,
            );
            insert_state_family(&mut resolved, family_key, found, base, diagnostics, family_key);
        }
        let _ = variant;
    }
    for (kind, geometry) in [
        ("nodata", Geometry::ap(236, 133)),
        ("blank_thumbnail", Geometry::bmp(294, 166)),
        ("new_badge", Geometry::ap(60, 37)),
        ("colon", Geometry::ap(4, 14)),
        ("slash", Geometry::ap(6, 19)),
    ] {
        discover_single_into_variant(
            &entries,
            &mut resolved,
            diagnostics,
            geometry,
            FamilyVariant::Save,
            prefix_ref,
            &format!("card.{kind}.save"),
            &format!("card.{kind}.save"),
        );
        discover_single_into_variant(
            &entries,
            &mut resolved,
            diagnostics,
            geometry,
            FamilyVariant::Load,
            prefix_ref,
            &format!("card.{kind}.load"),
            &format!("card.{kind}.load"),
        );
    }
    let slot_digits = ['1', '2', '3', '4', '5', '6', '7', '8'];
    for (variant, fam_variant) in [
        ("save", FamilyVariant::Save),
        ("load", FamilyVariant::Load),
    ] {
        let key_prefix = format!("card.slot_digits.{variant}");
        if slot_digits
            .iter()
            .all(|digit| !resolved.assets.contains_key(&format!("{key_prefix}.{digit}")))
        {
            if let Some(found) = discover_digit_family(
                &entries,
                Geometry::ap(15, 17),
                &slot_digits,
                &[],
                fam_variant,
                prefix_ref,
                &scheme,
                diagnostics,
                &key_prefix,
            ) {
                insert_digit_family(&mut resolved, &key_prefix, &slot_digits, &found);
            }
        }
    }
    let timestamp_digits = ['0', '1', '2', '3', '4', '5', '6', '7', '8', '9'];
    for (variant, fam_variant) in [
        ("save", FamilyVariant::Save),
        ("load", FamilyVariant::Load),
    ] {
        let key_prefix = format!("card.timestamp_digits.{variant}");
        if timestamp_digits
            .iter()
            .all(|digit| !resolved.assets.contains_key(&format!("{key_prefix}.{digit}")))
        {
            if let Some(found) = discover_digit_family(
                &entries,
                Geometry::ap(10, 18),
                &timestamp_digits,
                &[],
                fam_variant,
                prefix_ref,
                &scheme,
                diagnostics,
                &key_prefix,
            ) {
                insert_digit_family(&mut resolved, &key_prefix, &timestamp_digits, &found);
            }
        }
    }
    for (variant, fam_variant) in [
        ("save", FamilyVariant::Save),
        ("load", FamilyVariant::Load),
    ] {
        let family_key = format!("card.delete_x.{variant}");
        let geom: Vec<(Geometry, &str)> = ["normal", "off", "hover", "click"]
            .into_iter()
            .map(|s| (Geometry::ap(24, 21), s))
            .collect();
        let states = ["normal", "off", "hover", "click"];
        if states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("{family_key}.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &geom,
                &states,
                fam_variant,
                prefix_ref,
                &scheme,
                diagnostics,
                &family_key,
            );
            insert_state_family(&mut resolved, &family_key, found, base, diagnostics, &family_key);
        }
    }

    // Switch families: destination-save has off state, destination-load has
    // three states (normal/hover/click). Group all state families at geometry.
    {
        let geom: Vec<(Geometry, &str)> = vec![
            (Geometry::ap2(Rect::new(12, 634, 263, 77)), "normal"),
            (Geometry::ap2(Rect::new(12, 634, 263, 77)), "off"),
            (Geometry::ap2(Rect::new(7, 629, 273, 87)), "hover"),
            (Geometry::ap2(Rect::new(7, 629, 273, 84)), "click"),
        ];
        let states = ["normal", "off", "hover", "click"];
        let has_any = states.iter().any(|state| {
            resolved.assets.contains_key(&format!("switch.to_save.{state}"))
                || resolved.assets.contains_key(&format!("switch.to_load.{state}"))
        });
        if !has_any {
            let groups = discover_state_groups(
                &entries,
                &geom,
                &states,
                prefix_ref,
                FamilyVariant::Save,
                &scheme,
            );
            let groups = if groups.is_empty() {
                discover_state_groups(
                    &entries,
                    &geom,
                    &states,
                    prefix_ref,
                    FamilyVariant::Load,
                    &scheme,
                )
            } else {
                groups
            };
            let mut with_off: Vec<(String, BTreeMap<String, IndexedImage>)> = Vec::new();
            let mut without_off: Vec<(String, BTreeMap<String, IndexedImage>)> = Vec::new();
            for (base, map) in groups {
                if map.contains_key("off") {
                    with_off.push((base, map));
                } else {
                    without_off.push((base, map));
                }
            }
            if with_off.len() == 1 {
                let (base, map) = with_off.remove(0);
                for (state, entry) in &map {
                    resolved.assets.insert(
                        format!("switch.to_save.{state}"),
                        entry.asset_ref(),
                    );
                }
                resolved.stems.insert("switch.to_save".into(), base);
                resolved.discovered_roles.push("switch.to_save".into());
            } else if with_off.len() > 1 {
                resolved.ambiguous_roles.push("switch.to_save".into());
                push_diag(
                    diagnostics,
                    "warning",
                    "save_load.family_ambiguous",
                    format!(
                        "role switch.to_save: {} state families contain an off state; unresolved",
                        with_off.len()
                    ),
                );
            }
            if without_off.len() == 1 {
                let (base, map) = without_off.remove(0);
                for (state, entry) in &map {
                    resolved.assets.insert(
                        format!("switch.to_load.{state}"),
                        entry.asset_ref(),
                    );
                }
                resolved.stems.insert("switch.to_load".into(), base);
                resolved.discovered_roles.push("switch.to_load".into());
            } else if without_off.len() > 1 {
                resolved.ambiguous_roles.push("switch.to_load".into());
                push_diag(
                    diagnostics,
                    "warning",
                    "save_load.family_ambiguous",
                    format!(
                        "role switch.to_load: {} three-state families; unresolved",
                        without_off.len()
                    ),
                );
            }
        }
    }

    // Title / cancel / bulk-delete save and L-prefixed load twins.
    for (variant, fam_variant) in [
        ("save", FamilyVariant::Save),
        ("load", FamilyVariant::Load),
    ] {
        let title_geom = vec![
            (Geometry::ap2(Rect::new(489, 634, 227, 77)), "normal"),
            (Geometry::ap2(Rect::new(489, 634, 227, 77)), "off"),
            (Geometry::ap2(Rect::new(484, 629, 237, 87)), "hover"),
            (Geometry::ap2(Rect::new(484, 629, 236, 83)), "click"),
        ];
        let title_key = format!("title.{variant}");
        let title_states = ["normal", "off", "hover", "click"];
        if title_states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("{title_key}.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &title_geom,
                &title_states,
                fam_variant,
                prefix_ref,
                &scheme,
                diagnostics,
                &title_key,
            );
            insert_state_family(&mut resolved, &title_key, found, base, diagnostics, &title_key);
        }
        let cancel_key = format!("cancel.{variant}");
        let cancel_geom = vec![
            (Geometry::ap2(Rect::new(745, 634, 190, 77)), "normal"),
            (Geometry::ap2(Rect::new(740, 629, 200, 87)), "hover"),
            (Geometry::ap2(Rect::new(740, 629, 200, 84)), "click"),
        ];
        let cancel_states = ["normal", "hover", "click"];
        if cancel_states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("{cancel_key}.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &cancel_geom,
                &cancel_states,
                fam_variant,
                prefix_ref,
                &scheme,
                diagnostics,
                &cancel_key,
            );
            insert_state_family(&mut resolved, &cancel_key, found, base, diagnostics, &cancel_key);
        }
        let bulk_key = format!("bulk_delete.{variant}");
        let bulk_geom = vec![
            (Geometry::ap2(Rect::new(1046, 664, 154, 48)), "normal"),
            (Geometry::ap2(Rect::new(1046, 664, 154, 48)), "off"),
            (Geometry::ap2(Rect::new(1043, 661, 160, 54)), "hover"),
            (Geometry::ap2(Rect::new(1039, 657, 168, 59)), "click"),
        ];
        let bulk_states = ["normal", "off", "hover", "click"];
        if bulk_states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("{bulk_key}.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &bulk_geom,
                &bulk_states,
                fam_variant,
                prefix_ref,
                &scheme,
                diagnostics,
                &bulk_key,
            );
            insert_state_family(&mut resolved, &bulk_key, found, base, diagnostics, &bulk_key);
        }
    }

    // Page header digits (legacy AP 18x35).
    {
        let key_prefix = "page.header_digits";
        if timestamp_digits
            .iter()
            .all(|digit| !resolved.assets.contains_key(&format!("{key_prefix}.{digit}")))
        {
            let found = discover_digit_family(
                &entries,
                Geometry::ap(18, 35),
                &timestamp_digits,
                &[],
                FamilyVariant::Save,
                prefix_ref,
                &scheme,
                diagnostics,
                key_prefix,
            )
            .or_else(|| {
                discover_digit_family(
                    &entries,
                    Geometry::ap(18, 35),
                    &timestamp_digits,
                    &[],
                    FamilyVariant::Load,
                    prefix_ref,
                    &scheme,
                    diagnostics,
                    key_prefix,
                )
            });
            if let Some(found) = found {
                insert_digit_family(&mut resolved, key_prefix, &timestamp_digits, &found);
            }
        }
    }

    // Confirmation buttons (200x47 at left/right) then frames (3 x 556x413).
    for (rect, left_key, right_key) in [
        (
            Rect::new(434, 458, 200, 47),
            "save_confirm",
            "load_confirm",
        ),
        (
            Rect::new(666, 458, 200, 47),
            "save_cancel",
            "load_cancel",
        ),
    ] {
        let _ = (left_key, right_key);
        let geom = vec![
            (Geometry::ap2(rect), "normal"),
            (Geometry::ap2(rect), "hover"),
            (Geometry::ap2(rect), "click"),
        ];
        let states = ["normal", "hover", "click"];
        let save_role = if rect.x == 434 {
            "save_confirm"
        } else {
            "save_cancel"
        };
        let load_role = if rect.x == 434 {
            "load_confirm"
        } else {
            "load_cancel"
        };
        for (role, fam_variant) in [
            (save_role, FamilyVariant::Save),
            (load_role, FamilyVariant::Load),
        ] {
            let family_key = format!("confirm.button.{role}");
            if states
                .iter()
                .all(|state| !resolved.assets.contains_key(&format!("{family_key}.{state}")))
            {
                let (found, base) = discover_state_family(
                    &entries,
                    &geom,
                    &states,
                    fam_variant,
                    prefix_ref,
                    &scheme,
                    diagnostics,
                    &family_key,
                );
                insert_state_family(
                    &mut resolved,
                    &family_key,
                    found,
                    base,
                    diagnostics,
                    &family_key,
                );
            }
        }
    }
    {
        let frame_geom = Geometry::ap2(SAVE_LOAD_CONFIRM_FRAME_RECT);
        let mut candidates: Vec<&IndexedImage> = entries
            .iter()
            .filter(|entry| frame_geom.matches(entry))
            .filter(|entry| {
                !resolved
                    .assets
                    .values()
                    .any(|asset| asset.label() == entry.name)
            })
            .collect();
        // Deterministic lexicographic order only for candidate presentation;
        // assignment is by unique name affinity, never by archive order.
        candidates.sort_by(|a, b| a.stem.cmp(&b.stem));
        let save_anchors: Vec<String> = resolved
            .stems
            .iter()
            .filter(|(key, _)| {
                key.starts_with("confirm.button.save")
                    || key.starts_with("title.save")
                    || key.starts_with("cancel.save")
                    || key.starts_with("bulk_delete.save")
                    || key.starts_with("switch.to_save")
            })
            .map(|(_, stem)| stem.clone())
            .collect();
        let load_anchors: Vec<String> = resolved
            .stems
            .iter()
            .filter(|(key, _)| {
                key.starts_with("confirm.button.load")
                    || key.starts_with("title.load")
                    || key.starts_with("cancel.load")
                    || key.starts_with("bulk_delete.load")
                    || key.starts_with("switch.to_load")
            })
            .map(|(_, stem)| stem.clone())
            .collect();
        let score_frame = |entry: &IndexedImage, anchors: &[String]| -> usize {
            anchors
                .iter()
                .map(|anchor| lcs_len(&entry.stem, anchor))
                .max()
                .unwrap_or(0)
        };
        let mut assigned: BTreeSet<(usize, usize)> = BTreeSet::new();
        for role in ["save", "load"] {
            if resolved
                .assets
                .contains_key(&format!("confirm.frame.{role}"))
            {
                continue;
            }
            let anchors = if role == "save" {
                &save_anchors
            } else {
                &load_anchors
            };
            if anchors.is_empty() {
                continue;
            }
            let scored: Vec<(usize, &IndexedImage)> = candidates
                .iter()
                .filter(|entry| {
                    !assigned.contains(&(entry.archive_index, entry.entry_index))
                })
                .map(|entry| (score_frame(entry, anchors), *entry))
                .collect();
            let max = scored.iter().map(|(score, _)| *score).max().unwrap_or(0);
            if max < 2 {
                continue;
            }
            let top: Vec<&IndexedImage> = scored
                .iter()
                .filter(|(score, _)| *score == max)
                .map(|(_, entry)| *entry)
                .collect();
            if top.len() == 1 {
                resolved.assets.insert(
                    format!("confirm.frame.{role}"),
                    top[0].asset_ref(),
                );
                resolved
                    .stems
                    .insert(format!("confirm.frame.{role}"), top[0].stem.clone());
                resolved
                    .discovered_roles
                    .push(format!("confirm.frame.{role}"));
                assigned.insert((top[0].archive_index, top[0].entry_index));
            } else {
                resolved.ambiguous_roles.push(format!("confirm.frame.{role}"));
                push_diag(
                    diagnostics,
                    "warning",
                    "save_load.frame_ambiguous",
                    format!(
                        "role confirm.frame.{role}: {} frames tie name affinity {max}; unresolved",
                        top.len()
                    ),
                );
            }
        }
        if !resolved.assets.contains_key("confirm.frame.overwrite") {
            let leftover: Vec<&IndexedImage> = candidates
                .iter()
                .copied()
                .filter(|entry| {
                    !assigned.contains(&(entry.archive_index, entry.entry_index))
                        && !resolved.assets.values().any(|a| a.label() == entry.name)
                })
                .collect();
            if leftover.len() == 1 {
                resolved.assets.insert(
                    "confirm.frame.overwrite".into(),
                    leftover[0].asset_ref(),
                );
                resolved
                    .stems
                    .insert("confirm.frame.overwrite".into(), leftover[0].stem.clone());
                resolved
                    .discovered_roles
                    .push("confirm.frame.overwrite".into());
            } else if leftover.len() > 1 {
                resolved.ambiguous_roles.push("confirm.frame.overwrite".into());
                push_diag(
                    diagnostics,
                    "warning",
                    "save_load.frame_ambiguous",
                    format!(
                        "role confirm.frame.overwrite: {} unassigned 556x413 frames; unresolved without pack selector",
                        leftover.len()
                    ),
                );
            }
        }
    }

    // Confirmation glyph sets (legacy AP, save/L twins).
    for (variant, fam_variant) in [
        ("save", FamilyVariant::Save),
        ("load", FamilyVariant::Load),
    ] {
        for (kind, geometry, digits, first) in [
            (
                "file_index_digits",
                Geometry::ap(22, 34),
                &slot_digits[..],
                1,
            ),
            (
                "file_page_digits",
                Geometry::ap(20, 28),
                &timestamp_digits[..],
                0,
            ),
            (
                "file_date_digits",
                Geometry::ap(12, 17),
                &timestamp_digits[..],
                0,
            ),
            (
                "file_time_digits",
                Geometry::ap(16, 23),
                &timestamp_digits[..],
                0,
            ),
        ] {
            let key_prefix = format!("confirm.{kind}.{variant}");
            if digits
                .iter()
                .all(|digit| !resolved.assets.contains_key(&format!("{key_prefix}.{digit}")))
            {
                if let Some(found) = discover_digit_family(
                    &entries,
                    geometry,
                    digits,
                    &[],
                    fam_variant,
                    prefix_ref,
                    &scheme,
                    diagnostics,
                    &key_prefix,
                ) {
                    for (digit, by_state) in &found.1 {
                        if let Some((_, entry)) = by_state.iter().next() {
                            let digit_value = digit.to_digit(10).unwrap_or(0) as usize;
                            if digit_value >= first && digit_value < first + digits.len() {
                                resolved.assets.insert(
                                    format!("{key_prefix}.{digit}"),
                                    entry.asset_ref(),
                                );
                            }
                        }
                    }
                    resolved.discovered_roles.push(key_prefix);
                }
            }
        }
        for (kind, geometry) in [
            ("slash", Geometry::ap(10, 20)),
            ("colon", Geometry::ap(5, 17)),
        ] {
            discover_single_into_variant(
                &entries,
                &mut resolved,
                diagnostics,
                geometry,
                fam_variant,
                prefix_ref,
                &format!("confirm.{kind}.{variant}"),
                &format!("confirm.{kind}.{variant}"),
            );
        }
    }
    {
        let key_prefix = "confirm.page_digits";
        if timestamp_digits
            .iter()
            .all(|digit| !resolved.assets.contains_key(&format!("{key_prefix}.{digit}")))
        {
            let found = discover_digit_family(
                &entries,
                Geometry::ap(18, 26),
                &timestamp_digits,
                &[],
                FamilyVariant::Save,
                prefix_ref,
                &scheme,
                diagnostics,
                key_prefix,
            )
            .or_else(|| {
                discover_digit_family(
                    &entries,
                    Geometry::ap(18, 26),
                    &timestamp_digits,
                    &[],
                    FamilyVariant::Load,
                    prefix_ref,
                    &scheme,
                    diagnostics,
                    key_prefix,
                )
            });
            if let Some((_, digits)) = found {
                for (digit, by_state) in digits {
                    if let Some((_, entry)) = by_state.iter().next() {
                        resolved.assets.insert(
                            format!("{key_prefix}.{digit}"),
                            entry.asset_ref(),
                        );
                        resolved.discovered_roles.push(key_prefix.into());
                    }
                }
            }
        }
    }

    // Quick/auto confirmation badge images (two 100x37 @501,189 entries).
    {
        let geometry = Geometry::ap2(SAVE_LOAD_QUICK_BADGE_RECT);
        let candidates: Vec<&IndexedImage> = entries
            .iter()
            .filter(|entry| geometry.matches(entry))
            .filter(|entry| {
                !resolved
                    .assets
                    .values()
                    .any(|asset| asset.label() == entry.name)
            })
            .collect();
        let quick_anchor = resolved
            .stems
            .get("tab.quick")
            .or_else(|| resolved.stems.get("base.load_quick"))
            .cloned();
        let auto_anchor = resolved
            .stems
            .get("tab.auto")
            .or_else(|| resolved.stems.get("base.load_auto"))
            .cloned();
        if candidates.len() >= 1 {
            for (_role, key, anchor) in [
                ("quick", "confirm.quick_badge", quick_anchor),
                ("auto", "confirm.auto_badge", auto_anchor),
            ] {
                if resolved.assets.contains_key(key) {
                    continue;
                }
                let Some(anchor) = anchor else {
                    continue;
                };
                let scored: Vec<(usize, &IndexedImage)> = candidates
                    .iter()
                    .filter(|entry| {
                        !resolved.assets.values().any(|a| a.label() == entry.name)
                    })
                    .map(|entry| (lcs_len(&entry.stem, &anchor), *entry))
                    .collect();
                let max = scored.iter().map(|(score, _)| *score).max().unwrap_or(0);
                if max < 2 {
                    continue;
                }
                let top: Vec<&IndexedImage> = scored
                    .iter()
                    .filter(|(score, _)| *score == max)
                    .map(|(_, entry)| *entry)
                    .collect();
                if top.len() == 1 {
                    resolved.assets.insert(key.into(), top[0].asset_ref());
                    resolved.discovered_roles.push(key.into());
                } else {
                    resolved.ambiguous_roles.push(key.into());
                    push_diag(
                        diagnostics,
                        "warning",
                        "save_load.badge_ambiguous",
                        format!(
                            "role {key}: {} quick/auto badge candidates tie affinity {max}; unresolved",
                            top.len()
                        ),
                    );
                }
            }
        }
    }

    // Prompt strips and generic frames by exact AP-2 rectangles.
    for (role, rect) in [
        ("confirm.message_strip.quick_save", Rect::new(480, 315, 318, 31)),
        ("confirm.message_strip.quick_load", Rect::new(480, 316, 318, 30)),
        ("confirm.message_strip.title", Rect::new(492, 316, 293, 30)),
        (
            "confirm.message_strip.initial_settings",
            Rect::new(489, 316, 295, 30),
        ),
        ("confirm.message_strip.exit", Rect::new(491, 315, 294, 31)),
        ("confirm.message_strip.char_select", Rect::new(494, 327, 314, 26)),
        ("confirm.delete_prompt.page_slot", Rect::new(366, 281, 560, 65)),
        ("confirm.delete_prompt.page_all", Rect::new(366, 281, 576, 65)),
        ("confirm.delete_prompt.quick_all", Rect::new(332, 281, 616, 65)),
        ("confirm.delete_prompt.auto_all", Rect::new(350, 281, 578, 65)),
        ("confirm.small_frame", SAVE_LOAD_SMALL_FRAME_RECT),
        ("confirm.large_frame", SAVE_LOAD_LARGE_FRAME_RECT),
    ] {
        discover_single_into_variant(
            &entries,
            &mut resolved,
            diagnostics,
            Geometry::ap2(rect),
            FamilyVariant::Any,
            prefix_ref,
            role,
            role,
        );
    }

    // Yes/no buttons.
    for (role, rect) in [
        ("confirm.yes", SAVE_LOAD_YES_RECT),
        ("confirm.no", SAVE_LOAD_NO_RECT),
    ] {
        let geom = vec![
            (Geometry::ap2(rect), "normal"),
            (Geometry::ap2(rect), "hover"),
            (Geometry::ap2(rect), "click"),
        ];
        let states = ["normal", "hover", "click"];
        if states
            .iter()
            .all(|state| !resolved.assets.contains_key(&format!("{role}.{state}")))
        {
            let (found, base) = discover_state_family(
                &entries,
                &geom,
                &states,
                FamilyVariant::Save,
                prefix_ref,
                &scheme,
                diagnostics,
                role,
            );
            let (found, base) = if found.is_empty() {
                discover_state_family(
                    &entries,
                    &geom,
                    &states,
                    FamilyVariant::Load,
                    prefix_ref,
                    &scheme,
                    diagnostics,
                    role,
                )
            } else {
                (found, base)
            };
            insert_state_family(&mut resolved, role, found, base, diagnostics, role);
        }
    }

    // Chrome bases last so name-affinity anchors are already resolved.
    let chrome_entries = alpha_classify_chrome_bases(game, &entries);
    assign_chrome_bases(game, &chrome_entries, &mut resolved, diagnostics);

    add_page_list_twins(game, &mut resolved);

    // Record role-level unresolved diagnostics (one per essential family).

    let families: [(&str, Vec<String>); 24] = [
        ("base.save", vec!["base.save".into()]),
        ("base.load_normal", vec!["base.load_normal".into()]),
        ("base.load_quick", vec!["base.load_quick".into()]),
        ("base.load_auto", vec!["base.load_auto".into()]),
        (
            "tab.normal",
            ["normal", "selected", "hover", "click"]
                .iter()
                .map(|s| tab_role_key("normal", s))
                .collect(),
        ),
        (
            "page.prev",
            ["normal", "off", "hover", "click"]
                .iter()
                .map(|s| page_role_key("prev", s))
                .collect(),
        ),
        (
            "page.next",
            ["normal", "off", "hover", "click"]
                .iter()
                .map(|s| page_role_key("next", s))
                .collect(),
        ),
        (
            "card.save",
            vec![card_role_key("save", "normal")],
        ),
        (
            "card.load",
            vec![card_role_key("load", "normal")],
        ),
        ("card.nodata.save", vec!["card.nodata.save".into()]),
        ("card.new_badge.save", vec!["card.new_badge.save".into()]),
        (
            "card.delete_x.save",
            vec!["card.delete_x.save.normal".into()],
        ),
        ("card.slot_digits.save", vec!["card.slot_digits.save.1".into()]),
        (
            "card.timestamp_digits.save",
            vec!["card.timestamp_digits.save.0".into()],
        ),
        ("confirm.frame.save", vec!["confirm.frame.save".into()]),
        ("confirm.frame.overwrite", vec!["confirm.frame.overwrite".into()]),
        ("confirm.frame.load", vec!["confirm.frame.load".into()]),
        (
            "confirm.button.save_confirm",
            vec!["confirm.button.save_confirm.normal".into()],
        ),
        ("confirm.yes", vec!["confirm.yes.normal".into()]),
        ("switch.to_save", vec!["switch.to_save.normal".into()]),
        ("switch.to_load", vec!["switch.to_load.normal".into()]),
        ("title.save", vec!["title.save.normal".into()]),
        ("cancel.save", vec!["cancel.save.normal".into()]),
        ("bulk_delete.save", vec!["bulk_delete.save.normal".into()]),
    ];
    for (family, keys) in families {
        let resolved_any = keys.iter().any(|key| resolved.assets.contains_key(key));
        if !resolved_any
            && !resolved.unresolved_roles.iter().any(|r| r == family)
            && !resolved.ambiguous_roles.iter().any(|r| r == family)
        {
            resolved.unresolved_roles.push(family.to_string());
        }
    }
    for role in &resolved.unresolved_roles.clone() {
        push_diag(
            diagnostics,
            "warning",
            "save_load.role_unresolved",
            format!(
                "save/load role {role:?} unresolved; using clean-room fallback with interaction preserved"
            ),
        );
    }
    resolved
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLoadSlotView {
    pub slot: u32,
    pub exists: bool,
    pub error: Option<String>,
    pub title: String,
    /// Stored comment/caption (second original string or native `comment`);
    /// empty means display falls back to `title`.
    pub comment: String,
    pub date: String,
    pub is_new: bool,
    pub thumbnail_path: Option<PathBuf>,
}

impl SaveLoadSlotView {
    pub fn empty(slot: u32) -> Self {
        Self {
            slot,
            exists: false,
            error: None,
            title: String::new(),
            comment: String::new(),
            date: String::new(),
            is_new: false,
            thumbnail_path: None,
        }
    }

    pub fn display_caption(&self) -> &str {
        crate::persistence::resolve_display_caption(self.comment.as_str(), self.title.as_str())
    }
}

/// Pending `SaveConfirm`/`OverwriteConfirm`/`QuickSaveConfirm` payload: the
/// new timestamp, caption/title and captured preview frame that the save
/// operation will write. Never populated from an existing slot's metadata.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLoadPendingSave {
    pub date: String,
    /// Resolved pending display caption (comment if non-empty else title),
    /// retained for preview/event binding compatibility.
    pub caption: String,
    /// Exact pending title captured when the save confirm dialog opened.
    pub title: String,
    /// Exact pending live comment captured when the save confirm dialog opened.
    pub comment: String,
    pub preview: Option<Rc<Image>>,
}

impl SaveLoadPendingSave {
    pub fn display_caption(&self) -> &str {
        if !self.comment.is_empty() {
            self.comment.as_str()
        } else if !self.title.is_empty() {
            self.title.as_str()
        } else {
            self.caption.as_str()
        }
    }
}

/// Convert a rendered frame capture into an image usable as a pending-save
/// preview source (the confirmation dialog draws it with cover cropping).
pub fn capture_image_from_frame(frame: &FrameBuffer) -> Image {
    Image {
        format: "RGBA".into(),
        width: frame.width.max(0) as usize,
        height: frame.height.max(0) as usize,
        rgba: frame.rgba.clone(),
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(32),
        diagnostics: Vec::new(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveLoadDialogKind {
    SaveConfirm,
    OverwriteConfirm,
    LoadConfirm,
    QuickSaveConfirm,
    QuickLoadConfirm,
    DeleteSlot { slot: u32 },
    DeletePage,
    DeleteQuickAll,
    DeleteAutoAll,
    TitleConfirm,
    Error { message: String },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLoadView {
    pub mode: SaveLoadMode,
    pub tab: SaveLoadTab,
    pub load_from_title: bool,
    pub page: usize,
    pub page_count: usize,
    pub selected: usize,
    pub hover: Option<i32>,
    pub pressed: Option<i32>,
    pub popup: Option<SaveLoadPagePopup>,
    pub dialog: Option<SaveLoadDialogKind>,
    pub dialog_selected: usize,
    pub dialog_slot: Option<SaveLoadSlotView>,
    pub pending_slot: u32,
    pub pending_save: Option<SaveLoadPendingSave>,
    pub slots: Vec<SaveLoadSlotView>,
    pub error_message: Option<String>,
    /// Page tabs of the v5.7 screen; `None` on the v5.8 screen.
    pub older: Option<OlderPageView>,
}

impl Default for SaveLoadView {
    fn default() -> Self {
        Self {
            mode: SaveLoadMode::Load,
            tab: SaveLoadTab::Normal,
            load_from_title: false,
            page: 0,
            page_count: SAVE_LOAD_DEFAULT_PAGE_COUNT,
            selected: 0,
            hover: None,
            pressed: None,
            popup: None,
            dialog: None,
            dialog_selected: 0,
            dialog_slot: None,
            pending_slot: 1,
            pending_save: None,
            slots: (1..=8).map(SaveLoadSlotView::empty).collect(),
            error_message: None,
            older: None,
        }
    }
}

impl SaveLoadView {
    pub fn title_field_truncated(&self, title: &str) -> String {
        let max_units = (SAVE_LOAD_TITLE_FIELD_RECT.width / 6).max(1) as usize;
        truncate_title_cp932(title, max_units)
    }
}

pub fn truncate_title_cp932(text: &str, max_units: usize) -> String {
    let single_line: String = text
        .chars()
        .map(|ch| if ch == '\r' || ch == '\n' { ' ' } else { ch })
        .collect();
    let width_of = |ch: char| -> usize {
        if ch.is_ascii() {
            1
        } else {
            let mut buf = [0u8; 4];
            let encoded = ch.encode_utf8(&mut buf);
            let (bytes, _, _) = SHIFT_JIS.encode(encoded);
            if bytes.len() >= 2 { 2 } else { 1 }
        }
    };
    let total: usize = single_line.chars().map(width_of).sum();
    if total <= max_units {
        return single_line;
    }
    let ellipsis = '…';
    let ellipsis_width = width_of(ellipsis).max(1);
    if max_units <= ellipsis_width {
        return ellipsis.to_string();
    }
    let budget = max_units - ellipsis_width;
    let mut out = String::new();
    let mut used = 0usize;
    for ch in single_line.chars() {
        let w = width_of(ch);
        if used + w > budget {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push(ellipsis);
    out
}

/// Half-width column count used by the confirmation caption truncation:
/// ASCII/single-byte glyphs count 1, CP932 double-byte glyphs count 2.
pub fn confirm_caption_column_width(ch: char) -> usize {
    if ch.is_ascii() {
        return 1;
    }
    let mut buf = [0u8; 4];
    let encoded = ch.encode_utf8(&mut buf);
    let (bytes, _, _) = SHIFT_JIS.encode(encoded);
    if bytes.len() >= 2 { 2 } else { 1 }
}

fn truncate_confirm_caption_line(line: &str) -> String {
    let mut kept = String::new();
    let mut columns = 0usize;
    let mut overflow = false;
    for ch in line.chars() {
        if ch == '\r' || (ch as u32) < 0x20 {
            continue;
        }
        let width = confirm_caption_column_width(ch);
        if columns + width > SAVE_LOAD_CONFIRM_CAPTION_MAX_COLUMNS {
            overflow = true;
            break;
        }
        kept.push(ch);
        columns += width;
    }
    if overflow {
        kept.pop();
        kept.push('…');
    }
    kept
}

/// Layout the confirmation caption text: explicit newlines only (no word
/// wrap), at most two lines, 40 half-width columns per line with the last
/// kept glyph replaced by `…` on overflow.
pub fn confirm_caption_lines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let normalized = text.replace('\r', "");
    normalized
        .split('\n')
        .take(SAVE_LOAD_CONFIRM_CAPTION_MAX_LINES)
        .map(truncate_confirm_caption_line)
        .collect()
}

/// Draw the confirmation caption with its first line at `origin`, clipped to
/// `clip_rect` (both in 1280x720 coordinates).
fn draw_confirm_caption(
    frame: &mut FrameBuffer,
    renderer: &mut Option<&mut TextRenderer>,
    text: &str,
    is_load_family: bool,
    origin: (i32, i32),
    clip_rect: Rect,
) {
    let lines = confirm_caption_lines(text);
    if lines.iter().all(|line| line.is_empty()) {
        return;
    }
    let clip = scaled_rect(clip_rect, frame.width, frame.height);
    if clip.width <= 0 || clip.height <= 0 {
        return;
    }
    let Ok(mut temp) = FrameBuffer::new(clip.width, clip.height) else {
        return;
    };
    let sx = frame.width as f32 / 1280.0;
    let sy = frame.height as f32 / 720.0;
    let origin_x = ((origin.0 as f32) * sx).round() as i32 - clip.x;
    let origin_y = ((origin.1 as f32) * sy).round() as i32 - clip.y;
    let pitch = ((SAVE_LOAD_CONFIRM_CAPTION_LINE_PITCH as f32) * sy)
        .round()
        .max(1.0) as i32;
    let base_font_px = ((SAVE_LOAD_CONFIRM_CAPTION_FONT_HEIGHT as f32) * sy)
        .round()
        .max(1.0) as i32;
    let color = if is_load_family {
        SAVE_LOAD_CONFIRM_CAPTION_LOAD_COLOR
    } else {
        SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR
    };
    let effect = EffectSpec::plain([color[0], color[1], color[2]]).with_mode(1);
    let available_width = (temp.width - origin_x).max(1);
    let measure_line = |renderer: &mut Option<&mut TextRenderer>, line: &str, font_px: i32| -> i32 {
        let items = parse_display_string(line);
        let style = TextLayoutStyle::horizontal(font_px, 500, 0, 0);
        let rect = if let Some(renderer) = renderer.as_deref_mut() {
            renderer.measure_display_items(&items, 0, 0, &style)
        } else {
            let mut provider = FallbackGlyphProvider::new();
            crate::text::measure_display(&mut provider, &items, 0, 0, &style)
        };
        rect.map(|r| r.width()).unwrap_or(0)
    };
    if renderer.is_some() {
        let mut font_px = base_font_px;
        while font_px > 8 {
            let max_width = lines
                .iter()
                .filter(|line| !line.is_empty())
                .map(|line| measure_line(renderer, line, font_px))
                .max()
                .unwrap_or(0);
            if max_width <= available_width {
                break;
            }
            font_px -= 1;
        }
        for (index, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let y = origin_y + index as i32 * pitch;
            let items = parse_display_string(line);
            let style = TextLayoutStyle::horizontal(font_px, 500, 0, 0);
            if let Some(renderer) = renderer.as_deref_mut() {
                draw_display_items(renderer, &mut temp, &items, origin_x, y, &style, &effect);
            }
        }
    } else {
        let mut font_px = base_font_px;
        while font_px > 8 {
            let max_width = lines
                .iter()
                .filter(|line| !line.is_empty())
                .map(|line| measure_line(renderer, line, font_px))
                .max()
                .unwrap_or(0);
            if max_width <= available_width {
                break;
            }
            font_px -= 1;
        }
        let mut provider = FallbackGlyphProvider::new();
        for (index, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let y = origin_y + index as i32 * pitch;
            let items = parse_display_string(line);
            let style = TextLayoutStyle::horizontal(font_px, 500, 0, 0);
            draw_display_items(&mut provider, &mut temp, &items, origin_x, y, &style, &effect);
        }
    }
    let temp_stride = temp.width as usize * 4;
    for ty in 0..temp.height {
        let dy = clip.y + ty;
        if dy < 0 || dy >= frame.height {
            continue;
        }
        for tx in 0..temp.width {
            let dx = clip.x + tx;
            if dx < 0 || dx >= frame.width {
                continue;
            }
            let offset = (ty as usize) * temp_stride + (tx as usize) * 4;
            let alpha = temp.rgba[offset + 3];
            if alpha == 0 {
                continue;
            }
            frame.blend_pixel_at(
                dx,
                dy,
                temp.rgba[offset],
                temp.rgba[offset + 1],
                temp.rgba[offset + 2],
                alpha,
            );
        }
    }
}

/// Parse a stored save timestamp into the 13 card glyph characters
/// (`YY/MM/DDHH:MM`). Accepts both single-space native metadata and the
/// CRLF/indented literal forms; empty/malformed strings fall back to
/// the deterministic `00/00/00 00:00` sentinel (never current wall-clock/UTC).
pub fn parse_card_timestamp(date: &str) -> [char; 13] {
    let digits: Vec<char> = date.chars().filter(|c| c.is_ascii_digit()).collect();
    if digits.len() >= 10 {
        return [
            digits[0],
            digits[1],
            '/',
            digits[2],
            digits[3],
            '/',
            digits[4],
            digits[5],
            digits[6],
            digits[7],
            ':',
            digits[8],
            digits[9],
        ];
    }
    [
        '0', '0', '/', '0', '0', '/', '0', '0', '0', '0', ':', '0', '0',
    ]
}

pub fn format_timestamp_crlf(
    year: i32,
    month: i32,
    day: i32,
    hour: i32,
    minute: i32,
) -> String {
    format!("{year:02}/{month:02}/{day:02}\r\n   {hour:02}:{minute:02}")
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct SaveLoadCleanCacheKey {
    asset: SaveLoadAssetRef,
    roles: String,
    state: String,
}

#[derive(Debug, Clone)]
pub struct SaveLoadScreen {
    pub pack: SaveLoadPack,
    pub config: SaveLoadConfigPack,
    pub assets: ResolvedSaveLoadAssets,
    pub overlay: ResolvedUiLabelOverlay,
    pub diagnostics: Vec<Diagnostic>,
    pub warnings: Vec<String>,
    pub stylized: bool,
    /// Assets asked for, and whether they decoded; the pictures are in the
    /// game's cache.
    image_cache: BTreeMap<SaveLoadAssetRef, bool>,
    cleaned_cache: BTreeMap<SaveLoadCleanCacheKey, Rc<Image>>,
    thumbnail_cache: BTreeMap<PathBuf, Option<Rc<Image>>>,
    /// Set for a v5.7 game, which has its own screen.
    older: Option<older::OlderScreen>,
    clean_builds: u64,
    overlay_diag_keys: BTreeSet<String>,
    diagnostics_emitted: bool,
}

impl SaveLoadScreen {
    pub fn build(game: &Game, ui_pack: Option<&UiPack>) -> Self {
        let mut overlay_diagnostics = Vec::new();
        let overlay = match ui_pack {
            Some(pack) => resolve_ui_pack_overlay(
                pack,
                &UiLabelRuntimeSources::default(),
                &mut overlay_diagnostics,
            ),
            None => ResolvedUiLabelOverlay::default(),
        };
        Self::build_internal(game, ui_pack, overlay, overlay_diagnostics)
    }

    pub fn build_with_overlay(
        game: &Game,
        ui_pack: Option<&UiPack>,
        overlay: ResolvedUiLabelOverlay,
    ) -> Self {
        Self::build_internal(game, ui_pack, overlay, Vec::new())
    }

    fn build_internal(
        game: &Game,
        ui_pack: Option<&UiPack>,
        overlay: ResolvedUiLabelOverlay,
        overlay_diagnostics: Vec<Diagnostic>,
    ) -> Self {
        let mut diagnostics = Vec::new();
        let mut warnings = Vec::new();
        if let Some(pack) = ui_pack {
            warnings.extend(pack.warnings.clone());
            for warning in &pack.warnings {
                push_diag(
                    &mut diagnostics,
                    "warning",
                    "save_load.pack_warning",
                    format!("UI pack warning: {warning}"),
                );
            }
        }
        diagnostics.extend(overlay_diagnostics);
        let mut pack = ui_pack
            .map(|pack| pack.save_load.clone())
            .unwrap_or_default();
        // The game's engine generation picks the screen. A section made for
        // the other one is not used: its sizes and positions do not fit.
        let generation = save_load_generation(game);
        if let Some(declared) = pack.layout_generation.filter(|d| *d != generation) {
            push_diag(
                &mut diagnostics,
                "warning",
                "save_load.layout_generation_mismatch",
                format!(
                    "UI pack save_load layout is for the {} screen but the game is {}; its layout and assets are ignored",
                    declared.as_str(),
                    generation.as_str()
                ),
            );
            pack = SaveLoadPack {
                display_labels: pack.display_labels,
                ..SaveLoadPack::default()
            };
        }
        let mut older = None;
        let assets = if generation == SaveLoadGeneration::Older {
            let (screen, assets) = older::OlderScreen::resolve(game, &pack, &mut diagnostics);
            older = Some(screen);
            assets
        } else if pack.layout_generation.is_none()
            && ui_pack.is_some_and(|p| p.save_load.layout_generation.is_some())
        {
            resolve_save_load_assets(game, None, &mut diagnostics)
        } else {
            resolve_save_load_assets(game, ui_pack, &mut diagnostics)
        };
        let config = ui_pack
            .map(|pack| pack.save_load_config.clone())
            .unwrap_or_default();
        let has_assets = !assets.assets.is_empty();
        let stylized = has_assets || ui_pack.is_some();
        if !has_assets {
            push_diag(
                &mut diagnostics,
                "info",
                "save_load.cleanroom_fallback",
                "no save/load pack selectors or discoverable vrm.arc save/load assets resolved; using clean-room stylized layout and interaction",
            );
        }
        Self {
            pack,
            config,
            assets,
            overlay,
            diagnostics,
            warnings,
            stylized,
            image_cache: BTreeMap::new(),
            cleaned_cache: BTreeMap::new(),
            thumbnail_cache: BTreeMap::new(),
            older,
            clean_builds: 0,
            overlay_diag_keys: BTreeSet::new(),
            diagnostics_emitted: false,
        }
    }

    pub fn set_ui_label_overlay(&mut self, overlay: ResolvedUiLabelOverlay) {
        let old_enabled = self.overlay.is_enabled();
        let new_enabled = overlay.is_enabled();
        let old_effective = self.overlay.effective_mode;
        let new_effective = overlay.effective_mode;
        let boxes_changed = self.overlay.boxes != overlay.boxes;
        self.overlay = overlay;
        if old_enabled != new_enabled || old_effective != new_effective || boxes_changed {
            self.cleaned_cache.clear();
            self.clean_builds = 0;
        }
        self.overlay_diag_keys.clear();
    }

    pub fn cleaned_cache_len(&self) -> usize {
        self.cleaned_cache.len()
    }

    pub fn clean_build_count(&self) -> u64 {
        self.clean_builds
    }

    fn note_overlay_diag_once(&mut self, key: String, code: &str, message: String) {
        if self.overlay_diag_keys.insert(key) {
            push_diag(&mut self.diagnostics, "warning", code, message);
        }
    }

    pub fn drain_diagnostics(&mut self) -> Vec<Diagnostic> {
        if self.diagnostics_emitted && self.diagnostics.is_empty() {
            return Vec::new();
        }
        self.diagnostics_emitted = true;
        std::mem::take(&mut self.diagnostics)
    }

    pub fn display_label(&self, key: &str) -> String {
        let label = self.pack.display_labels.get(key);
        if label.is_empty() {
            match key {
                "save" => "Save".into(),
                "load" => "Load".into(),
                "normal" => "Normal Save".into(),
                "quick" => "Quick Save".into(),
                "auto" => "Auto Save".into(),
                "confirm" => "Confirm".into(),
                "cancel" => "Cancel".into(),
                "delete" => "Delete".into(),
                "yes" => "Yes".into(),
                "no" => "No".into(),
                "error" => "Error".into(),
                "page" => "Page".into(),
                other => other.to_string(),
            }
        } else {
            label.to_string()
        }
    }

    pub fn layout(&self) -> &crate::ui_pack::SaveLoadLayout {
        &self.pack.layout
    }

    fn load_asset_image(
        &mut self,
        game: &Game,
        asset: &SaveLoadAssetRef,
    ) -> Option<Rc<Image>> {
        if self.image_cache.get(asset) == Some(&false) {
            return None;
        }
        let resolved = asset.to_resolved_file("save_load");
        let mut local = Vec::new();
        let image = match game.get_image(&resolved, &mut local) {
            Ok(image) => Some(image),
            Err(exc) => {
                self.diagnostics.push(Diagnostic::new(
                    "warning",
                    "save_load.asset_decode_failed",
                    format!("could not decode save/load asset {:?}: {exc}", asset.label()),
                    None,
                ));
                None
            }
        };
        self.image_cache.insert(asset.clone(), image.is_some());
        image
    }

    /// Decode or reuse a cached pack asset image. Returns a shared handle so
    /// repeated frames do not copy decoded RGBA buffers.
    #[doc(hidden)]
    pub fn cached_asset_image(&mut self, game: &Game, key: &str) -> Option<Rc<Image>> {
        let asset = self.assets.get(key)?.clone();
        self.load_asset_image(game, &asset)
    }

    pub fn asset_cache_len(&self) -> usize {
        self.image_cache.len()
    }

    pub fn thumbnail_cache_len(&self) -> usize {
        self.thumbnail_cache.len()
    }

    /// Drop cached slot thumbnails after slot files are overwritten or
    /// deleted. Full-screen pack assets are static and stay cached.
    pub fn invalidate_thumbnail_cache(&mut self) {
        self.thumbnail_cache.clear();
    }

    fn asset_keys_for(&self, keys: &[&str]) -> Option<SaveLoadAssetRef> {
        for key in keys {
            if let Some(asset) = self.assets.get(key) {
                return Some(asset.clone());
            }
        }
        None
    }

    fn asset_key_ref_for(&self, keys: &[&str]) -> Option<(String, SaveLoadAssetRef)> {
        for key in keys {
            if let Some(asset) = self.assets.get(key) {
                return Some(((*key).to_string(), asset.clone()));
            }
        }
        None
    }

    fn resolved_active_roles(
        &self,
        asset_key: &str,
        state: &str,
        forced: Option<&[&'static str]>,
    ) -> Vec<&'static str> {
        if !self.overlay.is_enabled() {
            return Vec::new();
        }
        let candidates = match forced {
            Some(roles) => roles.to_vec(),
            None => save_load_asset_roles(asset_key, state),
        };
        candidates
            .into_iter()
            .filter(|role| self.overlay.save_load_label(role).is_some())
            .collect()
    }

    fn cleaned_image_for_asset(
        &mut self,
        raw: &Rc<Image>,
        asset: &SaveLoadAssetRef,
        asset_key: &str,
        state: &str,
        roles: &[&str],
    ) -> Result<Rc<Image>, String> {
        let mut sorted_roles: Vec<&str> = roles.to_vec();
        sorted_roles.sort_unstable();
        sorted_roles.dedup();
        let roles_key = sorted_roles.join(",");
        let state_key = save_load_asset_state(asset_key, state).to_string();
        let key = SaveLoadCleanCacheKey {
            asset: asset.clone(),
            roles: roles_key,
            state: state_key.clone(),
        };
        if let Some(cached) = self.cleaned_cache.get(&key) {
            return Ok(cached.clone());
        }
        let cleaned = clean_save_load_asset_image(
            raw,
            asset_key,
            &state_key,
            &sorted_roles,
            &self.overlay.boxes,
        )?;
        let cleaned = Rc::new(cleaned);
        self.cleaned_cache.insert(key, cleaned.clone());
        self.clean_builds += 1;
        Ok(cleaned)
    }

    fn draw_save_load_role_labels(
        &mut self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        asset_key: &str,
        state: &str,
        roles: &[&str],
        image: Option<&Image>,
        palette_hint: Option<[u8; 4]>,
    ) {
        for role in roles {
            let Some(label) = self.overlay.save_load_label(role).map(str::to_string) else {
                continue;
            };
            let Some(safe) = save_load_role_safe_box(
                role,
                asset_key,
                state,
                &self.overlay.boxes,
            ) else {
                continue;
            };
            let style =
                resolve_save_load_label_style(&self.overlay, role, asset_key, state, image);
            let mut fill = style.fill;
            let mut outline = style.outline;
            if *role == "page_display" && image.is_none() {
                if let Some(vivid) = palette_hint {
                    let state = save_load_asset_state(asset_key, state);
                    let white = [255u8, 255u8, 255u8, 255u8];
                    if state == "click" || state == "off" {
                        fill = white;
                        outline = vivid;
                    } else {
                        fill = vivid;
                        outline = white;
                    }
                    if state == "off" {
                        fill[3] = fill[3].min(77);
                        outline[3] = outline[3].min(77);
                    }
                }
            }
            let max_width = style.max_width.unwrap_or(safe.width);
            let spec = SaveLoadLabelDrawSpec {
                text: &label,
                safe,
                align_x: UiLabelAlignX::Center,
                align_y: UiLabelAlignY::Center,
                font_height: style.font_height,
                min_font_height: style.min_font_height,
                max_width,
                max_lines: style.max_lines,
                line_pitch: style.line_pitch,
                fill,
                outline,
                outline_px: style.outline_px,
                shadow: save_load_state_shadow(role),
            };
            let _ = draw_save_load_label(frame, &spec, renderer.as_deref_mut());
        }
    }

    fn draw_overlay_asset(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        keys: &[&str],
        rect: Rect,
        use_header_origin: bool,
        palette_hint: Option<[u8; 4]>,
        forced_roles: Option<&[&'static str]>,
    ) -> bool {
        let Some((actual_key, asset)) = self.asset_key_ref_for(keys) else {
            return false;
        };
        let Some(raw) = self.load_asset_image(game, &asset) else {
            return false;
        };
        let role_key = keys
            .first()
            .copied()
            .unwrap_or(actual_key.as_str())
            .to_string();
        let state = save_load_asset_state(&role_key, "normal").to_string();
        let actual_state = save_load_asset_state(&actual_key, "normal").to_string();
        let roles = self.resolved_active_roles(&role_key, &state, forced_roles);
        let draw_rect = if use_header_origin && raw.positioned {
            Rect::new(
                raw.offset_x,
                raw.offset_y,
                raw.width as i32,
                raw.height as i32,
            )
        } else {
            rect
        };
        let target = scaled_rect(draw_rect, frame.width, frame.height);
        if target.width <= 0 || target.height <= 0 {
            return false;
        }
        if roles.is_empty() {
            frame.draw_image_scaled(&raw, target.x, target.y, target.width, target.height);
            return true;
        }
        match self.cleaned_image_for_asset(&raw, &asset, &actual_key, &actual_state, &roles) {
            Ok(cleaned) => {
                frame.draw_image_scaled(
                    &cleaned,
                    target.x,
                    target.y,
                    target.width,
                    target.height,
                );
                self.draw_save_load_role_labels(
                    frame,
                    renderer,
                    &role_key,
                    &state,
                    &roles,
                    Some(&raw),
                    palette_hint,
                );
            }
            Err(message) => {
                let diag_key = format!(
                    "clean|{}|{}|{}",
                    actual_key,
                    actual_state,
                    roles.join(",")
                );
                self.note_overlay_diag_once(
                    diag_key,
                    "save_load.overlay_clean_skipped",
                    format!(
                        "save/load label overlay cleaning skipped for {actual_key:?} state {actual_state:?}: {message}; leaving original art"
                    ),
                );
                frame.draw_image_scaled(&raw, target.x, target.y, target.width, target.height);
            }
        }
        true
    }

    fn note_overlay_fallback(
        &mut self,
        role: &str,
        asset_key: &str,
        reason: &str,
    ) {
        if !self.overlay.is_enabled() || self.overlay.save_load_label(role).is_none() {
            return;
        }
        self.note_overlay_diag_once(
            format!("fallback|{role}|{asset_key}"),
            "save_load.overlay_fallback_label",
            format!(
                "save/load art missing for role {role:?} ({asset_key}): {reason}; drawing overlay label on clean-room fallback"
            ),
        );
    }

    fn draw_asset_named(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        keys: &[&str],
        fallback_rect: Rect,
        use_header_origin: bool,
    ) -> bool {
        let Some(asset) = self.asset_keys_for(keys) else {
            return false;
        };
        let Some(image) = self.load_asset_image(game, &asset) else {
            return false;
        };
        let rect = if use_header_origin && image.positioned {
            Rect::new(
                image.offset_x,
                image.offset_y,
                image.width as i32,
                image.height as i32,
            )
        } else {
            fallback_rect
        };
        draw_in_design_rect(frame, &image, rect)
    }

    fn draw_asset_in_rect(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        keys: &[&str],
        rect: Rect,
    ) -> bool {
        let Some(asset) = self.asset_keys_for(keys) else {
            return false;
        };
        let Some(image) = self.load_asset_image(game, &asset) else {
            return false;
        };
        draw_in_design_rect(frame, &image, rect)
    }

    fn draw_label(
        &self,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        text: &str,
        design_rect: Rect,
        color: [u8; 4],
        font_px: i32,
    ) {
        if text.is_empty() {
            return;
        }
        let rect = scaled_rect(design_rect, frame.width, frame.height);
        if rect.width <= 0 || rect.height <= 0 {
            return;
        }
        let sy = frame.height as f32 / 720.0;
        let font_scaled = ((font_px as f32 * sy).round() as i32).max(7);
        if let Some(renderer) = renderer.as_deref_mut() {
            let scale = (font_scaled as f32 / renderer.pixel_size.max(1) as f32).max(0.1);
            let metrics = renderer.metrics(scale);
            let y = rect.y + ((rect.height - metrics.line_height).max(0) / 2);
            renderer.draw(
                frame,
                text,
                rect.x + 2,
                y,
                color,
                scale,
                Some((rect.width - 4).max(1)),
                "left",
                false,
            );
        } else {
            let fallback_scale = if rect.width >= 80 && rect.height >= 24 { 1 } else { 1 };
            let max_chars = (rect.width / (6 * fallback_scale).max(1)).max(1) as usize;
            let clipped: String = text.chars().take(max_chars).collect();
            let y = rect.y + (rect.height - 7 * fallback_scale).max(0) / 2;
            draw_text(
                frame,
                &clipped,
                rect.x + 2,
                y,
                color,
                fallback_scale,
                0,
            );
        }
    }

    pub fn hit_regions(
        &self,
        view: &SaveLoadView,
        frame_width: i32,
        frame_height: i32,
    ) -> Vec<MenuHitRegion> {
        let width = frame_width.max(1);
        let height = frame_height.max(1);
        if self.older.is_some() {
            return self.older_hit_regions(view, width, height);
        }
        let mut hits = Vec::new();
        if let Some(dialog) = &view.dialog {
            let (accept_rect, accept_label, cancel_rect, cancel_label, accept_id, cancel_id) =
                match dialog {
                    SaveLoadDialogKind::SaveConfirm
                    | SaveLoadDialogKind::OverwriteConfirm
                    | SaveLoadDialogKind::LoadConfirm
                    | SaveLoadDialogKind::QuickSaveConfirm
                    | SaveLoadDialogKind::QuickLoadConfirm => (
                        SAVE_LOAD_CONFIRM_ACCEPT_RECT,
                        self.display_label("confirm"),
                        SAVE_LOAD_CONFIRM_CANCEL_RECT,
                        self.display_label("cancel"),
                        SAVE_LOAD_HIT_DIALOG_ACCEPT,
                        SAVE_LOAD_HIT_DIALOG_CANCEL,
                    ),
                    SaveLoadDialogKind::DeleteSlot { .. }
                    | SaveLoadDialogKind::DeletePage
                    | SaveLoadDialogKind::DeleteQuickAll
                    | SaveLoadDialogKind::DeleteAutoAll
                    | SaveLoadDialogKind::TitleConfirm => (
                        SAVE_LOAD_YES_RECT,
                        self.display_label("yes"),
                        SAVE_LOAD_NO_RECT,
                        self.display_label("no"),
                        SAVE_LOAD_HIT_DIALOG_YES,
                        SAVE_LOAD_HIT_DIALOG_NO,
                    ),
                    SaveLoadDialogKind::Error { .. } => (
                        SAVE_LOAD_YES_RECT,
                        "OK".to_string(),
                        SAVE_LOAD_NO_RECT,
                        String::new(),
                        SAVE_LOAD_HIT_DIALOG_OK,
                        SAVE_LOAD_HIT_DIALOG_CANCEL,
                    ),
                };
            hits.push(MenuHitRegion {
                index: accept_id,
                label: accept_label,
                rect: scaled_rect(accept_rect, width, height),
            });
            if cancel_id != SAVE_LOAD_HIT_DIALOG_CANCEL
                || !matches!(dialog, SaveLoadDialogKind::Error { .. })
            {
                if !cancel_label.is_empty() {
                    hits.push(MenuHitRegion {
                        index: cancel_id,
                        label: cancel_label,
                        rect: scaled_rect(cancel_rect, width, height),
                    });
                }
            }
            return hits;
        }
        if let Some(popup) = view.popup {
            hits.extend(Self::page_list_hits(view, popup, width, height));
            return hits;
        }

        // Topmost interactive regions first (delete-X before the card body).
        for index in 0..SAVE_LOAD_GRID_SLOTS {
            let card = self.card_rect(view, index);
            hits.push(MenuHitRegion {
                index: SAVE_LOAD_HIT_DELETE_X_BASE + index as i32,
                label: format!("Delete Slot {}", index + 1),
                rect: scaled_rect(
                    Rect::new(
                        card.x + SAVE_LOAD_DELETE_X_RECT.x,
                        card.y + SAVE_LOAD_DELETE_X_RECT.y,
                        SAVE_LOAD_DELETE_X_RECT.width,
                        SAVE_LOAD_DELETE_X_RECT.height,
                    ),
                    width,
                    height,
                ),
            });
        }
        for index in 0..SAVE_LOAD_GRID_SLOTS {
            let card = self.card_rect(view, index);
            let slot = view
                .slots
                .get(index)
                .map(|slot| slot.slot)
                .unwrap_or((index + 1) as u32);
            let label = match view.slots.get(index) {
                Some(slot_view) if slot_view.exists => format!(
                    "Slot {:02}: {}",
                    slot,
                    {
                        let caption = slot_view.display_caption();
                        if caption.is_empty() {
                            slot_view.date.as_str()
                        } else {
                            caption
                        }
                    }
                ),
                _ => format!("Slot {:02}: [empty]", slot),
            };
            hits.push(MenuHitRegion {
                index: SAVE_LOAD_HIT_CARD_BASE + index as i32,
                label,
                rect: scaled_rect(card, width, height),
            });
        }
        if view.tab == SaveLoadTab::Normal {
            hits.push(MenuHitRegion {
                index: SAVE_LOAD_HIT_PAGE_PREV,
                label: "Previous Page".into(),
                rect: scaled_rect(SAVE_LOAD_PAGE_PREV_RECT, width, height),
            });
            hits.push(MenuHitRegion {
                index: SAVE_LOAD_HIT_PAGE_NEXT,
                label: "Next Page".into(),
                rect: scaled_rect(SAVE_LOAD_PAGE_NEXT_RECT, width, height),
            });
            hits.push(MenuHitRegion {
                index: SAVE_LOAD_HIT_PAGE_DISPLAY,
                label: self.display_label("page"),
                rect: scaled_rect(SAVE_LOAD_PAGE_DISPLAY_RECT, width, height),
            });
        }
        if view.mode == SaveLoadMode::Load {
            for (rect, family) in [
                (SAVE_LOAD_TAB_RECTS[0].0, "normal"),
                (SAVE_LOAD_TAB_RECTS[1].0, "quick"),
                (SAVE_LOAD_TAB_RECTS[2].0, "auto"),
            ] {
                let (index, label) = match family {
                    "normal" => (SAVE_LOAD_HIT_TAB_NORMAL, self.display_label("normal")),
                    "quick" => (SAVE_LOAD_HIT_TAB_QUICK, self.display_label("quick")),
                    _ => (SAVE_LOAD_HIT_TAB_AUTO, self.display_label("auto")),
                };
                hits.push(MenuHitRegion {
                    index,
                    label,
                    rect: scaled_rect(rect, width, height),
                });
            }
        }
        hits.push(MenuHitRegion {
            index: SAVE_LOAD_HIT_SWITCH,
            label: if view.mode == SaveLoadMode::Save {
                format!("To {}", self.display_label("load"))
            } else {
                format!("To {}", self.display_label("save"))
            },
            rect: scaled_rect(SAVE_LOAD_SWITCH_RECT, width, height),
        });
        hits.push(MenuHitRegion {
            index: SAVE_LOAD_HIT_TITLE,
            label: "Title".into(),
            rect: scaled_rect(SAVE_LOAD_TITLE_RECT, width, height),
        });
        hits.push(MenuHitRegion {
            index: SAVE_LOAD_HIT_CANCEL,
            label: self.display_label("cancel"),
            rect: scaled_rect(SAVE_LOAD_CANCEL_RECT, width, height),
        });
        hits.push(MenuHitRegion {
            index: SAVE_LOAD_HIT_BULK_DELETE,
            label: self.display_label("delete"),
            rect: scaled_rect(SAVE_LOAD_BULK_DELETE_RECT, width, height),
        });
        hits
    }

    fn card_rect(&self, _view: &SaveLoadView, index: usize) -> Rect {
        let layout = &self.pack.layout;
        let origin = layout
            .card_origins
            .get(index)
            .copied()
            .unwrap_or([0, 0]);
        Rect::new(
            origin[0],
            origin[1],
            layout.card_size[0],
            layout.card_size[1],
        )
    }

    pub fn hit_at(
        &self,
        view: &SaveLoadView,
        x: f32,
        y: f32,
        frame_width: i32,
        frame_height: i32,
    ) -> Option<i32> {
        for region in self.hit_regions(view, frame_width, frame_height) {
            let rect = region.rect;
            if rect.contains_point(x, y) {
                return Some(region.index);
            }
        }
        None
    }

    pub fn render(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        mut renderer: Option<&mut TextRenderer>,
        view: &SaveLoadView,
    ) -> Vec<MenuHitRegion> {
        let mut renderer_ref = renderer.take();
        if self.older.is_some() {
            self.render_older(game, frame, &mut renderer_ref, view);
            return self.hit_regions(view, frame.width, frame.height);
        }
        self.draw_base(game, frame, view);
        self.draw_tabs(game, frame, &mut renderer_ref, view);
        self.draw_page_header(game, frame, &mut renderer_ref, view);
        self.draw_cards(game, frame, &mut renderer_ref, view);
        self.draw_bottom_controls(game, frame, &mut renderer_ref, view);
        if let Some(popup) = view.popup {
            self.draw_page_list(game, frame, view, popup);
        }
        if let Some(dialog) = &view.dialog {
            self.draw_dialog(game, frame, &mut renderer_ref, view, dialog);
        }
        self.hit_regions(view, frame.width, frame.height)
    }

    fn draw_base(&mut self, game: &Game, frame: &mut FrameBuffer, view: &SaveLoadView) {
        let key: &[&str] = match (view.mode, view.tab) {
            (SaveLoadMode::Save, _) => &["base.save"],
            (SaveLoadMode::Load, SaveLoadTab::Normal) => &["base.load_normal"],
            (SaveLoadMode::Load, SaveLoadTab::Quick) => {
                &["base.load_quick", "base.load_normal"]
            }
            (SaveLoadMode::Load, SaveLoadTab::Auto) => &["base.load_auto", "base.load_normal"],
        };
        if self.draw_asset_named(
            game,
            frame,
            key,
            Rect::new(0, 0, 1280, 720),
            true,
        ) {
            return;
        }
        let tint = match (view.mode, view.tab) {
            (SaveLoadMode::Save, _) => [184, 96, 132, 179],
            (SaveLoadMode::Load, SaveLoadTab::Normal) => [86, 126, 190, 179],
            (SaveLoadMode::Load, SaveLoadTab::Quick) => [96, 138, 186, 179],
            (SaveLoadMode::Load, SaveLoadTab::Auto) => [104, 128, 178, 179],
        };
        frame.fill_rect(0, 0, frame.width, frame.height, tint);
        let strip = scaled_rect(Rect::new(315, 125, 965, 105), frame.width, frame.height);
        frame.fill_rect(
            strip.x,
            strip.y,
            strip.width,
            strip.height,
            [255, 255, 255, 60],
        );
    }

    fn draw_tabs(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &SaveLoadView,
    ) {
        if view.mode != SaveLoadMode::Load {
            return;
        }
        for (index, (rect, family)) in SAVE_LOAD_TAB_RECTS.iter().enumerate() {
            let (hit_id, selected) = match index {
                0 => (SAVE_LOAD_HIT_TAB_NORMAL, view.tab == SaveLoadTab::Normal),
                1 => (SAVE_LOAD_HIT_TAB_QUICK, view.tab == SaveLoadTab::Quick),
                _ => (SAVE_LOAD_HIT_TAB_AUTO, view.tab == SaveLoadTab::Auto),
            };
            let state = if view.pressed == Some(hit_id) {
                "click"
            } else if view.hover == Some(hit_id) {
                "hover"
            } else if selected {
                "selected"
            } else {
                "normal"
            };
            let key = tab_role_key(family, state);
            let normal_key = tab_role_key(family, "normal");
            let keys = [key.as_str(), normal_key.as_str()];
            let drawn = self.draw_overlay_asset(
                game,
                frame,
                renderer,
                &keys,
                *rect,
                true,
                None,
                None,
            );
            if !drawn {
                let target = scaled_rect(*rect, frame.width, frame.height);
                let color = if selected {
                    [244, 186, 214, 235]
                } else if view.hover == Some(hit_id) {
                    [206, 222, 246, 220]
                } else {
                    [112, 136, 178, 210]
                };
                frame.fill_rect(target.x, target.y, target.width, target.height, color);
                frame.draw_rect_outline(target, [240, 244, 252, 255], 1);
                if self.overlay.is_enabled() {
                    let asset_key = tab_role_key(family, state);
                    let roles = self.resolved_active_roles(&asset_key, state, None);
                    for role in &roles {
                        self.note_overlay_fallback(role, &asset_key, "tab asset missing");
                    }
                    self.draw_save_load_role_labels(
                        frame,
                        renderer,
                        &asset_key,
                        state,
                        &roles,
                        None,
                        None,
                    );
                } else {
                    let label = match *family {
                        "normal" => self.display_label("normal"),
                        "quick" => self.display_label("quick"),
                        _ => self.display_label("auto"),
                    };
                    let inset = Rect::new(
                        rect.x + 14,
                        rect.y + rect.height / 2 - 14,
                        rect.width - 20,
                        28,
                    );
                    self.draw_label(
                        frame,
                        renderer,
                        &label,
                        inset,
                        [24, 26, 34, 255],
                        14,
                    );
                }
            }
        }
    }

    fn draw_page_header(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &SaveLoadView,
    ) {
        if view.tab != SaveLoadTab::Normal {
            return;
        }
        let total = view.page_count.max(1);
        let page = view.page.clamp(0, total.saturating_sub(1));
        let prev_disabled = page == 0;
        let next_disabled = page + 1 >= total;
        for (hit_id, rect, disabled, role, default_label) in [
            (
                SAVE_LOAD_HIT_PAGE_PREV,
                SAVE_LOAD_PAGE_PREV_RECT,
                prev_disabled,
                "prev",
                "Previous Page",
            ),
            (
                SAVE_LOAD_HIT_PAGE_NEXT,
                SAVE_LOAD_PAGE_NEXT_RECT,
                next_disabled,
                "next",
                "Next Page",
            ),
        ] {
            let state = if view.pressed == Some(hit_id) {
                "click"
            } else if disabled {
                "off"
            } else if view.hover == Some(hit_id) {
                "hover"
            } else {
                "normal"
            };
            let primary = page_role_key(role, state);
            let fallback = page_role_key(role, if disabled { "off" } else { "normal" });
            let drawn = self.draw_asset_named(
                game,
                frame,
                &[primary.as_str(), fallback.as_str()],
                rect,
                true,
            );
            if !drawn {
                let target = scaled_rect(rect, frame.width, frame.height);
                let color = if disabled {
                    [90, 96, 112, 150]
                } else if view.hover == Some(hit_id) {
                    [226, 234, 250, 235]
                } else {
                    [156, 178, 220, 225]
                };
                frame.fill_rect(target.x, target.y, target.width, target.height, color);
                frame.draw_rect_outline(target, [238, 242, 252, 255], 1);
                let glyph = if role == "prev" { "<" } else { ">" };
                draw_text(
                    frame,
                    glyph,
                    target.x + target.width / 2 - 3,
                    target.y + target.height / 2 - 4,
                    [20, 22, 30, 255],
                    1,
                    0,
                );
                let _ = default_label;
            }
        }
        let display_state = if view.pressed == Some(SAVE_LOAD_HIT_PAGE_DISPLAY) {
            "click"
        } else if view.hover == Some(SAVE_LOAD_HIT_PAGE_DISPLAY) {
            "hover"
        } else {
            "normal"
        };
        let display_primary = page_role_key("display_button", display_state);
        let display_fallback = page_role_key("display_button", "normal");
        let display_palette_hint = if view.mode == SaveLoadMode::Save {
            [255, 56, 171, 255]
        } else {
            [83, 134, 255, 255]
        };
        if !self.draw_overlay_asset(
            game,
            frame,
            renderer,
            &[display_primary.as_str(), display_fallback.as_str()],
            SAVE_LOAD_PAGE_DISPLAY_RECT,
            true,
            Some(display_palette_hint),
            None,
        ) {
            let target = scaled_rect(SAVE_LOAD_PAGE_DISPLAY_RECT, frame.width, frame.height);
            frame.fill_rect(
                target.x,
                target.y,
                target.width,
                target.height,
                [232, 238, 250, 225],
            );
            frame.draw_rect_outline(target, [60, 74, 104, 255], 1);
            if self.overlay.is_enabled() {
                let asset_key = page_role_key("display_button", display_state);
                let roles = self.resolved_active_roles(&asset_key, display_state, None);
                for role in &roles {
                    self.note_overlay_fallback(role, &asset_key, "page display asset missing");
                }
                self.draw_save_load_role_labels(
                    frame,
                    renderer,
                    &asset_key,
                    display_state,
                    &roles,
                    None,
                    Some(display_palette_hint),
                );
            } else {
                let label = format!(
                    "{} {:03} / {:03}",
                    self.display_label("page"),
                    page + 1,
                    total
                );
                let inset = Rect::new(
                    SAVE_LOAD_PAGE_DISPLAY_RECT.x + 6,
                    SAVE_LOAD_PAGE_DISPLAY_RECT.y + 16,
                    SAVE_LOAD_PAGE_DISPLAY_RECT.width - 12,
                    30,
                );
                self.draw_label(
                    frame,
                    renderer,
                    &label,
                    inset,
                    [18, 22, 34, 255],
                    16,
                );
            }
        }
        // Draw six 3-digit page glyphs at their anchors. Positions are
        // stored right-to-left (ones/tens/hundreds).
        let page_digit_positions = self.pack.layout.page_digit_positions;
        let widths: [i32; 2] = [18, 18];
        for group in 0..2 {
            let number = if group == 0 { page + 1 } else { total };
            for place in 0..3 {
                let digit = (number / 10usize.pow(place as u32)) % 10;
                let pos = page_digit_positions[group * 3 + place];
                let digit_char = char::from(b'0' + digit as u8);
                let key = format!("page.header_digits.{digit_char}");
                let rect = Rect::new(pos[0], pos[1], widths[0], 35);
                let drawn = self.draw_asset_in_rect(
                    game,
                    frame,
                    &[key.as_str()],
                    rect,
                );
                if !drawn {
                    let target = scaled_rect(rect, frame.width, frame.height);
                    draw_text(
                        frame,
                        &digit.to_string(),
                        target.x + 2,
                        target.y + 8,
                        [18, 22, 34, 255],
                        if frame.height >= 600 { 2 } else { 1 },
                        0,
                    );
                }
            }
        }
        // Draw slash between current and total page when base art is missing.
        if self.assets.get("base.save").is_none()
            && self.assets.get("base.load_normal").is_none()
        {
            let slash_pos = Rect::new(
                page_digit_positions[2][0] + 20,
                132,
                10,
                35,
            );
            let target = scaled_rect(slash_pos, frame.width, frame.height);
            draw_text(
                frame,
                "/",
                target.x,
                target.y + 8,
                [18, 22, 34, 255],
                if frame.height >= 600 { 2 } else { 1 },
                0,
            );
        }
    }

    fn draw_cards(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &SaveLoadView,
    ) {
        let variant = if view.mode == SaveLoadMode::Save {
            "save"
        } else {
            "load"
        };
        let thumbnail_rect = self.pack.layout.thumbnail_rect;
        let timestamp_positions = self.pack.layout.timestamp_positions;
        for index in 0..SAVE_LOAD_GRID_SLOTS {
            let card = self.card_rect(view, index);
            let empty_slot = SaveLoadSlotView::empty((index + 1) as u32);
            let slot_view = view.slots.get(index).unwrap_or(&empty_slot);
            let card_hit = SAVE_LOAD_HIT_CARD_BASE + index as i32;
            let delete_hit = SAVE_LOAD_HIT_DELETE_X_BASE + index as i32;
            let highlighted = view.selected == index
                || view.hover == Some(card_hit)
                || view.hover == Some(delete_hit);
            let state = if highlighted { "hover" } else { "normal" };
            let primary = card_role_key(variant, state);
            let fallback = card_role_key(variant, "normal");
            let save_fallback = card_role_key("save", "normal");
            let drawn = self.draw_asset_named(
                game,
                frame,
                &[primary.as_str(), fallback.as_str(), save_fallback.as_str()],
                card,
                false,
            );
            if !drawn {
                let target = scaled_rect(card, frame.width, frame.height);
                let border = if highlighted {
                    [255, 190, 226, 255]
                } else {
                    [242, 206, 224, 255]
                };
                frame.fill_rect(target.x, target.y, target.width, target.height, border);
                let inner = scaled_rect(
                    Rect::new(
                        card.x + 3,
                        card.y + 3,
                        card.width - 6,
                        card.height - 6,
                    ),
                    frame.width,
                    frame.height,
                );
                frame.fill_rect(
                    inner.x,
                    inner.y,
                    inner.width,
                    inner.height,
                    if slot_view.exists {
                        [255, 255, 255, 238]
                    } else {
                        [230, 232, 240, 220]
                    },
                );
                frame.draw_rect_outline(target, [200, 140, 172, 255], 1);
            }
            let thumb_design = Rect::new(
                card.x + thumbnail_rect.x,
                card.y + thumbnail_rect.y,
                thumbnail_rect.width,
                thumbnail_rect.height,
            );
            let thumb_target = scaled_rect(thumb_design, frame.width, frame.height);
            if slot_view.exists {
                let mut drew_thumbnail = false;
                if let Some(path) = &slot_view.thumbnail_path {
                    if let Some(image) = self.load_thumbnail(path) {
                        draw_image_cover(frame, &image, thumb_target);
                        drew_thumbnail = true;
                    }
                }
                if !drew_thumbnail {
                    let key = format!("card.blank_thumbnail.{variant}");
                    let save_key = "card.blank_thumbnail.save".to_string();
                    let blank_drawn = self.draw_asset_in_rect(
                        game,
                        frame,
                        &[key.as_str(), save_key.as_str()],
                        thumb_design,
                    );
                    if !blank_drawn {
                        frame.fill_rect(
                            thumb_target.x,
                            thumb_target.y,
                            thumb_target.width,
                            thumb_target.height,
                            [122, 146, 184, 225],
                        );
                        let inset = Rect::new(
                            thumb_design.x + 16,
                            thumb_design.y + thumb_design.height / 2 - 14,
                            thumb_design.width - 32,
                            28,
                        );
                        self.draw_label(
                            frame,
                            renderer,
                            "Thumbnail",
                            inset,
                            [240, 244, 252, 255],
                            14,
                        );
                    }
                }
                if slot_view.is_new {
                    let key = format!("card.new_badge.{variant}");
                    let save_key = "card.new_badge.save".to_string();
                    let badge_rect = Rect::new(thumb_design.x, thumb_design.y, 60, 37);
                    if !self.draw_asset_in_rect(
                        game,
                        frame,
                        &[key.as_str(), save_key.as_str()],
                        badge_rect,
                    ) {
                        let target = scaled_rect(badge_rect, frame.width, frame.height);
                        frame.fill_rect(
                            target.x,
                            target.y,
                            target.width,
                            target.height,
                            [244, 76, 134, 240],
                        );
                        frame.draw_rect_outline(target, [255, 240, 248, 255], 1);
                        draw_text(
                            frame,
                            "NEW",
                            target.x + 6,
                            target.y + target.height / 2 - 4,
                            [255, 255, 255, 255],
                            1,
                            0,
                        );
                    }
                }
            } else {
                let key = format!("card.nodata.{variant}");
                let save_key = "card.nodata.save";
                if !self.draw_asset_in_rect(
                    game,
                    frame,
                    &[key.as_str(), save_key],
                    thumb_design,
                ) {
                    frame.fill_rect(
                        thumb_target.x,
                        thumb_target.y,
                        thumb_target.width,
                        thumb_target.height,
                        [214, 218, 229, 220],
                    );
                    let inset = Rect::new(
                        thumb_design.x + 12,
                        thumb_design.y + thumb_design.height / 2 - 16,
                        thumb_design.width - 24,
                        32,
                    );
                    self.draw_label(
                        frame,
                        renderer,
                        "NO DATA",
                        inset,
                        [92, 100, 118, 255],
                        18,
                    );
                }
            }
            // Slot number digit (1..8) at card-local (14,167).
            let digit_key = format!("card.slot_digits.{variant}.{}", index + 1);
            let save_digit_key = format!("card.slot_digits.save.{}", index + 1);
            let digit_rect = Rect::new(card.x + 14, card.y + 167, 15, 17);
            if !self.draw_asset_in_rect(
                game,
                frame,
                &[digit_key.as_str(), save_digit_key.as_str()],
                digit_rect,
            ) {
                let target = scaled_rect(digit_rect, frame.width, frame.height);
                draw_text(
                    frame,
                    &(index + 1).to_string(),
                    target.x + 1,
                    target.y + 1,
                    [36, 40, 52, 255],
                    if frame.height >= 600 { 2 } else { 1 },
                    0,
                );
            }
            // Timestamp glyphs (date YY/MM/DD, time HH:MM).
            if slot_view.exists {
                let glyphs = parse_card_timestamp(&slot_view.date);
                for (glyph_index, glyph) in glyphs.iter().enumerate() {
                    let pos = timestamp_positions
                        .get(glyph_index)
                        .copied()
                        .unwrap_or([52 + glyph_index as i32 * 12, 166]);
                    let rect = if *glyph == '/' {
                        Rect::new(card.x + pos[0], card.y + pos[1], 6, 19)
                    } else if *glyph == ':' {
                        Rect::new(card.x + pos[0], card.y + pos[1], 4, 14)
                    } else {
                        Rect::new(card.x + pos[0], card.y + pos[1], 10, 18)
                    };
                    let drawn = if glyph.is_ascii_digit() {
                        let digit_key =
                            format!("card.timestamp_digits.{variant}.{glyph}");
                        let save_digit_key =
                            format!("card.timestamp_digits.save.{glyph}");
                        self.draw_asset_in_rect(
                            game,
                            frame,
                            &[digit_key.as_str(), save_digit_key.as_str()],
                            rect,
                        )
                    } else if *glyph == '/' {
                        let key = format!("card.slash.{variant}");
                        let save_key = "card.slash.save";
                        self.draw_asset_in_rect(game, frame, &[key.as_str(), save_key], rect)
                    } else {
                        let key = format!("card.colon.{variant}");
                        let save_key = "card.colon.save";
                        self.draw_asset_in_rect(game, frame, &[key.as_str(), save_key], rect)
                    };
                    if !drawn {
                        let target = scaled_rect(rect, frame.width, frame.height);
                        draw_text(
                            frame,
                            &glyph.to_string(),
                            target.x,
                            target.y,
                            [34, 38, 50, 255],
                            if frame.height >= 600 { 1 } else { 1 },
                            0,
                        );
                    }
                }
            }
            // Title/caption text: comment when non-empty else title, then
            // CP932-aware single-line truncation with ellipsis.
            if slot_view.exists {
                let caption = slot_view.display_caption();
                let truncated = view.title_field_truncated(caption);
                let title_rect = Rect::new(
                    card.x + SAVE_LOAD_TITLE_FIELD_RECT.x,
                    card.y + SAVE_LOAD_TITLE_FIELD_RECT.y,
                    SAVE_LOAD_TITLE_FIELD_RECT.width,
                    SAVE_LOAD_TITLE_FIELD_RECT.height,
                );
                self.draw_label(
                    frame,
                    renderer,
                    &truncated,
                    title_rect,
                    [32, 36, 48, 255],
                    14,
                );
            }
            // Delete-X art: off/disabled for empty slots, active for filled.
            let delete_state = if view.pressed == Some(delete_hit) {
                "click"
            } else if view.hover == Some(delete_hit) {
                "hover"
            } else if slot_view.exists {
                "normal"
            } else {
                "off"
            };
            let primary_x = format!("card.delete_x.{variant}.{delete_state}");
            let fallback_x = format!("card.delete_x.{variant}.normal");
            let save_x = format!("card.delete_x.save.{delete_state}");
            let delete_rect = Rect::new(
                card.x + SAVE_LOAD_DELETE_X_RECT.x,
                card.y + SAVE_LOAD_DELETE_X_RECT.y,
                SAVE_LOAD_DELETE_X_RECT.width,
                SAVE_LOAD_DELETE_X_RECT.height,
            );
            if !self.draw_asset_in_rect(
                game,
                frame,
                &[primary_x.as_str(), fallback_x.as_str(), save_x.as_str()],
                delete_rect,
            ) {
                let target = scaled_rect(delete_rect, frame.width, frame.height);
                let color = if slot_view.exists {
                    [214, 54, 88, 235]
                } else {
                    [176, 180, 194, 160]
                };
                frame.fill_rect(target.x, target.y, target.width, target.height, color);
                let x = if frame.height >= 600 { 1 } else { 1 };
                draw_text(
                    frame,
                    "X",
                    target.x + target.width / 2 - 3,
                    target.y + target.height / 2 - 4,
                    [255, 255, 255, 255],
                    x,
                    0,
                );
            }
        }
    }

    fn draw_bottom_controls(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &SaveLoadView,
    ) {
        // Save <-> Load switch: Save mode shows destination-load; Load mode
        // shows destination-save (disabled when Load was opened from title).
        let switch_role = if view.mode == SaveLoadMode::Save {
            "to_load"
        } else {
            "to_save"
        };
        let switch_disabled =
            view.mode == SaveLoadMode::Load && view.load_from_title && view.popup.is_none();
        let switch_state = if view.pressed == Some(SAVE_LOAD_HIT_SWITCH) {
            "click"
        } else if switch_disabled {
            "off"
        } else if view.hover == Some(SAVE_LOAD_HIT_SWITCH) {
            "hover"
        } else {
            "normal"
        };
        let switch_key = switch_role_key(switch_role, switch_state);
        let switch_normal = switch_role_key(switch_role, "normal");
        let switch_other = if switch_role == "to_load" {
            "switch.to_save.normal"
        } else {
            "switch.to_load.normal"
        };
        if !self.draw_overlay_asset(
            game,
            frame,
            renderer,
            &[
                switch_key.as_str(),
                switch_normal.as_str(),
                switch_other,
            ],
            SAVE_LOAD_SWITCH_RECT,
            true,
            None,
            None,
        ) {
            let target = scaled_rect(SAVE_LOAD_SWITCH_RECT, frame.width, frame.height);
            let color = if switch_disabled {
                [112, 116, 130, 200]
            } else if view.hover == Some(SAVE_LOAD_HIT_SWITCH) {
                [228, 236, 252, 240]
            } else {
                [176, 198, 238, 235]
            };
            frame.fill_rect(target.x, target.y, target.width, target.height, color);
            frame.draw_rect_outline(target, [246, 248, 255, 255], 1);
            if self.overlay.is_enabled() {
                let roles = self.resolved_active_roles(&switch_key, switch_state, None);
                for role in &roles {
                    self.note_overlay_fallback(role, &switch_key, "switch button asset missing");
                }
                self.draw_save_load_role_labels(
                    frame,
                    renderer,
                    &switch_key,
                    switch_state,
                    &roles,
                    None,
                    None,
                );
            } else {
                let label = if view.mode == SaveLoadMode::Save {
                    format!("To {}", self.display_label("load"))
                } else {
                    format!("To {}", self.display_label("save"))
                };
                let inset = Rect::new(
                    SAVE_LOAD_SWITCH_RECT.x + 20,
                    SAVE_LOAD_SWITCH_RECT.y + 20,
                    SAVE_LOAD_SWITCH_RECT.width - 40,
                    36,
                );
                self.draw_label(frame, renderer, &label, inset, [20, 24, 36, 255], 18);
            }
        }

        // Title button (save/load twin variants).
        let title_variant = if view.mode == SaveLoadMode::Save {
            "save"
        } else {
            "load"
        };
        let title_state = if view.pressed == Some(SAVE_LOAD_HIT_TITLE) {
            "click"
        } else if view.hover == Some(SAVE_LOAD_HIT_TITLE) {
            "hover"
        } else {
            "normal"
        };
        let title_primary = title_role_key(title_variant, title_state);
        let title_fallback = title_role_key(title_variant, "normal");
        let title_save = title_role_key("save", "normal");
        if !self.draw_overlay_asset(
            game,
            frame,
            renderer,
            &[title_primary.as_str(), title_fallback.as_str(), title_save.as_str()],
            SAVE_LOAD_TITLE_RECT,
            true,
            None,
            None,
        ) {
            let target = scaled_rect(SAVE_LOAD_TITLE_RECT, frame.width, frame.height);
            frame.fill_rect(
                target.x,
                target.y,
                target.width,
                target.height,
                if view.hover == Some(SAVE_LOAD_HIT_TITLE) {
                    [232, 238, 252, 240]
                } else {
                    [190, 204, 230, 232]
                },
            );
            frame.draw_rect_outline(target, [246, 248, 255, 255], 1);
            if self.overlay.is_enabled() {
                let roles = self.resolved_active_roles(&title_primary, title_state, None);
                for role in &roles {
                    self.note_overlay_fallback(role, &title_primary, "title button asset missing");
                }
                self.draw_save_load_role_labels(
                    frame,
                    renderer,
                    &title_primary,
                    title_state,
                    &roles,
                    None,
                    None,
                );
            } else {
                let inset = Rect::new(
                    SAVE_LOAD_TITLE_RECT.x + 18,
                    SAVE_LOAD_TITLE_RECT.y + 20,
                    SAVE_LOAD_TITLE_RECT.width - 36,
                    36,
                );
                self.draw_label(frame, renderer, "Title", inset, [20, 24, 36, 255], 18);
            }
        }

        // Cancel button.
        let cancel_variant = if view.mode == SaveLoadMode::Save {
            "save"
        } else {
            "load"
        };
        let cancel_state = if view.pressed == Some(SAVE_LOAD_HIT_CANCEL) {
            "click"
        } else if view.hover == Some(SAVE_LOAD_HIT_CANCEL) {
            "hover"
        } else {
            "normal"
        };
        let cancel_primary = cancel_role_key(cancel_variant, cancel_state);
        let cancel_fallback = cancel_role_key(cancel_variant, "normal");
        let cancel_save = cancel_role_key("save", "normal");
        if !self.draw_overlay_asset(
            game,
            frame,
            renderer,
            &[
                cancel_primary.as_str(),
                cancel_fallback.as_str(),
                cancel_save.as_str(),
            ],
            SAVE_LOAD_CANCEL_RECT,
            true,
            None,
            None,
        ) {
            let target = scaled_rect(SAVE_LOAD_CANCEL_RECT, frame.width, frame.height);
            frame.fill_rect(
                target.x,
                target.y,
                target.width,
                target.height,
                if view.hover == Some(SAVE_LOAD_HIT_CANCEL) {
                    [236, 236, 244, 240]
                } else {
                    [204, 206, 220, 232]
                },
            );
            frame.draw_rect_outline(target, [246, 248, 255, 255], 1);
            if self.overlay.is_enabled() {
                let roles = self.resolved_active_roles(&cancel_primary, cancel_state, None);
                for role in &roles {
                    self.note_overlay_fallback(role, &cancel_primary, "cancel button asset missing");
                }
                self.draw_save_load_role_labels(
                    frame,
                    renderer,
                    &cancel_primary,
                    cancel_state,
                    &roles,
                    None,
                    None,
                );
            } else {
                let inset = Rect::new(
                    SAVE_LOAD_CANCEL_RECT.x + 16,
                    SAVE_LOAD_CANCEL_RECT.y + 20,
                    SAVE_LOAD_CANCEL_RECT.width - 32,
                    36,
                );
                let label = self.display_label("cancel");
                self.draw_label(frame, renderer, &label, inset, [20, 24, 36, 255], 18);
            }
        }

        // Bulk delete page/all button.
        let has_any = view.slots.iter().any(|slot| slot.exists);
        let bulk_variant = if view.mode == SaveLoadMode::Save {
            "save"
        } else {
            "load"
        };
        let bulk_state = if view.pressed == Some(SAVE_LOAD_HIT_BULK_DELETE) {
            "click"
        } else if !has_any {
            "off"
        } else if view.hover == Some(SAVE_LOAD_HIT_BULK_DELETE) {
            "hover"
        } else {
            "normal"
        };
        let bulk_primary = bulk_role_key(bulk_variant, bulk_state);
        let bulk_fallback = bulk_role_key(bulk_variant, "normal");
        let bulk_save = bulk_role_key("save", "normal");
        if !self.draw_overlay_asset(
            game,
            frame,
            renderer,
            &[bulk_primary.as_str(), bulk_fallback.as_str(), bulk_save.as_str()],
            SAVE_LOAD_BULK_DELETE_RECT,
            true,
            None,
            None,
        ) {
            let target = scaled_rect(SAVE_LOAD_BULK_DELETE_RECT, frame.width, frame.height);
            let color = if !has_any {
                [114, 118, 132, 180]
            } else if view.hover == Some(SAVE_LOAD_HIT_BULK_DELETE) {
                [246, 196, 216, 242]
            } else {
                [224, 132, 170, 232]
            };
            frame.fill_rect(target.x, target.y, target.width, target.height, color);
            frame.draw_rect_outline(target, [255, 244, 250, 255], 1);
            if self.overlay.is_enabled() {
                let roles = self.resolved_active_roles(&bulk_primary, bulk_state, None);
                for role in &roles {
                    self.note_overlay_fallback(role, &bulk_primary, "bulk delete button asset missing");
                }
                self.draw_save_load_role_labels(
                    frame,
                    renderer,
                    &bulk_primary,
                    bulk_state,
                    &roles,
                    None,
                    None,
                );
            } else {
                let inset = Rect::new(
                    SAVE_LOAD_BULK_DELETE_RECT.x + 8,
                    SAVE_LOAD_BULK_DELETE_RECT.y + 10,
                    SAVE_LOAD_BULK_DELETE_RECT.width - 16,
                    28,
                );
                let label = self.display_label("delete");
                self.draw_label(frame, renderer, &label, inset, [40, 20, 32, 255], 15);
            }
        }
    }

    fn draw_dim(&mut self, game: &Game, frame: &mut FrameBuffer) {
        let drawn = self.draw_asset_named(
            game,
            frame,
            &["dim.primary", "dim.fallback"],
            Rect::new(0, 0, 1280, 720),
            true,
        );
        if !drawn {
            frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 161]);
        }
    }

    fn draw_dialog_frame(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        rect: Rect,
        keys: &[&str],
        heading_role: Option<&'static str>,
        title: &str,
        message: Option<&str>,
    ) {
        let forced: Option<Vec<&'static str>> = heading_role.map(|role| vec![role]);
        let drawn = self.draw_overlay_asset(
            game,
            frame,
            renderer,
            keys,
            rect,
            false,
            None,
            forced.as_deref(),
        );
        if !drawn {
            let target = scaled_rect(rect, frame.width, frame.height);
            frame.fill_rect(target.x, target.y, target.width, target.height, [26, 30, 44, 242]);
            frame.draw_rect_outline(target, [232, 236, 248, 255], 1);
            if self.overlay.is_enabled() {
                if let Some(role) = heading_role {
                    let asset_key = match role {
                        "confirm_heading_save" => "confirm.frame.save",
                        "confirm_heading_overwrite" => "confirm.frame.overwrite",
                        "confirm_heading_load" => "confirm.frame.load",
                        _ => "confirm.frame.save",
                    };
                    let roles = self.resolved_active_roles(asset_key, "normal", Some(&[role]));
                    for role in &roles {
                        self.note_overlay_fallback(role, asset_key, "confirm frame asset missing");
                    }
                    self.draw_save_load_role_labels(
                        frame,
                        renderer,
                        asset_key,
                        "normal",
                        &roles,
                        None,
                        None,
                    );
                } else {
                    let title_rect = Rect::new(rect.x + 18, rect.y + 12, rect.width - 36, 30);
                    self.draw_label(frame, renderer, title, title_rect, [248, 250, 255, 255], 18);
                }
            } else {
                let title_rect = Rect::new(rect.x + 18, rect.y + 12, rect.width - 36, 30);
                self.draw_label(frame, renderer, title, title_rect, [248, 250, 255, 255], 18);
            }
            if let Some(message) = message {
                let message_rect = Rect::new(
                    rect.x + 18,
                    rect.y + rect.height / 2,
                    rect.width - 36,
                    42,
                );
                self.draw_label(frame, renderer, message, message_rect, [232, 236, 246, 255], 15);
            }
        }
    }

    fn draw_confirm_preview(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        view: &SaveLoadView,
        is_load_family: bool,
    ) {
        let variant = if is_load_family { "load" } else { "save" };
        let preview: Option<Rc<Image>> = if is_load_family {
            view.dialog_slot
                .as_ref()
                .and_then(|slot| slot.thumbnail_path.as_deref())
                .and_then(|path| self.load_thumbnail(path))
        } else {
            view.pending_save
                .as_ref()
                .and_then(|pending| pending.preview.clone())
        };
        if let Some(image) = preview {
            if image.width > 0 && image.height > 0 {
                let target = scaled_rect(SAVE_LOAD_CONFIRM_PREVIEW_RECT, frame.width, frame.height);
                draw_image_cover(frame, &image, target);
                return;
            }
        }
        let placeholder_key = format!("card.blank_thumbnail.{variant}");
        if self.draw_asset_in_rect(
            game,
            frame,
            &[placeholder_key.as_str()],
            SAVE_LOAD_CONFIRM_PREVIEW_RECT,
        ) {
            return;
        }
        let diag_key = format!("confirm_preview|{variant}|missing");
        self.note_overlay_diag_once(
            diag_key,
            "save_load.confirm_preview_missing",
            format!(
                "confirmation dialog preview unavailable for {variant} family (no readable thumbnail or placeholder asset); leaving frame preview rectangle blank"
            ),
        );
    }

    fn draw_dialog(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &SaveLoadView,
        dialog: &SaveLoadDialogKind,
    ) {
        self.draw_dim(game, frame);
        match dialog {
            SaveLoadDialogKind::SaveConfirm
            | SaveLoadDialogKind::OverwriteConfirm
            | SaveLoadDialogKind::LoadConfirm
            | SaveLoadDialogKind::QuickSaveConfirm
            | SaveLoadDialogKind::QuickLoadConfirm => {
                let (frame_role, is_load_buttons, quick_or_auto) = match dialog {
                    SaveLoadDialogKind::SaveConfirm => ("save", false, None),
                    SaveLoadDialogKind::OverwriteConfirm => ("overwrite", false, None),
                    SaveLoadDialogKind::LoadConfirm => ("load", true, None),
                    SaveLoadDialogKind::QuickSaveConfirm => ("overwrite", false, Some("quick")),
                    SaveLoadDialogKind::QuickLoadConfirm => ("load", true, Some("quick")),
                    _ => unreachable!(),
                };
                let frame_keys = [
                    format!("confirm.frame.{frame_role}"),
                    "confirm.frame.save".to_string(),
                    "confirm.frame.load".to_string(),
                ];
                let key_refs: Vec<&str> = frame_keys.iter().map(|s| s.as_str()).collect();
                let default_title = match dialog {
                    SaveLoadDialogKind::SaveConfirm => self.display_label("save"),
                    SaveLoadDialogKind::OverwriteConfirm => "Overwrite".into(),
                    SaveLoadDialogKind::LoadConfirm => self.display_label("load"),
                    SaveLoadDialogKind::QuickSaveConfirm => self.display_label("quick"),
                    SaveLoadDialogKind::QuickLoadConfirm => self.display_label("quick"),
                    _ => String::new(),
                };
                let heading_role = match frame_role {
                    "save" => Some("confirm_heading_save"),
                    "overwrite" => Some("confirm_heading_overwrite"),
                    "load" => Some("confirm_heading_load"),
                    _ => None,
                };
                self.draw_dialog_frame(
                    game,
                    frame,
                    renderer,
                    SAVE_LOAD_CONFIRM_FRAME_RECT,
                    &key_refs,
                    heading_role,
                    &default_title,
                    None,
                );
                let variant = if is_load_buttons { "load" } else { "save" };
                // Preview image over the frame's white preview rectangle.
                self.draw_confirm_preview(game, frame, view, is_load_buttons);
                // Caption/message field in the rounded white pill.
                let caption = if is_load_buttons {
                    view.dialog_slot
                        .as_ref()
                        .map(|slot| slot.display_caption())
                        .unwrap_or("")
                } else {
                    view.pending_save
                        .as_ref()
                        .map(|pending| pending.display_caption())
                        .unwrap_or("")
                };
                draw_confirm_caption(
                    frame,
                    renderer,
                    caption,
                    is_load_buttons,
                    SAVE_LOAD_CONFIRM_CAPTION_ORIGIN,
                    SAVE_LOAD_CONFIRM_CAPTION_CLIP_RECT,
                );
                // Fill PAGE / DATE / TIME / NO. fields with dedicated glyphs.
                let slot_number = view
                    .dialog_slot
                    .as_ref()
                    .map(|s| s.slot)
                    .unwrap_or(view.pending_slot)
                    .max(1);
                let card_row = if view.tab == SaveLoadTab::Normal {
                    ((slot_number - 1) % 8) + 1
                } else {
                    slot_number.min(8)
                };
                let page = view.page + 1;
                let draw_glyph = |screen: &mut Self,
                                  frame: &mut FrameBuffer,
                                  keys: &[String],
                                  rect: Rect,
                                  fallback: &str| {
                    let refs: Vec<&str> = keys.iter().map(|s| s.as_str()).collect();
                    if !screen.draw_asset_in_rect(game, frame, &refs, rect) {
                        let target = scaled_rect(rect, frame.width, frame.height);
                        draw_text(
                            frame,
                            fallback,
                            target.x,
                            target.y,
                            [34, 38, 52, 255],
                            1,
                            0,
                        );
                    }
                };
                let badge_kind = quick_or_auto.or_else(|| match view.tab {
                    SaveLoadTab::Quick => Some("quick"),
                    SaveLoadTab::Auto => Some("auto"),
                    SaveLoadTab::Normal => None,
                });
                // PAGE digits: 3 rightmost digits of the 1-based page formatted
                // as %04d. Quick/auto pages use the badge instead of digits.
                if badge_kind.is_none() {
                    let page_text = format!("{:04}", page);
                    let start = page_text.len().saturating_sub(3);
                    for (index, ch) in page_text[start..].chars().enumerate() {
                        let pos = SAVE_LOAD_CONFIRM_PAGE_POSITIONS[index];
                        let key = format!("confirm.file_page_digits.{variant}.{ch}");
                        let rect = Rect::new(pos[0], pos[1], 20, 28);
                        draw_glyph(self, frame, &[key], rect, &ch.to_string());
                    }
                }
                // NO. slot digit (%02d, last character only).
                {
                    let key = format!("confirm.file_index_digits.{variant}.{card_row}");
                    let rect = Rect::new(
                        SAVE_LOAD_CONFIRM_SLOT_POSITION[0],
                        SAVE_LOAD_CONFIRM_SLOT_POSITION[1],
                        22,
                        34,
                    );
                    draw_glyph(
                        self,
                        frame,
                        &[key],
                        rect,
                        &card_row.to_string(),
                    );
                }
                // DATE/TIME glyphs bind to pending new data for save-family
                // dialogs and to stored slot metadata for load-family dialogs.
                let date_text = if is_load_buttons {
                    view.dialog_slot
                        .as_ref()
                        .map(|s| s.date.as_str())
                        .unwrap_or("")
                } else {
                    view.pending_save
                        .as_ref()
                        .map(|pending| pending.date.as_str())
                        .unwrap_or("")
                };
                let glyphs = parse_card_timestamp(date_text);
                for (glyph_index, pos) in SAVE_LOAD_CONFIRM_DATE_POSITIONS.iter().enumerate() {
                    let ch = glyphs[glyph_index];
                    if ch == '/' {
                        let key = format!("confirm.slash.{variant}");
                        let rect = Rect::new(pos[0], pos[1], 10, 20);
                        draw_glyph(self, frame, &[key], rect, "/");
                    } else if ch.is_ascii_digit() {
                        let key = format!("confirm.file_date_digits.{variant}.{ch}");
                        let rect = Rect::new(pos[0], pos[1], 12, 17);
                        draw_glyph(self, frame, &[key], rect, &ch.to_string());
                    }
                }
                for (glyph_index, pos) in SAVE_LOAD_CONFIRM_TIME_POSITIONS.iter().enumerate() {
                    let ch = glyphs[8 + glyph_index];
                    if ch == ':' {
                        let key = format!("confirm.colon.{variant}");
                        let rect = Rect::new(pos[0], pos[1], 5, 17);
                        draw_glyph(self, frame, &[key], rect, ":");
                    } else if ch.is_ascii_digit() {
                        let key = format!("confirm.file_time_digits.{variant}.{ch}");
                        let rect = Rect::new(pos[0], pos[1], 16, 23);
                        draw_glyph(self, frame, &[key], rect, &ch.to_string());
                    }
                }
                // Quick/auto badge overlay replaces the PAGE digits.
                if let Some(kind) = badge_kind {
                    let key = if kind == "quick" {
                        "confirm.quick_badge"
                    } else {
                        "confirm.auto_badge"
                    };
                    if !self.draw_overlay_asset(
                        game,
                        frame,
                        renderer,
                        &[key],
                        SAVE_LOAD_QUICK_BADGE_RECT,
                        false,
                        None,
                        None,
                    ) {
                        let target = scaled_rect(
                            SAVE_LOAD_QUICK_BADGE_RECT,
                            frame.width,
                            frame.height,
                        );
                        frame.fill_rect(
                            target.x,
                            target.y,
                            target.width,
                            target.height,
                            [164, 152, 248, 255],
                        );
                        if self.overlay.is_enabled() {
                            let roles = self.resolved_active_roles(key, "normal", None);
                            for role in &roles {
                                self.note_overlay_fallback(
                                    role,
                                    key,
                                    "quick/auto badge asset missing",
                                );
                            }
                            self.draw_save_load_role_labels(
                                frame,
                                renderer,
                                key,
                                "normal",
                                &roles,
                                None,
                                None,
                            );
                        } else {
                            let label = if kind == "quick" {
                                self.display_label("quick")
                            } else {
                                self.display_label("auto")
                            };
                            self.draw_label(
                                frame,
                                renderer,
                                &label,
                                SAVE_LOAD_QUICK_BADGE_RECT,
                                [255, 255, 255, 255],
                                14,
                            );
                        }
                    }
                }
                let confirm_role = if is_load_buttons {
                    "load_confirm"
                } else {
                    "save_confirm"
                };
                let cancel_role = if is_load_buttons {
                    "load_cancel"
                } else {
                    "save_cancel"
                };
                for (rect, role, fallback_label, hit_id, is_accept) in [
                    (
                        SAVE_LOAD_CONFIRM_ACCEPT_RECT,
                        confirm_role,
                        self.display_label("confirm"),
                        SAVE_LOAD_HIT_DIALOG_ACCEPT,
                        true,
                    ),
                    (
                        SAVE_LOAD_CONFIRM_CANCEL_RECT,
                        cancel_role,
                        self.display_label("cancel"),
                        SAVE_LOAD_HIT_DIALOG_CANCEL,
                        false,
                    ),
                ] {
                    let selected = (is_accept && view.dialog_selected == 0)
                        || (!is_accept && view.dialog_selected == 1);
                    let state = if view.pressed == Some(hit_id) {
                        "click"
                    } else if view.hover == Some(hit_id) || selected {
                        "hover"
                    } else {
                        "normal"
                    };
                    let key = confirm_button_role_key(role, state);
                    let normal = confirm_button_role_key(role, "normal");
                    let save_normal = confirm_button_role_key(
                        if is_accept {
                            "save_confirm"
                        } else {
                            "save_cancel"
                        },
                        "normal",
                    );
                    if !self.draw_overlay_asset(
                        game,
                        frame,
                        renderer,
                        &[key.as_str(), normal.as_str(), save_normal.as_str()],
                        rect,
                        true,
                        None,
                        None,
                    ) {
                        let target = scaled_rect(rect, frame.width, frame.height);
                        let color = if view.hover == Some(hit_id) || selected {
                            [230, 182, 214, 242]
                        } else {
                            [202, 208, 226, 235]
                        };
                        frame.fill_rect(target.x, target.y, target.width, target.height, color);
                        frame.draw_rect_outline(target, [250, 250, 255, 255], 1);
                        if self.overlay.is_enabled() {
                            let roles = self.resolved_active_roles(&key, state, None);
                            for role_name in &roles {
                                self.note_overlay_fallback(
                                    role_name,
                                    &key,
                                    "confirm button asset missing",
                                );
                            }
                            self.draw_save_load_role_labels(
                                frame,
                                renderer,
                                &key,
                                state,
                                &roles,
                                None,
                                None,
                            );
                        } else {
                            let label_rect = Rect::new(
                                rect.x + 12,
                                rect.y + 12,
                                rect.width - 24,
                                22,
                            );
                            self.draw_label(
                                frame,
                                renderer,
                                &fallback_label,
                                label_rect,
                                [22, 24, 36, 255],
                                15,
                            );
                        }
                    }
                }
            }
            SaveLoadDialogKind::DeleteSlot { .. }
            | SaveLoadDialogKind::DeletePage
            | SaveLoadDialogKind::DeleteQuickAll
            | SaveLoadDialogKind::DeleteAutoAll
            | SaveLoadDialogKind::TitleConfirm => {
                let (keys, strip_rect, fallback_msg) = match dialog {
                    SaveLoadDialogKind::DeleteSlot { slot } => (
                        vec!["confirm.delete_prompt.page_slot"],
                        Rect::new(366, 281, 560, 65),
                        format!("Delete slot {slot}?"),
                    ),
                    SaveLoadDialogKind::DeletePage => (
                        vec!["confirm.delete_prompt.page_all"],
                        Rect::new(366, 281, 576, 65),
                        "Delete all save data on this page?".into(),
                    ),
                    SaveLoadDialogKind::DeleteQuickAll => (
                        vec!["confirm.delete_prompt.quick_all"],
                        Rect::new(332, 281, 616, 65),
                        "Delete all quick-save data?".into(),
                    ),
                    SaveLoadDialogKind::DeleteAutoAll => (
                        vec!["confirm.delete_prompt.auto_all"],
                        Rect::new(350, 281, 578, 65),
                        "Delete all auto-save data?".into(),
                    ),
                    SaveLoadDialogKind::TitleConfirm => (
                        vec!["confirm.message_strip.title"],
                        Rect::new(492, 316, 293, 30),
                        "Return to title?".into(),
                    ),
                    _ => unreachable!(),
                };
                self.draw_dialog_frame(
                    game,
                    frame,
                    renderer,
                    SAVE_LOAD_SMALL_FRAME_RECT,
                    &["confirm.small_frame"],
                    None,
                    &self.display_label("confirm"),
                    None,
                );
                let key_refs: Vec<&str> = keys.iter().map(|s| *s).collect();
                if !self.draw_overlay_asset(
                    game,
                    frame,
                    renderer,
                    &key_refs,
                    strip_rect,
                    false,
                    None,
                    None,
                ) {
                    let target = scaled_rect(strip_rect, frame.width, frame.height);
                    frame.fill_rect(target.x, target.y, target.width, target.height, [52, 58, 78, 238]);
                    frame.draw_rect_outline(target, [236, 240, 250, 255], 1);
                    if self.overlay.is_enabled() {
                        let asset_key = key_refs.first().copied().unwrap_or("");
                        let roles = self.resolved_active_roles(asset_key, "normal", None);
                        for role in &roles {
                            self.note_overlay_fallback(role, asset_key, "prompt strip asset missing");
                        }
                        self.draw_save_load_role_labels(
                            frame,
                            renderer,
                            asset_key,
                            "normal",
                            &roles,
                            None,
                            None,
                        );
                    } else {
                        self.draw_label(
                            frame,
                            renderer,
                            &fallback_msg,
                            Rect::new(strip_rect.x + 12, strip_rect.y + 14, strip_rect.width - 24, 32),
                            [248, 250, 255, 255],
                            16,
                        );
                    }
                }
                for (rect, role, label, hit_id, accept) in [
                    (
                        SAVE_LOAD_YES_RECT,
                        "confirm.yes",
                        self.display_label("yes"),
                        SAVE_LOAD_HIT_DIALOG_YES,
                        true,
                    ),
                    (
                        SAVE_LOAD_NO_RECT,
                        "confirm.no",
                        self.display_label("no"),
                        SAVE_LOAD_HIT_DIALOG_NO,
                        false,
                    ),
                ] {
                    let selected = (accept && view.dialog_selected == 0)
                        || (!accept && view.dialog_selected == 1);
                    let state = if view.pressed == Some(hit_id) {
                        "click"
                    } else if view.hover == Some(hit_id) || selected {
                        "hover"
                    } else {
                        "normal"
                    };
                    let key = format!("{role}.{state}");
                    let normal = format!("{role}.normal");
                    if !self.draw_overlay_asset(
                        game,
                        frame,
                        renderer,
                        &[key.as_str(), normal.as_str()],
                        rect,
                        true,
                        None,
                        None,
                    ) {
                        let target = scaled_rect(rect, frame.width, frame.height);
                        frame.fill_rect(
                            target.x,
                            target.y,
                            target.width,
                            target.height,
                            if view.hover == Some(hit_id) || selected {
                                [228, 190, 216, 242]
                            } else {
                                [198, 204, 224, 235]
                            },
                        );
                        frame.draw_rect_outline(target, [250, 250, 255, 255], 1);
                        if self.overlay.is_enabled() {
                            let roles = self.resolved_active_roles(&key, state, None);
                            for role_name in &roles {
                                self.note_overlay_fallback(
                                    role_name,
                                    &key,
                                    "yes/no button asset missing",
                                );
                            }
                            self.draw_save_load_role_labels(
                                frame,
                                renderer,
                                &key,
                                state,
                                &roles,
                                None,
                                None,
                            );
                        } else {
                            self.draw_label(
                                frame,
                                renderer,
                                &label,
                                Rect::new(rect.x + 12, rect.y + 12, rect.width - 24, 24),
                                [22, 24, 36, 255],
                                15,
                            );
                        }
                    }
                }
            }
            SaveLoadDialogKind::Error { message } => {
                let message = view.error_message.as_deref().unwrap_or(message.as_str());
                self.draw_dialog_frame(
                    game,
                    frame,
                    renderer,
                    SAVE_LOAD_LARGE_FRAME_RECT,
                    &["confirm.large_frame", "confirm.small_frame"],
                    None,
                    &self.display_label("error"),
                    Some(message),
                );
                if self.draw_asset_in_rect(game, frame, &["confirm.large_frame"], SAVE_LOAD_LARGE_FRAME_RECT)
                    || self.draw_asset_in_rect(game, frame, &["confirm.small_frame"], SAVE_LOAD_LARGE_FRAME_RECT)
                {
                    let msg_rect = Rect::new(
                        SAVE_LOAD_LARGE_FRAME_RECT.x + 28,
                        SAVE_LOAD_LARGE_FRAME_RECT.y + 52,
                        SAVE_LOAD_LARGE_FRAME_RECT.width - 56,
                        70,
                    );
                    self.draw_label(
                        frame,
                        renderer,
                        message,
                        msg_rect,
                        [244, 246, 252, 255],
                        15,
                    );
                }
                let state = if view.pressed == Some(SAVE_LOAD_HIT_DIALOG_OK) {
                    "click"
                } else if view.hover == Some(SAVE_LOAD_HIT_DIALOG_OK) {
                    "hover"
                } else {
                    "normal"
                };
                let key = format!("confirm.yes.{state}");
                let normal = "confirm.yes.normal";
                if !self.draw_overlay_asset(
                    game,
                    frame,
                    renderer,
                    &[key.as_str(), normal],
                    SAVE_LOAD_YES_RECT,
                    true,
                    None,
                    None,
                ) {
                    let target = scaled_rect(SAVE_LOAD_YES_RECT, frame.width, frame.height);
                    frame.fill_rect(target.x, target.y, target.width, target.height, [202, 208, 226, 235]);
                    frame.draw_rect_outline(target, [250, 250, 255, 255], 1);
                    if self.overlay.is_enabled() {
                        let roles = self.resolved_active_roles(&key, state, None);
                        for role_name in &roles {
                            self.note_overlay_fallback(
                                role_name,
                                &key,
                                "yes/no button asset missing",
                            );
                        }
                        self.draw_save_load_role_labels(
                            frame,
                            renderer,
                            &key,
                            state,
                            &roles,
                            None,
                            None,
                        );
                    } else {
                        self.draw_label(
                            frame,
                            renderer,
                            "OK",
                            Rect::new(
                                SAVE_LOAD_YES_RECT.x + 12,
                                SAVE_LOAD_YES_RECT.y + 12,
                                SAVE_LOAD_YES_RECT.width - 24,
                                24,
                            ),
                            [22, 24, 36, 255],
                            15,
                        );
                    }
                }
            }
        }
    }

    fn load_thumbnail(&mut self, path: &Path) -> Option<Rc<Image>> {
        if let Some(cached) = self.thumbnail_cache.get(path) {
            return cached.clone();
        }
        let image = match std::fs::read(path) {
            Ok(data) => {
                let decoded = match decode_png_rgba(&data) {
                    Ok(image) => Ok(image),
                    Err(png_err) => decode_image(&data)
                        .map_err(|bmp_err| format!("{png_err}; {bmp_err}")),
                };
                match decoded {
                    Ok(image) => Some(Rc::new(image)),
                    Err(exc) => {
                        self.diagnostics.push(Diagnostic::new(
                            "warning",
                            "save_load.thumbnail_decode_failed",
                            format!("could not decode slot thumbnail {}: {exc}", path.display()),
                            None,
                        ));
                        None
                    }
                }
            }
            Err(_) => None,
        };
        self.thumbnail_cache.insert(path.to_path_buf(), image.clone());
        image
    }

    /// Decode or reuse a cached slot thumbnail. Returns a shared handle.
    #[doc(hidden)]
    pub fn cached_thumbnail(&mut self, path: &Path) -> Option<Rc<Image>> {
        self.load_thumbnail(path)
    }
}

fn read_be_u32(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

fn inflate_stored_zlib(data: &[u8]) -> Result<Vec<u8>, String> {
    if data.len() < 6 {
        return Err("zlib stream too short".into());
    }
    let cmf = data[0];
    let flg = data[1];
    if cmf & 0x0f != 8 {
        return Err("unsupported zlib compression method".into());
    }
    if ((u16::from(cmf) << 8) | u16::from(flg)) % 31 != 0 {
        return Err("invalid zlib header checksum".into());
    }
    if flg & 0x20 != 0 {
        return Err("zlib preset dictionary unsupported".into());
    }
    let mut pos = 2usize;
    let mut out = Vec::new();
    loop {
        if pos >= data.len() {
            return Err("truncated deflate block".into());
        }
        let header = data[pos];
        pos += 1;
        let bfinal = header & 1 != 0;
        let btype = (header >> 1) & 3;
        if btype != 0 {
            return Err(format!("unsupported deflate block type {btype} (stored blocks only)"));
        }
        if pos + 4 > data.len() {
            return Err("truncated stored block header".into());
        }
        let len = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        let nlen = u16::from_le_bytes([data[pos + 2], data[pos + 3]]) as usize;
        if len ^ 0xFFFF != nlen {
            return Err("stored block length check failed".into());
        }
        pos += 4;
        if pos + len > data.len() {
            return Err("truncated stored block payload".into());
        }
        out.extend_from_slice(&data[pos..pos + len]);
        pos += len;
        if bfinal {
            break;
        }
    }
    Ok(out)
}

fn paeth(a: u8, b: u8, c: u8) -> u8 {
    let p = i32::from(a) + i32::from(b) - i32::from(c);
    let pa = (p - i32::from(a)).abs();
    let pb = (p - i32::from(b)).abs();
    let pc = (p - i32::from(c)).abs();
    if pa <= pb && pa <= pc {
        a
    } else if pb <= pc {
        b
    } else {
        c
    }
}

pub(crate) fn decode_png_rgba(data: &[u8]) -> Result<Image, String> {
    if data.len() < 8 || &data[..8] != b"\x89PNG\r\n\x1a\n" {
        return Err("invalid PNG signature".into());
    }
    let mut pos = 8usize;
    let mut width = 0u32;
    let mut height = 0u32;
    let mut color_type = 6u8;
    let mut bit_depth = 8u8;
    let mut idat = Vec::new();
    while pos + 8 <= data.len() {
        let len = read_be_u32(data, pos).ok_or("truncated PNG chunk")? as usize;
        let kind = &data[pos + 4..pos + 8];
        let payload_start = pos + 8;
        let payload_end = payload_start.checked_add(len).ok_or("PNG chunk overflow")?;
        if payload_end + 4 > data.len() {
            return Err("truncated PNG chunk payload".into());
        }
        let payload = &data[payload_start..payload_end];
        match kind {
            b"IHDR" => {
                if payload.len() < 13 {
                    return Err("short IHDR".into());
                }
                width = read_be_u32(payload, 0).unwrap_or(0);
                height = read_be_u32(payload, 4).unwrap_or(0);
                bit_depth = payload[8];
                color_type = payload[9];
            }
            b"IDAT" => idat.extend_from_slice(payload),
            b"IEND" => break,
            _ => {}
        }
        pos = payload_end + 4;
    }
    if width == 0 || height == 0 || width > crate::alp::MAX_IMAGE_DIM as u32 || height > crate::alp::MAX_IMAGE_DIM as u32 {
        return Err(format!("unsupported PNG dimensions {width}x{height}"));
    }
    if bit_depth != 8 || !matches!(color_type, 2 | 6) {
        return Err(format!(
            "unsupported PNG format bit_depth={bit_depth} color_type={color_type}"
        ));
    }
    let channels = if color_type == 6 { 4usize } else { 3usize };
    let raw = inflate_stored_zlib(&idat)?;
    let stride = width as usize * channels;
    let expected = (stride + 1) * height as usize;
    if raw.len() < expected {
        return Err(format!(
            "PNG pixel data too short: expected {expected}, got {}",
            raw.len()
        ));
    }
    let mut rgba = vec![0u8; width as usize * height as usize * 4];
    let mut prev = vec![0u8; stride];
    let mut cur = vec![0u8; stride];
    for y in 0..height as usize {
        let base = y * (stride + 1);
        let filter = raw[base];
        let line = &raw[base + 1..base + 1 + stride];
        for x in 0..stride {
            let left = if x >= channels { cur[x - channels] } else { 0 };
            let up = prev[x];
            let up_left = if x >= channels { prev[x - channels] } else { 0 };
            cur[x] = match filter {
                0 => line[x],
                1 => line[x].wrapping_add(left),
                2 => line[x].wrapping_add(up),
                3 => line[x].wrapping_add(((u16::from(left) + u16::from(up)) / 2) as u8),
                4 => line[x].wrapping_add(paeth(left, up, up_left)),
                other => return Err(format!("unsupported PNG filter {other}")),
            };
        }
        for x in 0..width as usize {
            let src = x * channels;
            let dst = (y * width as usize + x) * 4;
            if channels == 4 {
                rgba[dst..dst + 4].copy_from_slice(&cur[src..src + 4]);
            } else {
                rgba[dst] = cur[src];
                rgba[dst + 1] = cur[src + 1];
                rgba[dst + 2] = cur[src + 2];
                rgba[dst + 3] = 255;
            }
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    Ok(Image {
        format: "PNG".into(),
        width: width as usize,
        height: height as usize,
        rgba,
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(channels as i32 * 8),
        header_bits_per_pixel: Some(bit_depth as i32 * channels as i32),
        diagnostics: Vec::new(),
    })
}

fn draw_image_cover(frame: &mut FrameBuffer, image: &Image, target: Rect) {
    if target.width <= 0 || target.height <= 0 || image.width == 0 || image.height == 0 {
        return;
    }
    let target_aspect = target.width as f64 / target.height as f64;
    let image_aspect = image.width as f64 / image.height as f64;
    let (src_w, src_h) = if image_aspect > target_aspect {
        (image.height as f64 * target_aspect, image.height as f64)
    } else {
        (image.width as f64, image.width as f64 / target_aspect)
    };
    let src_x = (image.width as f64 - src_w) / 2.0;
    let src_y = (image.height as f64 - src_h) / 2.0;
    for dy in 0..target.height {
        let ty = target.y + dy;
        if ty < 0 || ty >= frame.height {
            continue;
        }
        let ny = (dy as f64 + 0.5) / target.height as f64;
        let sy = ((src_y + ny * src_h).floor() as isize)
            .clamp(0, image.height as isize - 1) as usize;
        for dx in 0..target.width {
            let tx = target.x + dx;
            if tx < 0 || tx >= frame.width {
                continue;
            }
            let nx = (dx as f64 + 0.5) / target.width as f64;
            let sx = ((src_x + nx * src_w).floor() as isize)
                .clamp(0, image.width as isize - 1) as usize;
            let offset = (sy * image.width + sx) * 4;
            let sa = image.rgba[offset + 3];
            if sa == 0 {
                continue;
            }
            frame.blend_pixel_at(
                tx,
                ty,
                image.rgba[offset],
                image.rgba[offset + 1],
                image.rgba[offset + 2],
                sa,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// v5.8 page/slot mapping helpers

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SlotLocation {
    pub family: SlotFamily,
    pub page: usize, // 0-based; always 0 quick/auto
    pub row: usize,  // 0-based 0..7
    pub slot: u32,   // native 1-based logical slot
}

pub fn v58_slot_location(family: SlotFamily, page: usize, row: usize) -> SlotLocation {
    let row = row.min(7);
    match family {
        SlotFamily::Normal => {
            let page = page.min(49);
            SlotLocation {
                family,
                page,
                row,
                slot: (page * 8 + row + 1) as u32,
            }
        }
        SlotFamily::Quick | SlotFamily::Auto => SlotLocation {
            family,
            page: 0,
            row,
            slot: (row + 1) as u32,
        },
    }
}

pub fn v58_slot_page_row(family: SlotFamily, slot: u32) -> (usize, usize) {
    let slot = slot.max(1);
    match family {
        SlotFamily::Normal => {
            let index = (slot - 1) as usize;
            (index / 8, index % 8)
        }
        SlotFamily::Quick | SlotFamily::Auto => (0, ((slot - 1) as usize).min(7)),
    }
}

pub fn v58_page_count(family: SlotFamily, layout: &crate::ui_pack::SaveLoadLayout) -> usize {
    match family {
        SlotFamily::Normal => layout.page_count.max(1),
        SlotFamily::Quick | SlotFamily::Auto => 1,
    }
}

/// Reference-filename semantics used for import/export mapping only; native
/// authoritative storage remains `slot_NNNN`/`qslot_NNNN`/`aslot_NNNN`.
pub fn v58_reference_stem(family: SlotFamily, slot: u32) -> String {
    match family {
        SlotFamily::Normal => {
            let (page, row) = v58_slot_page_row(family, slot);
            format!("save{:04}_{:02}", page + 1, row + 1)
        }
        SlotFamily::Quick => format!("qsave{:02}", slot.clamp(1, 8)),
        SlotFamily::Auto => format!("asave{:02}", slot.clamp(1, 8)),
    }
}

pub fn format_display_timestamp(date: &str) -> String {
    let glyphs = parse_card_timestamp(date);
    format!(
        "{}{}{}{}{}{}{}{} {}{}{}{}{}",
        glyphs[0],
        glyphs[1],
        glyphs[2],
        glyphs[3],
        glyphs[4],
        glyphs[5],
        glyphs[6],
        glyphs[7],
        glyphs[8],
        glyphs[9],
        glyphs[10],
        glyphs[11],
        glyphs[12]
    )
}

#[allow(dead_code)]
fn _keep_types(_: &KaguyaError, _: &Value, _: &Map<String, Value>) {}
