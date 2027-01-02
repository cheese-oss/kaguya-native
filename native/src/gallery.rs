//! Stylized build-D/v5.8 CG and Scene gallery screens.
//!
//! Clean-room implementation of the gallery contract: params data
//! pipeline (`picture gallery` -> `Cg` -> thumbnail records, `scene gallery` -> `Scenes` /
//! named position), stable keyed unlock state, generic UI-pack parser/selectors,
//! deterministic `vrm.arc` geometry/name discovery, 3x3 cell grid, selector
//! paging, recovery rate, CG detail composition/navigation and Scene replay
//! target resolution. No title-specific group names, asset stems, artwork or
//! scene text live here.

use std::rc::Rc;
use crate::screen_assets::{IMAGE_HEADER_BYTES, read_stored};
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use crate::alp::Image;
use crate::binary::Diagnostic;
use crate::fonts::TextRenderer;
use crate::game::{Game, ResolvedFile};
use crate::game::table_position;
use crate::params::{ParamsFile, SceneGalleryItem};
use crate::persistence::SecretIni;
use crate::render::{FrameBuffer, MenuHitRegion, draw_text};
use crate::screen_assets::{
    ImageHeader, IndexedImage, draw_in_design_rect, entry_stem, find_vrm_archive, load_cached_image, parse_image_header,
};
use crate::screen_util::push_diag;
use crate::ui::{Rect, scaled_rect};
use crate::ui_labels::{
    ResolvedUiLabelOverlay, UiLabelAlignX, UiLabelAlignY, UiLabelBoxes, UiLabelDrawSpec,
    UiLabelDrawStyle, UiLabelRuntimeSources, clean_gallery_base_bmp_image,
    clean_gallery_detail_back_image,
    clean_gallery_page_arrow_image, clean_gallery_page_unit_image,
    clean_gallery_switch_button_image, draw_label, gallery_detail_back_draw_box,
    gallery_group_name_draw_boxes, gallery_page_arrow_draw_box, gallery_page_unit_draw_box,
    gallery_recovery_draw_box, gallery_switch_label_safe_box, resolve_gallery_detail_back_style,
    resolve_gallery_group_name_styles, resolve_gallery_page_arrow_style,
    resolve_gallery_page_unit_style, resolve_gallery_recovery_style,
    resolve_gallery_switch_label_style,
};
use crate::ui_pack::{
    AssetSelector, GalleryConfigPack, GalleryDetailPack, GalleryLayout, GalleryPack,
    GalleryScreenPack, PercentageRoundingPolicy, StatePosition, UiPack, UnlockUpdatePolicy,
};

pub const GALLERY_CELLS_PER_PAGE: usize = 9;
pub const GALLERY_MAX_PAGES: usize = 3;
pub const GALLERY_MAX_CELLS: usize = GALLERY_CELLS_PER_PAGE * GALLERY_MAX_PAGES;
pub const GALLERY_DETAIL_VARIATIONS_PER_PAGE: usize = 9;
/// One scroll step of a picture larger than the screen, on the 1280x720 layout.
pub const GALLERY_DETAIL_SCROLL_STEP: i32 = 40;
pub const GALLERY_SWITCH_SIZE: [i32; 2] = [219, 39];
pub const GALLERY_SELECTOR_SIZE: [i32; 2] = [90, 90];

pub const SCENE_REPLAY_FAILED_MESSAGE: &str = "The scene replay failed.";
pub const SCENE_REPLAY_INVALID_MESSAGE: &str = "The scene replay is set up wrongly.";

// Detail control geometry (design-space 1280x720, build-D AP-2 origins).
pub const DETAIL_PANEL_RECT: Rect = Rect::new(1011, 107, 238, 533);
pub const DETAIL_BOTTOM_BAR_RECT: Rect = Rect::new(840, 658, 308, 50);
pub const DETAIL_PAGE_PREV_RECT: Rect = Rect::new(1073, 580, 51, 34);
pub const DETAIL_PAGE_NEXT_RECT: Rect = Rect::new(1137, 580, 51, 34);
pub const DETAIL_DIFF_PREV_NORMAL_RECT: Rect = Rect::new(876, 667, 15, 32);
pub const DETAIL_DIFF_PREV_ACTIVE_RECT: Rect = Rect::new(866, 665, 36, 36);
pub const DETAIL_DIFF_NEXT_NORMAL_RECT: Rect = Rect::new(1064, 667, 15, 32);
pub const DETAIL_DIFF_NEXT_ACTIVE_RECT: Rect = Rect::new(1053, 665, 36, 36);
pub const DETAIL_FRAME_NORMAL_RECT: Rect = Rect::new(1011, 671, 25, 22);
pub const DETAIL_FRAME_ACTIVE_RECT: Rect = Rect::new(1010, 669, 27, 27);
pub const DETAIL_HIDE_NORMAL_RECT: Rect = Rect::new(1100, 670, 26, 26);
pub const DETAIL_HIDE_ACTIVE_RECT: Rect = Rect::new(1098, 668, 30, 30);
pub const DETAIL_BACK_NORMAL_RECT: Rect = Rect::new(1176, 652, 82, 57);
pub const DETAIL_BACK_ACTIVE_RECT: Rect = Rect::new(1177, 654, 81, 54);
// Clean-room panel row layout (exact panel row coordinates are unknown).
pub const DETAIL_VALUE_BUTTON_RECT: Rect = Rect::new(1032, 140, 97, 35);
pub const DETAIL_VALUE_DIGIT_RECT: Rect = Rect::new(1140, 146, 26, 24);

// Grid/hit-region IDs.
pub const GALLERY_HIT_CELL_BASE: i32 = 0; // 0..8 visible cells
pub const GALLERY_HIT_SELECTOR_BASE: i32 = 10; // 10..14 visible selectors
pub const GALLERY_HIT_CELL_PAGE_PREV: i32 = 20;
pub const GALLERY_HIT_CELL_PAGE_NEXT: i32 = 21;
pub const GALLERY_HIT_SELECTOR_PAGE_PREV: i32 = 30;
pub const GALLERY_HIT_SELECTOR_PAGE_NEXT: i32 = 31;
pub const GALLERY_HIT_SWITCH_CG: i32 = 40;
pub const GALLERY_HIT_SWITCH_SCENE: i32 = 41;
pub const GALLERY_HIT_SWITCH_MUSIC: i32 = 42;
pub const GALLERY_HIT_SWITCH_TITLE: i32 = 43;
pub const GALLERY_HIT_DETAIL_PAGE_PREV: i32 = 50;
pub const GALLERY_HIT_DETAIL_PAGE_NEXT: i32 = 51;
pub const GALLERY_HIT_DETAIL_DIFF_PREV: i32 = 52;
pub const GALLERY_HIT_DETAIL_DIFF_NEXT: i32 = 53;
pub const GALLERY_HIT_DETAIL_FRAME_TOGGLE: i32 = 54;
pub const GALLERY_HIT_DETAIL_HIDE_UI: i32 = 55;
pub const GALLERY_HIT_DETAIL_BACK: i32 = 56;
pub const GALLERY_HIT_DETAIL_VALUE_BUTTON: i32 = 57;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum GalleryKind {
    Cg,
    Scene,
}

impl GalleryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cg => "cg",
            Self::Scene => "scene",
        }
    }

    pub fn screen_key(self) -> &'static str {
        match self {
            Self::Cg => "picture gallery",
            Self::Scene => "scene gallery",
        }
    }

    pub fn switch_destinations(self) -> [GallerySwitchTarget; 3] {
        match self {
            Self::Cg => [
                GallerySwitchTarget::Scene,
                GallerySwitchTarget::Music,
                GallerySwitchTarget::Title,
            ],
            Self::Scene => [
                GallerySwitchTarget::Cg,
                GallerySwitchTarget::Music,
                GallerySwitchTarget::Title,
            ],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GallerySwitchTarget {
    Cg,
    Scene,
    Music,
    Title,
}

impl GallerySwitchTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Cg => "cg",
            Self::Scene => "scene",
            Self::Music => "music",
            Self::Title => "title",
        }
    }

    pub fn hit_id(self) -> i32 {
        match self {
            Self::Cg => GALLERY_HIT_SWITCH_CG,
            Self::Scene => GALLERY_HIT_SWITCH_SCENE,
            Self::Music => GALLERY_HIT_SWITCH_MUSIC,
            Self::Title => GALLERY_HIT_SWITCH_TITLE,
        }
    }

    pub fn from_hit_id(id: i32) -> Option<Self> {
        match id {
            GALLERY_HIT_SWITCH_CG => Some(Self::Cg),
            GALLERY_HIT_SWITCH_SCENE => Some(Self::Scene),
            GALLERY_HIT_SWITCH_MUSIC => Some(Self::Music),
            GALLERY_HIT_SWITCH_TITLE => Some(Self::Title),
            _ => None,
        }
    }

    pub fn default_label(self) -> &'static str {
        match self {
            Self::Cg => "CG",
            Self::Scene => "Scene",
            Self::Music => "Music",
            Self::Title => "Title",
        }
    }
}

pub use crate::screen_assets::AssetRef as GalleryAssetRef;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryCellData {
    /// Stable item key within its Regist group (`picture gallery` item Name or
    /// `scene gallery` item Name, falling back to File/index if malformed).
    pub item_name: String,
    /// `scene gallery` item `File` string (named position lookup key).
    pub scene_file: String,
    pub cg_group_index: Option<usize>,
    pub cg_group_name: Option<String>,
    pub variation_layer_group_indices: Vec<i32>,
    /// Stable per-variation keys (`fm:<layer group index>[#occurrence]`).
    pub variation_keys: Vec<String>,
    pub named_position_name: Option<String>,
    pub scene_script_index: Option<i32>,
    pub scene_byte_offset: Option<i32>,
    pub scene_target_valid: bool,
    pub thumbnail_label: Option<String>,
    pub thumbnail_entry: Option<GalleryAssetRef>,
    pub thumbnail_stem: Option<String>,
    /// Key used for `gallery.scene.thumbnail_selector` / `gallery.cg.thumbnail_selector`.
    pub thumbnail_key: Option<String>,
    pub diagnostics: Vec<String>,
}

impl Default for GalleryCellData {
    fn default() -> Self {
        Self {
            item_name: String::new(),
            scene_file: String::new(),
            cg_group_index: None,
            cg_group_name: None,
            variation_layer_group_indices: Vec::new(),
            variation_keys: Vec::new(),
            named_position_name: None,
            scene_script_index: None,
            scene_byte_offset: None,
            scene_target_valid: false,
            thumbnail_label: None,
            thumbnail_entry: None,
            thumbnail_stem: None,
            thumbnail_key: None,
            diagnostics: Vec::new(),
        }
    }
}

impl GalleryCellData {
    pub fn variation_total(&self) -> usize {
        self.variation_keys.len()
    }

    pub fn variation_unlocked_count(&self, unlocks: &GalleryUnlockState) -> usize {
        let Some(group) = self.cg_group_name.as_deref() else {
            return 0;
        };
        let Some(items) = unlocks.cg.get(group) else {
            return 0;
        };
        self.variation_keys
            .iter()
            .filter(|key| items.contains(key.as_str()))
            .count()
    }

    pub fn is_cg_cell_unlocked(&self, unlocks: &GalleryUnlockState) -> bool {
        self.variation_unlocked_count(unlocks) > 0
    }

    pub fn variation_key(&self, variation_index: usize) -> Option<&str> {
        self.variation_keys.get(variation_index).map(String::as_str)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryGroupData {
    pub kind: GalleryKind,
    pub name: String,
    pub cells: Vec<GalleryCellData>,
    pub diagnostics: Vec<String>,
}

impl GalleryGroupData {
    pub fn total(&self) -> usize {
        self.cells.len()
    }

    pub fn unlocked_count(&self, kind: GalleryKind, unlocks: &GalleryUnlockState) -> usize {
        match kind {
            GalleryKind::Cg => self
                .cells
                .iter()
                .map(|cell| cell.variation_unlocked_count(unlocks))
                .sum(),
            GalleryKind::Scene => {
                let set = unlocks.scene.get(&self.name);
                self.cells
                    .iter()
                    .filter(|cell| {
                        set.is_some_and(|items| items.contains(cell.item_name.as_str()))
                    })
                    .count()
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryCgVariationGroup {
    pub name: String,
    pub layer_group_indices: Vec<i32>,
    pub variation_keys: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GalleryData {
    pub picture_groups: Vec<GalleryGroupData>,
    pub scene_groups: Vec<GalleryGroupData>,
    /// All `params.dat` `Cg` groups in order, used for counters and
    /// layer group-based gameplay unlocks.
    pub cg_variations: Vec<GalleryCgVariationGroup>,
    /// Flattened `(group, variation_key)` pairs in original `secret.ini`
    /// stream-1 order: thumbnail record name order -> matching `Cg` group item
    /// order, falling back to `cg_variations` order with a diagnostic.
    pub secret_cg_order: Vec<(String, String)>,
    /// Why `secret_cg_order` fell back to `cg_variations` order (if it did).
    pub secret_cg_order_fallback_reason: Option<String>,
    pub cg_total: usize,
    pub scene_total: usize,
    pub diagnostics: Vec<Diagnostic>,
}

impl GalleryData {
    pub fn from_game(game: &Game) -> Self {
        let mut diagnostics = Vec::new();
        let mut out = Self::default();
        let params = &game.params;
        let thumbnails = index_thumbnail_labels(params, &mut diagnostics);
        let vrm_archive = find_vrm_archive(game);

        // All Cg groups in params order drive counters and secret stream 1.
        for group in params.picture_groups.iter() {
            let variation_keys = stable_variation_keys(&group.items);
            if group.items.len() > GALLERY_MAX_CELLS {
                diagnostics.push(Diagnostic::new(
                    "warning",
                    "gallery.cg_group_items_beyond_ui_limit",
                    format!(
                        "Cg group {:?} has {} variation(s); gallery UI shows at most {} per group, remaining data preserved",
                        group.name,
                        group.items.len(),
                        GALLERY_MAX_CELLS
                    ),
                    None,
                ));
            }
            for &map_index in &group.items {
                if map_index as usize >= params.layer_group_table.len() {
                    diagnostics.push(Diagnostic::new(
                        "warning",
                        "gallery.cg_layer_group_missing",
                        format!(
                            "Cg group {:?} references layer group index {} outside layer group (count {})",
                            group.name,
                            map_index,
                            params.layer_group_table.len()
                        ),
                        None,
                    ));
                }
            }
            out.cg_variations.push(GalleryCgVariationGroup {
                name: group.name.clone(),
                layer_group_indices: signed(&group.items),
                variation_keys,
            });
        }
        out.cg_total = params.picture_groups.iter().map(|group| group.items.len()).sum();
        let (secret_order, secret_fallback) = build_secret_cg_order(params, &out.cg_variations);
        out.secret_cg_order = secret_order;
        out.secret_cg_order_fallback_reason = secret_fallback;

        // picture gallery -> ordered CG gallery groups/cells.
        for (group_index, regist) in params.picture_gallery.iter().enumerate() {
            let mut group_diags = Vec::new();
            let raw_name = regist.name.as_str();
            let group_name = if raw_name.trim().is_empty() {
                group_diags.push(format!(
                    "picture gallery group {group_index} has a missing/empty name; using fallback selector key"
                ));
                diagnostics.push(Diagnostic::new(
                    "warning",
                    "gallery.picture_gallery_group_name_invalid",
                    format!("picture gallery group {group_index} has a missing or empty name"),
                    None,
                ));
                format!("__group_{group_index}")
            } else {
                raw_name.to_string()
            };
            if regist.items.len() > GALLERY_MAX_CELLS {
                diagnostics.push(Diagnostic::new(
                    "warning",
                    "gallery.cg_items_beyond_ui_limit",
                    format!(
                        "picture gallery group {:?} has {} items; UI shows at most {} cells, remaining cells preserved",
                        group_name,
                        regist.items.len(),
                        GALLERY_MAX_CELLS
                    ),
                    None,
                ));
            }
            let mut cells = Vec::new();
            for (item_index, item) in regist.items.iter().enumerate() {
                let mut cell = GalleryCellData::default();
                let raw_item = item.name.as_str();
                cell.item_name = if raw_item.trim().is_empty() {
                    cell.diagnostics.push(format!(
                        "picture gallery item {item_index} has a missing/empty name"
                    ));
                    diagnostics.push(Diagnostic::new(
                        "warning",
                        "gallery.picture_gallery_item_name_invalid",
                        format!(
                            "picture gallery group {:?} item {item_index} has a missing or empty name",
                            group_name
                        ),
                        None,
                    ));
                    format!("__item_{item_index}")
                } else {
                    raw_item.to_string()
                };
                if let Some(cg_idx) = params
                    .picture_groups
                    .iter()
                    .position(|cg| cg.name == cell.item_name)
                {
                    let cg_group = &params.picture_groups[cg_idx];
                    cell.cg_group_index = Some(cg_idx);
                    cell.cg_group_name = Some(cg_group.name.clone());
                    cell.variation_layer_group_indices = signed(&cg_group.items);
                    cell.variation_keys = stable_variation_keys(&cg_group.items);
                    if cg_group.items.len() > GALLERY_MAX_CELLS {
                        // Diagnostics for UI cap are emitted once per Cg group.
                    }
                } else {
                    cell.diagnostics.push(format!(
                        "picture gallery item {:?} has no matching Cg group",
                        cell.item_name
                    ));
                    diagnostics.push(Diagnostic::new(
                        "warning",
                        "gallery.cg_group_missing",
                        format!(
                            "picture gallery item {:?} in group {:?} has no matching Cg group; counter total is 0",
                            cell.item_name, group_name
                        ),
                        None,
                    ));
                }
                let (thumb_label, thumb_entry, thumb_stem) =
                    resolve_thumbnail(game, &cell.item_name, &thumbnails, vrm_archive, &mut diagnostics);
                cell.thumbnail_label = thumb_label;
                cell.thumbnail_entry = thumb_entry;
                cell.thumbnail_stem = thumb_stem;
                cell.thumbnail_key = Some(cell.item_name.clone());
                cells.push(cell);
            }
            out.picture_groups.push(GalleryGroupData {
                kind: GalleryKind::Cg,
                name: group_name,
                cells,
                diagnostics: group_diags,
            });
        }

        // scene gallery -> ordered Scene gallery groups/cells + replay targets.
        for (group_index, regist) in params.scene_gallery.iter().enumerate() {
            let mut group_diags = Vec::new();
            let raw_name = regist.name.as_str();
            let group_name = if raw_name.trim().is_empty() {
                group_diags.push(format!(
                    "scene gallery group {group_index} has a missing/empty name; using fallback selector key"
                ));
                diagnostics.push(Diagnostic::new(
                    "warning",
                    "gallery.scene_gallery_group_name_invalid",
                    format!("scene gallery group {group_index} has a missing or empty name"),
                    None,
                ));
                format!("__scene_group_{group_index}")
            } else {
                raw_name.to_string()
            };
            if regist.items.len() > GALLERY_MAX_CELLS {
                diagnostics.push(Diagnostic::new(
                    "warning",
                    "gallery.scene_items_beyond_ui_limit",
                    format!(
                        "scene gallery group {:?} has {} items; UI shows at most {} cells, remaining cells preserved",
                        group_name,
                        regist.items.len(),
                        GALLERY_MAX_CELLS
                    ),
                    None,
                ));
            }
            let mut cells = Vec::new();
            for (item_index, item) in regist.items.iter().enumerate() {
                let mut cell = GalleryCellData::default();
                let (raw_name, raw_file) = item_strings(params.version, item);
                let is_v58 = params.version == (5, 8);
                // Stable unlock identity remains the first string (matching
                // earlier packs) in both versions.
                cell.item_name = if raw_name.trim().is_empty() {
                    cell.diagnostics.push(format!(
                        "scene gallery item {item_index} has a missing/empty first string"
                    ));
                    if raw_file.trim().is_empty() {
                        format!("__scene_item_{item_index}")
                    } else {
                        raw_file.to_string()
                    }
                } else {
                    raw_name.to_string()
                };
                cell.scene_file = if raw_file.trim().is_empty() {
                    String::new()
                } else {
                    raw_file.to_string()
                };
                let (display_key, thumb_key) = if is_v58 {
                    (raw_file.trim(), raw_name.trim())
                } else {
                    (raw_name.trim(), raw_file.trim())
                };
                if display_key.is_empty() {
                    diagnostics.push(Diagnostic::new(
                        "warning",
                        "gallery.scene_display_key_invalid",
                        format!(
                            "scene gallery group index {group_index} item index {item_index} has a missing/empty display/replay key; replay disabled for this cell"
                        ),
                        None,
                    ));
                } else {
                    cell.named_position_name = Some(display_key.to_string());
                    match params
                        .named_positions
                        .iter()
                        .find(|label| label.name == display_key)
                    {
                        Some(label) => {
                            cell.scene_script_index = Some(table_position(label.script_number));
                            cell.scene_byte_offset = Some(table_position(label.byte_offset));
                            let file_count = params.file_table.len();
                            let script_ok = (label.script_number as usize) < file_count;
                            let offset_ok = i32::try_from(label.byte_offset).is_ok();
                            cell.scene_target_valid = script_ok && offset_ok;
                            if !script_ok {
                                diagnostics.push(Diagnostic::new(
                                    "warning",
                                    "gallery.named_position_script_out_of_range",
                                    format!(
                                        "named position for group index {group_index} item index {item_index} references Files index {} outside Files (count {file_count})",
                                        label.script_number
                                    ),
                                    None,
                                ));
                            }
                            if !offset_ok {
                                diagnostics.push(Diagnostic::new(
                                    "warning",
                                    "gallery.named_position_offset_invalid",
                                    format!(
                                        "named position for group index {group_index} item index {item_index} has out-of-range byte offset {}",
                                        label.byte_offset
                                    ),
                                    None,
                                ));
                            }
                        }
                        None => {
                            diagnostics.push(Diagnostic::new(
                                "warning",
                                "gallery.named_position_missing",
                                format!(
                                    "scene gallery group index {group_index} item index {item_index} display key has no matching named position by name"
                                ),
                                None,
                            ));
                        }
                    }
                }
                if thumb_key.is_empty() {
                    diagnostics.push(Diagnostic::new(
                        "warning",
                        "gallery.scene_thumbnail_key_invalid",
                        format!(
                            "scene gallery group index {group_index} item index {item_index} has a missing/empty thumbnail/CG key; using placeholder"
                        ),
                        None,
                    ));
                } else {
                    let (thumb_label, thumb_entry, thumb_stem) = resolve_thumbnail(
                        game,
                        thumb_key,
                        &thumbnails,
                        vrm_archive,
                        &mut diagnostics,
                    );
                    cell.thumbnail_label = thumb_label;
                    cell.thumbnail_entry = thumb_entry;
                    cell.thumbnail_stem = thumb_stem;
                    cell.thumbnail_key = Some(thumb_key.to_string());
                }
                cells.push(cell);
            }
            out.scene_groups.push(GalleryGroupData {
                kind: GalleryKind::Scene,
                name: group_name,
                cells,
                diagnostics: group_diags,
            });
        }
        out.scene_total = out.scene_groups.iter().map(|group| group.cells.len()).sum();
        out.diagnostics = diagnostics;
        out
    }

    pub fn groups(&self, kind: GalleryKind) -> &[GalleryGroupData] {
        match kind {
            GalleryKind::Cg => &self.picture_groups,
            GalleryKind::Scene => &self.scene_groups,
        }
    }

    pub fn groups_mut(&mut self, kind: GalleryKind) -> &mut Vec<GalleryGroupData> {
        match kind {
            GalleryKind::Cg => &mut self.picture_groups,
            GalleryKind::Scene => &mut self.scene_groups,
        }
    }

    pub fn total(&self, kind: GalleryKind) -> usize {
        match kind {
            GalleryKind::Cg => self.cg_total,
            GalleryKind::Scene => self.scene_total,
        }
    }

    pub fn has_any_groups(&self) -> bool {
        !self.picture_groups.is_empty() || !self.scene_groups.is_empty()
    }

    pub fn cell_for_group(&self, kind: GalleryKind, group_index: usize, cell_index: usize) -> Option<&GalleryCellData> {
        self.groups(kind).get(group_index)?.cells.get(cell_index)
    }

    pub fn cg_variation_unlock_key(&self, group_name: &str, variation_index: usize) -> Option<String> {
        let group = self.cg_variations.iter().find(|g| g.name == group_name)?;
        group.variation_keys.get(variation_index).cloned()
    }

    pub fn unlocked_total(&self, kind: GalleryKind, unlocks: &GalleryUnlockState) -> usize {
        match kind {
            GalleryKind::Cg => self
                .cg_variations
                .iter()
                .map(|group| {
                    unlocks
                        .cg
                        .get(&group.name)
                        .map(|items| {
                            group
                                .variation_keys
                                .iter()
                                .filter(|key| items.contains(key.as_str()))
                                .count()
                        })
                        .unwrap_or(0)
                })
                .sum(),
            GalleryKind::Scene => {
                let mut count = 0usize;
                for group in &self.scene_groups {
                    if let Some(items) = unlocks.scene.get(&group.name) {
                        count += group
                            .cells
                            .iter()
                            .filter(|cell| items.contains(cell.item_name.as_str()))
                            .count();
                    }
                }
                count
            }
        }
    }

    pub fn percentage(&self, kind: GalleryKind, unlocks: &GalleryUnlockState, rounding: PercentageRoundingPolicy) -> u32 {
        let total = self.total(kind);
        if total == 0 {
            return 0;
        }
        let unlocked = self.unlocked_total(kind, unlocks).min(total);
        let value = match rounding {
            PercentageRoundingPolicy::Floor => (unlocked * 100) / total,
            PercentageRoundingPolicy::Round => ((unlocked * 100) + total / 2) / total,
        };
        value.min(100) as u32
    }
}

/// One `Cg` variation target reachable from a layer-0 `layer group` gameplay
/// event. Keys match `GalleryData`/`GalleryUnlockState` keyed config entries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameplayCgVariation {
    pub group: String,
    pub item: String,
    pub layer_group: i32,
}

/// One scene cell target matched by named position name in `Scenes`/`scene gallery`
/// group-item order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameplaySceneCell {
    pub group: String,
    pub item: String,
    pub label: String,
}

/// Lightweight logical index for gameplay-driven gallery unlocks. It derives
/// only params group/item data (no asset/pack resolution), so missing gallery
/// art never disables unlock progression.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GalleryGameplayIndex {
    pub cg_by_layer_group: BTreeMap<i32, Vec<GameplayCgVariation>>,
    /// All Cg variations in Cg group/item order (used by program all-flags).
    pub cg_variations: Vec<GameplayCgVariation>,
    /// Scene cells grouped by label in flattened scene gallery group/item order.
    pub scene_cells_by_label: BTreeMap<String, Vec<GameplaySceneCell>>,
    /// All scene cells in flattened scene gallery group/item order.
    pub scene_cells: Vec<GameplaySceneCell>,
    /// named position names in registry index order (scene register instruction operand index).
    pub named_position_names: Vec<String>,
    pub has_thumbnails: bool,
    pub has_picture_groups: bool,
    pub has_scene_gallery: bool,
    pub has_named_positions: bool,
    pub layer_group_count: usize,
    pub invalid_cg_layer_groups: BTreeSet<i32>,
    /// Build-time warnings (flushed once by the app when the index is created).
    pub diagnostics: Vec<Diagnostic>,
}

impl GalleryGameplayIndex {
    pub fn from_game(game: &Game) -> Self {
        Self::from_params(&game.params)
    }

    pub fn from_params(params: &ParamsFile) -> Self {
        let mut out = Self::default();
        out.has_thumbnails = !params.thumbnails.is_empty();
        out.has_picture_groups = !params.picture_groups.is_empty();
        out.has_scene_gallery = !params.scene_gallery.is_empty();
        out.has_named_positions = !params.named_positions.is_empty();
        out.layer_group_count = params.layer_group_table.len();
        out.named_position_names = params
            .named_positions
            .iter()
            .map(|label| label.name.clone())
            .collect();

        // Cg group/item -> variation key + layer group reverse index. Duplicate
        // layer group keeps every matching variation, so all of them are unlocked.
        let cg_group_names: BTreeSet<&str> =
            params.picture_groups.iter().map(|group| group.name.as_str()).collect();
        let mut missing_picture_gallery = Vec::new();
        for regist in &params.picture_gallery {
            for item in &regist.items {
                let name = item.name.as_str();
                if !name.trim().is_empty() && !cg_group_names.contains(name) {
                    missing_picture_gallery.push(name.to_string());
                }
            }
        }
        if !missing_picture_gallery.is_empty() {
            out.diagnostics.push(Diagnostic::new(
                "warning",
                "gallery.gameplay_cg_mapping_missing",
                format!(
                    "picture gallery item(s) without matching Cg group skipped for gameplay mapping: {}",
                    summarize_names(&missing_picture_gallery)
                ),
                None,
            ));
        }

        let layer_group_count = params.layer_group_table.len();
        for group in &params.picture_groups {
            let keys = stable_variation_keys(&group.items);
            for (&position, key) in group.items.iter().zip(keys.iter()) {
                let layer_group = table_position(position);
                if layer_group < 0 || layer_group as usize >= layer_group_count {
                    out.invalid_cg_layer_groups.insert(layer_group);
                    continue;
                }
                let target = GameplayCgVariation {
                    group: group.name.clone(),
                    item: key.clone(),
                    layer_group,
                };
                out.cg_by_layer_group
                    .entry(layer_group)
                    .or_default()
                    .push(target.clone());
                out.cg_variations.push(target);
            }
        }
        if !out.invalid_cg_layer_groups.is_empty() {
            let listed: Vec<String> = out
                .invalid_cg_layer_groups
                .iter()
                .take(8)
                .map(i32::to_string)
                .collect();
            out.diagnostics.push(Diagnostic::new(
                "warning",
                "gallery.gameplay_cg_layer_group_invalid",
                format!(
                    "Cg variation(s) referencing invalid layer group index value(s) [{}] skipped for gameplay unlocks (layer group count {})",
                    listed.join(", "),
                    layer_group_count
                ),
                None,
            ));
        }

        // scene gallery group/item flatten order matches Scenes/named position name
        // lookup keys; v5.7 uses the first string as the display key while
        // v5.8 uses the later second string as the display/replay key.
        for (group_index, regist) in params.scene_gallery.iter().enumerate() {
            let raw_group = regist.name.as_str();
            let group_name = if raw_group.trim().is_empty() {
                format!("__scene_group_{group_index}")
            } else {
                raw_group.to_string()
            };
            for (item_index, item) in regist.items.iter().enumerate() {
                let (raw_name, raw_file) = item_strings(params.version, item);
                let item_name = if raw_name.trim().is_empty() {
                    if raw_file.trim().is_empty() {
                        format!("__scene_item_{item_index}")
                    } else {
                        raw_file.to_string()
                    }
                } else {
                    raw_name.to_string()
                };
                let display_key = if params.version == (5, 8) {
                    raw_file.trim()
                } else {
                    raw_name.trim()
                };
                if display_key.is_empty() {
                    continue;
                }
                let cell = GameplaySceneCell {
                    group: group_name.clone(),
                    item: item_name,
                    label: display_key.to_string(),
                };
                out.scene_cells_by_label
                    .entry(cell.label.clone())
                    .or_default()
                    .push(cell.clone());
                out.scene_cells.push(cell);
            }
        }
        out
    }

    pub fn has_any_gallery_data(&self) -> bool {
        self.has_thumbnails
            || self.has_picture_groups
            || self.has_scene_gallery
            || self.has_named_positions
    }

    pub fn has_any_mapping(&self) -> bool {
        !self.cg_by_layer_group.is_empty() || !self.scene_cells_by_label.is_empty()
    }

    pub fn cg_variation_targets(&self, layer_group: i32) -> &[GameplayCgVariation] {
        self.cg_by_layer_group
            .get(&layer_group)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }

    pub fn scene_targets(&self, label: &str) -> &[GameplaySceneCell] {
        self.scene_cells_by_label
            .get(label)
            .map(Vec::as_slice)
            .unwrap_or(&[])
    }
}

/// The first and second name of a scene gallery item in stored order: scene
/// and thumbnail in 5.7, thumbnail and scene in 5.8. Of several scene names
/// in a 5.8 item, whose meaning is unknown, the first is used.
fn item_strings(version: (u8, u8), item: &SceneGalleryItem) -> (&str, &str) {
    let scene = item.scenes.first().map_or("", String::as_str);
    if version == (5, 7) {
        (scene, item.thumbnail.as_str())
    } else {
        (item.thumbnail.as_str(), scene)
    }
}

fn signed(positions: &[u32]) -> Vec<i32> {
    positions.iter().map(|&p| table_position(p)).collect()
}

fn stable_variation_keys(items: &[u32]) -> Vec<String> {
    let mut totals: BTreeMap<u32, usize> = BTreeMap::new();
    for &item in items {
        *totals.entry(item).or_insert(0) += 1;
    }
    let mut seen: BTreeMap<u32, usize> = BTreeMap::new();
    items
        .iter()
        .map(|&item| {
            let occurrence = seen.entry(item).or_insert(0);
            let index = *occurrence;
            *occurrence += 1;
            if totals.get(&item).copied().unwrap_or(0) > 1 {
                format!("fm:{item}#{index}")
            } else {
                format!("fm:{item}")
            }
        })
        .collect()
}

fn build_secret_cg_order(
    params: &ParamsFile,
    cg_variations: &[GalleryCgVariationGroup],
) -> (Vec<(String, String)>, Option<String>) {
    let mut order: Vec<(String, String)> = Vec::new();
    let mut used: BTreeSet<String> = BTreeSet::new();
    let mut unmatched_thumbnails: Vec<String> = Vec::new();
    let mut had_thumbnail_entries = false;
    {
        for (index, thumb) in params.thumbnails.iter().enumerate() {
            let name = thumb.name.as_str();
            if name.trim().is_empty() {
                unmatched_thumbnails.push(format!("entry {index} (empty name)"));
                continue;
            }
            had_thumbnail_entries = true;
            let Some(group) = cg_variations.iter().find(|group| group.name == name) else {
                unmatched_thumbnails.push(name.to_string());
                continue;
            };
            if used.insert(group.name.clone()) {
                for key in &group.variation_keys {
                    order.push((group.name.clone(), key.clone()));
                }
            }
        }
    }
    let missing_groups: Vec<String> = cg_variations
        .iter()
        .filter(|group| !used.contains(&group.name))
        .map(|group| group.name.clone())
        .collect();
    let mut fallback_reason = None;
    if !had_thumbnail_entries {
        // No usable thumbnail record names: original build-D CG order is unknown.
        fallback_reason = Some(
            "thumbnail record names are absent or unusable; using Cg group/item order for legacy secret.ini CG stream"
                .to_string(),
        );
        order.clear();
        for group in cg_variations {
            for key in &group.variation_keys {
                order.push((group.name.clone(), key.clone()));
            }
        }
    } else if used.is_empty() {
        fallback_reason = Some(format!(
            "no thumbnail record name matches a Cg group (unmatched: {}); using Cg group/item order for legacy secret.ini CG stream",
            summarize_names(&unmatched_thumbnails)
        ));
        order.clear();
        for group in cg_variations {
            for key in &group.variation_keys {
                order.push((group.name.clone(), key.clone()));
            }
        }
    } else {
        if !unmatched_thumbnails.is_empty() || !missing_groups.is_empty() {
            fallback_reason = Some(format!(
                "thumbnail record/Cg order is partial (unmatched thumbnail records: {}; Cg groups missing from thumbnail records appended in Cg order: {})",
                summarize_names(&unmatched_thumbnails),
                summarize_names(&missing_groups)
            ));
        }
        // Preserve thumbnail record order while still covering every Cg
        // variation so native counts/keys remain complete.
        for group in cg_variations {
            if !used.contains(&group.name) {
                for key in &group.variation_keys {
                    order.push((group.name.clone(), key.clone()));
                }
            }
        }
    }
    (order, fallback_reason)
}

fn summarize_names(names: &[String]) -> String {
    if names.is_empty() {
        return "none".into();
    }
    let mut shown: Vec<&str> = names.iter().take(4).map(String::as_str).collect();
    if names.len() > shown.len() {
        shown.push("...");
    }
    shown.join(", ")
}

fn index_thumbnail_labels(
    params: &ParamsFile,
    diagnostics: &mut Vec<Diagnostic>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for thumb in &params.thumbnails {
        let name = thumb.name.clone();
        let label = thumb.thumbnail.clone();
        if label.is_empty() {
            diagnostics.push(Diagnostic::new(
                "warning",
                "gallery.thumbnail_label_missing",
                format!("thumbnail record entry {name:?} has no first label; falling back to stem lookup"),
                None,
            ));
        }
        out.insert(name, label);
    }
    out
}

fn resolve_thumbnail(
    game: &Game,
    name: &str,
    thumbnails: &BTreeMap<String, String>,
    vrm_archive: Option<usize>,
    diagnostics: &mut Vec<Diagnostic>,
) -> (Option<String>, Option<GalleryAssetRef>, Option<String>) {
    let label = thumbnails.get(name).cloned().filter(|s| !s.trim().is_empty());
    if let Some(label) = &label {
        let mut local = Vec::new();
        let resolved = game.resolve_name(label, Some(&mut local));
        if let (Some(ai), Some(ei)) = (resolved.archive_index, resolved.entry_index) {
            let entry_name = resolved
                .resolved_name
                .clone()
                .unwrap_or_else(|| resolved.name.clone());
            if let Some(stem) = thumbnail_stem_from(&resolved, name) {
                if validate_entry_image(game, ai, ei, diagnostics, &format!("thumbnail {name:?}")) {
                    return (
                        Some(label.clone()),
                        Some(GalleryAssetRef::Archive {
                            archive_index: ai,
                            entry_index: ei,
                            entry_name,
                        }),
                        Some(stem),
                    );
                }
            }
        } else if resolved.kind == "loose" {
            if let Some(path) = resolved.path.clone() {
                if let Ok(bytes) = std::fs::read(&path) {
                    if parse_image_header(&bytes).is_some() {
                        let stem = path
                            .file_stem()
                            .and_then(|s| s.to_str())
                            .unwrap_or(name)
                            .to_string();
                        return (
                            Some(label.clone()),
                            Some(GalleryAssetRef::Loose {
                                name: label.clone(),
                                path,
                            }),
                            Some(stem),
                        );
                    }
                }
            }
        }
        diagnostics.push(Diagnostic::new(
            "warning",
            "gallery.thumbnail_label_unresolved",
            format!(
                "thumbnail record label {label:?} for {name:?} did not resolve to an image; falling back to same-stem vrm lookup"
            ),
            None,
        ));
    }
    // Fallback: same-stem search in vrm.arc (`<name>.vrm` -> same-stem entry).
    if let Some(ai) = vrm_archive {
        let source = &game.archive_sources[ai];
        let mut matches: Vec<(usize, String)> = source
            .archive
            .entries
            .iter()
            .filter(|entry| entry_stem(&entry.name) == name)
            .map(|entry| (entry.index, entry.name.clone()))
            .collect();
        matches.sort_by(|a, b| a.1.cmp(&b.1));
        for (ei, entry_name) in matches {
            if validate_entry_image(game, ai, ei, diagnostics, &format!("thumbnail {name:?}")) {
                return (
                    Some(format!("{name}.vrm")),
                    Some(GalleryAssetRef::Archive {
                        archive_index: ai,
                        entry_index: ei,
                        entry_name,
                    }),
                    Some(name.to_string()),
                );
            }
        }
    }
    diagnostics.push(Diagnostic::new(
        "warning",
        "gallery.thumbnail_missing",
        format!("no thumbnail record entry or same-stem vrm image found for {name:?}; using clean-room placeholder"),
        None,
    ));
    (label, None, None)
}

fn thumbnail_stem_from(resolved: &ResolvedFile, fallback: &str) -> Option<String> {
    if let Some(name) = resolved.resolved_name.as_deref() {
        return Some(entry_stem(name).to_string());
    }
    if let Some(path) = &resolved.path {
        return path.file_stem().and_then(|s| s.to_str()).map(str::to_string);
    }
    Some(fallback.to_string())
}

// ---------------------------------------------------------------------------
// Stable keyed unlock state (native config `gallery_unlocks`)

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GalleryUnlockState {
    pub cg: BTreeMap<String, BTreeSet<String>>,
    pub scene: BTreeMap<String, BTreeSet<String>>,
}

impl GalleryUnlockState {
    pub fn is_empty(&self) -> bool {
        self.cg.values().all(|set| set.is_empty()) && self.scene.values().all(|set| set.is_empty())
    }

    pub fn is_unlocked(&self, kind: GalleryKind, group: &str, item: &str) -> bool {
        match kind {
            GalleryKind::Cg => self
                .cg
                .get(group)
                .is_some_and(|items| items.contains(item)),
            GalleryKind::Scene => self
                .scene
                .get(group)
                .is_some_and(|items| items.contains(item)),
        }
    }

    pub fn set_unlocked(&mut self, kind: GalleryKind, group: &str, item: &str, value: bool) -> bool {
        if group.is_empty() || item.is_empty() {
            return false;
        }
        let map = match kind {
            GalleryKind::Cg => &mut self.cg,
            GalleryKind::Scene => &mut self.scene,
        };
        if value {
            map.entry(group.to_string())
                .or_default()
                .insert(item.to_string())
        } else if let Some(items) = map.get_mut(group) {
            let removed = items.remove(item);
            if items.is_empty() {
                map.remove(group);
            }
            removed
        } else {
            false
        }
    }

    pub fn unlock_cg_variation(&mut self, cell: &GalleryCellData, variation_index: usize) -> bool {
        let (Some(group), Some(key)) = (
            cell.cg_group_name.as_deref(),
            cell.variation_key(variation_index),
        ) else {
            return false;
        };
        self.set_unlocked(GalleryKind::Cg, group, key, true)
    }

    pub fn unlock_scene_cell(&mut self, group: &str, cell: &GalleryCellData) -> bool {
        self.set_unlocked(GalleryKind::Scene, group, &cell.item_name, true)
    }

    pub fn to_json(&self) -> Value {
        let entries = |map: &BTreeMap<String, BTreeSet<String>>| -> Value {
            let mut out = Vec::new();
            for (group, items) in map {
                for item in items {
                    out.push(json!({"group": group, "item": item}));
                }
            }
            Value::Array(out)
        };
        json!({
            "cg": entries(&self.cg),
            "scene": entries(&self.scene),
        })
    }

    /// Parse a `gallery_unlocks` value tolerantly. Supports the canonical
    /// `{"cg":[{"group","item"}],"scene":[...]}` form plus grouped maps
    /// (`{"cg":{"group":["item",...]}}`) and `"group/item"` strings.
    pub fn from_json_value(value: &Value) -> (Self, Vec<String>) {
        let mut out = Self::default();
        let mut warnings = Vec::new();
        let Some(obj) = value.as_object() else {
            if !value.is_null() {
                warnings.push("gallery_unlocks: must be a JSON object; using empty unlock state".into());
            }
            return (out, warnings);
        };
        for (key, target) in [("cg", &mut out.cg), ("scene", &mut out.scene)] {
            let Some(section) = obj.get(key) else {
                continue;
            };
            if section.is_null() {
                continue;
            }
            parse_unlock_section(key, section, target, &mut warnings);
        }
        (out, warnings)
    }
}

fn parse_unlock_section(
    kind: &str,
    value: &Value,
    out: &mut BTreeMap<String, BTreeSet<String>>,
    warnings: &mut Vec<String>,
) {
    match value {
        Value::Array(items) => {
            for (idx, item) in items.iter().enumerate() {
                match item {
                    Value::Object(map) => {
                        let group = map.get("group").and_then(Value::as_str);
                        let name = map.get("item").and_then(Value::as_str);
                        if let (Some(group), Some(name)) = (group, name) {
                            if !group.is_empty() && !name.is_empty() {
                                out.entry(group.to_string())
                                    .or_default()
                                    .insert(name.to_string());
                            }
                        } else {
                            warnings.push(format!(
                                "gallery_unlocks.{kind}[{idx}]: expected string group/item; ignored"
                            ));
                        }
                    }
                    Value::String(s) => {
                        if let Some((group, item)) = s.split_once('/') {
                            if !group.is_empty() && !item.is_empty() {
                                out.entry(group.to_string())
                                    .or_default()
                                    .insert(item.to_string());
                            }
                        } else {
                            warnings.push(format!(
                                "gallery_unlocks.{kind}[{idx}]: string must be group/item; ignored"
                            ));
                        }
                    }
                    Value::Array(pair) if pair.len() == 2 => {
                        if let (Some(group), Some(item)) =
                            (pair[0].as_str(), pair[1].as_str())
                        {
                            if !group.is_empty() && !item.is_empty() {
                                out.entry(group.to_string())
                                    .or_default()
                                    .insert(item.to_string());
                            }
                        }
                    }
                    _ => warnings.push(format!(
                        "gallery_unlocks.{kind}[{idx}]: unsupported unlock entry; ignored"
                    )),
                }
            }
        }
        Value::Object(map) => {
            for (group, items) in map {
                match items {
                    Value::Array(list) => {
                        for (idx, item) in list.iter().enumerate() {
                            if let Some(name) = item.as_str() {
                                if !name.is_empty() {
                                    out.entry(group.clone()).or_default().insert(name.to_string());
                                }
                            } else {
                                warnings.push(format!(
                                    "gallery_unlocks.{kind}.{group}[{idx}]: must be a string; ignored"
                                ));
                            }
                        }
                    }
                    Value::Object(item_map) => {
                        for (item, flag) in item_map {
                            let active = match flag {
                                Value::Bool(v) => *v,
                                Value::Number(n) => n.as_i64().is_some_and(|v| v != 0),
                                Value::String(s) => !s.is_empty() && s != "0" && s != "false",
                                _ => false,
                            };
                            if active && !item.is_empty() {
                                out.entry(group.clone()).or_default().insert(item.clone());
                            }
                        }
                    }
                    _ => warnings.push(format!(
                        "gallery_unlocks.{kind}.{group}: expected array or object; ignored"
                    )),
                }
            }
        }
        _ => warnings.push(format!(
            "gallery_unlocks.{kind}: expected array or object; ignored"
        )),
    }
}

/// Import legacy `secret.ini` read-only streams into stable keyed state.
/// Requires keyed truth decoding and exact stream lengths matching the CG
/// variation total and Scene item total; otherwise diagnostics + empty state.
pub fn unlocks_from_secret(
    data: &GalleryData,
    secret: &SecretIni,
    diagnostics: &mut Vec<Diagnostic>,
) -> GalleryUnlockState {
    let mut out = GalleryUnlockState::default();
    if !secret.keyed_decode {
        diagnostics.push(Diagnostic::new(
            "warning",
            "gallery.secret_ini_without_key",
            "secret.ini was parsed without a params.dat picture key; keyed flag truth cannot be verified, leaving gallery unlocks empty",
            None,
        ));
        return out;
    }
    let mut ok = true;
    if secret.array1.len() != data.cg_total {
        diagnostics.push(Diagnostic::new(
            "warning",
            "gallery.secret_ini_cg_count_mismatch",
            format!(
                "secret.ini CG stream count {} does not match Cg variation total {}; CG legacy unlocks skipped",
                secret.array1.len(),
                data.cg_total
            ),
            None,
        ));
        ok = false;
    }
    if secret.array2.len() != data.scene_total {
        diagnostics.push(Diagnostic::new(
            "warning",
            "gallery.secret_ini_scene_count_mismatch",
            format!(
                "secret.ini scene stream count {} does not match scene gallery item total {}; Scene legacy unlocks skipped",
                secret.array2.len(),
                data.scene_total
            ),
            None,
        ));
        ok = false;
    }
    if !ok {
        return out;
    }
    if let Some(reason) = &data.secret_cg_order_fallback_reason {
        diagnostics.push(Diagnostic::new(
            "warning",
            "gallery.secret_ini_cg_order_fallback",
            reason.clone(),
            None,
        ));
    }
    let fallback_order: Vec<(String, String)>;
    let cg_order: &[(String, String)] = if data.secret_cg_order.is_empty() && data.cg_total > 0 {
        fallback_order = data
            .cg_variations
            .iter()
            .flat_map(|group| {
                group
                    .variation_keys
                    .iter()
                    .map(|key| (group.name.clone(), key.clone()))
            })
            .collect();
        &fallback_order
    } else {
        &data.secret_cg_order
    };
    let mut cg_true = 0usize;
    let mut flat_index = 0usize;
    for (group, key) in cg_order {
        if secret.flags1.get(flat_index).copied().unwrap_or(false) {
            out.set_unlocked(GalleryKind::Cg, group, key, true);
            cg_true += 1;
        }
        flat_index += 1;
    }
    let mut scene_true = 0usize;
    flat_index = 0;
    for group in &data.scene_groups {
        for cell in &group.cells {
            if secret.flags2.get(flat_index).copied().unwrap_or(false) {
                out.set_unlocked(GalleryKind::Scene, &group.name, &cell.item_name, true);
                scene_true += 1;
            }
            flat_index += 1;
        }
    }
    diagnostics.push(Diagnostic::new(
        "info",
        "gallery.secret_ini_imported",
        format!(
            "imported read-only legacy secret.ini with keyed picture key: CG true={cg_true}/{}, Scene true={scene_true}/{} (CG stream follows thumbnail record name order -> matching Cg group item order with safe fallback; Scene stream follows scene gallery group/item order)",
            data.cg_total, data.scene_total
        ),
        None,
    ));
    out
}

// ---------------------------------------------------------------------------
// Image indexing and generic asset resolution

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedGalleryAssets {
    pub assets: BTreeMap<String, GalleryAssetRef>,
    pub override_roles: Vec<String>,
    pub discovered_roles: Vec<String>,
    pub unresolved_roles: Vec<String>,
    pub ambiguous_roles: Vec<String>,
    /// Chosen design rectangles for CG-detail assets (layout > AP-2 > default).
    pub detail_rects: BTreeMap<String, Rect>,
}

impl ResolvedGalleryAssets {
    pub fn get(&self, key: &str) -> Option<&GalleryAssetRef> {
        self.assets.get(key)
    }

    pub fn get_any(&self, keys: &[&str]) -> Option<&GalleryAssetRef> {
        for key in keys {
            if let Some(asset) = self.assets.get(*key) {
                return Some(asset);
            }
        }
        None
    }

    pub(crate) fn insert(&mut self, key: impl Into<String>, asset: GalleryAssetRef) {
        self.assets.insert(key.into(), asset);
    }
}

fn extract_entry_header(
    game: &Game,
    archive_index: usize,
    entry_index: usize,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<ImageHeader> {
    let source = game.archive_sources.get(archive_index)?;
    let entry = source.archive.entries.get(entry_index)?;
    let head = read_stored(entry, IMAGE_HEADER_BYTES, diagnostics)?;
    if let Some(header) = parse_image_header(&head) {
        return Some(header);
    }
    if entry.compressed() || entry.encrypted() {
        let mut local = Vec::new();
        match source.archive.extract_entry(
            entry_index,
            game.params.picture_key(),
            &mut local,
            64 * 1024 * 1024,
        ) {
            Ok(bytes) => {
                diagnostics.extend(local);
                return parse_image_header(&bytes);
            }
            Err(exc) => {
                diagnostics.extend(local);
                push_diag(
                    diagnostics,
                    "warning",
                    "gallery.archive_extract_failed",
                    format!(
                        "could not extract archive entry {:?} for {context}: {exc}",
                        entry.name
                    ),
                );
            }
        }
    }
    None
}

fn validate_entry_image(
    game: &Game,
    archive_index: usize,
    entry_index: usize,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> bool {
    let Some(source) = game.archive_sources.get(archive_index) else {
        return false;
    };
    let Some(entry) = source.archive.entries.get(entry_index) else {
        return false;
    };
    let mut local = Vec::new();
    if extract_entry_header(game, archive_index, entry_index, &mut local, context).is_some() {
        diagnostics.extend(local);
        return true;
    }
    let entry_name = entry.name.clone();
    diagnostics.extend(local);
    push_diag(
        diagnostics,
        "warning",
        "gallery.selector_not_image",
        format!(
            "gallery selector for {context} resolved to {entry_name:?}, which is not an AP/AP-2/BMP image; falling back"
        ),
    );
    false
}

pub(crate) fn index_vrm_images(game: &Game, diagnostics: &mut Vec<Diagnostic>) -> Vec<IndexedImage> {
    let Some(archive_index) = find_vrm_archive(game) else {
        return Vec::new();
    };
    let source = &game.archive_sources[archive_index];
    let mut out = Vec::new();
    for entry in &source.archive.entries {
        let Some(head) = read_stored(entry, IMAGE_HEADER_BYTES, diagnostics) else {
            continue;
        };
        let payload: &[u8] = &head;
        let looks_image = parse_image_header(payload).is_some()
            || payload.starts_with(b"AP")
            || payload.starts_with(b"BM");
        if !looks_image && !entry.compressed() && !entry.encrypted() {
            continue;
        }
        let header = if let Some(header) = parse_image_header(payload) {
            Some(header)
        } else if entry.compressed() || entry.encrypted() {
            let mut local = Vec::new();
            match source.archive.extract_entry(
                entry.index,
                game.params.picture_key(),
                &mut local,
                16 * 1024 * 1024,
            ) {
                Ok(bytes) => {
                    diagnostics.extend(local);
                    parse_image_header(&bytes)
                }
                Err(_) => None,
            }
        } else {
            None
        };
        let Some(header) = header else {
            continue;
        };
        out.push(IndexedImage::new(
            archive_index,
            entry.index,
            &entry.name,
            header,
        ));
    }
    out
}

fn try_resolve_selector_name(
    game: &Game,
    selector: &str,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<GalleryAssetRef> {
    let selector = selector.trim();
    if selector.is_empty() {
        return None;
    }
    let vrm = find_vrm_archive(game);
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
    let selector_context = format!("{context} selector {selector:?}");
    if let Some((ai, ei, entry_name)) = exact.first().cloned() {
        if validate_entry_image(game, ai, ei, &mut Vec::new(), &selector_context) {
            return Some(GalleryAssetRef::Archive {
                archive_index: ai,
                entry_index: ei,
                entry_name,
            });
        }
        validate_entry_image(game, ai, ei, diagnostics, &selector_context);
        return None;
    }
    let mut local = Vec::new();
    let resolved = game.resolve_name(selector, Some(&mut local));
    if let (Some(ai), Some(ei)) = (resolved.archive_index, resolved.entry_index) {
        let entry_name = resolved
            .resolved_name
            .clone()
            .unwrap_or_else(|| resolved.name.clone());
        if validate_entry_image(game, ai, ei, &mut Vec::new(), &selector_context) {
            return Some(GalleryAssetRef::Archive {
                archive_index: ai,
                entry_index: ei,
                entry_name,
            });
        }
        validate_entry_image(game, ai, ei, diagnostics, &selector_context);
        return None;
    } else if resolved.kind == "loose" {
        if let Some(path) = resolved.path.clone() {
            if let Ok(bytes) = std::fs::read(&path) {
                if parse_image_header(&bytes).is_some() {
                    return Some(GalleryAssetRef::Loose {
                        name: selector.to_string(),
                        path,
                    });
                }
            }
            push_diag(
                diagnostics,
                "warning",
                "gallery.selector_not_image",
                format!(
                    "gallery selector for {selector_context} resolved to non-image loose file {}; falling back",
                    path.display()
                ),
            );
        }
    }
    if !selector.contains(':') {
        if let Some(ai) = vrm {
            let source = &game.archive_sources[ai];
            if let Some(entry) = source.archive.entries.iter().find(|e| e.name == selector) {
                if validate_entry_image(
                    game,
                    ai,
                    entry.index,
                    &mut Vec::new(),
                    &selector_context,
                ) {
                    return Some(GalleryAssetRef::Archive {
                        archive_index: ai,
                        entry_index: entry.index,
                        entry_name: entry.name.clone(),
                    });
                }
                validate_entry_image(game, ai, entry.index, diagnostics, &selector_context);
            }
        }
    }
    None
}

pub(crate) fn resolve_explicit_selector(
    game: &Game,
    selector: &str,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<GalleryAssetRef> {
    if selector.trim().is_empty() {
        return None;
    }
    let before = diagnostics.len();
    match try_resolve_selector_name(game, selector, diagnostics, context) {
        Some(asset) => Some(asset),
        None => {
            if diagnostics.len() == before {
                push_diag(
                    diagnostics,
                    "warning",
                    "gallery.selector_unresolved",
                    format!(
                        "gallery pack selector {selector:?} for {context} did not resolve to an image asset; falling back to discovery/clean-room"
                    ),
                );
            }
            None
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct GalleryTokenScheme {
    position: StatePosition,
    separator: String,
    state_tokens: BTreeMap<String, String>,
    selector_tokens: BTreeMap<String, String>,
}

impl GalleryTokenScheme {
    pub(crate) fn new(
        position: StatePosition,
        separator: String,
        state_tokens: &BTreeMap<String, String>,
        selector_tokens: &BTreeMap<String, String>,
    ) -> Self {
        Self {
            position,
            separator,
            state_tokens: state_tokens.clone(),
            selector_tokens: selector_tokens.clone(),
        }
    }

    fn add_aliases(
        &self,
        out: &mut Vec<String>,
        keys: &[(&str, Option<&str>)],
        ascii: &[&str],
    ) {
        let mut push = |token: &str| {
            if !token.is_empty() && !out.iter().any(|existing| existing == token) {
                out.push(token.to_string());
            }
        };
        for (source, key) in keys {
            let Some(key) = *key else { continue };
            let token = match *source {
                "selector" => self.selector_tokens.get(key),
                "state" => self.state_tokens.get(key),
                _ => None,
            };
            if let Some(token) = token {
                push(token);
            }
        }
        for token in ascii {
            push(token);
        }
    }

    pub(crate) fn role_tokens(&self, role: &str) -> Vec<String> {
        let mut out = Vec::new();
        match role {
            "active" => self.add_aliases(
                &mut out,
                &[
                    ("selector", Some("active")),
                    ("state", Some("active")),
                    ("state", Some("off")),
                    ("state", Some("selected")),
                ],
                &["active", "off", "selected", "full"],
            ),
            "inactive" => self.add_aliases(
                &mut out,
                &[
                    ("selector", Some("inactive")),
                    ("state", Some("inactive")),
                    ("state", Some("on")),
                ],
                &["inactive", "on", "dim", "sepia"],
            ),
            "hover" => self.add_aliases(
                &mut out,
                &[
                    ("selector", Some("hover")),
                    ("state", Some("hover")),
                    ("state", Some("target")),
                    ("state", Some("cursor")),
                ],
                &["hover", "target", "cursor"],
            ),
            "click" => self.add_aliases(
                &mut out,
                &[
                    ("selector", Some("click")),
                    ("state", Some("click")),
                    ("state", Some("pressed")),
                ],
                &["click", "pressed"],
            ),
            "normal" => self.add_aliases(
                &mut out,
                &[
                    ("state", Some("normal")),
                    ("state", Some("off")),
                    ("state", Some("on")),
                ],
                &["normal", "off", "on"],
            ),
            "off" => self.add_aliases(&mut out, &[("state", Some("off"))], &["off"]),
            "on" => self.add_aliases(&mut out, &[("state", Some("on"))], &["on"]),
            "play" => self.add_aliases(&mut out, &[("state", Some("play"))], &["play"]),
            "range" => self.add_aliases(&mut out, &[("state", Some("range"))], &["range"]),
            "target" => self.add_aliases(
                &mut out,
                &[("state", Some("target"))],
                &["target"],
            ),
            "pressed" => self.add_aliases(
                &mut out,
                &[("state", Some("pressed"))],
                &["pressed"],
            ),
            other => {
                let token = self.state_tokens.get(other).cloned();
                if let Some(token) = token {
                    if !token.is_empty() {
                        out.push(token);
                    }
                }
                out.push(other.to_string());
            }
        }
        out
    }

    fn strip_token<'a>(&self, stem: &'a str, token: &str) -> Option<&'a str> {
        if token.is_empty() {
            return None;
        }
        match self.position {
            StatePosition::Suffix => {
                if !stem.ends_with(token) {
                    return None;
                }
                let mut base = &stem[..stem.len() - token.len()];
                if !self.separator.is_empty() {
                    base = base.strip_suffix(&self.separator)?;
                }
                Some(base)
            }
            StatePosition::Prefix => {
                if !stem.starts_with(token) {
                    return None;
                }
                let mut rest = &stem[token.len()..];
                if !self.separator.is_empty() {
                    rest = rest.strip_prefix(&self.separator)?;
                }
                Some(rest)
            }
        }
    }

    fn match_state<'a>(
        &self,
        stem: &'a str,
        roles: &[&str],
    ) -> Option<(String, String, &'a str)> {
        let mut best: Option<(usize, usize, String, String, &'a str)> = None;
        for (role_order, role) in roles.iter().enumerate() {
            for token in self.role_tokens(role) {
                if let Some(base) = self.strip_token(stem, &token) {
                    let token_chars = token.chars().count();
                    let better = match &best {
                        None => true,
                        Some((best_len, best_role, _, _, _)) => {
                            token_chars > *best_len
                                || (token_chars == *best_len && role_order < *best_role)
                        }
                    };
                    if better {
                        best = Some((
                            token_chars,
                            role_order,
                            (*role).to_string(),
                            token,
                            base,
                        ));
                    }
                }
            }
        }
        best.map(|(_, _, role, token, base)| (role, token, base))
    }

    fn synthesize(&self, stem: &str, role: &str) -> Vec<String> {
        let mut out = Vec::new();
        for token in self.role_tokens(role) {
            if token.is_empty() {
                continue;
            }
            let candidate = match self.position {
                StatePosition::Suffix => format!("{stem}{}{token}", self.separator),
                StatePosition::Prefix => format!("{token}{}{stem}", self.separator),
            };
            if !out.contains(&candidate) {
                out.push(candidate);
            }
        }
        if !out.iter().any(|candidate| candidate == stem) {
            // Allow selector stems that already include the full state token.
            let direct = stem.to_string();
            if self
                .role_tokens(role)
                .iter()
                .any(|token| stem.ends_with(token) || stem.starts_with(token))
            {
                out.push(direct);
            }
        }
        out
    }
}

fn role_state_aliases(role: &str) -> Vec<&'static str> {
    match role {
        "normal" => vec!["normal", "on", "off"],
        "hover" => vec!["hover", "target", "cursor"],
        "click" => vec!["click", "pressed"],
        "active" => vec!["active", "off", "selected"],
        "inactive" => vec!["inactive", "on"],
        "play" => vec!["play"],
        "range" => vec!["range"],
        "off" => vec!["off", "normal"],
        "on" => vec!["on", "normal"],
        _ => vec!["normal", "hover", "click"],
    }
}

pub(crate) fn resolve_pack_selector(
    game: &Game,
    selector: &AssetSelector,
    role: &str,
    scheme: &GalleryTokenScheme,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<GalleryAssetRef> {
    let aliases = role_state_aliases(role);
    for alias in &aliases {
        if let Some(value) = selector.states.get(*alias) {
            if let Some(asset) = resolve_explicit_selector(
                game,
                value,
                diagnostics,
                &format!("{context}.{role}"),
            ) {
                return Some(asset);
            }
        }
    }
    // Also accept a literal state key even when not in the alias list.
    if let Some(value) = selector.states.get(role) {
        if let Some(asset) =
            resolve_explicit_selector(game, value, diagnostics, &format!("{context}.{role}"))
        {
            return Some(asset);
        }
    }
    if let Some(stem) = selector.stem.as_deref() {
        let mut tried_unresolved = false;
        for alias in &aliases {
            for candidate in scheme.synthesize(stem, alias) {
                let mut probe = Vec::new();
                if let Some(asset) = try_resolve_selector_name(game, &candidate, &mut probe, context) {
                    return Some(asset);
                }
                tried_unresolved = true;
            }
        }
        if tried_unresolved {
            push_diag(
                diagnostics,
                "warning",
                "gallery.selector_unresolved",
                format!(
                    "gallery pack selector stem {stem:?} for {context}.{role} did not resolve to an image asset; falling back to discovery/clean-room"
                ),
            );
        }
    }
    None
}

#[derive(Debug, Clone)]
pub(crate) struct DetectedStateFamily {
    pub(crate) states: BTreeMap<String, IndexedImage>,
    pub(crate) conflicts: Vec<String>,
    pub(crate) all_entries: Vec<IndexedImage>,
}

impl DetectedStateFamily {
    pub(crate) fn stems(&self) -> Vec<String> {
        self.all_entries
            .iter()
            .map(|entry| entry.stem.clone())
            .collect()
    }

    pub(crate) fn entry_for(&self, role: &str) -> Option<&IndexedImage> {
        match role {
            "normal" => self
                .states
                .get("normal")
                .or_else(|| self.states.get("on"))
                .or_else(|| self.states.get("off")),
            "hover" => self
                .states
                .get("hover")
                .or_else(|| self.states.get("target")),
            "click" => self
                .states
                .get("click")
                .or_else(|| self.states.get("pressed")),
            other => self.states.get(other),
        }
    }
}

pub(crate) fn build_state_families(
    entries: &[IndexedImage],
    scheme: &GalleryTokenScheme,
    roles: &[&str],
    filter: impl Fn(&IndexedImage) -> bool,
) -> Vec<DetectedStateFamily> {
    let mut map: BTreeMap<String, DetectedStateFamily> = BTreeMap::new();
    for entry in entries.iter().filter(|entry| filter(entry)) {
        let Some((role, _token, base)) = scheme.match_state(&entry.stem, roles) else {
            continue;
        };
        let family = map
            .entry(base.to_string())
            .or_insert_with(|| DetectedStateFamily {
                states: BTreeMap::new(),
                conflicts: Vec::new(),
                all_entries: Vec::new(),
            });
        family.all_entries.push(entry.clone());
        if let Some(existing) = family.states.get(&role) {
            if existing.entry_index != entry.entry_index {
                family.conflicts.push(format!(
                    "role {role} matched both {:?} and {:?}",
                    existing.name, entry.name
                ));
            }
        } else {
            family.states.insert(role, entry.clone());
        }
    }
    map.into_values().collect()
}


fn unique_substring_score(candidate: &str, include: &[String], exclude: &[String]) -> usize {
    let chars: Vec<char> = candidate.chars().collect();
    let mut best = 0usize;
    for start in 0..chars.len() {
        let mut sub = String::new();
        for end in start..chars.len() {
            sub.push(chars[end]);
            let len = end - start + 1;
            if len <= best || len < 2 {
                continue;
            }
            let included = include.iter().any(|stem| stem.contains(&sub));
            if !included {
                continue;
            }
            let excluded = exclude.iter().any(|stem| stem.contains(&sub));
            if !excluded {
                best = len;
            }
        }
    }
    best
}

pub(crate) fn ascii_role_token_in(stems: &[String], role: &str) -> bool {
    let needles: &[&str] = match role {
        "cg" => &["cg"],
        "scene" => &["scene"],
        "music" => &["music", "bgm"],
        "title" => &["title"],
        _ => &[],
    };
    stems.iter().any(|stem| {
        let lower = stem.to_ascii_lowercase();
        needles.iter().any(|needle| {
            lower.match_indices(needle).any(|(idx, _)| {
                let before = lower[..idx].chars().next_back();
                let after = lower[idx + needle.len()..].chars().next();
                let boundary = |ch: Option<char>| {
                    ch.map(|c| !c.is_ascii_alphanumeric()).unwrap_or(true)
                };
                boundary(before) && boundary(after)
            })
        })
    })
}

#[derive(Debug, Clone)]
pub(crate) struct GroupFamilyCandidate {
    key: String,
    entries: BTreeMap<String, IndexedImage>,
    stems: Vec<String>,
}

fn discover_complete_group_families(
    entries: &[IndexedImage],
    group_names: &[String],
) -> Vec<GroupFamilyCandidate> {
    if group_names.is_empty() {
        return Vec::new();
    }
    // candidate key -> group name -> entries
    let mut raw: BTreeMap<String, BTreeMap<String, Vec<IndexedImage>>> = BTreeMap::new();
    for entry in entries {
        if entry.format != "BMP" || entry.width != 1280 || entry.height != 720 {
            continue;
        }
        for group in group_names {
            if group.is_empty() || group.starts_with("__") {
                continue;
            }
            if let Some((prefix, _)) = stem_group_suffix(&entry.stem, group) {
                raw.entry(prefix.to_string())
                    .or_default()
                    .entry(group.clone())
                    .or_default()
                    .push(entry.clone());
            }
        }
    }
    let mut out = Vec::new();
    for (key, groups) in raw {
        if groups.len() != group_names.len() {
            continue;
        }
        let mut map = BTreeMap::new();
        let mut ok = true;
        for group in group_names {
            match groups.get(group) {
                Some(items) if items.len() == 1 => {
                    map.insert(group.clone(), items[0].clone());
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            let stems = map.values().map(|entry| entry.stem.clone()).collect();
            out.push(GroupFamilyCandidate {
                key,
                entries: map,
                stems,
            });
        }
    }
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

fn stem_group_suffix<'a>(stem: &'a str, group: &str) -> Option<(&'a str, &'a str)> {
    if stem == group {
        return Some(("", ""));
    }
    let mut search_end = stem.len();
    while let Some(pos) = stem[..search_end].rfind(group) {
        let after = pos + group.len();
        if after == stem.len() {
            if pos > 0 {
                let before_char = stem[..pos].chars().next_back();
                if before_char.is_some_and(|c| !c.is_alphanumeric()) {
                    let delim_start = stem[..pos]
                        .char_indices()
                        .rev()
                        .find(|(_, c)| c.is_alphanumeric())
                        .map(|(idx, c)| idx + c.len_utf8())
                        .unwrap_or(0);
                    let prefix = &stem[..delim_start];
                    let delimiter = &stem[delim_start..pos];
                    if !prefix.is_empty() {
                        return Some((prefix, delimiter));
                    }
                }
            }
        }
        search_end = pos;
        if search_end == 0 {
            break;
        }
    }
    None
}

fn family_entry_for_group<'a>(
    family: &'a GroupFamilyCandidate,
    group: &str,
) -> Option<&'a IndexedImage> {
    family.entries.get(group)
}

fn score_switch_against_bases(
    switch_stems: &[String],
    candidate: &GroupFamilyCandidate,
    other_candidates: &[&GroupFamilyCandidate],
) -> usize {
    let other_stems: Vec<String> = other_candidates
        .iter()
        .flat_map(|candidate| candidate.stems.clone())
        .collect();
    switch_stems
        .iter()
        .map(|switch_stem| unique_substring_score(switch_stem, &candidate.stems, &other_stems))
        .max()
        .unwrap_or(0)
}

fn score_base_against_switches(
    candidate: &GroupFamilyCandidate,
    role_stems: &[String],
    other_role_stems: &[String],
) -> usize {
    candidate
        .stems
        .iter()
        .map(|stem| unique_substring_score(stem, role_stems, other_role_stems))
        .max()
        .unwrap_or(0)
}

fn discover_switch_families(
    entries: &[IndexedImage],
    scheme: &GalleryTokenScheme,
) -> Vec<DetectedStateFamily> {
    build_state_families(
        entries,
        scheme,
        &["normal", "hover", "click"],
        |entry| {
            entry.format == "AP"
                && entry.width == GALLERY_SWITCH_SIZE[0] as u32
                && entry.height == GALLERY_SWITCH_SIZE[1] as u32
        },
    )
}

fn family_matches_stem(family: &DetectedStateFamily, stem: &str) -> bool {
    family.stems().iter().any(|entry_stem| {
        entry_stem == stem
            || entry_stem.contains(stem)
            || stem.contains(entry_stem.as_str())
    })
}

fn family_contains_asset(family: &DetectedStateFamily, asset: &GalleryAssetRef) -> bool {
    family.stems().iter().any(|stem| {
        asset.label() == stem
            || entry_stem(asset.label()) == stem
            || asset.label().contains(stem)
    })
}

pub(crate) struct SwitchResolution {
    pub(crate) families: Vec<DetectedStateFamily>,
    pub(crate) role_family: BTreeMap<String, usize>,
}

pub(crate) fn resolve_switch_roles(
    game: &Game,
    entries: &[IndexedImage],
    scheme: &GalleryTokenScheme,
    pack: &GalleryPack,
    base_candidates: &[GroupFamilyCandidate],
    base_role_hint: &BTreeMap<String, GalleryKind>,
    diagnostics: &mut Vec<Diagnostic>,
    out: &mut ResolvedGalleryAssets,
) -> SwitchResolution {
    let roles = ["cg", "scene", "music", "title"];
    let families = discover_switch_families(entries, scheme);
    let mut role_family: BTreeMap<String, usize> = BTreeMap::new();
    let mut explicit_states: BTreeMap<String, BTreeMap<String, GalleryAssetRef>> = BTreeMap::new();
    let mut from_override: BTreeMap<String, bool> = BTreeMap::new();

    for role in roles {
        let mut states = BTreeMap::new();
        let mut override_used = false;
        if let Some(selector) = pack.common.assets.switch_buttons.get(role) {
            for state in ["normal", "hover", "click"] {
                if let Some(asset) = resolve_pack_selector(
                    game,
                    selector,
                    state,
                    scheme,
                    diagnostics,
                    &format!("gallery.common.assets.switch_buttons.{role}"),
                ) {
                    states.insert(state.to_string(), asset);
                    override_used = true;
                }
            }
        }
        explicit_states.insert(role.to_string(), states.clone());
        from_override.insert(role.to_string(), override_used);
        // Bind explicit selector stem / asset to a discovered family.
        let mut bound: Vec<usize> = Vec::new();
        if let Some(selector) = pack.common.assets.switch_buttons.get(role) {
            if let Some(stem) = selector.stem.as_deref() {
                bound.extend(
                    families
                        .iter()
                        .enumerate()
                        .filter(|(_, family)| family_matches_stem(family, stem))
                        .map(|(idx, _)| idx),
                );
            }
        }
        for asset in states.values() {
            bound.extend(
                families
                    .iter()
                    .enumerate()
                    .filter(|(_, family)| family_contains_asset(family, asset))
                    .map(|(idx, _)| idx),
            );
        }
        bound.sort_unstable();
        bound.dedup();
        if bound.len() == 1 && !role_family.values().any(|idx| *idx == bound[0]) {
            role_family.insert(role.to_string(), bound[0]);
        }
    }

    // ASCII literal role tokens in stems (`_cg_`, `music`, ...).
    for role in roles {
        if role_family.contains_key(role) {
            continue;
        }
        let matches: Vec<usize> = families
            .iter()
            .enumerate()
            .filter(|(idx, family)| {
                !role_family.values().any(|used| used == idx)
                    && ascii_role_token_in(&family.stems(), role)
            })
            .map(|(idx, _)| idx)
            .collect();
        if matches.len() == 1 {
            role_family.insert(role.to_string(), matches[0]);
        }
    }

    // Base-family <-> switch family unique token affinity.
    if !base_candidates.is_empty() {
        let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
        for (family_idx, family) in families.iter().enumerate() {
            for (cand_idx, candidate) in base_candidates.iter().enumerate() {
                let others: Vec<&GroupFamilyCandidate> = base_candidates
                    .iter()
                    .enumerate()
                    .filter(|(i, _)| *i != cand_idx)
                    .map(|(_, c)| c)
                    .collect();
                let score = score_switch_against_bases(&family.stems(), candidate, &others);
                if score >= 2 {
                    pairs.push((score, family_idx, cand_idx));
                }
            }
        }
        pairs.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
        let mut used_families: BTreeSet<usize> = role_family.values().copied().collect();
        let mut used_candidates: BTreeSet<usize> = BTreeSet::new();
        for (_score, family_idx, cand_idx) in pairs {
            if used_families.contains(&family_idx) || used_candidates.contains(&cand_idx) {
                continue;
            }
            let key = &base_candidates[cand_idx].key;
            let kind = base_role_hint.get(key).copied();
            let role = match kind {
                Some(GalleryKind::Cg) => "cg",
                Some(GalleryKind::Scene) => "scene",
                None => {
                    // If only one of cg/scene already bound, infer the other.
                    if role_family.contains_key("cg") && !role_family.contains_key("scene") {
                        "scene"
                    } else if role_family.contains_key("scene")
                        && !role_family.contains_key("cg")
                    {
                        "cg"
                    } else {
                        continue;
                    }
                }
            };
            if role_family.contains_key(role) {
                continue;
            }
            role_family.insert(role.to_string(), family_idx);
            used_families.insert(family_idx);
            used_candidates.insert(cand_idx);
        }
    }

    // Remaining roles: affinity with non-switch images, unique across
    // remaining switch families (build-D music/title token distinction).
    let switch_indices: BTreeSet<usize> = families
        .iter()
        .enumerate()
        .filter(|(_, family)| {
            family.stems().iter().all(|stem| {
                !entries.iter().any(|entry| {
                    entry.stem == *stem
                        && entry.format == "AP"
                        && entry.width == GALLERY_SWITCH_SIZE[0] as u32
                        && entry.height == GALLERY_SWITCH_SIZE[1] as u32
                })
            })
        })
        .map(|(idx, _)| idx)
        .collect();
    let _ = switch_indices;
    let non_switch_stems: Vec<String> = entries
        .iter()
        .filter(|entry| {
            !(entry.format == "AP"
                && entry.width == GALLERY_SWITCH_SIZE[0] as u32
                && entry.height == GALLERY_SWITCH_SIZE[1] as u32)
        })
        .map(|entry| entry.stem.clone())
        .collect();
    for role in roles {
        if role_family.contains_key(role) {
            continue;
        }
        let remaining: Vec<usize> = families
            .iter()
            .enumerate()
            .filter(|(idx, _)| !role_family.values().any(|used| used == idx))
            .map(|(idx, _)| idx)
            .collect();
        let mut scores: Vec<(usize, usize)> = Vec::new();
        for family_idx in remaining {
            let family = &families[family_idx];
            let other_remaining_stems: Vec<String> = families
                .iter()
                .enumerate()
                .filter(|(idx, _)| {
                    *idx != family_idx
                        && !role_family.values().any(|used| used == idx)
                })
                .flat_map(|(_, family)| family.stems().clone())
                .collect();
            let mut score = if ascii_role_token_in(&family.stems(), role) {
                100
            } else {
                0
            };
            if matches!(role, "cg" | "scene") {
                for candidate in base_candidates {
                    for other in base_candidates {
                        if other.key == candidate.key {
                            continue;
                        }
                        let s = score_switch_against_bases(
                            &family.stems(),
                            candidate,
                            &[other],
                        );
                        score = score.max(s);
                    }
                }
            }
            if matches!(role, "music" | "title") {
                for stem in &family.stems() {
                    score = score.max(unique_substring_score(
                        stem,
                        &non_switch_stems,
                        &other_remaining_stems,
                    ));
                }
            }
            if score > 0 {
                scores.push((family_idx, score));
            }
        }
        scores.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        if let Some((best, best_score)) = scores.first().copied() {
            let tie = scores.len() > 1 && scores[1].1 == best_score;
            if !tie && best_score >= 2 {
                role_family.insert(role.to_string(), best);
            }
        }
    }

    for role in roles {
        let family_idx = role_family.get(role).copied();
        let mut states = explicit_states.remove(role).unwrap_or_default();
        if let Some(idx) = family_idx {
            if let Some(family) = families.get(idx) {
                for state in ["normal", "hover", "click"] {
                    if states.contains_key(state) {
                        continue;
                    }
                    if let Some(entry) = family.entry_for(state) {
                        states.insert(state.to_string(), entry.asset_ref());
                    }
                }
            }
        }
        let complete = ["normal", "hover", "click"]
            .iter()
            .all(|state| states.contains_key(*state));
        let override_used = from_override.get(role).copied().unwrap_or(false);
        let mut role_keys = Vec::new();
        for (state, asset) in &states {
            let key = format!("common.switch.{role}.{state}");
            out.insert(key.clone(), asset.clone());
            role_keys.push(key);
        }
        if !role_keys.is_empty() {
            if override_used {
                out.override_roles.extend(role_keys);
            } else {
                out.discovered_roles.extend(role_keys);
            }
        }
        if !complete {
            if !override_used {
                out.ambiguous_roles.push(format!("common.switch.{role}"));
                push_diag(
                    diagnostics,
                    "warning",
                    "gallery.switch_unresolved",
                    format!(
                        "gallery switch button role {role:?} has no complete explicit selector or deterministic discovery; using clean-room fallback with destination label preserved"
                    ),
                );
            } else {
                out.unresolved_roles.push(format!("common.switch.{role}"));
            }
        }
    }
    SwitchResolution {
        families,
        role_family,
    }
}

fn resolve_group_bases(
    game: &Game,
    entries: &[IndexedImage],
    data: &GalleryData,
    pack: &GalleryPack,
    switch_resolution: &SwitchResolution,
    diagnostics: &mut Vec<Diagnostic>,
    out: &mut ResolvedGalleryAssets,
) {
    let cg_names: Vec<String> = data.picture_groups.iter().map(|g| g.name.clone()).collect();
    let scene_names: Vec<String> = data
        .scene_groups
        .iter()
        .map(|g| g.name.clone())
        .collect();
    let cg_candidates = discover_complete_group_families(entries, &cg_names);
    let scene_candidates = discover_complete_group_families(entries, &scene_names);
    let mut candidate_map: BTreeMap<String, GroupFamilyCandidate> = BTreeMap::new();
    for cand in cg_candidates.iter().chain(scene_candidates.iter()) {
        candidate_map
            .entry(cand.key.clone())
            .or_insert_with(|| cand.clone());
    }
    let base_candidates: Vec<GroupFamilyCandidate> = candidate_map.into_values().collect();

    let mut base_role: BTreeMap<String, GalleryKind> = BTreeMap::new();
    // Explicit ASCII role tokens in candidate stems.
    for candidate in &base_candidates {
        let has_cg = ascii_role_token_in(&candidate.stems, "cg");
        let has_scene = ascii_role_token_in(&candidate.stems, "scene");
        if has_cg && !has_scene {
            base_role.insert(candidate.key.clone(), GalleryKind::Cg);
        } else if has_scene && !has_cg {
            base_role.insert(candidate.key.clone(), GalleryKind::Scene);
        }
    }
    // Switch role affinity.
    let cg_switch_stems: Vec<String> = switch_resolution
        .role_family
        .get("cg")
        .and_then(|idx| switch_resolution.families.get(*idx))
        .map(DetectedStateFamily::stems)
        .unwrap_or_default();
    let scene_switch_stems: Vec<String> = switch_resolution
        .role_family
        .get("scene")
        .and_then(|idx| switch_resolution.families.get(*idx))
        .map(DetectedStateFamily::stems)
        .unwrap_or_default();
    if !cg_switch_stems.is_empty() || !scene_switch_stems.is_empty() {
        for candidate in &base_candidates {
            if base_role.contains_key(&candidate.key) {
                continue;
            }
            let score_cg = score_base_against_switches(candidate, &cg_switch_stems, &scene_switch_stems);
            let score_scene =
                score_base_against_switches(candidate, &scene_switch_stems, &cg_switch_stems);
            if score_cg >= 2 && score_cg > score_scene {
                base_role.insert(candidate.key.clone(), GalleryKind::Cg);
            } else if score_scene >= 2 && score_scene > score_cg {
                base_role.insert(candidate.key.clone(), GalleryKind::Scene);
            }
        }
    }
    // Exclusive coverage of one kind's group-name list.
    if !base_role.values().any(|k| *k == GalleryKind::Cg) {
        let candidates: Vec<&GroupFamilyCandidate> = base_candidates
            .iter()
            .filter(|c| {
                cg_candidates.iter().any(|x| x.key == c.key)
                    && !scene_candidates.iter().any(|x| x.key == c.key)
            })
            .collect();
        if candidates.len() == 1 {
            base_role.insert(candidates[0].key.clone(), GalleryKind::Cg);
        }
    }
    if !base_role.values().any(|k| *k == GalleryKind::Scene) {
        let candidates: Vec<&GroupFamilyCandidate> = base_candidates
            .iter()
            .filter(|c| {
                scene_candidates.iter().any(|x| x.key == c.key)
                    && !cg_candidates.iter().any(|x| x.key == c.key)
            })
            .collect();
        if candidates.len() == 1 {
            base_role.insert(candidates[0].key.clone(), GalleryKind::Scene);
        }
    }
    // Obvious single-kind games.
    if data.scene_groups.is_empty() && !data.picture_groups.is_empty() {
        if let Some(candidate) = base_candidates
            .iter()
            .find(|c| cg_candidates.iter().any(|x| x.key == c.key))
        {
            if base_candidates.len() == 1 && !base_role.contains_key(&candidate.key) {
                base_role.insert(candidate.key.clone(), GalleryKind::Cg);
            }
        }
    }
    if data.picture_groups.is_empty() && !data.scene_groups.is_empty() {
        if let Some(candidate) = base_candidates
            .iter()
            .find(|c| scene_candidates.iter().any(|x| x.key == c.key))
        {
            if base_candidates.len() == 1 && !base_role.contains_key(&candidate.key) {
                base_role.insert(candidate.key.clone(), GalleryKind::Scene);
            }
        }
    }
    // If two candidates and one has cg, the other shared candidate is scene.
    if base_candidates.len() == 2
        && base_role.len() == 1
        && !data.picture_groups.is_empty()
        && !data.scene_groups.is_empty()
    {
        if let Some(other) = base_candidates
            .iter()
            .find(|c| !base_role.contains_key(&c.key))
        {
            base_role.insert(other.key.clone(), GalleryKind::Scene);
        }
    }

    for kind in [GalleryKind::Cg, GalleryKind::Scene] {
        let groups = data.groups(kind);
        let kind_pack = match kind {
            GalleryKind::Cg => &pack.cg,
            GalleryKind::Scene => &pack.scene,
        };
        let candidates = match kind {
            GalleryKind::Cg => &cg_candidates,
            GalleryKind::Scene => &scene_candidates,
        };
        let assigned_family = base_role.iter().find_map(|(key, assigned)| {
            if *assigned == kind {
                base_candidates.iter().find(|c| c.key == *key)
            } else {
                None
            }
        });
        let mut unresolved = Vec::new();
        let mut explicit_unresolved = Vec::new();
        for group in groups {
            let key = format!("{}.base.{}", kind.as_str(), group.name);
            if let Some(selector) = kind_pack.group_bases.get(&group.name) {
                if let Some(asset) = resolve_explicit_selector(
                    game,
                    selector,
                    diagnostics,
                    &key,
                ) {
                    out.insert(key.clone(), asset);
                    out.override_roles.push(key);
                    continue;
                }
                explicit_unresolved.push(group.name.clone());
            }
            if let Some(family) = assigned_family {
                if let Some(entry) = family_entry_for_group(family, &group.name) {
                    out.insert(key.clone(), entry.asset_ref());
                    out.discovered_roles.push(key);
                    continue;
                }
            }
            if !kind_pack.group_bases.contains_key(&group.name) {
                unresolved.push(group.name.clone());
            }
        }
        if unresolved.is_empty() && explicit_unresolved.is_empty() && assigned_family.is_none() && candidates.len() > 1 && !groups.is_empty() {
            // All groups were explicitly overridden; no role ambiguity remains.
        }
        if !unresolved.is_empty() && assigned_family.is_none() && candidates.len() > 1 {
            out.ambiguous_roles.push(format!("{}.group_base", kind.as_str()));
            push_diag(
                diagnostics,
                "warning",
                "gallery.group_base_ambiguous",
                format!(
                    "{} group base BMP families are ambiguous ({} complete candidate(s): {:?}); explicit pack gallery.{}.group_bases selects the role",
                    kind.as_str(),
                    candidates.len(),
                    candidates.iter().map(|c| c.key.as_str()).collect::<Vec<_>>(),
                    kind.as_str()
                ),
            );
        }
        if !unresolved.is_empty() {
            out.unresolved_roles.push(format!("{}.group_base", kind.as_str()));
            push_diag(
                diagnostics,
                "warning",
                "gallery.group_base_unresolved",
                format!(
                    "{} group base BMP unresolved for group(s) {:?}; using clean-room base layout with same grid/interaction",
                    kind.as_str(),
                    unresolved
                ),
            );
        }
    }
    // Suppress unused warning for helper kept for tests.
    let _ = family_matches_stem as fn(&DetectedStateFamily, &str) -> bool;
}

fn discover_digit_set_candidates(
    entries: &[IndexedImage],
    width: u32,
    height: u32,
    filter: impl Fn(&IndexedImage) -> bool,
) -> Vec<(String, Vec<IndexedImage>)> {
    let mut bases: BTreeMap<String, BTreeMap<u8, IndexedImage>> = BTreeMap::new();
    let mut conflicts: BTreeSet<String> = BTreeSet::new();
    for entry in entries {
        if !entry.format.starts_with("AP")
            || entry.width != width
            || entry.height != height
            || !filter(entry)
        {
            continue;
        }
        let Some((base, digit)) = digit_suffix_of(&entry.stem) else {
            continue;
        };
        if bases
            .get(&base)
            .is_some_and(|map| map.contains_key(&digit))
        {
            conflicts.insert(base.clone());
            continue;
        }
        bases
            .entry(base)
            .or_default()
            .insert(digit, entry.clone());
    }
    let mut out = Vec::new();
    for (base, map) in bases {
        if conflicts.contains(&base) || map.len() != 10 {
            continue;
        }
        let mut ordered = Vec::with_capacity(10);
        let mut ok = true;
        for digit in 0..10u8 {
            match map.get(&digit) {
                Some(entry) => ordered.push(entry.clone()),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            out.push((base, ordered));
        }
    }
    out
}

fn digit_suffix_of(stem: &str) -> Option<(String, u8)> {
    let mut chars: Vec<char> = stem.chars().collect();
    let last = *chars.last()?;
    if !last.is_ascii_digit() {
        return None;
    }
    let digit = last.to_digit(10)? as u8;
    chars.pop();
    let base: String = chars.into_iter().collect();
    Some((base, digit))
}

fn resolve_common_controls(
    game: &Game,
    entries: &[IndexedImage],
    scheme: &GalleryTokenScheme,
    pack: &GalleryPack,
    diagnostics: &mut Vec<Diagnostic>,
    out: &mut ResolvedGalleryAssets,
) {
    let common = &pack.common.assets;

    // Cell frame.
    let mut frame_states: BTreeMap<String, GalleryAssetRef> = BTreeMap::new();
    for state in ["normal", "hover", "click"] {
        if let Some(selector) = common.cell_frame.get(state) {
            if let Some(asset) = resolve_explicit_selector(
                game,
                selector,
                diagnostics,
                &format!("gallery.common.assets.cell_frame.{state}"),
            ) {
                frame_states.insert(state.to_string(), asset);
                out.override_roles.push(format!("common.cell_frame.{state}"));
            }
        }
    }
    let frame_families = build_state_families(
        entries,
        scheme,
        &["normal", "hover", "click"],
        |entry| {
            entry.format.starts_with("AP")
                && entry.width == 196
                && entry.height == 112
        },
    );
    if frame_families.len() == 1 {
        let family = &frame_families[0];
        for state in ["normal", "hover", "click"] {
            if !frame_states.contains_key(state) {
                if let Some(entry) = family.entry_for(state) {
                    out.insert(format!("common.cell_frame.{state}"), entry.asset_ref());
                    out.discovered_roles
                        .push(format!("common.cell_frame.{state}"));
                }
            }
        }
    } else if frame_families.len() > 1 {
        out.ambiguous_roles.push("common.cell_frame".into());
        push_diag(
            diagnostics,
            "warning",
            "gallery.cell_frame_ambiguous",
            format!(
                "cell frame 196x112 state families are ambiguous ({} candidates); using pack selector or clean-room fallback",
                frame_families.len()
            ),
        );
    }
    for (state, asset) in frame_states {
        out.insert(format!("common.cell_frame.{state}"), asset);
    }

    // Counter digits (14x15 legacy AP).
    let mut counter_digits: BTreeMap<u8, GalleryAssetRef> = BTreeMap::new();
    for (digit, selector) in common.counter_digits.iter().enumerate() {
        if let Some(selector) = selector {
            if let Some(asset) = resolve_explicit_selector(
                game,
                selector,
                diagnostics,
                &format!("gallery.common.assets.counter_digits[{digit}]"),
            ) {
                counter_digits.insert(digit as u8, asset);
                out.override_roles
                    .push(format!("common.counter_digit.{digit}"));
            }
        }
    }
    if counter_digits.len() < 10 {
        let sets = discover_digit_set_candidates(entries, 14, 15, |_| true);
        if sets.len() == 1 {
            for digit in 0..10u8 {
                if !counter_digits.contains_key(&digit) {
                    let asset = sets[0].1[digit as usize].asset_ref();
                    out.insert(format!("common.counter_digit.{digit}"), asset);
                    out.discovered_roles
                        .push(format!("common.counter_digit.{digit}"));
                }
            }
        } else if sets.len() > 1 {
            out.ambiguous_roles.push("common.counter_digits".into());
            push_diag(
                diagnostics,
                "warning",
                "gallery.counter_digits_ambiguous",
                format!(
                    "counter digit 14x15 families are ambiguous ({} candidates); using clean-room digits where unresolved",
                    sets.len()
                ),
            );
        }
    }
    for (digit, asset) in counter_digits {
        out.insert(format!("common.counter_digit.{digit}"), asset);
    }
    if let Some(slash) = common.counter_slash.as_deref() {
        if let Some(asset) = resolve_explicit_selector(
            game,
            slash,
            diagnostics,
            "gallery.common.assets.counter_slash",
        ) {
            out.insert("common.counter_slash", asset);
            out.override_roles.push("common.counter_slash".into());
        }
    }
    if out.get("common.counter_slash").is_none() {
        let used_digits: BTreeSet<(usize, usize)> = (0..10u8)
            .filter_map(|d| out.get(&format!("common.counter_digit.{d}")))
            .filter_map(|asset| match asset {
                GalleryAssetRef::Archive {
                    archive_index,
                    entry_index,
                    ..
                } => Some((*archive_index, *entry_index)),
                _ => None,
            })
            .collect();
        let leftovers: Vec<&IndexedImage> = entries
            .iter()
            .filter(|entry| {
                entry.format.starts_with("AP")
                    && entry.width == 14
                    && entry.height == 15
                    && !used_digits.contains(&(entry.archive_index, entry.entry_index))
            })
            .collect();
        let chosen = if leftovers.len() == 1 {
            Some(leftovers[0])
        } else {
            leftovers.iter().copied().find(|entry| {
                let lower = entry.stem.to_ascii_lowercase();
                lower.contains("slash") || lower.contains("スラッシュ") || entry.stem.contains('/')
            })
        };
        if let Some(entry) = chosen {
            out.insert("common.counter_slash", entry.asset_ref());
            out.discovered_roles.push("common.counter_slash".into());
        } else {
            out.unresolved_roles.push("common.counter_slash".into());
            push_diag(
                diagnostics,
                "warning",
                "gallery.counter_slash_unresolved",
                "counter slash 14x15 glyph unresolved; using clean-room slash glyph",
            );
        }
    }

    // Recovery digits (19x29 legacy AP).
    let mut recovery_digits: BTreeMap<u8, GalleryAssetRef> = BTreeMap::new();
    for (digit, selector) in common.recovery_digits.iter().enumerate() {
        if let Some(selector) = selector {
            if let Some(asset) = resolve_explicit_selector(
                game,
                selector,
                diagnostics,
                &format!("gallery.common.assets.recovery_digits[{digit}]"),
            ) {
                recovery_digits.insert(digit as u8, asset);
                out.override_roles
                    .push(format!("common.recovery_digit.{digit}"));
            }
        }
    }
    if recovery_digits.len() < 10 {
        let sets = discover_digit_set_candidates(entries, 19, 29, |_| true);
        if sets.len() == 1 {
            for digit in 0..10u8 {
                if !recovery_digits.contains_key(&digit) {
                    let asset = sets[0].1[digit as usize].asset_ref();
                    out.insert(format!("common.recovery_digit.{digit}"), asset);
                    out.discovered_roles
                        .push(format!("common.recovery_digit.{digit}"));
                }
            }
        } else if sets.len() > 1 {
            out.ambiguous_roles.push("common.recovery_digits".into());
            push_diag(
                diagnostics,
                "warning",
                "gallery.recovery_digits_ambiguous",
                format!(
                    "recovery digit 19x29 families are ambiguous ({} candidates); using clean-room digits where unresolved",
                    sets.len()
                ),
            );
        }
    }
    for (digit, asset) in recovery_digits {
        out.insert(format!("common.recovery_digit.{digit}"), asset);
    }

    // Page indicators 1..3 (AP-2 75x89 @109,584).
    let mut indicators: BTreeMap<u8, GalleryAssetRef> = BTreeMap::new();
    for (idx, selector) in common.page_indicators.iter().enumerate() {
        if let Some(selector) = selector {
            if let Some(asset) = resolve_explicit_selector(
                game,
                selector,
                diagnostics,
                &format!("gallery.common.assets.page_indicators[{idx}]"),
            ) {
                indicators.insert((idx + 1) as u8, asset);
                out.override_roles
                    .push(format!("common.page_indicator.{}", idx + 1));
            }
        }
    }
    if indicators.len() < 3 {
        let candidate_entries: Vec<&IndexedImage> = entries
            .iter()
            .filter(|entry| {
                entry.format == "AP-2"
                    && entry.positioned
                    && entry.rect() == Rect::new(109, 584, 75, 89)
            })
            .collect();
        if candidate_entries.len() == 3 {
            let mut found: BTreeMap<u8, &IndexedImage> = BTreeMap::new();
            let mut ok = true;
            for entry in candidate_entries {
                match entry
                    .stem
                    .chars()
                    .find(|c| matches!(c, '1' | '2' | '3'))
                    .and_then(|c| c.to_digit(10))
                {
                    Some(d @ 1..=3) if !found.contains_key(&(d as u8)) => {
                        found.insert(d as u8, entry);
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && found.len() == 3 {
                for (digit, entry) in found {
                    if !indicators.contains_key(&digit) {
                        out.insert(format!("common.page_indicator.{digit}"), entry.asset_ref());
                        out.discovered_roles
                            .push(format!("common.page_indicator.{digit}"));
                    }
                }
            }
        } else if !candidate_entries.is_empty() {
            out.ambiguous_roles.push("common.page_indicators".into());
            push_diag(
                diagnostics,
                "warning",
                "gallery.page_indicators_unresolved",
                format!(
                    "page indicators 75x89 @(109,584) ambiguous or incomplete ({} entries); using clean-room page label",
                    candidate_entries.len()
                ),
            );
        }
    }
    for (digit, asset) in indicators {
        out.insert(format!("common.page_indicator.{digit}"), asset);
    }

    // Cell page prev/next controls (AP-2 80x89 @28/185,582).
    for (role, rect, selector) in [
        ("prev", Rect::new(28, 582, 80, 89), &common.page_prev),
        ("next", Rect::new(185, 582, 80, 89), &common.page_next),
    ] {
        let mut states: BTreeMap<String, GalleryAssetRef> = BTreeMap::new();
        for state in ["normal", "hover", "click"] {
            if let Some(asset) = resolve_pack_selector(
                game,
                selector,
                state,
                scheme,
                diagnostics,
                &format!("gallery.common.assets.page_{role}"),
            ) {
                states.insert(state.to_string(), asset);
                out.override_roles
                    .push(format!("common.page_{role}.{state}"));
            }
        }
        if states.len() < 3 {
            let families = build_state_families(
                entries,
                scheme,
                &["normal", "hover", "click"],
                |entry| {
                    entry.format == "AP-2"
                        && entry.positioned
                        && entry.rect() == rect
                },
            );
            if families.len() == 1 {
                for state in ["normal", "hover", "click"] {
                    if !states.contains_key(state) {
                        if let Some(entry) = families[0].entry_for(state) {
                            let key = format!("common.page_{role}.{state}");
                            out.insert(key.clone(), entry.asset_ref());
                            out.discovered_roles.push(key);
                        }
                    }
                }
            } else if families.len() > 1 {
                out.ambiguous_roles.push(format!("common.page_{role}"));
                push_diag(
                    diagnostics,
                    "warning",
                    "gallery.page_arrow_ambiguous",
                    format!("page {role} arrow state family at {:?} is ambiguous", rect),
                );
            }
        }
        for (state, asset) in states {
            out.insert(format!("common.page_{role}.{state}"), asset);
        }
        let complete = ["normal", "hover", "click"]
            .iter()
            .all(|state| out.get(&format!("common.page_{role}.{state}")).is_some());
        if !complete && !out.ambiguous_roles.iter().any(|r| r == &format!("common.page_{role}")) {
            out.unresolved_roles.push(format!("common.page_{role}"));
            push_diag(
                diagnostics,
                "warning",
                "gallery.page_arrow_unresolved",
                format!("page {role} arrow 80x89 at {:?} unresolved; using clean-room arrow", rect),
            );
        }
    }
}

fn delimited_substring(haystack: &str, needle: &str) -> bool {
    if needle.is_empty() {
        return false;
    }
    for (pos, _) in haystack.match_indices(needle) {
        let before = haystack[..pos].chars().next_back();
        let after = haystack[pos + needle.len()..].chars().next();
        let boundary = |ch: Option<char>| ch.map(|c| !c.is_alphanumeric()).unwrap_or(true);
        if boundary(before) && boundary(after) {
            return true;
        }
    }
    false
}

fn match_group_in_stem<'a>(stem: &str, groups: &'a [GalleryGroupData]) -> Option<&'a str> {
    let mut best: Option<&'a str> = None;
    let mut tie = false;
    for group in groups {
        if group.name.is_empty() || group.name.starts_with("__") {
            continue;
        }
        if delimited_substring(stem, &group.name) {
            match best {
                None => best = Some(&group.name),
                Some(existing) if group.name.chars().count() > existing.chars().count() => {
                    best = Some(&group.name);
                    tie = false;
                }
                Some(existing) if group.name.chars().count() == existing.chars().count() => {
                    if existing != group.name {
                        tie = true;
                    }
                }
                _ => {}
            }
        }
    }
    if tie {
        None
    } else {
        best
    }
}

fn resolve_group_selector_images(
    game: &Game,
    entries: &[IndexedImage],
    scheme: &GalleryTokenScheme,
    kind: GalleryKind,
    groups: &[GalleryGroupData],
    pack: &GalleryScreenPack,
    diagnostics: &mut Vec<Diagnostic>,
    out: &mut ResolvedGalleryAssets,
    used_selector_entries: &mut BTreeSet<(usize, usize)>,
) {
    // group -> base -> role -> entry
    let mut discovered: BTreeMap<String, BTreeMap<String, BTreeMap<String, IndexedImage>>> =
        BTreeMap::new();
    let mut group_entries: BTreeMap<String, Vec<IndexedImage>> = BTreeMap::new();
    for entry in entries {
        if !entry.format.starts_with("AP") || entry.width != 90 || entry.height != 90 {
            continue;
        }
        let Some(group_name) = match_group_in_stem(&entry.stem, groups) else {
            continue;
        };
        let Some((role, _token, base)) =
            scheme.match_state(&entry.stem, &["active", "inactive", "hover", "click"])
        else {
            continue;
        };
        used_selector_entries.insert((entry.archive_index, entry.entry_index));
        group_entries
            .entry(group_name.to_string())
            .or_default()
            .push(entry.clone());
        discovered
            .entry(group_name.to_string())
            .or_default()
            .entry(base.to_string())
            .or_default()
            .insert(role, entry.clone());
    }

    for group in groups {
        let mut explicit: BTreeMap<String, GalleryAssetRef> = BTreeMap::new();
        let mut override_states: BTreeSet<String> = BTreeSet::new();
        if let Some(selector) = pack.selector_images.get(&group.name) {
            for state in ["active", "inactive", "hover", "click"] {
                if let Some(asset) = resolve_pack_selector(
                    game,
                    selector,
                    state,
                    scheme,
                    diagnostics,
                    &format!(
                        "gallery.{}.selector_images.{}.{state}",
                        kind.as_str(),
                        group.name
                    ),
                ) {
                    explicit.insert(state.to_string(), asset);
                    override_states.insert(state.to_string());
                }
            }
        }
        let discovery = discovered.get(&group.name);
        let chosen_family = if let Some(families) = discovery {
            let mut candidates: Vec<(&String, &BTreeMap<String, IndexedImage>)> = families
                .iter()
                .filter(|(_, states)| states.len() >= 2 || states.contains_key("active"))
                .collect();
            candidates.sort_by(|a, b| {
                b.1.len()
                    .cmp(&a.1.len())
                    .then(a.0.cmp(b.0))
            });
            if candidates.len() > 1 && candidates[0].1.len() == candidates[1].1.len() {
                out.ambiguous_roles
                    .push(format!("{}.selector.{}", kind.as_str(), group.name));
                push_diag(
                    diagnostics,
                    "warning",
                    "gallery.selector_image_ambiguous",
                    format!(
                        "{} selector images for group {:?} have multiple equally-sized state families; use pack gallery.{}.selector_images or clean-room fallback",
                        kind.as_str(),
                        group.name,
                        kind.as_str()
                    ),
                );
                None
            } else {
                candidates.first().map(|(_, states)| *states)
            }
        } else {
            None
        };
        let mut any_state = false;
        for state in ["active", "inactive", "hover", "click"] {
            let key = format!("{}.selector.{}.{}", kind.as_str(), group.name, state);
            if let Some(asset) = explicit.get(state) {
                out.insert(key.clone(), asset.clone());
                if override_states.contains(state) {
                    out.override_roles.push(key);
                }
                any_state = true;
            } else if let Some(entry) = chosen_family.and_then(|family| family.get(state)) {
                out.insert(key.clone(), entry.asset_ref());
                out.discovered_roles.push(key);
                any_state = true;
            }
        }
        if chosen_family.is_none() && explicit.is_empty() && !group_entries.contains_key(&group.name) {
            out.unresolved_roles
                .push(format!("{}.selector.{}", kind.as_str(), group.name));
            push_diag(
                diagnostics,
                "warning",
                "gallery.selector_image_unresolved",
                format!(
                    "{} selector circle images unresolved for group {:?}; using clean-room selector retaining active/dimmed states",
                    kind.as_str(),
                    group.name
                ),
            );
        } else if !any_state {
            out.unresolved_roles
                .push(format!("{}.selector.{}", kind.as_str(), group.name));
        }
    }
}

fn resolve_selector_page_controls(
    game: &Game,
    entries: &[IndexedImage],
    scheme: &GalleryTokenScheme,
    pack: &GalleryPack,
    paging_needed: bool,
    diagnostics: &mut Vec<Diagnostic>,
    out: &mut ResolvedGalleryAssets,
    used: &BTreeSet<(usize, usize)>,
) {
    let mut ambiguous = Vec::new();
    let mut unresolved = Vec::new();
    let mut explicit_states: BTreeMap<&str, BTreeMap<String, GalleryAssetRef>> = BTreeMap::new();
    for (role, selector) in [
        ("prev", &pack.common.assets.selector_page_prev),
        ("next", &pack.common.assets.selector_page_next),
    ] {
        let mut states = BTreeMap::new();
        for state in ["normal", "off", "hover", "click"] {
            if let Some(asset) = resolve_pack_selector(
                game,
                selector,
                state,
                scheme,
                diagnostics,
                &format!("gallery.common.assets.selector_page_{role}"),
            ) {
                states.insert(state.to_string(), asset);
                out.override_roles
                    .push(format!("common.selector_page_{role}.{state}"));
            }
        }
        explicit_states.insert(role, states);
    }
    let remaining_filter = |entry: &IndexedImage| {
        entry.format.starts_with("AP")
            && entry.width == 90
            && entry.height == 90
            && !used.contains(&(entry.archive_index, entry.entry_index))
    };
    let families = build_state_families(
        entries,
        scheme,
        &["normal", "off", "hover", "click"],
        remaining_filter,
    );
    let mut discovered: BTreeMap<&str, Option<&DetectedStateFamily>> = BTreeMap::new();
    for role in ["prev", "next"] {
        let keywords: &[&str] = if role == "prev" {
            &["prev", "back", "left", "previous"]
        } else {
            &["next", "forward", "right", "send"]
        };
        let matches: Vec<&DetectedStateFamily> = families
            .iter()
            .filter(|family| {
                family.stems().iter().any(|stem| {
                    let lower = stem.to_ascii_lowercase();
                    keywords.iter().any(|kw| lower.contains(kw))
                })
            })
            .collect();
        if matches.len() == 1 {
            discovered.insert(role, Some(matches[0]));
        } else {
            if matches.len() > 1 && paging_needed {
                out.ambiguous_roles
                    .push(format!("common.selector_page_{role}"));
                ambiguous.push(role);
            }
            discovered.insert(role, None);
        }
    }
    for (role, mut states) in explicit_states {
        let family = discovered.get(role).and_then(|f| *f);
        for state in ["normal", "off", "hover", "click"] {
            if states.contains_key(state) {
                continue;
            }
            if let Some(entry) = family.and_then(|family| match state {
                "normal" => family.entry_for("normal"),
                "off" => family
                    .states
                    .get("off")
                    .or_else(|| family.entry_for("normal")),
                "hover" => family.entry_for("hover"),
                "click" => family.entry_for("click"),
                _ => None,
            }) {
                states.insert(state.to_string(), entry.asset_ref());
                out.discovered_roles
                    .push(format!("common.selector_page_{role}.{state}"));
            }
        }
        for (state, asset) in &states {
            out.insert(format!("common.selector_page_{role}.{state}"), asset.clone());
        }
        if paging_needed
            && !["normal", "hover", "click"]
                .iter()
                .all(|state| states.contains_key(*state))
        {
            unresolved.push(role);
            if !ambiguous.contains(&role) {
                out.unresolved_roles
                    .push(format!("common.selector_page_{role}"));
            }
        }
    }
    // One entry for both buttons.
    if !unresolved.is_empty() {
        let code = if ambiguous.is_empty() {
            "gallery.selector_page_unresolved"
        } else {
            "gallery.selector_page_ambiguous"
        };
        push_diag(
            diagnostics,
            "warning",
            code,
            format!(
                "selector page controls unresolved ({}); using plain paging buttons",
                unresolved.join(", ")
            ),
        );
    }
}

fn resolve_pack_state_assets(
    game: &Game,
    selector: &AssetSelector,
    states: &[&str],
    scheme: &GalleryTokenScheme,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> BTreeMap<String, GalleryAssetRef> {
    let mut out = BTreeMap::new();
    for state in states {
        if let Some(asset) =
            resolve_pack_selector(game, selector, state, scheme, diagnostics, context)
        {
            out.insert((*state).to_string(), asset);
        }
    }
    out
}

fn state_entry_for<'a>(
    family: &'a DetectedStateFamily,
    state: &str,
) -> Option<&'a IndexedImage> {
    match state {
        "normal" => family
            .states
            .get("normal")
            .or_else(|| family.states.get("off"))
            .or_else(|| family.states.get("on"))
            .or_else(|| family.states.get("target")),
        "hover" => family
            .states
            .get("hover")
            .or_else(|| family.states.get("target")),
        "click" => family
            .states
            .get("click")
            .or_else(|| family.states.get("pressed")),
        "off" => family
            .states
            .get("off")
            .or_else(|| family.states.get("normal")),
        "on" => family
            .states
            .get("on")
            .or_else(|| family.states.get("normal")),
        other => family.states.get(other),
    }
}

fn find_unique_rect_entry(
    entries: &[IndexedImage],
    rect: Rect,
    format_prefix: &str,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<GalleryAssetRef> {
    let matches: Vec<&IndexedImage> = entries
        .iter()
        .filter(|entry| entry.positioned && entry.format.starts_with(format_prefix) && entry.rect() == rect)
        .collect();
    match matches.len() {
        0 => None,
        1 => Some(matches[0].asset_ref()),
        _ => {
            push_diag(
                diagnostics,
                "warning",
                "gallery.detail_asset_ambiguous",
                format!(
                    "detail asset {context} at {:?} matches {} AP-2 entries; using pack selector or clean-room fallback",
                    rect,
                    matches.len()
                ),
            );
            None
        }
    }
}

fn detect_anchor_family(
    entries: &[IndexedImage],
    scheme: &GalleryTokenScheme,
    roles: &[&str],
    normal_rect: Rect,
    active_rect: Rect,
    active_roles: &[&str],
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<DetectedStateFamily> {
    let families = build_state_families(entries, scheme, roles, |entry| {
        entry.positioned
            && entry.format == "AP-2"
            && (entry.rect() == normal_rect || entry.rect() == active_rect)
    });
    let mut matches: Vec<DetectedStateFamily> = families
        .into_iter()
        .filter(|family| {
            let normal_ok = state_entry_for(family, "normal")
                .is_some_and(|entry| entry.rect() == normal_rect);
            let active_ok = active_roles.iter().any(|role| {
                family
                    .states
                    .get(*role)
                    .is_some_and(|entry| entry.rect() == active_rect)
            });
            normal_ok && active_ok
        })
        .collect();
    if matches.len() == 1 {
        Some(matches.remove(0))
    } else {
        if matches.len() > 1 {
            push_diag(
                diagnostics,
                "warning",
                "gallery.detail_asset_ambiguous",
                format!(
                    "detail asset {context} anchor family is ambiguous ({} candidates); using pack selector or clean-room fallback",
                    matches.len()
                ),
            );
        }
        None
    }
}

fn discover_value_digit_sets_for_size(
    entries: &[IndexedImage],
    scheme: &GalleryTokenScheme,
    width: u32,
    height: u32,
) -> (
    Option<Vec<IndexedImage>>,
    Option<Vec<IndexedImage>>,
) {
    let off_tokens = scheme.role_tokens("off");
    let mut bases: BTreeMap<(bool, String), BTreeMap<u8, IndexedImage>> = BTreeMap::new();
    let mut conflicts: BTreeSet<(bool, String)> = BTreeSet::new();
    for entry in entries {
        if !entry.format.starts_with("AP") || entry.width != width || entry.height != height {
            continue;
        }
        let mut stem = entry.stem.clone();
        let mut is_off = false;
        for token in &off_tokens {
            if token.is_empty() {
                continue;
            }
            if let Some(rest) = stem.strip_suffix(token.as_str()) {
                stem = rest
                    .strip_suffix(&scheme.separator)
                    .unwrap_or(rest)
                    .to_string();
                is_off = true;
                break;
            }
            if let Some(rest) = stem.strip_prefix(token.as_str()) {
                stem = rest
                    .strip_prefix(&scheme.separator)
                    .unwrap_or(rest)
                    .to_string();
                is_off = true;
                break;
            }
        }
        let Some((base, digit)) = digit_suffix_of(&stem) else {
            continue;
        };
        let key = (is_off, base);
        if bases
            .get(&key)
            .is_some_and(|map| map.contains_key(&digit))
        {
            conflicts.insert(key.clone());
            continue;
        }
        bases.entry(key).or_default().insert(digit, entry.clone());
    }
    let mut normal = Vec::new();
    let mut off = Vec::new();
    for ((is_off, base), map) in bases {
        if conflicts.contains(&(is_off, base.clone())) || map.len() != 10 {
            continue;
        }
        let mut ordered = Vec::new();
        let mut ok = true;
        for digit in 0..10u8 {
            if let Some(entry) = map.get(&digit) {
                ordered.push(entry.clone());
            } else {
                ok = false;
                break;
            }
        }
        if !ok {
            continue;
        }
        if is_off {
            if off.is_empty() {
                off = ordered;
            }
        } else if normal.is_empty() {
            normal = ordered;
        }
    }
    (
        (!normal.is_empty()).then_some(normal),
        (!off.is_empty()).then_some(off),
    )
}

fn discover_value_digit_sets(
    entries: &[IndexedImage],
    scheme: &GalleryTokenScheme,
) -> (
    Option<Vec<IndexedImage>>,
    Option<Vec<IndexedImage>>,
) {
    // Prefer the newer 26x24 family when present; older v5.7 22x20 digits
    // are otherwise accepted with their intrinsic image dimensions.
    let mut normal = None;
    let mut off = None;
    for (width, height) in [(26u32, 24u32), (22u32, 20u32)] {
        let (n, o) = discover_value_digit_sets_for_size(entries, scheme, width, height);
        if normal.is_none() {
            normal = n;
        }
        if off.is_none() {
            off = o;
        }
    }
    (normal, off)
}

fn detail_default_rect(role: &str, state: &str) -> Rect {
    match role {
        "panel" => DETAIL_PANEL_RECT,
        "bottom_bar" => DETAIL_BOTTOM_BAR_RECT,
        "page_prev" => DETAIL_PAGE_PREV_RECT,
        "page_next" => DETAIL_PAGE_NEXT_RECT,
        "diff_prev" => {
            if state == "normal" {
                DETAIL_DIFF_PREV_NORMAL_RECT
            } else {
                DETAIL_DIFF_PREV_ACTIVE_RECT
            }
        }
        "diff_next" => {
            if state == "normal" {
                DETAIL_DIFF_NEXT_NORMAL_RECT
            } else {
                DETAIL_DIFF_NEXT_ACTIVE_RECT
            }
        }
        "frame_toggle" => {
            if state == "normal" {
                DETAIL_FRAME_NORMAL_RECT
            } else {
                DETAIL_FRAME_ACTIVE_RECT
            }
        }
        "hide_ui" => {
            if state == "normal" {
                DETAIL_HIDE_NORMAL_RECT
            } else {
                DETAIL_HIDE_ACTIVE_RECT
            }
        }
        "back" => {
            if state == "hover" || state == "click" {
                DETAIL_BACK_ACTIVE_RECT
            } else {
                DETAIL_BACK_NORMAL_RECT
            }
        }
        "value_button" => DETAIL_VALUE_BUTTON_RECT,
        _ => DETAIL_PANEL_RECT,
    }
}

fn detail_asset_header_rect(
    entries: &[IndexedImage],
    asset: &GalleryAssetRef,
    role: &str,
) -> Option<Rect> {
    match asset {
        GalleryAssetRef::Archive {
            archive_index,
            entry_index,
            ..
        } => entries
            .iter()
            .find(|entry| {
                entry.archive_index == *archive_index && entry.entry_index == *entry_index
            })
            .filter(|entry| {
                entry.format == "AP-2"
                    && entry.positioned
                    && entry.width > 0
                    && entry.height > 0
                    && !(role == "back" && entry.origin_x == 0 && entry.origin_y == 0)
            })
            .map(|entry| entry.rect()),
        GalleryAssetRef::Loose { .. } => None,
    }
}

fn choose_detail_rect(
    layout: &crate::ui_pack::GalleryDetailLayout,
    role: &str,
    state: &str,
    entries: &[IndexedImage],
    asset: Option<&GalleryAssetRef>,
) -> Rect {
    if let Some(rect) = layout.rect_for(role, state) {
        return rect;
    }
    if let Some(asset) = asset {
        if let Some(rect) = detail_asset_header_rect(entries, asset, role) {
            return rect;
        }
    }
    detail_default_rect(role, state)
}

fn populate_detail_rects(
    out: &mut ResolvedGalleryAssets,
    layout: &crate::ui_pack::GalleryDetailLayout,
    entries: &[IndexedImage],
) {
    out.detail_rects.clear();
    for role in ["panel", "bottom_bar"] {
        let key = format!("detail.{role}");
        let asset = out.get(&key).cloned();
        let rect = choose_detail_rect(
            layout,
            role,
            "normal",
            entries,
            asset.as_ref(),
        );
        out.detail_rects.insert(key, rect);
    }
    for (role, states) in [
        ("page_prev", &["normal", "hover", "click"][..]),
        ("page_next", &["normal", "hover", "click"][..]),
        (
            "diff_prev",
            &["normal", "hover", "click", "range"][..],
        ),
        (
            "diff_next",
            &["normal", "hover", "click", "range"][..],
        ),
        (
            "frame_toggle",
            &["normal", "hover", "click", "play"][..],
        ),
        (
            "hide_ui",
            &["normal", "hover", "click", "range"][..],
        ),
        ("back", &["normal", "off", "on", "hover", "click"][..]),
        ("value_button", &["normal", "hover", "click"][..]),
    ] {
        for state in states {
            let key = format!("detail.{role}.{state}");
            let asset = out.get(&key).cloned();
            let rect = choose_detail_rect(layout, role, state, entries, asset.as_ref());
            out.detail_rects.insert(key, rect);
        }
    }
}

fn resolve_detail_assets(
    game: &Game,
    entries: &[IndexedImage],
    scheme: &GalleryTokenScheme,
    pack: &GalleryDetailPack,
    diagnostics: &mut Vec<Diagnostic>,
    out: &mut ResolvedGalleryAssets,
) {
    // Panel + bottom bar.
    if let Some(selector) = pack.panel.as_deref() {
        if let Some(asset) =
            resolve_explicit_selector(game, selector, diagnostics, "gallery.cg.detail.panel")
        {
            out.insert("detail.panel", asset);
            out.override_roles.push("detail.panel".into());
        }
    }
    if out.get("detail.panel").is_none() {
        if let Some(asset) = find_unique_rect_entry(
            entries,
            DETAIL_PANEL_RECT,
            "AP-2",
            diagnostics,
            "panel",
        ) {
            out.insert("detail.panel", asset);
            out.discovered_roles.push("detail.panel".into());
        }
    }
    if let Some(selector) = pack.bottom_bar.as_deref() {
        if let Some(asset) =
            resolve_explicit_selector(game, selector, diagnostics, "gallery.cg.detail.bottom_bar")
        {
            out.insert("detail.bottom_bar", asset);
            out.override_roles.push("detail.bottom_bar".into());
        }
    }
    if out.get("detail.bottom_bar").is_none() {
        if let Some(asset) = find_unique_rect_entry(
            entries,
            DETAIL_BOTTOM_BAR_RECT,
            "AP-2",
            diagnostics,
            "bottom_bar",
        ) {
            out.insert("detail.bottom_bar", asset);
            out.discovered_roles.push("detail.bottom_bar".into());
        }
    }

    // Page prev/next.
    for (role, rect, selector) in [
        ("page_prev", DETAIL_PAGE_PREV_RECT, &pack.page_prev),
        ("page_next", DETAIL_PAGE_NEXT_RECT, &pack.page_next),
    ] {
        let mut states = resolve_pack_state_assets(
            game,
            selector,
            &["normal", "hover", "click"],
            scheme,
            diagnostics,
            &format!("gallery.cg.detail.{role}"),
        );
        if states.len() < 3 {
            let families = build_state_families(
                entries,
                scheme,
                &["normal", "hover", "click"],
                |entry| entry.format == "AP-2" && entry.positioned && entry.rect() == rect,
            );
            if families.len() == 1 {
                for state in ["normal", "hover", "click"] {
                    if !states.contains_key(state) {
                        if let Some(entry) = state_entry_for(&families[0], state) {
                            states.insert(state.to_string(), entry.asset_ref());
                        }
                    }
                }
            } else if families.len() > 1 {
                push_diag(
                    diagnostics,
                    "warning",
                    "gallery.detail_asset_ambiguous",
                    format!("detail {role} family at {:?} is ambiguous", rect),
                );
            }
        }
        let complete = ["normal", "hover", "click"]
            .iter()
            .all(|state| states.contains_key(*state));
        for (state, asset) in states {
            let key = format!("detail.{role}.{state}");
            out.insert(key.clone(), asset);
            if out.override_roles.iter().any(|k| k.starts_with(&format!("detail.{role}."))) {
                // Already tracked below.
            } else {
                out.discovered_roles.push(key);
            }
        }
        if !complete {
            out.unresolved_roles.push(format!("detail.{role}"));
            push_diag(
                diagnostics,
                "warning",
                "gallery.detail_asset_unresolved",
                format!("detail {role} controls unresolved; using clean-room fallback at rect"),
            );
        }
    }
    // Track explicit override keys (pack selector non-empty wins were resolved
    // above; mark all explicit state assets as override rather than discovery).
    if !pack.page_prev.states.is_empty() || pack.page_prev.stem.is_some() {
        for state in ["normal", "hover", "click"] {
            let key = format!("detail.page_prev.{state}");
            if out.get(&key).is_some() && !out.override_roles.contains(&key) {
                out.override_roles.push(key);
            }
        }
    }
    if !pack.page_next.states.is_empty() || pack.page_next.stem.is_some() {
        for state in ["normal", "hover", "click"] {
            let key = format!("detail.page_next.{state}");
            if out.get(&key).is_some() && !out.override_roles.contains(&key) {
                out.override_roles.push(key);
            }
        }
    }

    // Variation prev/next, frame toggle, hide UI, back.
    struct AnchorSpec<'a> {
        role: &'a str,
        selector: &'a AssetSelector,
        states: &'a [&'a str],
        discovery_roles: &'a [&'a str],
        normal_rect: Rect,
        active_rect: Rect,
        active_roles: &'a [&'a str],
    }
    let specs = [
        AnchorSpec {
            role: "diff_prev",
            selector: &pack.diff_prev,
            states: &["normal", "hover", "click", "range"],
            discovery_roles: &["normal", "hover", "click", "range"],
            normal_rect: DETAIL_DIFF_PREV_NORMAL_RECT,
            active_rect: DETAIL_DIFF_PREV_ACTIVE_RECT,
            active_roles: &["hover", "click", "range"],
        },
        AnchorSpec {
            role: "diff_next",
            selector: &pack.diff_next,
            states: &["normal", "hover", "click", "range"],
            discovery_roles: &["normal", "hover", "click", "range"],
            normal_rect: DETAIL_DIFF_NEXT_NORMAL_RECT,
            active_rect: DETAIL_DIFF_NEXT_ACTIVE_RECT,
            active_roles: &["hover", "click", "range"],
        },
        AnchorSpec {
            role: "frame_toggle",
            selector: &pack.frame_toggle,
            states: &["normal", "hover", "click", "play"],
            discovery_roles: &["normal", "hover", "click", "play"],
            normal_rect: DETAIL_FRAME_NORMAL_RECT,
            active_rect: DETAIL_FRAME_ACTIVE_RECT,
            active_roles: &["hover", "click", "play"],
        },
        AnchorSpec {
            role: "hide_ui",
            selector: &pack.hide_ui,
            states: &["normal", "hover", "click", "range"],
            discovery_roles: &["normal", "hover", "click", "range"],
            normal_rect: DETAIL_HIDE_NORMAL_RECT,
            active_rect: DETAIL_HIDE_ACTIVE_RECT,
            active_roles: &["hover", "click", "range"],
        },
        AnchorSpec {
            role: "back",
            selector: &pack.back,
            states: &["normal", "off", "on", "hover", "click"],
            discovery_roles: &["off", "on", "normal", "hover", "click"],
            normal_rect: DETAIL_BACK_NORMAL_RECT,
            active_rect: DETAIL_BACK_ACTIVE_RECT,
            active_roles: &["hover", "click"],
        },
    ];
    for spec in specs {
        let mut states = resolve_pack_state_assets(
            game,
            spec.selector,
            spec.states,
            scheme,
            diagnostics,
            &format!("gallery.cg.detail.{}", spec.role),
        );
        let override_used =
            !states.is_empty() && (spec.selector.stem.is_some() || !spec.selector.states.is_empty());
        if spec.states.iter().any(|state| !states.contains_key(*state)) {
            if let Some(family) = detect_anchor_family(
                entries,
                scheme,
                spec.discovery_roles,
                spec.normal_rect,
                spec.active_rect,
                spec.active_roles,
                diagnostics,
                spec.role,
            ) {
                for state in spec.states {
                    if !states.contains_key(*state) {
                        if let Some(entry) = state_entry_for(&family, state) {
                            states.insert((*state).to_string(), entry.asset_ref());
                        }
                    }
                }
            }
        }
        for (state, asset) in states {
            let key = format!("detail.{}.{state}", spec.role);
            out.insert(key.clone(), asset);
            if override_used {
                out.override_roles.push(key);
            } else {
                out.discovered_roles.push(key);
            }
        }
        if !spec
            .states
            .iter()
            .any(|state| out.get(&format!("detail.{}.{state}", spec.role)).is_some())
        {
            out.unresolved_roles.push(format!("detail.{}", spec.role));
            push_diag(
                diagnostics,
                "warning",
                "gallery.detail_asset_unresolved",
                format!(
                    "detail {} control unresolved at anchor; using clean-room fallback",
                    spec.role
                ),
            );
        }
    }

    // Variation value digits.
    let (mut normal_digits, mut off_digits): (
        BTreeMap<u8, GalleryAssetRef>,
        BTreeMap<u8, GalleryAssetRef>,
    ) = (BTreeMap::new(), BTreeMap::new());
    for (digit, selector) in pack.value_digits.iter().enumerate() {
        if let Some(selector) = selector {
            if let Some(asset) = resolve_explicit_selector(
                game,
                selector,
                diagnostics,
                &format!("gallery.cg.detail.value_digits[{digit}]"),
            ) {
                normal_digits.insert(digit as u8, asset);
                out.override_roles.push(format!("detail.value_digit.{digit}"));
            }
        }
    }
    for (digit, selector) in pack.value_digits_off.iter().enumerate() {
        if let Some(selector) = selector {
            if let Some(asset) = resolve_explicit_selector(
                game,
                selector,
                diagnostics,
                &format!("gallery.cg.detail.value_digits_off[{digit}]"),
            ) {
                off_digits.insert(digit as u8, asset);
                out.override_roles
                    .push(format!("detail.value_digit_off.{digit}"));
            }
        }
    }
    if normal_digits.len() < 10 || off_digits.len() < 10 {
        let (discovered_normal, discovered_off) = discover_value_digit_sets(entries, scheme);
        if let Some(set) = discovered_normal {
            for digit in 0..10u8 {
                if !normal_digits.contains_key(&digit) {
                    normal_digits.insert(digit, set[digit as usize].asset_ref());
                    out.discovered_roles
                        .push(format!("detail.value_digit.{digit}"));
                }
            }
        }
        if let Some(set) = discovered_off {
            for digit in 0..10u8 {
                if !off_digits.contains_key(&digit) {
                    off_digits.insert(digit, set[digit as usize].asset_ref());
                    out.discovered_roles
                        .push(format!("detail.value_digit_off.{digit}"));
                }
            }
        }
        if off_digits.is_empty() && !pack.value_digits_off.is_empty() {
            push_diag(
                diagnostics,
                "warning",
                "gallery.detail_value_digits_off_unresolved",
                "detail value_digits_off selectors did not resolve; using normal digits for panel values",
            );
        }
    }
    for (digit, asset) in normal_digits {
        out.insert(format!("detail.value_digit.{digit}"), asset);
    }
    for (digit, asset) in off_digits {
        out.insert(format!("detail.value_digit_off.{digit}"), asset);
    }

    // Value button 97x35 legacy AP (on/target/click in build D).
    let mut value_button = resolve_pack_state_assets(
        game,
        &pack.value_button,
        &["normal", "hover", "click"],
        scheme,
        diagnostics,
        "gallery.cg.detail.value_button",
    );
    if !pack.value_button.states.is_empty() || pack.value_button.stem.is_some() {
        for state in ["normal", "hover", "click"] {
            let key = format!("detail.value_button.{state}");
            if out.get(&key).is_some() && !out.override_roles.contains(&key) {
                out.override_roles.push(key);
            }
        }
    }
    if ["normal", "hover", "click"]
        .iter()
        .any(|state| !value_button.contains_key(*state))
    {
        let families = build_state_families(
            entries,
            scheme,
            &["on", "off", "normal", "hover", "target", "click"],
            |entry| {
                entry.format.starts_with("AP") && entry.width == 97 && entry.height == 35
            },
        );
        if families.len() == 1 {
            let family = &families[0];
            for state in ["normal", "hover", "click"] {
                if !value_button.contains_key(state) {
                    if let Some(entry) = state_entry_for(family, state) {
                        value_button.insert(state.to_string(), entry.asset_ref());
                    }
                }
            }
        } else if families.len() > 1 {
            push_diag(
                diagnostics,
                "warning",
                "gallery.detail_value_button_ambiguous",
                format!(
                    "detail value button 97x35 families ambiguous ({}); using clean-room button",
                    families.len()
                ),
            );
        }
    }
    for (state, asset) in value_button {
        let key = format!("detail.value_button.{state}");
        out.insert(key.clone(), asset);
        if !out.override_roles.contains(&key) {
            out.discovered_roles.push(key);
        }
    }
    populate_detail_rects(out, &pack.layout, entries);
}

fn resolve_thumbnail_and_overlays(
    game: &Game,
    entries: &[IndexedImage],
    data: &GalleryData,
    pack: &GalleryPack,
    diagnostics: &mut Vec<Diagnostic>,
    out: &mut ResolvedGalleryAssets,
) {
    for kind in [GalleryKind::Cg, GalleryKind::Scene] {
        let screen_pack = match kind {
            GalleryKind::Cg => &pack.cg,
            GalleryKind::Scene => &pack.scene,
        };
        for (key, selector) in &screen_pack.thumbnail_selector {
            let asset_key = format!("{}.thumbnail.{key}", kind.as_str());
            if let Some(asset) = resolve_explicit_selector(
                game,
                selector,
                diagnostics,
                &asset_key,
            ) {
                out.insert(asset_key.clone(), asset);
                out.override_roles.push(asset_key);
            }
        }
        for (cell_key, overlay) in &screen_pack.cell_overlays {
            for (state, selector) in [
                ("normal", &overlay.normal),
                ("click", &overlay.click),
                ("focus", &overlay.focus),
            ] {
                if let Some(selector) = selector {
                    let asset_key = format!(
                        "{}.overlay.{cell_key}.{state}",
                        kind.as_str()
                    );
                    if let Some(asset) = resolve_explicit_selector(
                        game,
                        selector,
                        diagnostics,
                        &asset_key,
                    ) {
                        out.insert(asset_key.clone(), asset);
                        out.override_roles.push(asset_key);
                    }
                }
            }
        }
        // Optional per-cell overlay template タイプ<group>_画像<cell>_{...}.
        let entries_by_stem: BTreeMap<&str, &IndexedImage> = entries
            .iter()
            .map(|entry| (entry.stem.as_str(), entry))
            .collect();
        let groups = data.groups(kind);
        for (group_index, group) in groups.iter().enumerate() {
            for (cell_index, cell) in group.cells.iter().enumerate() {
                let base = format!("タイプ{}_画像{}", group_index, cell_index);
                for (state, suffix) in [
                    ("normal", "ノーマル"),
                    ("click", "クリック"),
                    ("focus", "フォーカス"),
                ] {
                    let key = format!(
                        "{}.overlay.{}/{}.{state}",
                        kind.as_str(),
                        group.name,
                        cell.item_name
                    );
                    if out.get(&key).is_some() {
                        continue;
                    }
                    let stem = format!("{base}_{suffix}");
                    if let Some(entry) = entries_by_stem.get(stem.as_str()) {
                        out.insert(key.clone(), entry.asset_ref());
                        out.discovered_roles.push(key);
                    }
                }
            }
        }
    }
}

/// Resolve all gallery assets via pack selectors, deterministic discovery and
/// clean-room fallbacks. Missing/ambiguous roles emit diagnostics and do not
/// abort screen construction.
pub fn resolve_gallery_assets(
    game: &Game,
    data: &GalleryData,
    pack: &GalleryPack,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedGalleryAssets {
    let mut out = ResolvedGalleryAssets::default();
    let entries = index_vrm_images(game, diagnostics);
    let scheme = GalleryTokenScheme::new(
        pack.common.assets.state_position,
        pack.common.assets.state_separator.clone(),
        &pack.common.assets.state_tokens,
        &pack.common.assets.selector_state_tokens,
    );

    // Pre-compute base-family role hints for switch affinity.
    let cg_names: Vec<String> = data.picture_groups.iter().map(|g| g.name.clone()).collect();
    let scene_names: Vec<String> = data.scene_groups.iter().map(|g| g.name.clone()).collect();
    let cg_candidates = discover_complete_group_families(&entries, &cg_names);
    let scene_candidates = discover_complete_group_families(&entries, &scene_names);
    let mut candidate_map: BTreeMap<String, GroupFamilyCandidate> = BTreeMap::new();
    for cand in cg_candidates.iter().chain(scene_candidates.iter()) {
        candidate_map
            .entry(cand.key.clone())
            .or_insert_with(|| cand.clone());
    }
    let base_candidates: Vec<GroupFamilyCandidate> = candidate_map.into_values().collect();
    let mut base_role_hint: BTreeMap<String, GalleryKind> = BTreeMap::new();
    for candidate in &base_candidates {
        let has_cg = ascii_role_token_in(&candidate.stems, "cg");
        let has_scene = ascii_role_token_in(&candidate.stems, "scene");
        if has_cg && !has_scene {
            base_role_hint.insert(candidate.key.clone(), GalleryKind::Cg);
        } else if has_scene && !has_cg {
            base_role_hint.insert(candidate.key.clone(), GalleryKind::Scene);
        } else {
            let in_cg = cg_candidates.iter().any(|c| c.key == candidate.key);
            let in_scene = scene_candidates.iter().any(|c| c.key == candidate.key);
            if in_cg && !in_scene {
                base_role_hint.insert(candidate.key.clone(), GalleryKind::Cg);
            } else if in_scene && !in_cg {
                base_role_hint.insert(candidate.key.clone(), GalleryKind::Scene);
            }
        }
    }
    if base_candidates.len() == 2
        && base_role_hint.len() == 1
        && !data.picture_groups.is_empty()
        && !data.scene_groups.is_empty()
    {
        if base_role_hint.values().next() == Some(&GalleryKind::Cg) {
            if let Some(other) = base_candidates
                .iter()
                .find(|c| !base_role_hint.contains_key(&c.key))
            {
                base_role_hint.insert(other.key.clone(), GalleryKind::Scene);
            }
        }
    }

    let switch_resolution = resolve_switch_roles(
        game,
        &entries,
        &scheme,
        pack,
        &base_candidates,
        &base_role_hint,
        diagnostics,
        &mut out,
    );
    resolve_group_bases(
        game,
        &entries,
        data,
        pack,
        &switch_resolution,
        diagnostics,
        &mut out,
    );
    resolve_common_controls(game, &entries, &scheme, pack, diagnostics, &mut out);
    let mut used_selector_entries: BTreeSet<(usize, usize)> = BTreeSet::new();
    for kind in [GalleryKind::Cg, GalleryKind::Scene] {
        let groups = data.groups(kind);
        let screen_pack = match kind {
            GalleryKind::Cg => &pack.cg,
            GalleryKind::Scene => &pack.scene,
        };
        resolve_group_selector_images(
            game,
            &entries,
            &scheme,
            kind,
            groups,
            screen_pack,
            diagnostics,
            &mut out,
            &mut used_selector_entries,
        );
    }
    // Page buttons are needed only if some gallery has more characters than
    // selector positions.
    let layout = &pack.common.layout;
    let page_size = layout
        .selector_page_size
        .min(layout.selector_positions.len())
        .max(1);
    let paging_needed = [GalleryKind::Cg, GalleryKind::Scene]
        .iter()
        .any(|kind| data.groups(*kind).len() > page_size);
    resolve_selector_page_controls(
        game,
        &entries,
        &scheme,
        pack,
        paging_needed,
        diagnostics,
        &mut out,
        &used_selector_entries,
    );
    resolve_detail_assets(
        game,
        &entries,
        &scheme,
        &pack.cg.detail,
        diagnostics,
        &mut out,
    );
    resolve_thumbnail_and_overlays(game, &entries, data, pack, diagnostics, &mut out);
    out
}

// ---------------------------------------------------------------------------
// View state and screen lifecycle helpers

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GalleryDetailView {
    pub group_index: usize,
    pub cell_index: usize,
    pub variation_index: usize,
    pub variation_page: usize,
    pub frame_overlay: bool,
    pub hide_ui: bool,
    /// How far a picture larger than the screen is scrolled from where it
    /// opens, on the 1280x720 layout.
    pub scroll: (i32, i32),
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GalleryView {
    pub kind: GalleryKind,
    pub selected_group: usize,
    pub selector_page: usize,
    pub cell_page: usize,
    pub hover: Option<i32>,
    pub pressed: Option<i32>,
    pub detail: Option<GalleryDetailView>,
    pub scene_error: Option<String>,
    pub status_message: Option<String>,
}

impl Default for GalleryKind {
    fn default() -> Self {
        Self::Cg
    }
}

impl GalleryView {
    pub fn new(kind: GalleryKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneReplayTarget {
    pub group_name: String,
    pub cell_index: usize,
    pub item_name: String,
    pub label_name: String,
    pub script_index: i32,
    pub byte_offset: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SceneReplayError {
    pub message: String,
    pub label_name: Option<String>,
    pub reason: String,
}

#[derive(Debug, Clone)]
pub struct GalleryScreen {
    pub pack: GalleryPack,
    pub config: GalleryConfigPack,
    pub percentage_rounding: PercentageRoundingPolicy,
    pub data: GalleryData,
    pub assets: ResolvedGalleryAssets,
    pub diagnostics: Vec<Diagnostic>,
    pub warnings: Vec<String>,
    pub stylized: bool,
    failed_images: BTreeSet<String>,
    diagnostics_emitted: bool,
    overlay: Box<ResolvedUiLabelOverlay>,
    cleaned_cache: BTreeMap<String, Rc<Image>>,
    clean_build_count: usize,
    logged_diag_keys: BTreeSet<String>,
}

impl GalleryScreen {
    pub fn build(game: &Game, ui_pack: Option<&UiPack>) -> Self {
        let mut overlay_diagnostics = Vec::new();
        let overlay = match ui_pack {
            Some(pack) => crate::title::resolve_ui_pack_overlay(
                pack,
                &UiLabelRuntimeSources::default(),
                &mut overlay_diagnostics,
            ),
            None => ResolvedUiLabelOverlay::default(),
        };
        Self::build_internal(game, ui_pack, overlay, overlay_diagnostics)
    }

    fn build_internal(
        game: &Game,
        ui_pack: Option<&UiPack>,
        overlay: ResolvedUiLabelOverlay,
        overlay_diagnostics: Vec<Diagnostic>,
    ) -> Self {
        let mut diagnostics = overlay_diagnostics;
        let mut warnings = Vec::new();
        if let Some(pack) = ui_pack {
            warnings.extend(pack.warnings.clone());
            for warning in &pack.warnings {
                diagnostics.push(crate::screen_util::pack_warning_diagnostic(
                    warning,
                    "gallery.pack_warning",
                    "UI pack warning",
                ));
            }
        }
        let pack = ui_pack
            .and_then(|pack| pack.gallery.clone())
            .unwrap_or_default();
        let percentage_rounding = ui_pack
            .map(|pack| pack.save_load_config.percentage_rounding)
            .unwrap_or(PercentageRoundingPolicy::Floor);
        let mut data = GalleryData::from_game(game);
        let data_diagnostics = std::mem::take(&mut data.diagnostics);
        diagnostics.extend(data_diagnostics);
        let assets = resolve_gallery_assets(game, &data, &pack, &mut diagnostics);
        let stylized = !assets.assets.is_empty();
        if !stylized {
            diagnostics.push(Diagnostic::new(
                "info",
                "gallery.cleanroom_fallback",
                "no gallery pack selectors or discoverable vrm.arc gallery assets resolved; using clean-room stylized layout with full interaction/semantics",
                None,
            ));
        }
        let config = pack.config.clone();
        Self {
            pack,
            config,
            percentage_rounding,
            data,
            assets,
            diagnostics,
            warnings,
            stylized,
            failed_images: BTreeSet::new(),
            diagnostics_emitted: false,
            overlay: Box::new(overlay),
            cleaned_cache: BTreeMap::new(),
            clean_build_count: 0,
            logged_diag_keys: BTreeSet::new(),
        }
    }

    pub fn build_with_overlay(
        game: &Game,
        ui_pack: Option<&UiPack>,
        overlay: ResolvedUiLabelOverlay,
    ) -> Self {
        Self::build_internal(game, ui_pack, overlay, Vec::new())
    }

    pub fn set_ui_label_overlay(&mut self, overlay: ResolvedUiLabelOverlay) {
        if *self.overlay != overlay {
            self.overlay = Box::new(overlay);
            self.cleaned_cache.clear();
            self.clean_build_count = 0;
            self.logged_diag_keys.clear();
        }
    }

    pub fn set_overlay(&mut self, overlay: ResolvedUiLabelOverlay) {
        self.set_ui_label_overlay(overlay);
    }

    pub fn ui_label_overlay(&self) -> &ResolvedUiLabelOverlay {
        &self.overlay
    }

    pub fn cleaned_cache_len(&self) -> usize {
        self.cleaned_cache.len()
    }

    pub fn clean_build_count(&self) -> usize {
        self.clean_build_count
    }

    pub fn overlay_clean_builds(&self) -> usize {
        self.clean_build_count
    }

    fn note_overlay_diag_once(&mut self, key: String, code: &str, message: String) {
        if self.logged_diag_keys.insert(key) {
            self.diagnostics
                .push(Diagnostic::new("warning", code, message, None));
        }
    }

    pub fn drain_diagnostics(&mut self) -> Vec<Diagnostic> {
        if self.diagnostics_emitted && self.diagnostics.is_empty() {
            return Vec::new();
        }
        self.diagnostics_emitted = true;
        std::mem::take(&mut self.diagnostics)
    }

    pub fn layout(&self) -> &GalleryLayout {
        &self.pack.common.layout
    }

    pub fn unlocks_key(&self) -> &str {
        &self.config.unlocks_key
    }

    pub fn unlock_update_policy(&self) -> UnlockUpdatePolicy {
        self.config.unlock_update_policy
    }

    pub fn groups(&self, kind: GalleryKind) -> &[GalleryGroupData] {
        self.data.groups(kind)
    }

    pub fn group_count(&self, kind: GalleryKind) -> usize {
        self.groups(kind).len()
    }

    pub fn selector_page_size(&self) -> usize {
        self.layout()
            .selector_page_size
            .min(self.layout().selector_positions.len())
            .max(1)
    }

    pub fn selector_page_count(&self, kind: GalleryKind) -> usize {
        let groups = self.group_count(kind);
        let size = self.selector_page_size();
        ((groups + size - 1) / size).max(1)
    }

    pub fn clamp_view(&self, view: &mut GalleryView) {
        let groups = self.groups(view.kind);
        if groups.is_empty() {
            view.selected_group = 0;
            view.selector_page = 0;
            view.cell_page = 0;
            view.detail = None;
            return;
        }
        view.selected_group = view.selected_group.min(groups.len() - 1);
        let size = self.selector_page_size();
        let selector_pages = self.selector_page_count(view.kind);
        view.selector_page = view.selector_page.min(selector_pages - 1);
        let expected_selector_page = view.selected_group / size;
        if view.selector_page != expected_selector_page {
            view.selector_page = expected_selector_page;
        }
        let page_count = self.cell_page_count_for(&groups[view.selected_group]);
        view.cell_page = view.cell_page.min(page_count - 1);
        if let Some(detail) = view.detail.as_mut() {
            detail.group_index = detail.group_index.min(groups.len() - 1);
            let cell_count = groups[detail.group_index].cells.len();
            if cell_count == 0 {
                view.detail = None;
                return;
            }
            detail.cell_index = detail.cell_index.min(cell_count - 1);
            let count = groups[detail.group_index].cells[detail.cell_index]
                .variation_layer_group_indices
                .len();
            if count == 0 || view.kind != GalleryKind::Cg {
                view.detail = None;
                return;
            }
            let pages = ((count + GALLERY_DETAIL_VARIATIONS_PER_PAGE - 1)
                / GALLERY_DETAIL_VARIATIONS_PER_PAGE)
                .max(1);
            detail.variation_index = detail.variation_index.min(count - 1);
            detail.variation_page = detail
                .variation_index
                .min((pages - 1) * GALLERY_DETAIL_VARIATIONS_PER_PAGE)
                / GALLERY_DETAIL_VARIATIONS_PER_PAGE;
        }
    }

    pub fn select_group(&self, view: &mut GalleryView, group_index: usize) -> bool {
        let groups = self.groups(view.kind);
        if group_index >= groups.len() {
            return false;
        }
        let changed = view.selected_group != group_index;
        view.selected_group = group_index;
        view.selector_page = group_index / self.selector_page_size();
        view.status_message = None;
        view.scene_error = None;
        if changed {
            view.cell_page = 0;
            view.detail = None;
        }
        changed
    }

    pub fn visible_selector_group(&self, view: &GalleryView, selector_slot: usize) -> Option<usize> {
        let groups = self.groups(view.kind);
        let size = self.selector_page_size();
        let page = view.selector_page.min(self.selector_page_count(view.kind).saturating_sub(1));
        let index = page * size + selector_slot;
        (selector_slot < size && index < groups.len()).then_some(index)
    }

    pub fn step_selector_page(&self, view: &mut GalleryView, delta: i32) -> bool {
        let pages = self.selector_page_count(view.kind);
        if pages <= 1 || delta == 0 {
            return false;
        }
        let next = (view.selector_page as i32 + delta.clamp(-1, 1)).clamp(0, pages as i32 - 1) as usize;
        if next == view.selector_page {
            return false;
        }
        view.selector_page = next;
        let first = next * self.selector_page_size();
        let last = (first + self.selector_page_size()).min(self.group_count(view.kind));
        if view.selected_group < first || view.selected_group >= last {
            view.selected_group = first;
            view.cell_page = 0;
            view.detail = None;
        }
        view.status_message = None;
        true
    }

    pub fn cell_page_count_for(&self, group: &GalleryGroupData) -> usize {
        let cells = group.cells.len().min(GALLERY_MAX_CELLS);
        ((cells + GALLERY_CELLS_PER_PAGE - 1) / GALLERY_CELLS_PER_PAGE)
            .clamp(1, GALLERY_MAX_PAGES)
    }

    pub fn cell_page_count(&self, view: &GalleryView) -> usize {
        let groups = self.groups(view.kind);
        groups
            .get(view.selected_group)
            .map(|group| self.cell_page_count_for(group))
            .unwrap_or(1)
    }

    pub fn step_cell_page(&self, view: &mut GalleryView, delta: i32) -> bool {
        let pages = self.cell_page_count(view);
        if pages <= 1 || delta == 0 {
            return false;
        }
        let next = (view.cell_page as i32 + delta.signum()).clamp(0, pages as i32 - 1) as usize;
        if next == view.cell_page {
            return false;
        }
        view.cell_page = next;
        view.detail = None;
        view.status_message = None;
        true
    }

    pub fn visible_cell_index(&self, view: &GalleryView, cell_slot: usize) -> Option<usize> {
        if cell_slot >= GALLERY_CELLS_PER_PAGE {
            return None;
        }
        let groups = self.groups(view.kind);
        let group = groups.get(view.selected_group)?;
        let index = view.cell_page * GALLERY_CELLS_PER_PAGE + cell_slot;
        (index < group.cells.len() && index < GALLERY_MAX_CELLS).then_some(index)
    }

    pub fn visible_cell(&self, view: &GalleryView, cell_slot: usize) -> Option<&GalleryCellData> {
        let groups = self.groups(view.kind);
        let index = self.visible_cell_index(view, cell_slot)?;
        groups.get(view.selected_group)?.cells.get(index)
    }

    pub fn cell_unlocked_count(
        &self,
        kind: GalleryKind,
        group: &GalleryGroupData,
        cell: &GalleryCellData,
        unlocks: &GalleryUnlockState,
    ) -> usize {
        match kind {
            GalleryKind::Cg => cell.variation_unlocked_count(unlocks),
            GalleryKind::Scene => usize::from(
                unlocks
                    .scene
                    .get(&group.name)
                    .is_some_and(|items| items.contains(cell.item_name.as_str())),
            ),
        }
    }

    pub fn cell_total(kind: GalleryKind, cell: &GalleryCellData) -> usize {
        match kind {
            GalleryKind::Cg => cell.variation_total(),
            GalleryKind::Scene => 1,
        }
    }

    pub fn group_unlocked_count(
        &self,
        kind: GalleryKind,
        group: &GalleryGroupData,
        unlocks: &GalleryUnlockState,
    ) -> usize {
        group.unlocked_count(kind, unlocks)
    }

    pub fn percentage(&self, kind: GalleryKind, unlocks: &GalleryUnlockState) -> u32 {
        self.data.percentage(kind, unlocks, self.percentage_rounding)
    }

    pub fn open_detail(
        &self,
        view: &mut GalleryView,
        cell_slot: usize,
        unlocks: &GalleryUnlockState,
    ) -> Option<(usize, usize, usize)> {
        if view.kind != GalleryKind::Cg {
            return None;
        }
        let group_index = view.selected_group;
        let cell_index = self.visible_cell_index(view, cell_slot)?;
        let groups = self.groups(view.kind);
        let group = groups.get(group_index)?;
        let cell = group.cells.get(cell_index)?;
        if !cell.is_cg_cell_unlocked(unlocks) {
            return None;
        }
        let count = cell.variation_total();
        if count == 0 {
            return None;
        }
        let unlocked_first = cell
            .variation_keys
            .iter()
            .position(|key| {
                cell.cg_group_name
                    .as_deref()
                    .and_then(|g| unlocks.cg.get(g))
                    .is_some_and(|items| items.contains(key.as_str()))
            })
            .unwrap_or(0);
        let variation_page = unlocked_first / GALLERY_DETAIL_VARIATIONS_PER_PAGE;
        view.detail = Some(GalleryDetailView {
            group_index,
            cell_index,
            variation_index: unlocked_first,
            variation_page,
            frame_overlay: true,
            hide_ui: false,
            scroll: (0, 0),
        });
        view.scene_error = None;
        Some((group_index, cell_index, unlocked_first))
    }

    pub fn close_detail(&self, view: &mut GalleryView) -> bool {
        view.detail.take().is_some()
    }

    pub fn displayed_variation(&self, view: &GalleryView) -> Option<(usize, usize, usize)> {
        let detail = view.detail.as_ref()?;
        Some((detail.group_index, detail.cell_index, detail.variation_index))
    }

    pub fn detail_variation_page_count(&self, view: &GalleryView) -> usize {
        let Some(detail) = view.detail.as_ref() else {
            return 1;
        };
        let Some(cell) = self
            .data
            .cell_for_group(GalleryKind::Cg, detail.group_index, detail.cell_index)
        else {
            return 1;
        };
        ((cell.variation_total() + GALLERY_DETAIL_VARIATIONS_PER_PAGE - 1)
            / GALLERY_DETAIL_VARIATIONS_PER_PAGE)
            .max(1)
    }

    pub fn detail_step_variation(&self, view: &mut GalleryView, delta: i32) -> Option<usize> {
        let detail = view.detail.as_mut()?;
        let cell = self
            .data
            .cell_for_group(GalleryKind::Cg, detail.group_index, detail.cell_index)?;
        let count = cell.variation_total();
        if count == 0 || delta == 0 {
            return None;
        }
        let next = (detail.variation_index as i32 + delta.signum()).clamp(0, count as i32 - 1) as usize;
        if next != detail.variation_index {
            detail.scroll = (0, 0);
        }
        detail.variation_index = next;
        detail.variation_page = next / GALLERY_DETAIL_VARIATIONS_PER_PAGE;
        Some(next)
    }

    pub fn detail_step_page(&self, view: &mut GalleryView, delta: i32) -> bool {
        let page_count = self.detail_variation_page_count(view);
        if page_count <= 1 || delta == 0 {
            return false;
        }
        let Some(detail) = view.detail.as_mut() else {
            return false;
        };
        let cell = self
            .data
            .cell_for_group(GalleryKind::Cg, detail.group_index, detail.cell_index);
        let Some(cell) = cell else {
            return false;
        };
        let count = cell.variation_total();
        let next_page =
            (detail.variation_page as i32 + delta.signum()).clamp(0, page_count as i32 - 1) as usize;
        if next_page == detail.variation_page {
            return false;
        }
        detail.variation_page = next_page;
        detail.variation_index =
            (next_page * GALLERY_DETAIL_VARIATIONS_PER_PAGE).min(count.saturating_sub(1));
        detail.scroll = (0, 0);
        true
    }

    /// One scroll step of the opened picture, if it is larger than the screen:
    /// up and down when it can scroll vertically, else left and right.
    /// `direction` is -1 towards the top or left and 1 towards the bottom or
    /// right. The picture is its bottom layer. Returns whether it moved.
    pub fn detail_scroll(
        &self,
        game: &Game,
        view: &mut GalleryView,
        unlocks: &GalleryUnlockState,
        direction: i32,
    ) -> bool {
        let Some(detail) = view.detail.as_mut() else {
            return false;
        };
        let Some(cell) =
            self.data
                .cell_for_group(GalleryKind::Cg, detail.group_index, detail.cell_index)
        else {
            return false;
        };
        // A locked variation shows a placeholder, which does not move.
        let unlocked = cell
            .variation_keys
            .get(detail.variation_index)
            .zip(cell.cg_group_name.as_deref())
            .is_some_and(|(key, group)| {
                unlocks.cg.get(group).is_some_and(|items| items.contains(key))
            });
        if !unlocked {
            return false;
        }
        let Some(&map_index) = cell.variation_layer_group_indices.get(detail.variation_index) else {
            return false;
        };
        let Some(picture) = game
            .resolve_layer_group(map_index, None)
            .iter()
            .find_map(|file| game.get_image(file, &mut Vec::new()).ok())
        else {
            return false;
        };
        let (x, y) = if picture.positioned {
            (picture.offset_x, picture.offset_y)
        } else {
            (0, 0)
        };
        // How far the picture reaches past each side of the screen.
        let range = |start: i32, size: usize, screen: i32| {
            let end = start.saturating_add(size as i32);
            (start.min(0), end.saturating_sub(screen).max(0))
        };
        let across = range(x, picture.width, 1280);
        let down = range(y, picture.height, 720);
        let step = direction.signum() * GALLERY_DETAIL_SCROLL_STEP;
        let before = detail.scroll;
        if down.0 < down.1 {
            detail.scroll.1 = (detail.scroll.1 + step).clamp(down.0, down.1);
        } else if across.0 < across.1 {
            detail.scroll.0 = (detail.scroll.0 + step).clamp(across.0, across.1);
        }
        detail.scroll != before
    }

    pub fn detail_toggle_frame(&self, view: &mut GalleryView) -> bool {
        let Some(detail) = view.detail.as_mut() else {
            return false;
        };
        detail.frame_overlay = !detail.frame_overlay;
        detail.frame_overlay
    }

    pub fn detail_toggle_hide_ui(&self, view: &mut GalleryView) -> bool {
        let Some(detail) = view.detail.as_mut() else {
            return false;
        };
        detail.hide_ui = !detail.hide_ui;
        detail.hide_ui
    }

    pub fn detail_cycle_value(&self, view: &mut GalleryView) -> Option<usize> {
        let page_count = self.detail_variation_page_count(view);
        if page_count <= 1 {
            return None;
        }
        let detail = view.detail.as_mut()?;
        let next_page = (detail.variation_page + 1) % page_count;
        let cell = self
            .data
            .cell_for_group(GalleryKind::Cg, detail.group_index, detail.cell_index)?;
        let count = cell.variation_total();
        detail.variation_page = next_page;
        detail.scroll = (0, 0);
        detail.variation_index =
            (next_page * GALLERY_DETAIL_VARIATIONS_PER_PAGE).min(count.saturating_sub(1));
        Some(detail.variation_index)
    }

    pub fn scene_replay_target(
        &self,
        view: &GalleryView,
        cell_slot: usize,
    ) -> std::result::Result<SceneReplayTarget, SceneReplayError> {
        let Some(cell_index) = self.visible_cell_index(view, cell_slot) else {
            return Err(SceneReplayError {
                message: SCENE_REPLAY_INVALID_MESSAGE.into(),
                label_name: None,
                reason: "cell slot has no scene gallery item".into(),
            });
        };
        let Some(group) = self.groups(view.kind).get(view.selected_group) else {
            return Err(SceneReplayError {
                message: SCENE_REPLAY_INVALID_MESSAGE.into(),
                label_name: None,
                reason: "scene gallery group missing".into(),
            });
        };
        let Some(cell) = group.cells.get(cell_index) else {
            return Err(SceneReplayError {
                message: SCENE_REPLAY_INVALID_MESSAGE.into(),
                label_name: None,
                reason: "scene gallery cell missing".into(),
            });
        };
        let label_name = cell.named_position_name.clone();
        match (label_name.as_deref(), cell.scene_script_index, cell.scene_byte_offset, cell.scene_target_valid) {
            (Some(label), Some(script_index), Some(byte_offset), true) => Ok(SceneReplayTarget {
                group_name: group.name.clone(),
                cell_index,
                item_name: cell.item_name.clone(),
                label_name: label.to_string(),
                script_index,
                byte_offset,
            }),
            (label, _, _, _) => Err(SceneReplayError {
                message: SCENE_REPLAY_INVALID_MESSAGE.into(),
                label_name: label.map(str::to_string),
                reason: format!(
                    "scene gallery item {:?} did not resolve to a valid named position/script target",
                    cell.item_name
                ),
            }),
        }
    }
}

// ---------------------------------------------------------------------------
// Rendering and hit regions

fn draw_gallery_label(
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
        let max_chars = (rect.width / 6).max(1) as usize;
        let clipped: String = text.chars().take(max_chars).collect();
        draw_text(
            frame,
            &clipped,
            rect.x + 2,
            rect.y + (rect.height - 7).max(0) / 2,
            color,
            1,
            0,
        );
    }
}

#[derive(Debug, Clone)]
enum GalleryCleanRequest {
    PageUnit,
    PageArrow(String),
    Switch { role: String, state: String },
    DetailBack { state: String },
}

impl GalleryCleanRequest {
    fn component(&self) -> String {
        match self {
            Self::PageUnit => "page_unit".into(),
            Self::PageArrow(role) => format!("page_arrow.{role}"),
            Self::Switch { role, state } => format!("switch.{role}.{state}"),
            Self::DetailBack { state } => format!("detail_back.{state}"),
        }
    }
    fn describe(&self) -> String {
        match self {
            Self::PageUnit => "page_unit".into(),
            Self::PageArrow(role) => format!("page arrow {role}"),
            Self::Switch { role, state } => format!("switch {role}/{state}"),
            Self::DetailBack { state } => format!("detail back {state}"),
        }
    }
    fn style_key(&self, overlay: &ResolvedUiLabelOverlay) -> String {
        match self {
            Self::PageUnit => format!("{:?}", overlay.styles.page_unit),
            Self::PageArrow(_) => format!("{:?}", overlay.styles.page_arrow),
            Self::Switch { .. } => format!("{:?}", overlay.styles.switch_button),
            Self::DetailBack { .. } => format!("{:?}", overlay.styles.detail_back),
        }
    }
    fn box_key(&self, boxes: &UiLabelBoxes) -> String {
        match self {
            Self::PageUnit => format!("{:?}", boxes.gallery_common.get("page_unit")),
            Self::PageArrow(role) => {
                let key = if role == "prev" {
                    "page_prev"
                } else {
                    "page_next"
                };
                format!("{:?}", boxes.gallery_common.get(key))
            }
            Self::Switch { role, .. } => {
                format!("{:?}", boxes.gallery_common.get(&format!("switch_{role}")))
            }
            Self::DetailBack { .. } => format!("{:?}", boxes.gallery_detail.get("back")),
        }
    }
}

#[derive(Debug, Clone, Default)]
struct GalleryAssetDrawOutcome {
    drew: bool,
    raw: Option<Rc<Image>>,
    rect: Option<Rect>,
}

fn draw_gallery_overlay_label(
    frame: &mut FrameBuffer,
    renderer: &mut Option<&mut TextRenderer>,
    text: &str,
    safe: Rect,
    align_x: UiLabelAlignX,
    style: &UiLabelDrawStyle,
    max_width: Option<i32>,
) {
    if text.trim().is_empty() || safe.width <= 0 || safe.height <= 0 {
        return;
    }
    let width = max_width
        .or(style.max_width)
        .unwrap_or(safe.width)
        .max(1)
        .min(safe.width.max(1));
    let spec = UiLabelDrawSpec {
        text,
        safe,
        align_x,
        align_y: UiLabelAlignY::Center,
        font_height: style.font_height,
        min_font_height: style.min_font_height,
        max_width: width,
        fill: style.fill,
        outline: style.outline,
        outline_px: style.outline_px,
    };
    let _ = draw_label(frame, &spec, renderer.as_deref_mut());
}

fn gallery_base_screen_label<'a>(
    overlay: &'a ResolvedUiLabelOverlay,
    kind: GalleryKind,
    role: &str,
) -> Option<&'a str> {
    if !overlay.is_enabled() {
        return None;
    }
    match kind {
        GalleryKind::Cg => overlay.gallery_cg_label(role),
        GalleryKind::Scene => overlay.gallery_scene_caption(role),
    }
}

fn gallery_group_nameplate_label(
    overlay: &ResolvedUiLabelOverlay,
    kind: GalleryKind,
    group: &str,
) -> Option<(String, Option<String>)> {
    if !overlay.is_enabled() {
        return None;
    }
    let resolved = match kind {
        GalleryKind::Cg => overlay.gallery_cg_group_name(group),
        GalleryKind::Scene => overlay.gallery_scene_group_name(group),
    };
    resolved.map(|(name, reading)| {
        (
            name.to_string(),
            reading
                .filter(|text| !text.trim().is_empty())
                .map(str::to_string),
        )
    })
}

impl GalleryScreen {
    fn load_asset_image(&mut self, game: &Game, asset: &GalleryAssetRef) -> Option<Rc<Image>> {
        load_cached_image(&mut self.failed_images, game, asset, "gallery", |exc, _key| {
            push_diag(
                &mut self.diagnostics,
                "warning",
                "gallery.asset_decode_failed",
                format!("could not decode gallery asset {:?}: {exc}", asset.label()),
            );
        })
    }

    fn draw_gallery_base_asset(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        overlay: &ResolvedUiLabelOverlay,
        kind: GalleryKind,
        group_name: &str,
        base_key: &str,
    ) -> (bool, Option<Rc<Image>>) {
        let recovery_label =
            gallery_base_screen_label(overlay, kind, "recovery").map(str::to_string);
        let group_label = gallery_group_nameplate_label(overlay, kind, group_name);
        let recovery_active = recovery_label
            .as_deref()
            .is_some_and(|label| !label.trim().is_empty());
        let group_active = group_label
            .as_ref()
            .is_some_and(|(name, _)| !name.trim().is_empty());
        if !recovery_active && !group_active {
            let drew = self.draw_asset_key(
                game,
                frame,
                base_key,
                Rect::new(0, 0, 1280, 720),
                false,
            );
            let raw = self
                .assets
                .get(base_key)
                .cloned()
                .and_then(|asset| self.load_asset_image(game, &asset));
            return (drew, raw);
        }
        let Some(asset) = self.assets.get(base_key).cloned() else {
            self.note_overlay_diag_once(
                format!("base:{base_key}:missing"),
                "gallery.overlay_missing_art",
                format!(
                    "gallery {} base asset {base_key:?} for group {group_name:?} is missing; drawing resolved labels on the clean-room placeholder",
                    kind.as_str()
                ),
            );
            return (false, None);
        };
        let Some(raw) = self.load_asset_image(game, &asset) else {
            self.note_overlay_diag_once(
                format!("base:{base_key}:decode"),
                "gallery.overlay_missing_art",
                format!(
                    "gallery {} base asset {base_key:?} for group {group_name:?} could not be decoded; drawing resolved labels on the clean-room placeholder",
                    kind.as_str()
                ),
            );
            return (false, None);
        };
        let box_key = format!(
            "{:?}|{:?}|{:?}|{:?}",
            overlay.boxes.gallery_cg.get("recovery"),
            overlay.boxes.gallery_cg.get("group_name"),
            overlay.boxes.gallery_scene.get("recovery"),
            overlay.boxes.gallery_scene.get("group_name")
        );
        let style_key = format!(
            "{:?}|{:?}|{}",
            overlay.styles.recovery,
            overlay.styles.group_name,
            overlay.effective_mode.as_str()
        );
        let cache_key = format!(
            "base:{}:{}:{}:{}:{}:{:?}:{:?}:{}:{}",
            asset.cache_key(),
            kind.as_str(),
            group_name,
            recovery_active,
            group_active,
            recovery_label,
            group_label,
            box_key,
            style_key
        );
        let cleaned = if let Some(cached) = self.cleaned_cache.get(&cache_key) {
            Some(cached.clone())
        } else {
            match clean_gallery_base_bmp_image(
                &raw,
                kind.as_str(),
                recovery_active,
                group_active,
                &overlay.boxes,
            ) {
                Ok(image) => {
                    let image = Rc::new(image);
                    self.clean_build_count += 1;
                    self.cleaned_cache.insert(cache_key, image.clone());
                    Some(image)
                }
                Err(message) => {
                    self.note_overlay_diag_once(
                        format!("base-clean:{}:{group_name}:{message}", kind.as_str()),
                        "gallery.overlay_clean_failed",
                        format!(
                            "could not clean gallery {} base for group {group_name:?}: {message}; drawing resolved labels on the clean-room placeholder",
                            kind.as_str()
                        ),
                    );
                    None
                }
            }
        };
        let Some(cleaned) = cleaned else {
            return (false, Some(raw));
        };
        let target = scaled_rect(Rect::new(0, 0, 1280, 720), frame.width, frame.height);
        if target.width <= 0 || target.height <= 0 {
            return (false, Some(raw));
        }
        frame.draw_image_scaled(&cleaned, target.x, target.y, target.width, target.height);
        (true, Some(raw))
    }

    fn draw_gallery_overlayable_asset(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        overlay: &ResolvedUiLabelOverlay,
        asset_key: &str,
        fallback_rect: Rect,
        use_header_origin: bool,
        request: &GalleryCleanRequest,
        active_label: Option<&str>,
        fixed_rect: Option<Rect>,
    ) -> GalleryAssetDrawOutcome {
        let active = overlay.is_enabled()
            && active_label.is_some_and(|label| !label.trim().is_empty());
        let Some(asset) = self.assets.get(asset_key).cloned() else {
            if active {
                self.note_overlay_diag_once(
                    format!("overlay-asset:{asset_key}:missing"),
                    "gallery.overlay_missing_art",
                    format!(
                        "gallery overlay asset {asset_key:?} for {} is missing; drawing resolved label on the clean-room placeholder",
                        request.describe()
                    ),
                );
            }
            return GalleryAssetDrawOutcome::default();
        };
        let Some(raw) = self.load_asset_image(game, &asset) else {
            if active {
                self.note_overlay_diag_once(
                    format!("overlay-asset:{asset_key}:decode"),
                    "gallery.overlay_missing_art",
                    format!(
                        "gallery overlay asset {asset_key:?} for {} could not be decoded; drawing resolved label on the clean-room placeholder",
                        request.describe()
                    ),
                );
            }
            return GalleryAssetDrawOutcome::default();
        };
        if !active {
            let rect = fixed_rect.unwrap_or_else(|| {
                if use_header_origin && raw.positioned {
                    Rect::new(
                        raw.offset_x,
                        raw.offset_y,
                        raw.width as i32,
                        raw.height as i32,
                    )
                } else {
                    fallback_rect
                }
            });
            let target = scaled_rect(rect, frame.width, frame.height);
            if target.width <= 0 || target.height <= 0 {
                return GalleryAssetDrawOutcome {
                    drew: false,
                    raw: Some(raw),
                    rect: None,
                };
            }
            frame.draw_image_scaled(&raw, target.x, target.y, target.width, target.height);
            return GalleryAssetDrawOutcome {
                drew: true,
                raw: Some(raw),
                rect: Some(rect),
            };
        }
        let label = active_label.unwrap_or("");
        let cache_key = format!(
            "role:{}:{}:{}:{}:{}:{}",
            request.component(),
            asset.cache_key(),
            label,
            request.box_key(&overlay.boxes),
            request.style_key(overlay),
            overlay.effective_mode.as_str()
        );
        let cleaned = if let Some(cached) = self.cleaned_cache.get(&cache_key) {
            Some(cached.clone())
        } else {
            let boxes = &overlay.boxes;
            let result = match request {
                GalleryCleanRequest::PageUnit => clean_gallery_page_unit_image(&raw, boxes),
                GalleryCleanRequest::PageArrow(role) => {
                    clean_gallery_page_arrow_image(&raw, role, boxes)
                }
                GalleryCleanRequest::Switch { role, state } => {
                    clean_gallery_switch_button_image(&raw, role, state, boxes)
                }
                GalleryCleanRequest::DetailBack { state } => {
                    clean_gallery_detail_back_image(&raw, state, boxes)
                }
            };
            match result {
                Ok(image) => {
                    let image = Rc::new(image);
                    self.clean_build_count += 1;
                    self.cleaned_cache.insert(cache_key, image.clone());
                    Some(image)
                }
                Err(message) => {
                    self.note_overlay_diag_once(
                        format!("overlay-clean:{asset_key}:{message}"),
                        "gallery.overlay_clean_failed",
                        format!(
                            "could not clean gallery overlay asset {asset_key:?} ({}): {message}; drawing resolved label on the clean-room placeholder",
                            request.describe()
                        ),
                    );
                    None
                }
            }
        };
        let Some(cleaned) = cleaned else {
            return GalleryAssetDrawOutcome {
                drew: false,
                raw: Some(raw),
                rect: None,
            };
        };
        let rect = fixed_rect.unwrap_or_else(|| {
            if use_header_origin && cleaned.positioned {
                Rect::new(
                    cleaned.offset_x,
                    cleaned.offset_y,
                    cleaned.width as i32,
                    cleaned.height as i32,
                )
            } else {
                fallback_rect
            }
        });
        let target = scaled_rect(rect, frame.width, frame.height);
        if target.width <= 0 || target.height <= 0 {
            return GalleryAssetDrawOutcome {
                drew: false,
                raw: Some(raw),
                rect: None,
            };
        }
        frame.draw_image_scaled(&cleaned, target.x, target.y, target.width, target.height);
        GalleryAssetDrawOutcome {
            drew: true,
            raw: Some(raw),
            rect: Some(rect),
        }
    }

    fn draw_asset_key(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        key: &str,
        fallback_rect: Rect,
        use_header_origin: bool,
    ) -> bool {
        let Some(asset) = self.assets.get(key).cloned() else {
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

    fn detail_rect(&self, key: &str, fallback: Rect) -> Rect {
        self.assets
            .detail_rects
            .get(key)
            .copied()
            .unwrap_or(fallback)
    }

    fn draw_detail_asset(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        key: &str,
        fallback: Rect,
    ) -> bool {
        let rect = self.detail_rect(key, fallback);
        let Some(asset) = self.assets.get(key).cloned() else {
            return false;
        };
        let Some(image) = self.load_asset_image(game, &asset) else {
            return false;
        };
        draw_in_design_rect(frame, &image, rect)
    }

    fn detail_hit_rect(&self, role: &str, preferred: &[&str], fallback: Rect) -> Rect {
        let layout = &self.pack.cg.detail.layout;
        for state in preferred {
            if let Some(rect) = layout.rect_for(role, state) {
                return rect;
            }
        }
        for state in preferred {
            let key = format!("detail.{role}.{state}");
            if self.assets.assets.contains_key(&key) {
                if let Some(rect) = self.assets.detail_rects.get(&key) {
                    return *rect;
                }
            }
        }
        fallback
    }

    fn draw_asset_first(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        keys: &[&str],
        fallback_rect: Rect,
        use_header_origin: bool,
    ) -> bool {
        for key in keys {
            if self.draw_asset_key(game, frame, key, fallback_rect, use_header_origin) {
                return true;
            }
        }
        false
    }

    fn draw_digit_glyph(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        key: &str,
        design_rect: Rect,
        digit: char,
        color: [u8; 4],
        scale: i32,
    ) {
        if self.draw_asset_key(game, frame, key, design_rect, false) {
            return;
        }
        let target = scaled_rect(design_rect, frame.width, frame.height);
        let fs = if frame.height >= 600 { scale.max(2) } else { 1 };
        draw_text(
            frame,
            &digit.to_string(),
            target.x + (target.width - 5 * fs).max(0) / 2,
            target.y + (target.height - 7 * fs).max(0) / 2,
            color,
            fs,
            0,
        );
    }

    fn draw_number_with_digits(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        text: &str,
        anchor_x: i32,
        anchor_y: i32,
        digit_w: i32,
        spacing: i32,
        right_aligned: bool,
        key_prefix: &str,
        color: [u8; 4],
    ) {
        let digits: Vec<char> = text.chars().collect();
        for (index, ch) in digits.iter().enumerate() {
            let x = if right_aligned {
                anchor_x - (digits.len().saturating_sub(1) - index) as i32 * spacing
            } else {
                anchor_x + index as i32 * spacing
            };
            let key = format!("{key_prefix}{ch}");
            let design = Rect::new(x, anchor_y, digit_w, 15);
            self.draw_digit_glyph(game, frame, &key, design, *ch, color, 2);
        }
    }

    pub fn render(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        mut renderer: Option<&mut TextRenderer>,
        view: &GalleryView,
        unlocks: &GalleryUnlockState,
    ) -> Vec<MenuHitRegion> {
        if !self.overlay.is_enabled() {
            self.cleaned_cache.clear();
            self.clean_build_count = 0;
        }
        let mut renderer_ref = renderer.take();
        if let Some(detail) = view.detail.as_ref() {
            self.draw_detail(game, frame, &mut renderer_ref, view, detail, unlocks);
        } else {
            self.draw_grid(game, frame, &mut renderer_ref, view, unlocks);
        }
        self.hit_regions(view, frame.width, frame.height)
    }

    pub fn render_with_overlay(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: Option<&mut TextRenderer>,
        view: &GalleryView,
        unlocks: &GalleryUnlockState,
        overlay: Option<&ResolvedUiLabelOverlay>,
    ) -> Vec<MenuHitRegion> {
        match overlay {
            Some(overlay) => self.set_ui_label_overlay(overlay.clone()),
            None => self.set_ui_label_overlay(ResolvedUiLabelOverlay::default()),
        }
        self.render(game, frame, renderer, view, unlocks)
    }

    pub fn render_with_ui_label_overlay(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: Option<&mut TextRenderer>,
        view: &GalleryView,
        unlocks: &GalleryUnlockState,
        overlay: Option<&ResolvedUiLabelOverlay>,
    ) -> Vec<MenuHitRegion> {
        self.render_with_overlay(game, frame, renderer, view, unlocks, overlay)
    }

    fn draw_grid(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &GalleryView,
        unlocks: &GalleryUnlockState,
    ) {
        let kind = view.kind;
        let groups = self.groups(kind).to_vec();
        let layout = self.layout().clone();
        if groups.is_empty() {
            let tint = match kind {
                GalleryKind::Cg => [184, 96, 132, 230],
                GalleryKind::Scene => [86, 126, 190, 230],
            };
            frame.fill_rect(0, 0, frame.width, frame.height, tint);
            let label = match kind {
                GalleryKind::Cg => "CG Gallery (no groups)",
                GalleryKind::Scene => "Scene Gallery (no groups)",
            };
            draw_gallery_label(
                frame,
                renderer,
                label,
                Rect::new(40, 40, 600, 60),
                [255, 255, 255, 255],
                24,
            );
            return;
        }
        let group_index = view.selected_group.min(groups.len() - 1);
        let group = &groups[group_index];
        let overlay = (*self.overlay).clone();

        // Base BMP or clean-room tinted panel. When a recovery or group-name
        // label is active, clean only those role regions into an immutable
        // cached copy; heading/logo/portrait/art bytes stay untouched.
        let base_key = format!("{}.base.{}", kind.as_str(), group.name);
        let (base_drew, base_raw) =
            self.draw_gallery_base_asset(game, frame, &overlay, kind, &group.name, &base_key);
        if !base_drew {
            let tint = match kind {
                GalleryKind::Cg => [184, 96, 132, 255],
                GalleryKind::Scene => [86, 126, 190, 255],
            };
            frame.fill_rect(0, 0, frame.width, frame.height, tint);
            let header = scaled_rect(Rect::new(0, 0, 1280, 126), frame.width, frame.height);
            frame.fill_rect(header.x, header.y, header.width, header.height, [24, 26, 40, 190]);
            let label = match kind {
                GalleryKind::Cg => "CG Gallery",
                GalleryKind::Scene => "Scene Gallery",
            };
            draw_gallery_label(
                frame,
                renderer,
                label,
                Rect::new(40, 38, 520, 52),
                [255, 248, 252, 255],
                26,
            );
            draw_gallery_label(
                frame,
                renderer,
                &group.name,
                Rect::new(760, 38, 460, 52),
                [255, 248, 252, 255],
                22,
            );
        }

        // 3x3 visible cell grid.
        let cell_page = view
            .cell_page
            .min(self.cell_page_count_for(group).saturating_sub(1));
        for slot in 0..GALLERY_CELLS_PER_PAGE {
            let item_index = cell_page * GALLERY_CELLS_PER_PAGE + slot;
            if item_index >= group.cells.len() || item_index >= GALLERY_MAX_CELLS {
                continue;
            }
            let cell = &group.cells[item_index];
            let origin = layout.cell_origins[slot];
            let cell_rect = Rect::new(
                origin[0],
                origin[1],
                layout.cell_size[0],
                layout.cell_size[1],
            );
            let hit_id = GALLERY_HIT_CELL_BASE + slot as i32;
            let state = if view.pressed == Some(hit_id) {
                "click"
            } else if view.hover == Some(hit_id) {
                "hover"
            } else {
                "normal"
            };
            let unlocked = self.cell_unlocked_count(kind, group, cell, unlocks);
            let total = Self::cell_total(kind, cell);

            // Thumbnail first (when unlocked), then translucent frame over it.
            if unlocked > 0 {
                let inner = Rect::new(
                    cell_rect.x + layout.cell_inner_rect.x,
                    cell_rect.y + layout.cell_inner_rect.y,
                    layout.cell_inner_rect.width,
                    layout.cell_inner_rect.height,
                );
                let mut drew = false;
                if let Some(thumb_key) = cell.thumbnail_key.as_deref().filter(|k| !k.is_empty()) {
                    let selector_key = format!("{}.thumbnail.{thumb_key}", kind.as_str());
                    drew = self.draw_asset_key(game, frame, &selector_key, inner, false);
                }
                if !drew {
                    if let Some(asset) = cell.thumbnail_entry.clone() {
                        if let Some(image) = self.load_asset_image(game, &asset) {
                            let target = scaled_rect(inner, frame.width, frame.height);
                            frame.draw_image_scaled(
                                &image,
                                target.x,
                                target.y,
                                target.width,
                                target.height,
                            );
                            drew = true;
                        }
                    }
                }
                if !drew {
                    let target = scaled_rect(inner, frame.width, frame.height);
                    frame.fill_rect(
                        target.x,
                        target.y,
                        target.width,
                        target.height,
                        [116, 132, 168, 220],
                    );
                    draw_gallery_label(
                        frame,
                        renderer,
                        "Image",
                        inner,
                        [244, 248, 255, 255],
                        16,
                    );
                }
            }
            let frame_keys = [
                format!("common.cell_frame.{state}"),
                "common.cell_frame.normal".to_string(),
            ];
            let frame_refs: Vec<&str> = frame_keys.iter().map(String::as_str).collect();
            if !self.draw_asset_first(game, frame, &frame_refs, cell_rect, false) {
                let target = scaled_rect(cell_rect, frame.width, frame.height);
                let border = match state {
                    "click" => [255, 236, 160, 255],
                    "hover" => [255, 214, 236, 255],
                    _ => [242, 206, 224, 255],
                };
                frame.fill_rect(
                    target.x + 2,
                    target.y + 2,
                    (target.width - 4).max(0),
                    (target.height - 4).max(0),
                    [20, 24, 34, 77],
                );
                frame.draw_rect_outline(target, border, 2.max(target.width / 90));
            }

            // Optional overlay above frame/thumbnail.
            let overlay_key = match state {
                "click" => format!(
                    "{}.overlay.{}/{}.click",
                    kind.as_str(),
                    group.name,
                    cell.item_name
                ),
                "hover" => format!(
                    "{}.overlay.{}/{}.focus",
                    kind.as_str(),
                    group.name,
                    cell.item_name
                ),
                _ => format!(
                    "{}.overlay.{}/{}.normal",
                    kind.as_str(),
                    group.name,
                    cell.item_name
                ),
            };
            let _ = self.draw_asset_key(game, frame, &overlay_key, cell_rect, false);

            // Counter `unlocked / total` at anchors.
            let col = slot % 3;
            let row = slot / 3;
            let y = layout.counter_anchors.rows_y[row];
            let num_anchor = layout.counter_anchors.numerator_x[col];
            let den_anchor = layout.counter_anchors.denominator_x[col];
            let slash_pos = layout
                .counter_anchors
                .slash_xy
                .get(slot)
                .or_else(|| layout.counter_anchors.slash_xy.get(col))
                .copied()
                .unwrap_or([num_anchor + 20, y]);
            let slash_y = if layout.counter_anchors.slash_xy.len() >= 9 {
                slash_pos[1]
            } else {
                y
            };
            let counter_color = [252, 250, 244, 255];
            self.draw_number_with_digits(
                game,
                frame,
                &unlocked.to_string(),
                num_anchor,
                y,
                14,
                17,
                true,
                "common.counter_digit.",
                counter_color,
            );
            if !self.draw_asset_key(
                game,
                frame,
                "common.counter_slash",
                Rect::new(slash_pos[0], slash_y, 14, 15),
                false,
            ) {
                let target = scaled_rect(Rect::new(slash_pos[0], slash_y, 14, 15), frame.width, frame.height);
                draw_text(
                    frame,
                    "/",
                    target.x + 3,
                    target.y + 4,
                    counter_color,
                    if frame.height >= 600 { 2 } else { 1 },
                    0,
                );
            }
            self.draw_number_with_digits(
                game,
                frame,
                &total.to_string(),
                den_anchor,
                y,
                14,
                17,
                false,
                "common.counter_digit.",
                counter_color,
            );
        }

        // Page indicator + prev/next arrows (hidden when at edge).
        let page_count = self.cell_page_count_for(group);
        let indicator_key = format!("common.page_indicator.{}", cell_page + 1);
        let indicator_rect = Rect::new(109, 584, 75, 89);
        let page_unit_label = if overlay.is_enabled() {
            overlay.gallery_common_label("page_unit").map(str::to_string)
        } else {
            None
        };
        let indicator_outcome = self.draw_gallery_overlayable_asset(
            game,
            frame,
            &overlay,
            &indicator_key,
            indicator_rect,
            true,
            &GalleryCleanRequest::PageUnit,
            page_unit_label.as_deref(),
            None,
        );
        if !indicator_outcome.drew {
            let rect = indicator_rect;
            let target = scaled_rect(rect, frame.width, frame.height);
            frame.fill_rect(target.x, target.y, target.width, target.height, [22, 26, 38, 190]);
            frame.draw_rect_outline(target, [244, 240, 250, 255], 1);
            draw_gallery_label(
                frame,
                renderer,
                &format!("{}/{}", cell_page + 1, page_count),
                rect,
                [255, 255, 255, 255],
                20,
            );
        }
        let indicator_origin = indicator_outcome.rect.unwrap_or(indicator_rect);
        let page_unit_raw = indicator_outcome.raw.clone();
        let mut page_arrow_labels: Vec<(String, String, String, Option<Rc<Image>>, Rect)> = Vec::new();
        for (enabled, delta, hit_id, rect, role) in [
            (
                cell_page > 0,
                -1,
                GALLERY_HIT_CELL_PAGE_PREV,
                Rect::new(28, 582, 80, 89),
                "prev",
            ),
            (
                cell_page + 1 < page_count,
                1,
                GALLERY_HIT_CELL_PAGE_NEXT,
                Rect::new(185, 582, 80, 89),
                "next",
            ),
        ] {
            if !enabled {
                continue;
            }
            let state = if view.pressed == Some(hit_id) {
                "click"
            } else if view.hover == Some(hit_id) {
                "hover"
            } else {
                "normal"
            };
            let key = format!("common.page_{role}.{state}");
            let label_key = format!("page_{role}");
            let resolved_label = if overlay.is_enabled() {
                overlay.gallery_common_label(&label_key).map(str::to_string)
            } else {
                None
            };
            let outcome = self.draw_gallery_overlayable_asset(
                game,
                frame,
                &overlay,
                &key,
                rect,
                true,
                &GalleryCleanRequest::PageArrow(role.to_string()),
                resolved_label.as_deref(),
                None,
            );
            if !outcome.drew {
                let target = scaled_rect(rect, frame.width, frame.height);
                frame.fill_rect(target.x, target.y, target.width, target.height, [26, 30, 44, 190]);
                frame.draw_rect_outline(target, [244, 240, 250, 255], 1);
                if resolved_label.is_none() {
                    draw_gallery_label(
                        frame,
                        renderer,
                        if delta < 0 { "<" } else { ">" },
                        rect,
                        [255, 255, 255, 255],
                        24,
                    );
                }
            }
            if let Some(label) = resolved_label {
                page_arrow_labels.push((
                    role.to_string(),
                    state.to_string(),
                    label,
                    outcome.raw,
                    outcome.rect.unwrap_or(rect),
                ));
            }
        }

        // Recovery percentage digits (right-aligned ones/tens/hundreds).
        let percent = self.percentage(kind, unlocks);
        let percent_text = percent.to_string();
        for (index, ch) in percent_text.chars().rev().enumerate() {
            let pos = layout
                .recovery_digit_positions
                .get(index)
                .copied()
                .unwrap_or(layout.recovery_digit_positions[0]);
            let key = format!("common.recovery_digit.{ch}");
            let rect = Rect::new(pos[0], pos[1], 19, 29);
            self.draw_digit_glyph(game, frame, &key, rect, ch, [252, 250, 244, 255], 2);
        }

        // Character/group selector row + selector paging if > page size.
        let selector_size = self.selector_page_size();
        let selector_page = view
            .selector_page
            .min(self.selector_page_count(kind).saturating_sub(1));
        for slot in 0..selector_size.min(layout.selector_positions.len()) {
            let group_idx = selector_page * selector_size + slot;
            let Some(selector_group) = groups.get(group_idx) else {
                continue;
            };
            let pos = layout.selector_positions[slot];
            let rect = Rect::new(pos[0], pos[1], GALLERY_SELECTOR_SIZE[0], GALLERY_SELECTOR_SIZE[1]);
            let hit_id = GALLERY_HIT_SELECTOR_BASE + slot as i32;
            let selected = group_idx == group_index;
            let state = if view.pressed == Some(hit_id) {
                "click"
            } else if view.hover == Some(hit_id) {
                "hover"
            } else if selected {
                "active"
            } else {
                "inactive"
            };
            let key = format!("{}.selector.{}.{state}", kind.as_str(), selector_group.name);
            let fallback_key = format!(
                "{}.selector.{}.{}",
                kind.as_str(),
                selector_group.name,
                if selected { "active" } else { "inactive" }
            );
            if !self.draw_asset_first(
                game,
                frame,
                &[key.as_str(), fallback_key.as_str()],
                rect,
                false,
            ) {
                let target = scaled_rect(rect, frame.width, frame.height);
                let fill = if selected {
                    [246, 176, 214, 245]
                } else if state == "hover" {
                    [176, 182, 204, 220]
                } else {
                    [104, 108, 122, 205]
                };
                frame.fill_rect(target.x, target.y, target.width, target.height, fill);
                frame.draw_rect_outline(
                    target,
                    if selected {
                        [255, 244, 252, 255]
                    } else {
                        [80, 84, 98, 255]
                    },
                    2,
                );
                draw_gallery_label(
                    frame,
                    renderer,
                    &selector_group.name,
                    Rect::new(pos[0] + 4, pos[1] + 28, 82, 34),
                    if selected {
                        [28, 22, 34, 255]
                    } else {
                        [230, 232, 240, 255]
                    },
                    14,
                );
            }
        }
        if self.selector_page_count(kind) > 1 {
            for (enabled, delta, hit_id, rect, role) in [
                (
                    selector_page > 0,
                    -1,
                    GALLERY_HIT_SELECTOR_PAGE_PREV,
                    layout.selector_page_prev_rect,
                    "prev",
                ),
                (
                    selector_page + 1 < self.selector_page_count(kind),
                    1,
                    GALLERY_HIT_SELECTOR_PAGE_NEXT,
                    layout.selector_page_next_rect,
                    "next",
                ),
            ] {
                let state = if view.pressed == Some(hit_id) {
                    "click"
                } else if !enabled {
                    "off"
                } else if view.hover == Some(hit_id) {
                    "hover"
                } else {
                    "normal"
                };
                let key = format!("common.selector_page_{role}.{state}");
                if !self.draw_asset_key(game, frame, &key, rect, false) {
                    let target = scaled_rect(rect, frame.width, frame.height);
                    frame.fill_rect(
                        target.x,
                        target.y,
                        target.width,
                        target.height,
                        if enabled {
                            [36, 42, 60, 220]
                        } else {
                            [60, 62, 70, 140]
                        },
                    );
                    frame.draw_rect_outline(target, [238, 240, 248, 255], 1);
                    draw_gallery_label(
                        frame,
                        renderer,
                        if delta < 0 { "<" } else { ">" },
                        rect,
                        [255, 255, 255, 255],
                        24,
                    );
                }
            }
        }

        // Switch buttons (destination sets depend on screen).
        for (position_index, target) in kind.switch_destinations().iter().enumerate() {
            let pos = layout.switch_positions[position_index];
            let rect = Rect::new(pos[0], pos[1], GALLERY_SWITCH_SIZE[0], GALLERY_SWITCH_SIZE[1]);
            let hit_id = target.hit_id();
            let state = if view.pressed == Some(hit_id) {
                "click"
            } else if view.hover == Some(hit_id) {
                "hover"
            } else {
                "normal"
            };
            let role = target.as_str();
            let key = format!("common.switch.{role}.{state}");
            let label_key = format!("switch_{role}");
            let resolved_label = if overlay.is_enabled() {
                overlay.gallery_common_label(&label_key).map(str::to_string)
            } else {
                None
            };
            let request = GalleryCleanRequest::Switch {
                role: role.to_string(),
                state: state.to_string(),
            };
            let outcome = self.draw_gallery_overlayable_asset(
                game,
                frame,
                &overlay,
                &key,
                rect,
                false,
                &request,
                resolved_label.as_deref(),
                None,
            );
            if !outcome.drew {
                let target_rect = scaled_rect(rect, frame.width, frame.height);
                frame.fill_rect(
                    target_rect.x,
                    target_rect.y,
                    target_rect.width,
                    target_rect.height,
                    match state {
                        "click" => [210, 184, 120, 240],
                        "hover" => [236, 218, 170, 240],
                        _ => [196, 178, 140, 230],
                    },
                );
                frame.draw_rect_outline(target_rect, [62, 50, 38, 255], 1);
                if resolved_label.is_none() {
                    draw_gallery_label(
                        frame,
                        renderer,
                        target.default_label(),
                        rect,
                        [36, 28, 22, 255],
                        16,
                    );
                }
            }
            if let Some(label) = resolved_label
                .as_deref()
                .filter(|text| !text.trim().is_empty())
            {
                let local_safe = gallery_switch_label_safe_box(role, state, &overlay.boxes);
                let safe = Rect::new(
                    rect.x + local_safe.x,
                    rect.y + local_safe.y,
                    local_safe.width,
                    local_safe.height,
                );
                let style = resolve_gallery_switch_label_style(&overlay, role, state);
                draw_gallery_overlay_label(
                    frame,
                    renderer,
                    label,
                    safe,
                    UiLabelAlignX::Right,
                    &style,
                    None,
                );
            }
        }

        // Labels draw on top of cleaned art/controls and never intercept hits.
        if overlay.is_enabled() {
            if let Some(label) = page_unit_label.as_deref() {
                let local = gallery_page_unit_draw_box(&overlay.boxes);
                let safe = Rect::new(
                    indicator_origin.x + local.x,
                    indicator_origin.y + local.y,
                    local.width,
                    local.height,
                );
                let style = resolve_gallery_page_unit_style(&overlay, page_unit_raw.as_deref());
                draw_gallery_overlay_label(
                    frame,
                    renderer,
                    label,
                    safe,
                    UiLabelAlignX::Center,
                    &style,
                    None,
                );
            }
            for (role, state, label, raw, origin) in &page_arrow_labels {
                let Some(local) = gallery_page_arrow_draw_box(role, &overlay.boxes) else {
                    continue;
                };
                let safe = Rect::new(
                    origin.x + local.x,
                    origin.y + local.y,
                    local.width,
                    local.height,
                );
                let style = resolve_gallery_page_arrow_style(&overlay, role, state, raw.as_deref());
                draw_gallery_overlay_label(
                    frame,
                    renderer,
                    label,
                    safe,
                    UiLabelAlignX::Center,
                    &style,
                    None,
                );
            }
            if let Some((name, reading)) =
                gallery_group_nameplate_label(&overlay, kind, &group.name)
            {
                let has_reading = reading
                    .as_deref()
                    .is_some_and(|text| !text.trim().is_empty());
                let (main_style, reading_style) = resolve_gallery_group_name_styles(
                    &overlay,
                    kind.as_str(),
                    base_raw.as_deref(),
                    has_reading,
                );
                let reading_h = reading_style
                    .as_ref()
                    .map(|style| style.font_height)
                    .unwrap_or(17);
                let (main_box, reading_box) = gallery_group_name_draw_boxes(
                    kind.as_str(),
                    has_reading,
                    reading_h,
                    &overlay.boxes,
                );
                if let (Some(text), Some(reading_box)) = (
                    reading
                        .as_deref()
                        .filter(|text| !text.trim().is_empty()),
                    reading_box,
                ) {
                    if let Some(style) = reading_style.as_ref() {
                        draw_gallery_overlay_label(
                            frame,
                            renderer,
                            text,
                            reading_box,
                            UiLabelAlignX::Center,
                            style,
                            None,
                        );
                    }
                }
                if !name.trim().is_empty() {
                    draw_gallery_overlay_label(
                        frame,
                        renderer,
                        &name,
                        main_box,
                        UiLabelAlignX::Center,
                        &main_style,
                        None,
                    );
                }
            }
            if let Some(label) = gallery_base_screen_label(&overlay, kind, "recovery") {
                let safe = gallery_recovery_draw_box(kind.as_str(), &overlay.boxes);
                let style =
                    resolve_gallery_recovery_style(&overlay, kind.as_str(), base_raw.as_deref());
                draw_gallery_overlay_label(
                    frame,
                    renderer,
                    label,
                    safe,
                    UiLabelAlignX::Right,
                    &style,
                    None,
                );
            }
        }

        if let Some(error) = &view.scene_error {
            let rect = Rect::new(240, 250, 800, 84);
            let target = scaled_rect(rect, frame.width, frame.height);
            frame.fill_rect(target.x, target.y, target.width, target.height, [48, 14, 18, 238]);
            frame.draw_rect_outline(target, [252, 210, 210, 255], 2);
            draw_gallery_label(
                frame,
                renderer,
                error,
                rect,
                [255, 238, 238, 255],
                22,
            );
        }
    }

    fn draw_detail(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        renderer: &mut Option<&mut TextRenderer>,
        view: &GalleryView,
        detail: &GalleryDetailView,
        unlocks: &GalleryUnlockState,
    ) {
        let Some(cell) = self
            .data
            .cell_for_group(GalleryKind::Cg, detail.group_index, detail.cell_index)
            .cloned()
        else {
            frame.fill_rect(0, 0, frame.width, frame.height, [10, 12, 18, 255]);
            return;
        };
        let variation_index = detail
            .variation_index
            .min(cell.variation_total().saturating_sub(1));
        let unlocked = cell
            .variation_keys
            .get(variation_index)
            .map(|key| {
                cell.cg_group_name
                    .as_deref()
                    .and_then(|group| unlocks.cg.get(group))
                    .is_some_and(|items| items.contains(key.as_str()))
            })
            .unwrap_or(false);
        frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 255]);
        if !unlocked {
            let rect = Rect::new(320, 280, 640, 140);
            let target = scaled_rect(rect, frame.width, frame.height);
            frame.fill_rect(target.x, target.y, target.width, target.height, [24, 24, 32, 255]);
            frame.draw_rect_outline(target, [180, 184, 196, 255], 2);
            draw_gallery_label(
                frame,
                renderer,
                "Locked variation",
                rect,
                [236, 236, 244, 255],
                24,
            );
        } else {
            self.compose_cg_variation(game, frame, &cell, variation_index, detail.scroll);
        }

        if detail.hide_ui {
            return;
        }
        let panel_rect = self.detail_rect("detail.panel", DETAIL_PANEL_RECT);
        if detail.frame_overlay {
            if !self.draw_detail_asset(game, frame, "detail.panel", panel_rect) {
                let target = scaled_rect(panel_rect, frame.width, frame.height);
                frame.fill_rect(target.x, target.y, target.width, target.height, [16, 20, 28, 210]);
                frame.draw_rect_outline(target, [220, 224, 234, 220], 1);
            }
        } else {
            let target = scaled_rect(panel_rect, frame.width, frame.height);
            frame.draw_rect_outline(target, [120, 124, 136, 160], 1);
        }
        let bar_rect = self.detail_rect("detail.bottom_bar", DETAIL_BOTTOM_BAR_RECT);
        if !self.draw_detail_asset(game, frame, "detail.bottom_bar", bar_rect) {
            let target = scaled_rect(bar_rect, frame.width, frame.height);
            frame.fill_rect(target.x, target.y, target.width, target.height, [16, 20, 28, 210]);
            frame.draw_rect_outline(target, [220, 224, 234, 220], 1);
        }

        // Variation page prev/next.
        let page_count = self.detail_variation_page_count(view);
        for (role, hit_id, rect, delta, enabled) in [
            (
                "page_prev",
                GALLERY_HIT_DETAIL_PAGE_PREV,
                DETAIL_PAGE_PREV_RECT,
                -1,
                detail.variation_page > 0,
            ),
            (
                "page_next",
                GALLERY_HIT_DETAIL_PAGE_NEXT,
                DETAIL_PAGE_NEXT_RECT,
                1,
                detail.variation_page + 1 < page_count,
            ),
        ] {
            let state = if view.pressed == Some(hit_id) {
                "click"
            } else if view.hover == Some(hit_id) {
                "hover"
            } else {
                "normal"
            };
            let key = format!("detail.{role}.{state}");
            let state_rect = self.detail_rect(&key, rect);
            if !self.draw_detail_asset(game, frame, &key, rect) {
                let target = scaled_rect(state_rect, frame.width, frame.height);
                frame.fill_rect(
                    target.x,
                    target.y,
                    target.width,
                    target.height,
                    if enabled { [30, 36, 52, 220] } else { [50, 52, 60, 140] },
                );
                frame.draw_rect_outline(target, [230, 232, 240, 255], 1);
                draw_gallery_label(
                    frame,
                    renderer,
                    if delta < 0 { "<" } else { ">" },
                    state_rect,
                    [255, 255, 255, 255],
                    18,
                );
            }
        }

        // Variation prev/next.
        for (role, hit_id, normal_rect, active_rect, delta) in [
            (
                "diff_prev",
                GALLERY_HIT_DETAIL_DIFF_PREV,
                DETAIL_DIFF_PREV_NORMAL_RECT,
                DETAIL_DIFF_PREV_ACTIVE_RECT,
                -1,
            ),
            (
                "diff_next",
                GALLERY_HIT_DETAIL_DIFF_NEXT,
                DETAIL_DIFF_NEXT_NORMAL_RECT,
                DETAIL_DIFF_NEXT_ACTIVE_RECT,
                1,
            ),
        ] {
            let state = if view.pressed == Some(hit_id) {
                "click"
            } else if view.hover == Some(hit_id) {
                "hover"
            } else {
                "normal"
            };
            let key = format!("detail.{role}.{state}");
            let fallback = if state == "normal" { normal_rect } else { active_rect };
            let state_rect = self.detail_rect(&key, fallback);
            if !self.draw_detail_asset(game, frame, &key, fallback) {
                let target = scaled_rect(state_rect, frame.width, frame.height);
                frame.fill_rect(target.x, target.y, target.width, target.height, [24, 28, 40, 215]);
                frame.draw_rect_outline(target, [230, 232, 240, 255], 1);
                draw_gallery_label(
                    frame,
                    renderer,
                    if delta < 0 { "<" } else { ">" },
                    state_rect,
                    [255, 255, 255, 255],
                    16,
                );
            }
        }

        // Frame/overlay toggle.
        let frame_pressed = view.pressed == Some(GALLERY_HIT_DETAIL_FRAME_TOGGLE);
        let frame_hover = view.hover == Some(GALLERY_HIT_DETAIL_FRAME_TOGGLE);
        let normal_key = "detail.frame_toggle.normal";
        let normal_rect = self.detail_rect(normal_key, DETAIL_FRAME_NORMAL_RECT);
        let play_key = "detail.frame_toggle.play";
        let play_rect = self.detail_rect(play_key, DETAIL_FRAME_ACTIVE_RECT);
        let active_rect = self.detail_rect(
            if frame_pressed {
                "detail.frame_toggle.click"
            } else if frame_hover {
                "detail.frame_toggle.hover"
            } else {
                play_key
            },
            DETAIL_FRAME_ACTIVE_RECT,
        );
        let mut frame_drawn;
        if frame_pressed || frame_hover {
            let state = if frame_pressed { "click" } else { "hover" };
            let key = format!("detail.frame_toggle.{state}");
            let state_fallback = self.detail_rect(
                &key,
                if state == "click" {
                    self.detail_rect(
                        "detail.frame_toggle.click",
                        DETAIL_FRAME_ACTIVE_RECT,
                    )
                } else {
                    DETAIL_FRAME_ACTIVE_RECT
                },
            );
            frame_drawn = self.draw_detail_asset(game, frame, &key, state_fallback);
            if !frame_drawn {
                frame_drawn =
                    self.draw_detail_asset(game, frame, normal_key, DETAIL_FRAME_NORMAL_RECT);
            }
        } else if detail.frame_overlay {
            frame_drawn = self.draw_detail_asset(game, frame, play_key, DETAIL_FRAME_ACTIVE_RECT);
            if !frame_drawn {
                frame_drawn =
                    self.draw_detail_asset(game, frame, normal_key, DETAIL_FRAME_NORMAL_RECT);
            }
        } else {
            frame_drawn = self.draw_detail_asset(game, frame, normal_key, DETAIL_FRAME_NORMAL_RECT);
        }
        if !frame_drawn {
            let placeholder_rect = if frame_pressed || frame_hover {
                active_rect
            } else if detail.frame_overlay {
                play_rect
            } else {
                normal_rect
            };
            let target = scaled_rect(placeholder_rect, frame.width, frame.height);
            frame.fill_rect(
                target.x,
                target.y,
                target.width,
                target.height,
                if detail.frame_overlay {
                    [236, 196, 120, 220]
                } else {
                    [80, 86, 104, 200]
                },
            );
            frame.draw_rect_outline(target, [235, 235, 245, 255], 1);
        }
        draw_gallery_label(
            frame,
            renderer,
            "Frame",
            Rect::new(1042, 690, 90, 20),
            [240, 240, 248, 255],
            12,
        );

        // Hide UI toggle.
        let hide_state = if view.pressed == Some(GALLERY_HIT_DETAIL_HIDE_UI) {
            "click"
        } else if view.hover == Some(GALLERY_HIT_DETAIL_HIDE_UI) {
            "hover"
        } else {
            "normal"
        };
        let hide_key = format!("detail.hide_ui.{hide_state}");
        let hide_rect = if hide_state == "normal" {
            DETAIL_HIDE_NORMAL_RECT
        } else {
            DETAIL_HIDE_ACTIVE_RECT
        };
        let hide_state_rect = self.detail_rect(&hide_key, hide_rect);
        if !self.draw_detail_asset(game, frame, &hide_key, hide_rect) {
            let target = scaled_rect(hide_state_rect, frame.width, frame.height);
            frame.fill_rect(target.x, target.y, target.width, target.height, [60, 66, 86, 210]);
            frame.draw_rect_outline(target, [235, 235, 245, 255], 1);
        }

        // Back button.
        let back_state = if view.pressed == Some(GALLERY_HIT_DETAIL_BACK) {
            "click"
        } else if view.hover == Some(GALLERY_HIT_DETAIL_BACK) {
            "hover"
        } else {
            "normal"
        };
        let back_rect = if back_state == "normal" {
            DETAIL_BACK_NORMAL_RECT
        } else {
            DETAIL_BACK_ACTIVE_RECT
        };
        let back_keys = [
            format!("detail.back.{back_state}"),
            "detail.back.off".to_string(),
            "detail.back.on".to_string(),
            "detail.back.normal".to_string(),
        ];
        let overlay = (*self.overlay).clone();
        let back_label = if overlay.is_enabled() {
            overlay.gallery_detail_label("back").map(str::to_string)
        } else {
            None
        };
        let mut back_drew = false;
        let mut back_raw: Option<Rc<Image>> = None;
        let mut back_origin = self.detail_rect(&back_keys[0], back_rect);
        let mut back_style_state = back_state.to_string();
        if back_label.is_some() {
            for key in &back_keys {
                let state_suffix = key
                    .strip_prefix("detail.back.")
                    .unwrap_or(back_state)
                    .to_string();
                let key_fallback = if state_suffix == "hover" || state_suffix == "click" {
                    DETAIL_BACK_ACTIVE_RECT
                } else {
                    DETAIL_BACK_NORMAL_RECT
                };
                let back_key_rect = self.detail_rect(key, key_fallback);
                let request = GalleryCleanRequest::DetailBack {
                    state: state_suffix.clone(),
                };
                let outcome = self.draw_gallery_overlayable_asset(
                    game,
                    frame,
                    &overlay,
                    key,
                    back_key_rect,
                    true,
                    &request,
                    back_label.as_deref(),
                    Some(back_key_rect),
                );
                if outcome.raw.is_some() {
                    back_raw = outcome.raw;
                    back_origin = outcome.rect.unwrap_or(back_key_rect);
                    back_style_state = state_suffix;
                }
                if outcome.drew {
                    back_drew = true;
                    break;
                }
            }
        } else {
            for key in &back_keys {
                let state_suffix = key.strip_prefix("detail.back.").unwrap_or(back_state);
                let key_fallback = if state_suffix == "hover" || state_suffix == "click" {
                    DETAIL_BACK_ACTIVE_RECT
                } else {
                    DETAIL_BACK_NORMAL_RECT
                };
                let key_rect = self.detail_rect(key, key_fallback);
                if self.draw_detail_asset(game, frame, key, key_rect) {
                    back_origin = key_rect;
                    back_drew = true;
                    break;
                }
            }
        }
        if !back_drew {
            let placeholder_rect = self.detail_rect(&back_keys[0], back_rect);
            let target = scaled_rect(placeholder_rect, frame.width, frame.height);
            frame.fill_rect(target.x, target.y, target.width, target.height, [72, 48, 56, 220]);
            frame.draw_rect_outline(target, [248, 216, 224, 255], 1);
            if back_label.is_none() {
                draw_gallery_label(
                    frame,
                    renderer,
                    "Back",
                    placeholder_rect,
                    [255, 244, 248, 255],
                    18,
                );
            }
        }
        if let Some(label) = back_label
            .as_deref()
            .filter(|text| !text.trim().is_empty())
        {
            let local = gallery_detail_back_draw_box(&back_style_state, &overlay.boxes);
            let safe = Rect::new(
                back_origin.x + local.x,
                back_origin.y + local.y,
                local.width,
                local.height,
            );
            let style = resolve_gallery_detail_back_style(
                &overlay,
                &back_style_state,
                back_raw.as_deref(),
            );
            draw_gallery_overlay_label(
                frame,
                renderer,
                label,
                safe,
                UiLabelAlignX::Center,
                &style,
                None,
            );
        }

        // Variation value button + digits (part of the frame-overlay panel).
        if detail.frame_overlay {
            let value_state = if view.pressed == Some(GALLERY_HIT_DETAIL_VALUE_BUTTON) {
                "click"
            } else if view.hover == Some(GALLERY_HIT_DETAIL_VALUE_BUTTON) {
                "hover"
            } else {
                "normal"
            };
            let value_key = format!("detail.value_button.{value_state}");
            let value_rect = self.detail_rect(&value_key, DETAIL_VALUE_BUTTON_RECT);
            if !self.draw_detail_asset(game, frame, &value_key, DETAIL_VALUE_BUTTON_RECT) {
                let target = scaled_rect(value_rect, frame.width, frame.height);
                frame.fill_rect(target.x, target.y, target.width, target.height, [40, 46, 64, 220]);
                frame.draw_rect_outline(target, [222, 226, 238, 255], 1);
            }
            let digit_layout = self.pack.cg.detail.layout.clone();
            let value_text = (variation_index + 1).to_string();
            for (index, ch) in value_text.chars().rev().enumerate() {
                let key = format!("detail.value_digit.{ch}");
                let slot = Rect::new(
                    digit_layout.value_digit_rect.x
                        - index as i32 * digit_layout.value_digit_pitch,
                    digit_layout.value_digit_rect.y,
                    digit_layout.value_digit_rect.width,
                    digit_layout.value_digit_rect.height,
                );
                let asset = self.assets.get(&key).cloned();
                let image = asset
                    .as_ref()
                    .and_then(|asset| self.load_asset_image(game, asset));
                if let Some(image) = image {
                    let width = image.width as i32;
                    let height = image.height as i32;
                    let rect = Rect::new(
                        slot.x + slot.width - width,
                        slot.y + (slot.height - height).div_euclid(2),
                        width,
                        height,
                    );
                    draw_in_design_rect(frame, &image, rect);
                } else {
                    let target = scaled_rect(slot, frame.width, frame.height);
                    let color = [250, 250, 252, 255];
                    let scale = if frame.height >= 600 { 2 } else { 1 };
                    let text_w = 5 * scale;
                    let text_h = 7 * scale;
                    draw_text(
                        frame,
                        &ch.to_string(),
                        target.x + (target.width - text_w).max(0) / 2,
                        target.y + (target.height - text_h).max(0) / 2,
                        color,
                        scale,
                        0,
                    );
                }
            }
            draw_gallery_label(
                frame,
                renderer,
                &format!(
                    "Var {}/{}  Page {}/{}",
                    variation_index + 1,
                    cell.variation_total().max(1),
                    detail.variation_page + 1,
                    page_count
                ),
                Rect::new(1024, 240, 210, 60),
                [238, 240, 248, 255],
                15,
            );
        }
    }

    pub fn compose_cg_variation(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        cell: &GalleryCellData,
        variation_index: usize,
        scroll: (i32, i32),
    ) {
        let Some(&map_index) = cell.variation_layer_group_indices.get(variation_index) else {
            self.diagnostics.push(Diagnostic::new(
                "warning",
                "gallery.cg_layer_decode_failed",
                format!("CG item {:?} has no variation {variation_index}", cell.item_name),
                None,
            ));
            return;
        };
        let mut map_diags = Vec::new();
        let resolved = game.resolve_layer_group(map_index, Some(&mut map_diags));
        self.diagnostics.extend(map_diags);
        for resolved_file in resolved {
            let mut local = Vec::new();
            match game.get_image(&resolved_file, &mut local) {
                Ok(image) => {
                    self.diagnostics.extend(local);
                    let (dx, dy) = if image.positioned {
                        (image.offset_x, image.offset_y)
                    } else {
                        (0, 0)
                    };
                    let rect = Rect::new(
                        dx - scroll.0,
                        dy - scroll.1,
                        image.width as i32,
                        image.height as i32,
                    );
                    let target = scaled_rect(rect, frame.width, frame.height);
                    if target.width > 0 && target.height > 0 {
                        frame.draw_image_scaled(
                            &image,
                            target.x,
                            target.y,
                            target.width,
                            target.height,
                        );
                    }
                }
                Err(exc) => {
                    self.diagnostics.push(Diagnostic::new(
                        "warning",
                        "gallery.cg_layer_decode_failed",
                        format!(
                            "could not decode CG variation layer group[{map_index}] entry {:?}: {exc}",
                            resolved_file.name
                        ),
                        None,
                    ));
                }
            }
        }
    }

    pub fn hit_regions(
        &self,
        view: &GalleryView,
        frame_width: i32,
        frame_height: i32,
    ) -> Vec<MenuHitRegion> {
        let mut hits = Vec::new();
        if let Some(detail) = view.detail.as_ref() {
            if detail.hide_ui {
                hits.push(MenuHitRegion {
                    index: GALLERY_HIT_DETAIL_HIDE_UI,
                    label: "Show controls".into(),
                    rect: scaled_rect(Rect::new(0, 0, 1280, 720), frame_width, frame_height),
                });
                return hits;
            }
            let page_count = self.detail_variation_page_count(view);
            let back_hit = self.detail_hit_rect(
                "back",
                &["hover", "click"],
                DETAIL_BACK_ACTIVE_RECT,
            );
            hits.push(MenuHitRegion {
                index: GALLERY_HIT_DETAIL_BACK,
                label: "Back to gallery".into(),
                rect: scaled_rect(back_hit, frame_width, frame_height),
            });
            let frame_hit = self.detail_hit_rect(
                "frame_toggle",
                &["hover", "click", "play"],
                DETAIL_FRAME_ACTIVE_RECT,
            );
            hits.push(MenuHitRegion {
                index: GALLERY_HIT_DETAIL_FRAME_TOGGLE,
                label: "Toggle frame overlay".into(),
                rect: scaled_rect(frame_hit, frame_width, frame_height),
            });
            let hide_hit = self.detail_hit_rect(
                "hide_ui",
                &["hover", "click", "range"],
                DETAIL_HIDE_ACTIVE_RECT,
            );
            hits.push(MenuHitRegion {
                index: GALLERY_HIT_DETAIL_HIDE_UI,
                label: "Hide UI".into(),
                rect: scaled_rect(hide_hit, frame_width, frame_height),
            });
            if detail.frame_overlay {
                let value_hit = self.detail_hit_rect(
                    "value_button",
                    &["hover", "click"],
                    DETAIL_VALUE_BUTTON_RECT,
                );
                hits.push(MenuHitRegion {
                    index: GALLERY_HIT_DETAIL_VALUE_BUTTON,
                    label: "Variation value".into(),
                    rect: scaled_rect(value_hit, frame_width, frame_height),
                });
            }
            let diff_prev_hit = self.detail_hit_rect(
                "diff_prev",
                &["hover", "click", "range"],
                DETAIL_DIFF_PREV_ACTIVE_RECT,
            );
            hits.push(MenuHitRegion {
                index: GALLERY_HIT_DETAIL_DIFF_PREV,
                label: "Previous variation".into(),
                rect: scaled_rect(diff_prev_hit, frame_width, frame_height),
            });
            let diff_next_hit = self.detail_hit_rect(
                "diff_next",
                &["hover", "click", "range"],
                DETAIL_DIFF_NEXT_ACTIVE_RECT,
            );
            hits.push(MenuHitRegion {
                index: GALLERY_HIT_DETAIL_DIFF_NEXT,
                label: "Next variation".into(),
                rect: scaled_rect(diff_next_hit, frame_width, frame_height),
            });
            if detail.variation_page > 0 {
                let page_prev_hit = self.detail_hit_rect(
                    "page_prev",
                    &["hover", "click"],
                    DETAIL_PAGE_PREV_RECT,
                );
                hits.push(MenuHitRegion {
                    index: GALLERY_HIT_DETAIL_PAGE_PREV,
                    label: "Previous variation page".into(),
                    rect: scaled_rect(page_prev_hit, frame_width, frame_height),
                });
            }
            if detail.variation_page + 1 < page_count {
                let page_next_hit = self.detail_hit_rect(
                    "page_next",
                    &["hover", "click"],
                    DETAIL_PAGE_NEXT_RECT,
                );
                hits.push(MenuHitRegion {
                    index: GALLERY_HIT_DETAIL_PAGE_NEXT,
                    label: "Next variation page".into(),
                    rect: scaled_rect(page_next_hit, frame_width, frame_height),
                });
            }
            return hits;
        }

        let layout = self.layout();
        let kind = view.kind;
        let groups = self.groups(kind);
        if groups.is_empty() {
            return hits;
        }
        let group_index = view.selected_group.min(groups.len() - 1);
        let group = &groups[group_index];
        // Switch buttons.
        for (pos_index, target) in kind.switch_destinations().iter().enumerate() {
            let pos = layout.switch_positions[pos_index];
            hits.push(MenuHitRegion {
                index: target.hit_id(),
                label: format!("Switch to {}", target.default_label()),
                rect: scaled_rect(
                    Rect::new(pos[0], pos[1], GALLERY_SWITCH_SIZE[0], GALLERY_SWITCH_SIZE[1]),
                    frame_width,
                    frame_height,
                ),
            });
        }
        // Selector buttons + selector paging.
        let selector_size = self.selector_page_size();
        let selector_page = view
            .selector_page
            .min(self.selector_page_count(kind).saturating_sub(1));
        for slot in 0..selector_size.min(layout.selector_positions.len()) {
            let group_idx = selector_page * selector_size + slot;
            let Some(selector_group) = groups.get(group_idx) else {
                continue;
            };
            let pos = layout.selector_positions[slot];
            hits.push(MenuHitRegion {
                index: GALLERY_HIT_SELECTOR_BASE + slot as i32,
                label: format!("Gallery group {}", selector_group.name),
                rect: scaled_rect(
                    Rect::new(pos[0], pos[1], GALLERY_SELECTOR_SIZE[0], GALLERY_SELECTOR_SIZE[1]),
                    frame_width,
                    frame_height,
                ),
            });
        }
        if self.selector_page_count(kind) > 1 {
            if selector_page > 0 {
                hits.push(MenuHitRegion {
                    index: GALLERY_HIT_SELECTOR_PAGE_PREV,
                    label: "Previous selector page".into(),
                    rect: scaled_rect(layout.selector_page_prev_rect, frame_width, frame_height),
                });
            }
            if selector_page + 1 < self.selector_page_count(kind) {
                hits.push(MenuHitRegion {
                    index: GALLERY_HIT_SELECTOR_PAGE_NEXT,
                    label: "Next selector page".into(),
                    rect: scaled_rect(layout.selector_page_next_rect, frame_width, frame_height),
                });
            }
        }
        // Page arrows.
        let cell_page = view.cell_page.min(self.cell_page_count_for(group).saturating_sub(1));
        let page_count = self.cell_page_count_for(group);
        if cell_page > 0 {
            hits.push(MenuHitRegion {
                index: GALLERY_HIT_CELL_PAGE_PREV,
                label: "Previous cell page".into(),
                rect: scaled_rect(Rect::new(28, 582, 80, 89), frame_width, frame_height),
            });
        }
        if cell_page + 1 < page_count {
            hits.push(MenuHitRegion {
                index: GALLERY_HIT_CELL_PAGE_NEXT,
                label: "Next cell page".into(),
                rect: scaled_rect(Rect::new(185, 582, 80, 89), frame_width, frame_height),
            });
        }
        // Visible cells (locked cells included so app can emit no-op events).
        for slot in 0..GALLERY_CELLS_PER_PAGE {
            let item_index = cell_page * GALLERY_CELLS_PER_PAGE + slot;
            if item_index >= group.cells.len() || item_index >= GALLERY_MAX_CELLS {
                continue;
            }
            let cell = &group.cells[item_index];
            let origin = layout.cell_origins[slot];
            hits.push(MenuHitRegion {
                index: GALLERY_HIT_CELL_BASE + slot as i32,
                label: format!("Gallery cell {}", cell.item_name),
                rect: scaled_rect(
                    Rect::new(origin[0], origin[1], layout.cell_size[0], layout.cell_size[1]),
                    frame_width,
                    frame_height,
                ),
            });
        }
        hits
    }

    pub fn hit_at(
        &self,
        view: &GalleryView,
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
}
