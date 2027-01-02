//! Generic UI title-pack loader (`schema_version: 1`).
//!
//! The UI pack is the shared v5.8 title-pack contract used by the stylized
//! save/load, gallery and music screens. This module owns top-level schema
//! validation, warning collection and the save/load section; later gallery and
//! music workers can parse the preserved `gallery`/`music` values without
//! conflicting with this parser. Unknown keys warn and are ignored, and
//! malformed geometry fields are rejected independently with
//! defaults instead of aborting the whole pack.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::screen_util::{as_object, opt_string, warn_unknown_keys};
use crate::ui::Rect;
use crate::ui_labels::{parse_ui_label_overlay, UiLabelOverlayPackSpec};

pub const UI_PACK_SCHEMA_VERSION: u64 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AssetSelector {
    pub stem: Option<String>,
    pub states: BTreeMap<String, String>,
}

impl Default for AssetSelector {
    fn default() -> Self {
        Self {
            stem: None,
            states: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadBases {
    pub save: Option<String>,
    pub load_normal: Option<String>,
    pub load_quick: Option<String>,
    pub load_auto: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadDimLayer {
    pub primary: Option<String>,
    pub fallback: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadTabs {
    pub normal: AssetSelector,
    pub quick: AssetSelector,
    pub auto: AssetSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadPageAssets {
    pub prev: AssetSelector,
    pub next: AssetSelector,
    pub display_button: AssetSelector,
    pub popup_bar: Option<String>,
    pub popup_button: AssetSelector,
    pub popup_digits: BTreeMap<String, BTreeMap<String, String>>,
    pub popup_up: AssetSelector,
    pub popup_down: AssetSelector,
    pub popup_new: Option<String>,
    /// Saved-page marks of the newer page list, keyed `normal` / `current`.
    pub popup_saved_mark: BTreeMap<String, String>,
    pub slide: AssetSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadVariantStrings {
    pub save: Option<String>,
    pub load: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadVariantSelectors {
    pub save: AssetSelector,
    pub load: AssetSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadVariantDigits {
    pub save: Vec<Option<String>>,
    pub load: Vec<Option<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadCardAssets {
    pub save: AssetSelector,
    pub load: AssetSelector,
    pub nodata: SaveLoadVariantStrings,
    pub blank_thumbnail: SaveLoadVariantStrings,
    pub new_badge: SaveLoadVariantStrings,
    pub slot_digits: SaveLoadVariantDigits,
    pub timestamp_digits: SaveLoadVariantDigits,
    pub colon: SaveLoadVariantStrings,
    pub slash: SaveLoadVariantStrings,
    pub delete_x: SaveLoadVariantSelectors,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadSwitchButtons {
    pub to_save: AssetSelector,
    pub to_load: AssetSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadConfirmAssets {
    pub frames: SaveLoadConfirmFrames,
    pub buttons: BTreeMap<String, AssetSelector>,
    pub page_digits: Vec<Option<String>>,
    pub file_index_digits: SaveLoadVariantDigits,
    pub file_page_digits: SaveLoadVariantDigits,
    pub file_date_digits: SaveLoadVariantDigits,
    pub file_time_digits: SaveLoadVariantDigits,
    pub slash: SaveLoadVariantStrings,
    pub colon: SaveLoadVariantStrings,
    pub quick_badge: Option<String>,
    pub auto_badge: Option<String>,
    pub message_strips: BTreeMap<String, Option<String>>,
    pub delete_prompts: BTreeMap<String, Option<String>>,
    pub small_frame: Option<String>,
    pub large_frame: Option<String>,
    pub yes: AssetSelector,
    pub no: AssetSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadConfirmFrames {
    pub save: Option<String>,
    pub overwrite: Option<String>,
    pub load: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLoadPackAssets {
    pub load_variant_prefix: PrefixOverride,
    pub state_position: StatePosition,
    pub state_separator: String,
    pub state_tokens: BTreeMap<String, String>,
    pub bases: SaveLoadBases,
    pub dim_layer: SaveLoadDimLayer,
    pub tabs: SaveLoadTabs,
    pub page: SaveLoadPageAssets,
    pub card: SaveLoadCardAssets,
    pub switch_buttons: SaveLoadSwitchButtons,
    pub title_button: SaveLoadVariantSelectors,
    pub cancel_button: SaveLoadVariantSelectors,
    pub bulk_delete_button: SaveLoadVariantSelectors,
    pub confirm: SaveLoadConfirmAssets,
}

impl Default for SaveLoadPackAssets {
    fn default() -> Self {
        Self {
            load_variant_prefix: PrefixOverride::Discover,
            state_position: StatePosition::Suffix,
            state_separator: String::new(),
            state_tokens: BTreeMap::new(),
            bases: SaveLoadBases::default(),
            dim_layer: SaveLoadDimLayer::default(),
            tabs: SaveLoadTabs::default(),
            page: SaveLoadPageAssets::default(),
            card: SaveLoadCardAssets::default(),
            switch_buttons: SaveLoadSwitchButtons::default(),
            title_button: SaveLoadVariantSelectors::default(),
            cancel_button: SaveLoadVariantSelectors::default(),
            bulk_delete_button: SaveLoadVariantSelectors::default(),
            confirm: SaveLoadConfirmAssets::default(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatePosition {
    #[default]
    Suffix,
    Prefix,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrefixOverride {
    /// Absent: discover a consistent twin prefix from archive geometry.
    Discover,
    /// Explicit empty string: disable load-twin synthesis.
    Disabled,
    /// Explicit title-pack prefix override.
    Explicit(String),
}

impl Default for PrefixOverride {
    fn default() -> Self {
        Self::Discover
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLoadLayout {
    pub page_count: usize,
    pub rows: usize,
    pub columns: usize,
    pub quick_auto_slots: usize,
    pub card_origins: [[i32; 2]; 8],
    pub page_digit_positions: [[i32; 2]; 6],
    pub card_size: [i32; 2],
    pub thumbnail_rect: Rect,
    pub timestamp_positions: [[i32; 2]; 13],
}

impl Default for SaveLoadLayout {
    fn default() -> Self {
        Self {
            page_count: 50,
            rows: 2,
            columns: 4,
            quick_auto_slots: 8,
            card_origins: [
                [159, 215],
                [430, 215],
                [701, 215],
                [972, 215],
                [159, 418],
                [430, 418],
                [701, 418],
                [972, 418],
            ],
            // Stored right-to-left (ones, tens, hundreds).
            page_digit_positions: [
                [604, 132],
                [582, 132],
                [560, 132],
                [710, 132],
                [688, 132],
                [666, 132],
            ],
            card_size: [259, 194],
            thumbnail_rect: Rect::new(10, 5, 236, 133),
            timestamp_positions: [
                [52, 166],
                [64, 166],
                [80, 166],
                [94, 166],
                [106, 166],
                [122, 166],
                [136, 166],
                [148, 166],
                [177, 166],
                [189, 166],
                [202, 168],
                [209, 166],
                [221, 166],
            ],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLoadDisplayLabels {
    pub save: String,
    pub load: String,
    pub normal: String,
    pub quick: String,
    pub auto: String,
    pub confirm: String,
    pub cancel: String,
    pub delete: String,
    pub yes: String,
    pub no: String,
    pub error: String,
    pub page: String,
    /// Keys explicitly present in the pack's `save_load.display_labels`
    /// object (including empty strings), used for the save/load overlay's
    /// legacy fallback source without treating built-in defaults as overrides.
    pub explicit: BTreeMap<String, String>,
}

impl Default for SaveLoadDisplayLabels {
    fn default() -> Self {
        Self {
            save: "Save".into(),
            load: "Load".into(),
            normal: "Normal Save".into(),
            quick: "Quick Save".into(),
            auto: "Auto Save".into(),
            confirm: "Confirm".into(),
            cancel: "Cancel".into(),
            delete: "Delete".into(),
            yes: "Yes".into(),
            no: "No".into(),
            error: "Error".into(),
            page: "Page".into(),
            explicit: BTreeMap::new(),
        }
    }
}

impl SaveLoadDisplayLabels {
    pub fn get(&self, key: &str) -> &str {
        match key {
            "save" => &self.save,
            "load" => &self.load,
            "normal" => &self.normal,
            "quick" => &self.quick,
            "auto" => &self.auto,
            "confirm" => &self.confirm,
            "cancel" => &self.cancel,
            "delete" => &self.delete,
            "yes" => &self.yes,
            "no" => &self.no,
            "error" => &self.error,
            "page" => &self.page,
            _ => "",
        }
    }
}

/// Which engine generation's save/load screen a pack section describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveLoadGeneration {
    /// v5.7: 6 cards per page, dynamic page tabs.
    Older,
    /// v5.8: 8 cards per page, 50 fixed pages.
    Newer,
}

impl SaveLoadGeneration {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Older => "v5.7",
            Self::Newer => "v5.8",
        }
    }
}

/// Geometry of the v5.7 6-card screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLoadOlderLayout {
    /// Highest page number the add button and the page chooser offer.
    pub max_page: usize,
    pub rows: usize,
    pub columns: usize,
    pub card_origins: [[i32; 2]; 6],
    pub card_size: [i32; 2],
    pub thumbnail_rect: Rect,
    /// Ten date glyphs, then five time glyphs.
    pub timestamp_positions: [[i32; 2]; 15],
    pub slot_digit_rect: Rect,
    pub delete_x_rect: Rect,
    pub page_tab_positions: [[i32; 2]; 3],
    pub page_tab_delete_positions: [[i32; 2]; 3],
    /// Relative to the tab.
    pub page_tab_digit_positions: [[i32; 2]; 4],
    pub page_tab_size: [i32; 2],
}

impl Default for SaveLoadOlderLayout {
    fn default() -> Self {
        Self {
            max_page: 1000,
            rows: 2,
            columns: 3,
            card_origins: [
                [157, 148],
                [480, 148],
                [803, 148],
                [157, 400],
                [480, 400],
                [803, 400],
            ],
            card_size: [320, 248],
            thumbnail_rect: Rect::new(13, 15, 294, 166),
            timestamp_positions: [
                [134, 190],
                [149, 190],
                [164, 190],
                [179, 190],
                [196, 190],
                [214, 190],
                [229, 190],
                [252, 190],
                [267, 190],
                [282, 190],
                [173, 215],
                [190, 215],
                [213, 219],
                [224, 215],
                [241, 215],
            ],
            slot_digit_rect: Rect::new(16, 184, 30, 26),
            delete_x_rect: Rect::new(16, 212, 30, 25),
            page_tab_positions: [[357, 86], [563, 86], [769, 86]],
            page_tab_delete_positions: [[519, 99], [725, 99], [931, 99]],
            page_tab_digit_positions: [[20, 7], [53, 7], [86, 7], [119, 7]],
            page_tab_size: [201, 48],
        }
    }
}

/// Selectors that only the v5.7 screen has.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadOlderAssets {
    pub add_button: AssetSelector,
    pub page_tab: AssetSelector,
    /// State to selector, one entry per digit 0..9 (empty when not supplied).
    pub page_tab_digits: Vec<BTreeMap<String, String>>,
    pub page_tab_delete: AssetSelector,
    pub popup_center: Option<String>,
    pub marker_normal: Option<String>,
    pub marker_auto: Option<String>,
    pub quick_all: AssetSelector,
    pub auto_all: AssetSelector,
    pub prompt_slash: Option<String>,
    pub ok_button: AssetSelector,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SaveLoadPack {
    pub layout: SaveLoadLayout,
    /// Boxed, like `older_assets`, to keep the stack frames of code that
    /// holds a pack by value small.
    pub older_layout: Box<SaveLoadOlderLayout>,
    /// The generation the layout is marked or shaped for; `None` if it gives
    /// no sign of either.
    pub layout_generation: Option<SaveLoadGeneration>,
    pub older_assets: Box<SaveLoadOlderAssets>,
    pub assets: SaveLoadPackAssets,
    pub display_labels: SaveLoadDisplayLabels,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewFlagResetPolicy {
    Load,
    View,
    Never,
}

impl NewFlagResetPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Load => "load",
            Self::View => "view",
            Self::Never => "never",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PercentageRoundingPolicy {
    Floor,
    Round,
}

impl PercentageRoundingPolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Floor => "floor",
            Self::Round => "round",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLoadConfigPack {
    pub ui_state_in_slot_app: bool,
    pub new_flag_key: String,
    pub reset_new_on: NewFlagResetPolicy,
    pub percentage_rounding: PercentageRoundingPolicy,
}

impl Default for SaveLoadConfigPack {
    fn default() -> Self {
        Self {
            ui_state_in_slot_app: true,
            new_flag_key: "is_new".into(),
            reset_new_on: NewFlagResetPolicy::Load,
            percentage_rounding: PercentageRoundingPolicy::Floor,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnlockUpdatePolicy {
    OnDisplay,
    OnReplay,
    Explicit,
}

impl UnlockUpdatePolicy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::OnDisplay => "on_display",
            Self::OnReplay => "on_replay",
            Self::Explicit => "explicit",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryCounterAnchors {
    pub numerator_x: [i32; 3],
    pub denominator_x: [i32; 3],
    pub slash_xy: Vec<[i32; 2]>,
    pub rows_y: [i32; 3],
}

impl Default for GalleryCounterAnchors {
    fn default() -> Self {
        Self {
            numerator_x: [249, 486, 723],
            denominator_x: [286, 523, 760],
            slash_xy: vec![
                [269, 273],
                [506, 273],
                [743, 273],
                [269, 415],
                [506, 415],
                [743, 415],
                [269, 557],
                [506, 557],
                [743, 557],
            ],
            rows_y: [273, 415, 557],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryLayout {
    pub cell_origins: [[i32; 2]; 9],
    pub cell_size: [i32; 2],
    pub cell_inner_rect: Rect,
    pub selector_positions: Vec<[i32; 2]>,
    pub selector_page_size: usize,
    pub selector_page_prev_rect: Rect,
    pub selector_page_next_rect: Rect,
    pub counter_anchors: GalleryCounterAnchors,
    pub recovery_digit_positions: [[i32; 2]; 3],
    pub switch_positions: [[i32; 2]; 3],
}

impl Default for GalleryLayout {
    fn default() -> Self {
        Self {
            cell_origins: [
                [112, 157],
                [349, 157],
                [586, 157],
                [112, 299],
                [349, 299],
                [586, 299],
                [112, 441],
                [349, 441],
                [586, 441],
            ],
            cell_size: [196, 112],
            cell_inner_rect: Rect::new(2, 2, 192, 108),
            selector_positions: vec![[297, 623], [394, 623], [491, 623], [588, 623], [685, 623]],
            selector_page_size: 5,
            selector_page_prev_rect: Rect::new(202, 623, 90, 90),
            selector_page_next_rect: Rect::new(780, 623, 90, 90),
            counter_anchors: GalleryCounterAnchors::default(),
            recovery_digit_positions: [[216, 690], [198, 690], [187, 690]],
            switch_positions: [[1061, 566], [1061, 621], [1061, 676]],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GalleryCommonAssets {
    pub state_position: StatePosition,
    pub state_separator: String,
    pub state_tokens: BTreeMap<String, String>,
    pub cell_frame: BTreeMap<String, String>,
    pub counter_digits: Vec<Option<String>>,
    pub counter_slash: Option<String>,
    pub page_indicators: Vec<Option<String>>,
    pub page_prev: AssetSelector,
    pub page_next: AssetSelector,
    pub recovery_digits: Vec<Option<String>>,
    pub selector_page_prev: AssetSelector,
    pub selector_page_next: AssetSelector,
    pub switch_buttons: BTreeMap<String, AssetSelector>,
    pub selector_state_tokens: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GalleryCellOverlaySpec {
    pub normal: Option<String>,
    pub click: Option<String>,
    pub focus: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryDetailLayout {
    /// Role-wide rectangle applied to all states of that role.
    pub role_rects: BTreeMap<String, Rect>,
    /// Per-state rectangles keyed by `"role.state"`.
    pub state_rects: BTreeMap<String, Rect>,
    /// Ones-place value digit slot.
    pub value_digit_rect: Rect,
    /// Horizontal digit pitch (positive).
    pub value_digit_pitch: i32,
}

impl Default for GalleryDetailLayout {
    fn default() -> Self {
        Self {
            role_rects: BTreeMap::new(),
            state_rects: BTreeMap::new(),
            value_digit_rect: Rect::new(1140, 146, 26, 24),
            value_digit_pitch: 28,
        }
    }
}

impl GalleryDetailLayout {
    pub fn rect_for(&self, role: &str, state: &str) -> Option<Rect> {
        self.state_rects
            .get(&format!("{role}.{state}"))
            .copied()
            .or_else(|| self.role_rects.get(role).copied())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GalleryDetailPack {
    pub panel: Option<String>,
    pub bottom_bar: Option<String>,
    pub page_prev: AssetSelector,
    pub page_next: AssetSelector,
    pub diff_prev: AssetSelector,
    pub diff_next: AssetSelector,
    pub frame_toggle: AssetSelector,
    pub hide_ui: AssetSelector,
    pub back: AssetSelector,
    pub value_digits: Vec<Option<String>>,
    pub value_digits_off: Vec<Option<String>>,
    pub value_button: AssetSelector,
    /// Optional `gallery.cg.detail.layout` geometry extension.
    pub layout: Box<GalleryDetailLayout>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GalleryScreenPack {
    pub group_bases: BTreeMap<String, String>,
    pub selector_images: BTreeMap<String, AssetSelector>,
    pub thumbnail_selector: BTreeMap<String, String>,
    pub cell_overlays: BTreeMap<String, GalleryCellOverlaySpec>,
    pub detail: GalleryDetailPack,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryConfigPack {
    pub unlocks_key: String,
    pub unlock_update_policy: UnlockUpdatePolicy,
    /// The gallery's music track.
    pub bgm_ref: Option<String>,
}

impl Default for GalleryConfigPack {
    fn default() -> Self {
        Self {
            unlocks_key: "gallery_unlocks".into(),
            unlock_update_policy: UnlockUpdatePolicy::OnDisplay,
            bgm_ref: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryCommonPack {
    pub layout: GalleryLayout,
    pub assets: GalleryCommonAssets,
}

impl Default for GalleryCommonPack {
    fn default() -> Self {
        Self {
            layout: GalleryLayout::default(),
            assets: GalleryCommonAssets::default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GalleryPack {
    pub common: GalleryCommonPack,
    pub cg: GalleryScreenPack,
    pub scene: GalleryScreenPack,
    pub config: GalleryConfigPack,
}

// ---------------------------------------------------------------------------
// Music gallery section

/// Build-D music gallery row origins (18 entries, two columns x 9 rows).
pub const MUSIC_DEFAULT_ROW_ORIGINS: [[i32; 2]; 18] = [
    [162, 139],
    [685, 139],
    [148, 194],
    [671, 194],
    [134, 249],
    [657, 249],
    [120, 305],
    [643, 305],
    [106, 361],
    [629, 361],
    [92, 416],
    [615, 416],
    [78, 472],
    [601, 472],
    [64, 528],
    [587, 528],
    [50, 583],
    [573, 583],
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicLayout {
    pub row_origins: Vec<[i32; 2]>,
    pub row_size: [i32; 2],
    /// Row-relative play/state icon rectangle `[x, y, width, height]`.
    pub icon_rect: Rect,
    /// Optional family-specific row-relative play icon rectangles (`off`, `on`).
    pub play_icon_rects: BTreeMap<String, Rect>,
    pub title_overlay_rect: Rect,
    pub switch_positions: [[i32; 2]; 3],
}

impl Default for MusicLayout {
    fn default() -> Self {
        Self {
            row_origins: MUSIC_DEFAULT_ROW_ORIGINS.to_vec(),
            row_size: [490, 53],
            icon_rect: Rect::new(395, 9, 68, 33),
            play_icon_rects: BTreeMap::new(),
            title_overlay_rect: Rect::new(101, 151, 817, 471),
            switch_positions: [[1061, 566], [1061, 621], [1061, 676]],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MusicRowStatePack {
    pub hover: Option<String>,
    pub click: Option<String>,
    pub play: Option<String>,
    pub hover_alternate: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MusicAssetsPack {
    pub base: Option<String>,
    pub title_overlay: Option<String>,
    pub row_frame: Option<String>,
    pub selection_range: Option<String>,
    pub play_icons_off: AssetSelector,
    pub play_icons_on: AssetSelector,
    /// Music-screen switch selectors (`cg`, `scene`, `title`).
    pub switch_buttons: BTreeMap<String, AssetSelector>,
    /// Per-track row overlay selectors aligned by pack array position.
    pub row_states: Vec<MusicRowStatePack>,
    /// True only for a valid non-empty `row_states` array (base-only mode).
    pub row_states_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MusicTrackPack {
    pub index: Option<usize>,
    pub bgm_ref: String,
    pub label: String,
    /// True for a malformed/missing-reference entry retained as placeholder.
    pub invalid: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MusicDisplayLabelsPack {
    pub title: String,
    pub play: String,
    pub stop: String,
}

impl MusicDisplayLabelsPack {
    pub fn resolved_title(&self) -> &str {
        if self.title.trim().is_empty() {
            "Music"
        } else {
            &self.title
        }
    }
    pub fn resolved_play(&self) -> &str {
        if self.play.trim().is_empty() {
            "Play"
        } else {
            &self.play
        }
    }
    pub fn resolved_stop(&self) -> &str {
        if self.stop.trim().is_empty() {
            "Stop"
        } else {
            &self.stop
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MusicPack {
    pub layout: MusicLayout,
    pub assets: MusicAssetsPack,
    pub tracks: Vec<MusicTrackPack>,
    pub display_labels: MusicDisplayLabelsPack,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UiPack {
    pub schema_version: u64,
    pub engine_family: Option<String>,
    pub save_load: SaveLoadPack,
    pub save_load_config: SaveLoadConfigPack,
    /// Parsed gallery screen section (assets/layout/config).
    pub gallery: Option<GalleryPack>,
    /// Raw `music` section preserved for compatibility with workers/tests.
    pub music: Option<Value>,
    /// Parsed music gallery section (layout/assets/tracks/display labels).
    pub music_pack: Option<MusicPack>,
    /// Optional backlog/message-log visual-parity section.
    pub backlog: Option<crate::backlog::BacklogPack>,
    /// Optional likability/status visual-parity section (`variables.likability`,
    /// `assets.likability`, `display_labels.likability`).
    pub likability: Option<crate::likability::LikabilityPack>,
    /// Existing selection/title pack sections are tolerated in combined packs.
    pub selection: Option<Value>,
    /// `selection.bgm_ref`: the selection screen's music.
    pub selection_bgm_ref: Vec<Option<String>>,
    /// Parsed `map` section (location map screen / character map / map music).
    pub map: Option<Box<crate::map_screen::MapPackSection>>,
    /// `page_screen` section: the gauge popup of program 23.
    pub page_screen: crate::page_screen::PageScreenData,
    pub title: Option<Value>,
    /// Optional engine-side UI label overlay settings carried by a UI pack.
    pub ui_label_overlay: UiLabelOverlayPackSpec,
    /// Raw legacy top-level display_labels for backward-compatible overlay
    /// source fallback (command-strip keys optional).
    pub legacy_display_labels: Option<Value>,
    /// Title data for when no title pack is given.
    pub title_data: Option<Box<std::result::Result<crate::title::TitlePack, String>>>,
    /// Selection data for when no selection pack is given.
    pub selection_data:
        Option<Box<std::result::Result<crate::selection::SelectionPack, String>>>,
    pub replay_variable: Option<i32>,
    /// Root keys no reader knows.
    pub unknown_root_keys: Vec<String>,
    pub source_path: Option<PathBuf>,
    pub warnings: Vec<String>,
}

impl Default for UiPack {
    fn default() -> Self {
        Self {
            schema_version: UI_PACK_SCHEMA_VERSION,
            engine_family: None,
            save_load: SaveLoadPack::default(),
            save_load_config: SaveLoadConfigPack::default(),
            gallery: None,
            music: None,
            music_pack: None,
            backlog: None,
            likability: None,
            selection: None,
            selection_bgm_ref: Vec::new(),
            map: None,
            page_screen: Default::default(),
            title: None,
            ui_label_overlay: UiLabelOverlayPackSpec::default(),
            legacy_display_labels: None,
            title_data: None,
            selection_data: None,
            replay_variable: None,
            unknown_root_keys: Vec::new(),
            source_path: None,
            warnings: Vec::new(),
        }
    }
}

impl UiPack {
    pub fn from_json_str(text: &str) -> std::result::Result<Self, String> {
        let value: Value =
            serde_json::from_str(text).map_err(|e| format!("invalid UI pack JSON: {e}"))?;
        Self::from_value(&value)
    }

    pub fn load_file(path: impl AsRef<Path>) -> std::result::Result<Self, String> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("could not read UI pack {}: {e}", path.display()))?;
        let mut pack = Self::from_json_str(&text)
            .map_err(|e| format!("invalid UI pack {}: {e}", path.display()))?;
        pack.source_path = Some(path.to_path_buf());
        Ok(pack)
    }

    pub fn from_value(value: &Value) -> std::result::Result<Self, String> {
        let root = as_object(value, "UI pack")?;
        let mut warnings = Vec::new();
        let schema_version = match root.get("schema_version") {
            None | Some(Value::Null) => UI_PACK_SCHEMA_VERSION,
            Some(Value::Number(n)) => {
                let Some(v) = n.as_u64() else {
                    return Err("schema_version must be the integer 1".into());
                };
                if v != UI_PACK_SCHEMA_VERSION {
                    return Err(format!(
                        "unsupported schema_version {v}; expected {UI_PACK_SCHEMA_VERSION}"
                    ));
                }
                v
            }
            Some(_) => return Err("schema_version must be the integer 1".into()),
        };
        let unknown_root_keys = crate::pack_file::note_unknown_root_keys(root, &mut warnings);
        let engine_family = match root.get("engine_family") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => {
                warnings.push("engine_family: must be a string; ignored".into());
                None
            }
        };
        let save_load = match root.get("save_load") {
            None | Some(Value::Null) => SaveLoadPack::default(),
            Some(v) => parse_save_load(v, &mut warnings),
        };
        let save_load_config = match root.get("save_load_config") {
            None | Some(Value::Null) => SaveLoadConfigPack::default(),
            Some(v) => parse_save_load_config(v, &mut warnings),
        };
        let gallery = root
            .get("gallery")
            .filter(|v| !v.is_null())
            .map(|v| parse_gallery_section(v, &mut warnings));
        let music = root.get("music").filter(|v| !v.is_null()).cloned();
        let music_pack = root
            .get("music")
            .filter(|v| !v.is_null())
            .map(|v| parse_music_section(v, &mut warnings));
        let backlog = root
            .get("backlog")
            .filter(|v| !v.is_null())
            .map(|v| crate::backlog::parse_backlog_pack(v, "backlog", &mut warnings));
        let likability =
            crate::likability::parse_likability_pack_sections(root, &mut warnings);
        let selection = root.get("selection").filter(|v| !v.is_null()).cloned();
        let selection_bgm_ref = crate::selection::parse_selection_music(
            selection.as_ref().and_then(|v| v.get("bgm_ref")),
            "selection.bgm_ref",
            &mut warnings,
        );
        let map = root
            .get("map")
            .filter(|v| !v.is_null())
            .map(|value| Box::new(crate::map_screen::parse_map_pack(value, &mut warnings)));
        let page_screen = root
            .get("page_screen")
            .filter(|v| !v.is_null())
            .map(|v| crate::page_screen::parse_page_screen(v, &mut warnings))
            .unwrap_or_default();
        let title = root.get("title").filter(|v| !v.is_null()).cloned();
        let ui_label_overlay = match root.get("ui_label_overlay") {
            None | Some(Value::Null) => UiLabelOverlayPackSpec::default(),
            Some(v) => parse_ui_label_overlay(v, "ui_label_overlay", &mut warnings),
        };
        let legacy_display_labels = root
            .get("display_labels")
            .filter(|v| !v.is_null())
            .cloned();
        let replay_variable = match crate::pack_file::parse_replay_variable(root) {
            Ok(value) => value,
            Err(error) => {
                warnings.push(format!("{error}; ignored"));
                None
            }
        };
        Ok(Self {
            schema_version,
            engine_family,
            save_load,
            save_load_config,
            gallery,
            music,
            music_pack,
            backlog,
            likability,
            selection,
            selection_bgm_ref,
            map,
            page_screen,
            title,
            ui_label_overlay,
            legacy_display_labels,
            title_data: crate::pack_file::title_data(root).map(Box::new),
            selection_data: crate::pack_file::selection_data(root).map(Box::new),
            replay_variable,
            unknown_root_keys,
            source_path: None,
            warnings,
        })
    }
}

fn path_join(path: &str, key: &str) -> String {
    if path.is_empty() {
        key.to_string()
    } else {
        format!("{path}.{key}")
    }
}

fn parse_pair(value: &Value, path: &str) -> std::result::Result<[i32; 2], String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{path} must be an array [x, y]"));
    };
    if items.len() != 2 {
        return Err(format!("{path} must contain exactly 2 integers"));
    }
    let x = items[0]
        .as_i64()
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| format!("{path}[0] must be a 32-bit integer"))?;
    let y = items[1]
        .as_i64()
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| format!("{path}[1] must be a 32-bit integer"))?;
    Ok([x, y])
}

fn parse_pair_array<const N: usize>(
    value: &Value,
    path: &str,
) -> std::result::Result<[[i32; 2]; N], String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{path} must be an array of {N} [x, y] pairs"));
    };
    if items.len() != N {
        return Err(format!(
            "{path} must contain exactly {N} [x, y] pairs, got {}",
            items.len()
        ));
    }
    let mut out = [[0i32; 2]; N];
    for (index, item) in items.iter().enumerate() {
        out[index] = parse_pair(item, &format!("{path}[{index}]"))?;
    }
    Ok(out)
}

fn parse_positive_usize(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
    default: usize,
    warnings: &mut Vec<String>,
) -> usize {
    match obj.get(key) {
        None | Some(Value::Null) => default,
        Some(Value::Number(n)) => match n.as_u64() {
            Some(v) if v > 0 && v <= usize::MAX as u64 => v as usize,
            _ => {
                warnings.push(format!(
                    "{}.{key}: must be a positive integer; using default {default}",
                    path
                ));
                default
            }
        },
        Some(_) => {
            warnings.push(format!(
                "{}.{key}: must be a positive integer; using default {default}",
                path
            ));
            default
        }
    }
}

fn parse_rect_value(value: &Value, path: &str) -> std::result::Result<Rect, String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{path} must be an array [x, y, width, height]"));
    };
    if items.len() != 4 {
        return Err(format!("{path} must contain exactly 4 integers"));
    }
    let read = |index: usize| -> std::result::Result<i32, String> {
        items[index]
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| format!("{path}[{index}] must be a 32-bit integer"))
    };
    let x = read(0)?;
    let y = read(1)?;
    let width = read(2)?;
    let height = read(3)?;
    if width <= 0 || height <= 0 {
        return Err(format!("{path} width/height must be positive"));
    }
    Ok(Rect::new(x, y, width, height))
}

fn parse_save_load(value: &Value, warnings: &mut Vec<String>) -> SaveLoadPack {
    let mut out = SaveLoadPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push("save_load: must be a JSON object; ignored".into());
        return out;
    };
    warn_unknown_keys(
        obj,
        &["layout", "assets", "display_labels"],
        "save_load",
        warnings,
    );
    if let Some(layout) = obj.get("layout").filter(|v| !v.is_null()) {
        out.layout_generation = layout
            .as_object()
            .and_then(|map| save_load_layout_generation(map, warnings));
        match out.layout_generation {
            Some(SaveLoadGeneration::Older) => {
                out.older_layout = Box::new(parse_older_layout(layout, warnings));
            }
            Some(SaveLoadGeneration::Newer) => {
                out.layout = parse_save_load_layout(layout, warnings);
            }
            None => {
                out.layout = parse_save_load_layout(layout, warnings);
                // The same fields again for the other screen; their
                // problems are already reported.
                out.older_layout = Box::new(parse_older_layout(layout, &mut Vec::new()));
            }
        }
    }
    if let Some(assets) = obj.get("assets").filter(|v| !v.is_null()) {
        let (parsed, older) = parse_save_load_assets(assets, out.layout_generation, warnings);
        out.assets = parsed;
        out.older_assets = Box::new(older);
    }
    if let Some(labels) = obj.get("display_labels").filter(|v| !v.is_null()) {
        out.display_labels = parse_display_labels(labels, warnings);
    }
    out
}

/// Tell the two layouts apart: the version marker if there is one, else the
/// first field whose shape only one generation has.
fn save_load_layout_generation(
    obj: &Map<String, Value>,
    warnings: &mut Vec<String>,
) -> Option<SaveLoadGeneration> {
    use SaveLoadGeneration::{Newer, Older};
    match obj.get("version") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s == "v5.7" => return Some(Older),
        Some(Value::String(s)) if s == "v5.8" => return Some(Newer),
        Some(Value::String(s)) if s.is_empty() => {}
        Some(_) => warnings.push(
            "save_load.layout.version: expected \"v5.7\" or \"v5.8\"; ignored".into(),
        ),
    }
    let number = |key: &str| obj.get(key).and_then(Value::as_u64);
    let length = |key: &str| {
        obj.get(key)
            .and_then(Value::as_array)
            .map(Vec::len)
            .unwrap_or(0)
    };
    let by = |value: u64, older: u64, newer: u64| {
        (value == older)
            .then_some(Older)
            .or((value == newer).then_some(Newer))
    };
    number("slot_count")
        .and_then(|v| by(v, 6, 8))
        .or_else(|| number("columns").and_then(|v| by(v, 3, 4)))
        .or_else(|| by(length("card_origins") as u64, 6, 8))
        .or_else(|| by(length("timestamp_positions") as u64, 15, 13))
        .or_else(|| match obj.get("page_mode").and_then(Value::as_str) {
            Some("dynamic") => Some(Older),
            Some("fixed") => Some(Newer),
            _ => None,
        })
        .or_else(|| (length("page_tab_positions") > 0).then_some(Older))
        .or_else(|| (length("page_digit_positions") > 0).then_some(Newer))
        .or_else(|| number("quick_auto_slots").and_then(|v| by(v, 6, 8)))
}

/// Layout keys that either generation may carry.
const SAVE_LOAD_LAYOUT_KEYS: [&str; 19] = [
    "version",
    "slot_count",
    "page_mode",
    "page_count",
    "page_number_digits",
    "rows",
    "columns",
    "quick_auto_slots",
    "card_origins",
    "page_digit_positions",
    "card_size",
    "thumbnail_rect",
    "timestamp_positions",
    "card_slot_digit_rect",
    "delete_x_rect",
    "page_tab_positions",
    "page_tab_delete_positions",
    "page_tab_digit_positions",
    "page_tab_size",
];

/// A field whose value the screen fixes: anything else is reported.
fn expect_layout_value(
    obj: &Map<String, Value>,
    key: &str,
    expected: Value,
    warnings: &mut Vec<String>,
) {
    if let Some(value) = obj.get(key).filter(|v| !v.is_null()) {
        if *value != expected {
            warnings.push(format!(
                "save_load.layout.{key}: must be {expected}; using default"
            ));
        }
    }
}

fn parse_older_layout(value: &Value, warnings: &mut Vec<String>) -> SaveLoadOlderLayout {
    let mut out = SaveLoadOlderLayout::default();
    let Some(obj) = value.as_object() else {
        warnings.push("save_load.layout: must be a JSON object; using defaults".into());
        return out;
    };
    let mut allowed = SAVE_LOAD_LAYOUT_KEYS.to_vec();
    allowed.push("marker_rect");
    warn_unknown_keys(obj, &allowed, "save_load.layout", warnings);
    expect_layout_value(obj, "slot_count", Value::from(6), warnings);
    expect_layout_value(obj, "quick_auto_slots", Value::from(6), warnings);
    expect_layout_value(obj, "page_mode", Value::from("dynamic"), warnings);
    expect_layout_value(obj, "page_number_digits", Value::from(4), warnings);
    match obj.get("page_count") {
        None | Some(Value::Null) => {}
        Some(v) => match v.as_u64() {
            Some(0) => {}
            Some(n) if n <= 1000 => out.max_page = n as usize,
            _ => warnings.push(
                "save_load.layout.page_count: must be 0..=1000; using default 1000".into(),
            ),
        },
    }
    let present = |key: &str| obj.get(key).filter(|v| !v.is_null());
    if present("rows").is_some() || present("columns").is_some() {
        let read = |key: &str, default: usize| match present(key) {
            None => Some(default as u64),
            Some(v) => v.as_u64(),
        };
        match (read("rows", out.rows), read("columns", out.columns)) {
            (Some(rows), Some(columns)) if rows.checked_mul(columns) == Some(6) => {
                out.rows = rows as usize;
                out.columns = columns as usize;
            }
            _ => warnings.push(
                "save_load.layout.rows/columns: rows*columns must equal 6; using defaults 2x3"
                    .into(),
            ),
        }
    }
    if present("page_digit_positions")
        .is_some_and(|v| v.as_array().is_none_or(|a| !a.is_empty()))
    {
        warnings.push(
            "save_load.layout.page_digit_positions: the v5.7 screen has no page header; ignored"
                .into(),
        );
    }

    fn pairs<const N: usize>(
        obj: &Map<String, Value>,
        key: &str,
        bounds: [i32; 2],
        out: &mut [[i32; 2]; N],
        warnings: &mut Vec<String>,
    ) {
        let Some(value) = obj.get(key).filter(|v| !v.is_null()) else {
            return;
        };
        let path = format!("save_load.layout.{key}");
        match parse_pair_array::<N>(value, &path) {
            Ok(parsed)
                if parsed.iter().all(|[x, y]| {
                    (0..bounds[0]).contains(x) && (0..bounds[1]).contains(y)
                }) =>
            {
                *out = parsed
            }
            Ok(_) => warnings.push(format!(
                "{path}: positions must be inside {}x{}; using defaults",
                bounds[0], bounds[1]
            )),
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    let size = |key: &str, current: [i32; 2], warnings: &mut Vec<String>| {
        let Some(value) = present(key) else {
            return current;
        };
        let path = format!("save_load.layout.{key}");
        match parse_pair(value, &path) {
            Ok([w, h]) if (1..=1280).contains(&w) && (1..=720).contains(&h) => [w, h],
            Ok(_) => {
                warnings.push(format!(
                    "{path}: dimensions must be positive and on screen; using defaults"
                ));
                current
            }
            Err(message) => {
                warnings.push(format!("{message}; using defaults"));
                current
            }
        }
    };
    out.card_size = size("card_size", out.card_size, warnings);
    out.page_tab_size = size("page_tab_size", out.page_tab_size, warnings);
    pairs(obj, "card_origins", [1280, 720], &mut out.card_origins, warnings);
    pairs(obj, "timestamp_positions", out.card_size, &mut out.timestamp_positions, warnings);
    pairs(obj, "page_tab_positions", [1280, 720], &mut out.page_tab_positions, warnings);
    pairs(
        obj,
        "page_tab_delete_positions",
        [1280, 720],
        &mut out.page_tab_delete_positions,
        warnings,
    );
    pairs(
        obj,
        "page_tab_digit_positions",
        out.page_tab_size,
        &mut out.page_tab_digit_positions,
        warnings,
    );
    let card = out.card_size;
    for (key, slot) in [
        ("thumbnail_rect", &mut out.thumbnail_rect),
        ("card_slot_digit_rect", &mut out.slot_digit_rect),
        ("delete_x_rect", &mut out.delete_x_rect),
    ] {
        let Some(value) = present(key) else {
            continue;
        };
        let path = format!("save_load.layout.{key}");
        match parse_rect_value(value, &path) {
            Ok(r)
                if r.x >= 0
                    && r.y >= 0
                    && r.x.saturating_add(r.width) <= card[0]
                    && r.y.saturating_add(r.height) <= card[1] =>
            {
                *slot = r
            }
            Ok(_) => warnings.push(format!("{path}: must lie inside the card; using defaults")),
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    // Where the save marker animation would go; this player does not draw it.
    if let Some(value) = present("marker_rect") {
        if parse_pair(value, "").is_err() && parse_rect_value(value, "").is_err() {
            warnings.push(
                "save_load.layout.marker_rect: must be [x, y] or [x, y, width, height]; ignored"
                    .into(),
            );
        }
    }
    out
}

fn parse_save_load_layout(value: &Value, warnings: &mut Vec<String>) -> SaveLoadLayout {
    let mut out = SaveLoadLayout::default();
    let Some(obj) = value.as_object() else {
        warnings.push("save_load.layout: must be a JSON object; using defaults".into());
        return out;
    };
    let mut allowed = SAVE_LOAD_LAYOUT_KEYS.to_vec();
    allowed.push("marker_rect");
    warn_unknown_keys(obj, &allowed, "save_load.layout", warnings);
    expect_layout_value(obj, "slot_count", Value::from(8), warnings);
    for key in [
        "page_tab_positions",
        "page_tab_delete_positions",
        "page_tab_digit_positions",
    ] {
        if obj
            .get(key)
            .filter(|v| !v.is_null())
            .is_some_and(|v| v.as_array().is_none_or(|a| !a.is_empty()))
        {
            warnings.push(format!(
                "save_load.layout.{key}: the v5.8 screen has no page tabs; ignored"
            ));
        }
    }
    out.page_count = parse_positive_usize(
        obj,
        "page_count",
        "save_load.layout",
        out.page_count,
        warnings,
    );
    out.quick_auto_slots = parse_positive_usize(
        obj,
        "quick_auto_slots",
        "save_load.layout",
        out.quick_auto_slots,
        warnings,
    );
    let rows_present = obj.get("rows").is_some_and(|v| !v.is_null());
    let cols_present = obj.get("columns").is_some_and(|v| !v.is_null());
    if rows_present || cols_present {
        let rows = match obj.get("rows").and_then(Value::as_u64) {
            Some(v) if v > 0 && v <= usize::MAX as u64 => Some(v as usize),
            _ if rows_present => {
                warnings.push(
                    "save_load.layout.rows: must be a positive integer; rejected".into(),
                );
                None
            }
            _ => Some(out.rows),
        };
        let columns = match obj.get("columns").and_then(Value::as_u64) {
            Some(v) if v > 0 && v <= usize::MAX as u64 => Some(v as usize),
            _ if cols_present => {
                warnings.push(
                    "save_load.layout.columns: must be a positive integer; rejected".into(),
                );
                None
            }
            _ => Some(out.columns),
        };
        if let (Some(rows), Some(columns)) = (rows, columns) {
            if rows.saturating_mul(columns) == 8 {
                out.rows = rows;
                out.columns = columns;
            } else {
                warnings.push(format!(
                    "save_load.layout.rows/columns: rows*columns must equal 8 for the stylized grid (got {rows}*{columns}); using defaults 2x4"
                ));
            }
        } else {
            warnings.push(
                "save_load.layout.rows/columns: rejected malformed pair; using defaults 2x4"
                    .into(),
            );
        }
    }
    if let Some(value) = obj.get("card_origins").filter(|v| !v.is_null()) {
        match parse_pair_array::<8>(value, "save_load.layout.card_origins") {
            Ok(pairs) => out.card_origins = pairs,
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    if let Some(value) = obj.get("page_digit_positions").filter(|v| !v.is_null()) {
        match parse_pair_array::<6>(value, "save_load.layout.page_digit_positions") {
            Ok(pairs) => out.page_digit_positions = pairs,
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    if let Some(value) = obj.get("card_size").filter(|v| !v.is_null()) {
        match parse_pair(value, "save_load.layout.card_size") {
            Ok([w, h]) if w > 0 && h > 0 => out.card_size = [w, h],
            Ok(_) => warnings.push(
                "save_load.layout.card_size: dimensions must be positive; using defaults".into(),
            ),
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    if let Some(value) = obj.get("thumbnail_rect").filter(|v| !v.is_null()) {
        match parse_rect_value(value, "save_load.layout.thumbnail_rect") {
            Ok(rect) => out.thumbnail_rect = rect,
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    if let Some(value) = obj.get("timestamp_positions").filter(|v| !v.is_null()) {
        match parse_pair_array::<13>(value, "save_load.layout.timestamp_positions") {
            Ok(pairs) => out.timestamp_positions = pairs,
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    out
}

fn parse_selector(value: &Value, path: &str, warnings: &mut Vec<String>) -> AssetSelector {
    let mut out = AssetSelector::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    warn_unknown_keys(obj, &["stem", "states"], path, warnings);
    out.stem = opt_string(obj, "stem", path, warnings);
    if let Some(states) = obj.get("states").filter(|v| !v.is_null()) {
        match states.as_object() {
            Some(state_obj) => {
                for (key, value) in state_obj {
                    match value {
                        Value::String(s) => {
                            if !s.is_empty() {
                                out.states.insert(key.clone(), s.clone());
                            }
                        }
                        Value::Null => {}
                        _ => warnings.push(format!(
                            "{path}.states.{key}: must be a string; ignored"
                        )),
                    }
                }
            }
            None => warnings.push(format!("{path}.states: must be an object; ignored")),
        }
    }
    out
}

fn parse_optional_string_map(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
    allowed_keys: Option<&[&str]>,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, Option<String>> {
    let mut out = BTreeMap::new();
    let Some(value) = obj.get(key).filter(|v| !v.is_null()) else {
        return out;
    };
    let Some(map) = value.as_object() else {
        warnings.push(format!(
            "{}: must be an object; ignored",
            path_join(path, key)
        ));
        return out;
    };
    if let Some(allowed) = allowed_keys {
        for k in map.keys() {
            if !allowed.contains(&k.as_str()) {
                warnings.push(format!(
                    "{}.{key}.{k}: unknown role ignored",
                    path
                ));
            }
        }
    }
    for (role, value) in map {
        if allowed_keys.is_some_and(|allowed| !allowed.contains(&role.as_str())) {
            continue;
        }
        match value {
            Value::String(s) => {
                out.insert(role.clone(), (!s.is_empty()).then(|| s.clone()));
            }
            Value::Null => {
                out.insert(role.clone(), None);
            }
            _ => warnings.push(format!(
                "{}.{key}.{role}: must be a string; ignored",
                path
            )),
        }
    }
    out
}

fn parse_selector_map(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
    allowed_keys: Option<&[&str]>,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, AssetSelector> {
    let mut out = BTreeMap::new();
    let Some(value) = obj.get(key).filter(|v| !v.is_null()) else {
        return out;
    };
    let Some(map) = value.as_object() else {
        warnings.push(format!(
            "{}: must be an object; ignored",
            path_join(path, key)
        ));
        return out;
    };
    if let Some(allowed) = allowed_keys {
        for k in map.keys() {
            if !allowed.contains(&k.as_str()) {
                warnings.push(format!("{}.{key}.{k}: unknown role ignored", path));
            }
        }
    }
    for (role, value) in map {
        if allowed_keys.is_some_and(|allowed| !allowed.contains(&role.as_str())) {
            continue;
        }
        out.insert(
            role.clone(),
            parse_selector(value, &format!("{}.{key}.{role}", path), warnings),
        );
    }
    out
}

fn parse_string_array(
    value: &Value,
    path: &str,
    expected_len: usize,
    warnings: &mut Vec<String>,
) -> std::result::Result<Vec<Option<String>>, String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{path} must be an array of {expected_len} strings"));
    };
    if items.len() != expected_len {
        return Err(format!(
            "{path} must contain exactly {expected_len} entries, got {}",
            items.len()
        ));
    }
    let mut out = Vec::with_capacity(expected_len);
    for (index, item) in items.iter().enumerate() {
        match item {
            Value::String(s) if !s.is_empty() => out.push(Some(s.clone())),
            Value::String(_) | Value::Null => out.push(None),
            _ => {
                warnings.push(format!("{path}[{index}]: must be a string; ignored"));
                out.push(None);
            }
        }
    }
    Ok(out)
}

fn parse_variant_strings(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> SaveLoadVariantStrings {
    let mut out = SaveLoadVariantStrings::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    warn_unknown_keys(obj, &["save", "load"], path, warnings);
    out.save = opt_string(obj, "save", path, warnings);
    out.load = opt_string(obj, "load", path, warnings);
    out
}

fn parse_variant_selectors(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> SaveLoadVariantSelectors {
    let mut out = SaveLoadVariantSelectors::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    warn_unknown_keys(obj, &["save", "load"], path, warnings);
    if let Some(v) = obj.get("save").filter(|v| !v.is_null()) {
        out.save = parse_selector(v, &format!("{path}.save"), warnings);
    }
    if let Some(v) = obj.get("load").filter(|v| !v.is_null()) {
        out.load = parse_selector(v, &format!("{path}.load"), warnings);
    }
    out
}

fn parse_variant_digits(
    value: &Value,
    path: &str,
    len: usize,
    warnings: &mut Vec<String>,
) -> SaveLoadVariantDigits {
    let mut out = SaveLoadVariantDigits::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    warn_unknown_keys(obj, &["save", "load"], path, warnings);
    for (variant, key) in [("save", "save"), ("load", "load")] {
        let Some(v) = obj.get(key).filter(|v| !v.is_null()) else {
            continue;
        };
        let field = format!("{path}.{key}");
        match parse_string_array(v, &field, len, warnings) {
            Ok(items) => {
                if variant == "save" {
                    out.save = items;
                } else {
                    out.load = items;
                }
            }
            Err(message) => warnings.push(format!("{message}; ignored")),
        }
    }
    out
}

fn parse_state_map(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    for (key, value) in obj {
        match value {
            Value::String(s) => {
                if !s.is_empty() {
                    out.insert(key.clone(), s.clone());
                }
            }
            Value::Null => {}
            _ => warnings.push(format!("{path}.{key}: must be a string; ignored")),
        }
    }
    out
}

fn parse_save_load_assets(
    value: &Value,
    generation: Option<SaveLoadGeneration>,
    warnings: &mut Vec<String>,
) -> (SaveLoadPackAssets, SaveLoadOlderAssets) {
    let mut out = SaveLoadPackAssets::default();
    let mut older = SaveLoadOlderAssets::default();
    let Some(obj) = value.as_object() else {
        warnings.push("save_load.assets: must be a JSON object; ignored".into());
        return (out, older);
    };
    let path = "save_load.assets";
    warn_unknown_keys(
        obj,
        &[
            "load_variant_prefix",
            "state_position",
            "state_separator",
            "state_tokens",
            "bases",
            "dim_layer",
            "tabs",
            "page",
            "card",
            "switch_buttons",
            "title_button",
            "cancel_button",
            "bulk_delete_button",
            "confirm",
        ],
        path,
        warnings,
    );
    match obj.get("load_variant_prefix") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s.is_empty() => out.load_variant_prefix = PrefixOverride::Disabled,
        Some(Value::String(s)) => out.load_variant_prefix = PrefixOverride::Explicit(s.clone()),
        Some(_) => warnings.push(format!(
            "{path}.load_variant_prefix: must be a string; using discovery"
        )),
    }
    match obj.get("state_position") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s == "suffix" => out.state_position = StatePosition::Suffix,
        Some(Value::String(s)) if s == "prefix" => out.state_position = StatePosition::Prefix,
        Some(_) => warnings.push(format!(
            "{path}.state_position: expected \"suffix\" or \"prefix\"; using suffix"
        )),
    }
    match obj.get("state_separator") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) => out.state_separator = s.clone(),
        Some(_) => warnings.push(format!("{path}.state_separator: must be a string; ignored")),
    }
    if let Some(value) = obj.get("state_tokens").filter(|v| !v.is_null()) {
        out.state_tokens = parse_state_map(value, &format!("{path}.state_tokens"), warnings);
    }
    if let Some(value) = obj.get("bases").filter(|v| !v.is_null()) {
        if let Some(map) = value.as_object() {
            warn_unknown_keys(
                map,
                &["save", "load_normal", "load_quick", "load_auto"],
                &format!("{path}.bases"),
                warnings,
            );
            out.bases.save = opt_string(map, "save", &format!("{path}.bases"), warnings);
            out.bases.load_normal =
                opt_string(map, "load_normal", &format!("{path}.bases"), warnings);
            out.bases.load_quick =
                opt_string(map, "load_quick", &format!("{path}.bases"), warnings);
            out.bases.load_auto =
                opt_string(map, "load_auto", &format!("{path}.bases"), warnings);
        } else {
            warnings.push(format!("{path}.bases: must be an object; ignored"));
        }
    }
    if let Some(value) = obj.get("dim_layer").filter(|v| !v.is_null()) {
        if let Some(map) = value.as_object() {
            warn_unknown_keys(
                map,
                &["primary", "fallback"],
                &format!("{path}.dim_layer"),
                warnings,
            );
            out.dim_layer.primary =
                opt_string(map, "primary", &format!("{path}.dim_layer"), warnings);
            out.dim_layer.fallback =
                opt_string(map, "fallback", &format!("{path}.dim_layer"), warnings);
        } else {
            warnings.push(format!("{path}.dim_layer: must be an object; ignored"));
        }
    }
    if let Some(value) = obj.get("tabs").filter(|v| !v.is_null()) {
        if let Some(map) = value.as_object() {
            warn_unknown_keys(
                map,
                &["normal", "quick", "auto"],
                &format!("{path}.tabs"),
                warnings,
            );
            for (role, slot) in [
                ("normal", &mut out.tabs.normal),
                ("quick", &mut out.tabs.quick),
                ("auto", &mut out.tabs.auto),
            ] {
                if let Some(v) = map.get(role).filter(|v| !v.is_null()) {
                    *slot = parse_selector(v, &format!("{path}.tabs.{role}"), warnings);
                }
            }
        } else {
            warnings.push(format!("{path}.tabs: must be an object; ignored"));
        }
    }
    if let Some(value) = obj.get("page").filter(|v| !v.is_null()) {
        out.page = parse_page_assets(value, &format!("{path}.page"), &mut older, warnings);
    }
    if let Some(value) = obj.get("card").filter(|v| !v.is_null()) {
        out.card = parse_card_assets(
            value,
            &format!("{path}.card"),
            generation,
            &mut older,
            warnings,
        );
    }
    if let Some(value) = obj.get("switch_buttons").filter(|v| !v.is_null()) {
        if let Some(map) = value.as_object() {
            warn_unknown_keys(
                map,
                &["to_save", "to_load"],
                &format!("{path}.switch_buttons"),
                warnings,
            );
            if let Some(v) = map.get("to_save").filter(|v| !v.is_null()) {
                out.switch_buttons.to_save =
                    parse_selector(v, &format!("{path}.switch_buttons.to_save"), warnings);
            }
            if let Some(v) = map.get("to_load").filter(|v| !v.is_null()) {
                out.switch_buttons.to_load =
                    parse_selector(v, &format!("{path}.switch_buttons.to_load"), warnings);
            }
        } else {
            warnings.push(format!("{path}.switch_buttons: must be an object; ignored"));
        }
    }
    for (role, slot) in [
        ("title_button", &mut out.title_button),
        ("cancel_button", &mut out.cancel_button),
        ("bulk_delete_button", &mut out.bulk_delete_button),
    ] {
        if let Some(value) = obj.get(role).filter(|v| !v.is_null()) {
            let path = format!("{path}.{role}");
            if role == "bulk_delete_button" {
                // The quick/auto buttons of the v5.7 screen sit beside the
                // v5.8 save/load twins.
                if let Some(map) = value.as_object() {
                    let mut twins = map.clone();
                    for (key, target) in [
                        ("quick_all", &mut older.quick_all),
                        ("auto_all", &mut older.auto_all),
                    ] {
                        if let Some(v) = twins.remove(key).filter(|v| !v.is_null()) {
                            *target = parse_selector(&v, &format!("{path}.{key}"), warnings);
                        }
                    }
                    *slot = parse_variant_selectors(&Value::Object(twins), &path, warnings);
                    continue;
                }
            }
            *slot = parse_variant_selectors(value, &path, warnings);
        }
    }
    if let Some(value) = obj.get("confirm").filter(|v| !v.is_null()) {
        out.confirm = parse_confirm_assets(
            value,
            &format!("{path}.confirm"),
            generation,
            &mut older,
            warnings,
        );
    }
    (out, older)
}

/// An array of numbered pictures whose length depends on the generation.
/// With no sign of the generation both lengths are accepted.
fn slot_array_len(value: &Value, generation: Option<SaveLoadGeneration>) -> usize {
    match generation {
        Some(SaveLoadGeneration::Older) => 6,
        Some(SaveLoadGeneration::Newer) => 8,
        None => match value.as_array().map(Vec::len) {
            Some(6) => 6,
            _ => 8,
        },
    }
}

fn parse_slot_digits(
    value: &Value,
    path: &str,
    generation: Option<SaveLoadGeneration>,
    warnings: &mut Vec<String>,
) -> SaveLoadVariantDigits {
    let mut out = SaveLoadVariantDigits::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    warn_unknown_keys(obj, &["save", "load"], path, warnings);
    for (key, slot) in [("save", &mut out.save), ("load", &mut out.load)] {
        let Some(v) = obj.get(key).filter(|v| !v.is_null()) else {
            continue;
        };
        let len = slot_array_len(v, generation);
        match parse_string_array(v, &format!("{path}.{key}"), len, warnings) {
            Ok(items) => *slot = items,
            Err(message) => warnings.push(format!("{message}; ignored")),
        }
    }
    out
}

/// `page_tab_digits`: ten entries in digit order (an array, or an object keyed
/// by digit), each a picture name, a state map, or `{stem, states}`.
fn parse_tab_digits(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Vec<BTreeMap<String, String>> {
    let mut out = vec![BTreeMap::new(); 10];
    let entries: Vec<(usize, &Value)> = match value {
        Value::Array(items) if items.len() == 10 => items.iter().enumerate().collect(),
        Value::Array(items) if items.is_empty() => return Vec::new(),
        Value::Object(map) => map
            .iter()
            .filter_map(|(key, v)| match key.parse::<usize>() {
                Ok(digit) if digit < 10 => Some((digit, v)),
                _ => {
                    warnings.push(format!("{path}.{key}: expected a digit 0..9; ignored"));
                    None
                }
            })
            .collect(),
        _ => {
            warnings.push(format!("{path}: must list the ten digits; ignored"));
            return Vec::new();
        }
    };
    for (digit, entry) in entries {
        let path = format!("{path}.{digit}");
        match entry {
            Value::Null => {}
            Value::String(s) => {
                if !s.is_empty() {
                    out[digit].insert("normal".into(), s.clone());
                }
            }
            Value::Object(map) if map.contains_key("stem") || map.contains_key("states") => {
                let selector = parse_selector(entry, &path, warnings);
                if selector.states.is_empty() {
                    if let Some(stem) = selector.stem {
                        out[digit].insert("stem".into(), stem);
                    }
                } else {
                    out[digit] = selector.states;
                }
            }
            _ => out[digit] = parse_state_map(entry, &path, warnings),
        }
    }
    out
}

fn parse_page_assets(
    value: &Value,
    path: &str,
    older: &mut SaveLoadOlderAssets,
    warnings: &mut Vec<String>,
) -> SaveLoadPageAssets {
    let mut out = SaveLoadPageAssets::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    warn_unknown_keys(
        obj,
        &[
            "prev",
            "next",
            "display_button",
            "popup_bar",
            "popup_button",
            "popup_digits",
            "popup_up",
            "popup_down",
            "popup_new",
            "popup_saved_mark",
            "slide",
            "popup_center",
            "add_button",
            "page_tab",
            "page_tab_digits",
            "page_tab_delete",
        ],
        path,
        warnings,
    );
    for (key, slot) in [
        ("add_button", &mut older.add_button),
        ("page_tab", &mut older.page_tab),
        ("page_tab_delete", &mut older.page_tab_delete),
    ] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            *slot = parse_selector(v, &format!("{path}.{key}"), warnings);
        }
    }
    older.popup_center = opt_string(obj, "popup_center", path, warnings);
    if let Some(v) = obj.get("page_tab_digits").filter(|v| !v.is_null()) {
        older.page_tab_digits = parse_tab_digits(v, &format!("{path}.page_tab_digits"), warnings);
    }
    for (key, slot) in [
        ("prev", &mut out.prev),
        ("next", &mut out.next),
        ("display_button", &mut out.display_button),
        ("popup_button", &mut out.popup_button),
        ("popup_up", &mut out.popup_up),
        ("popup_down", &mut out.popup_down),
        ("slide", &mut out.slide),
    ] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            *slot = parse_selector(v, &format!("{path}.{key}"), warnings);
        }
    }
    out.popup_bar = opt_string(obj, "popup_bar", path, warnings);
    out.popup_new = opt_string(obj, "popup_new", path, warnings);
    if let Some(marks) = obj.get("popup_saved_mark").filter(|v| !v.is_null()) {
        if let Some(map) = marks.as_object() {
            let path = format!("{path}.popup_saved_mark");
            warn_unknown_keys(map, &["normal", "current"], &path, warnings);
            for name in ["normal", "current"] {
                if let Some(selector) = opt_string(map, name, &path, warnings) {
                    out.popup_saved_mark.insert(name.into(), selector);
                }
            }
        } else {
            warnings.push(format!("{path}.popup_saved_mark: must be an object; ignored"));
        }
    }
    if let Some(digits) = obj.get("popup_digits").filter(|v| !v.is_null()) {
        if let Some(map) = digits.as_object() {
            for (digit, states) in map {
                if !matches!(digit.as_str(), "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9") {
                    warnings.push(format!(
                        "{path}.popup_digits.{digit}: expected a digit 0..9; ignored"
                    ));
                    continue;
                }
                if let Some(state_map) = states.as_object() {
                    let mut parsed = BTreeMap::new();
                    for (state, selector) in state_map {
                        match selector {
                            Value::String(s) if !s.is_empty() => {
                                parsed.insert(state.clone(), s.clone());
                            }
                            Value::String(_) | Value::Null => {}
                            _ => warnings.push(format!(
                                "{path}.popup_digits.{digit}.{state}: must be a string; ignored"
                            )),
                        }
                    }
                    if !parsed.is_empty() {
                        out.popup_digits.insert(digit.clone(), parsed);
                    }
                } else {
                    warnings.push(format!(
                        "{path}.popup_digits.{digit}: must be an object; ignored"
                    ));
                }
            }
        } else {
            warnings.push(format!("{path}.popup_digits: must be an object; ignored"));
        }
    }
    out
}

fn parse_card_assets(
    value: &Value,
    path: &str,
    generation: Option<SaveLoadGeneration>,
    older: &mut SaveLoadOlderAssets,
    warnings: &mut Vec<String>,
) -> SaveLoadCardAssets {
    let mut out = SaveLoadCardAssets::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    warn_unknown_keys(
        obj,
        &[
            "save",
            "load",
            "nodata",
            "blank_thumbnail",
            "new_badge",
            "slot_digits",
            "timestamp_digits",
            "colon",
            "slash",
            "delete_x",
            "marker_animations",
        ],
        path,
        warnings,
    );
    if let Some(v) = obj.get("marker_animations").filter(|v| !v.is_null()) {
        let path = format!("{path}.marker_animations");
        if let Some(map) = v.as_object() {
            warn_unknown_keys(map, &["normal", "auto"], &path, warnings);
            older.marker_normal = opt_string(map, "normal", &path, warnings);
            older.marker_auto = opt_string(map, "auto", &path, warnings);
        } else {
            warnings.push(format!("{path}: must be a JSON object; ignored"));
        }
    }
    if let Some(v) = obj.get("save").filter(|v| !v.is_null()) {
        out.save = parse_selector(v, &format!("{path}.save"), warnings);
    }
    if let Some(v) = obj.get("load").filter(|v| !v.is_null()) {
        out.load = parse_selector(v, &format!("{path}.load"), warnings);
    }
    for (key, slot) in [
        ("nodata", &mut out.nodata),
        ("blank_thumbnail", &mut out.blank_thumbnail),
        ("new_badge", &mut out.new_badge),
        ("colon", &mut out.colon),
        ("slash", &mut out.slash),
    ] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            *slot = parse_variant_strings(v, &format!("{path}.{key}"), warnings);
        }
    }
    if let Some(v) = obj.get("slot_digits").filter(|v| !v.is_null()) {
        out.slot_digits =
            parse_slot_digits(v, &format!("{path}.slot_digits"), generation, warnings);
    }
    if let Some(v) = obj.get("timestamp_digits").filter(|v| !v.is_null()) {
        out.timestamp_digits =
            parse_variant_digits(v, &format!("{path}.timestamp_digits"), 10, warnings);
    }
    if let Some(v) = obj.get("delete_x").filter(|v| !v.is_null()) {
        out.delete_x = parse_variant_selectors(v, &format!("{path}.delete_x"), warnings);
    }
    out
}

fn parse_confirm_assets(
    value: &Value,
    path: &str,
    generation: Option<SaveLoadGeneration>,
    older: &mut SaveLoadOlderAssets,
    warnings: &mut Vec<String>,
) -> SaveLoadConfirmAssets {
    let mut out = SaveLoadConfirmAssets::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    warn_unknown_keys(
        obj,
        &[
            "frames",
            "buttons",
            "page_digits",
            "file_index_digits",
            "file_page_digits",
            "file_date_digits",
            "file_time_digits",
            "slash",
            "colon",
            "quick_badge",
            "auto_badge",
            "message_strips",
            "delete_prompts",
            "small_frame",
            "large_frame",
            "yes",
            "no",
            "prompt_slash",
            "ok_button",
        ],
        path,
        warnings,
    );
    older.prompt_slash = opt_string(obj, "prompt_slash", path, warnings);
    if let Some(v) = obj.get("ok_button").filter(|v| !v.is_null()) {
        older.ok_button = parse_selector(v, &format!("{path}.ok_button"), warnings);
    }
    if let Some(v) = obj.get("frames").filter(|v| !v.is_null()) {
        if let Some(map) = v.as_object() {
            warn_unknown_keys(map, &["save", "overwrite", "load"], &format!("{path}.frames"), warnings);
            out.frames.save = opt_string(map, "save", &format!("{path}.frames"), warnings);
            out.frames.overwrite =
                opt_string(map, "overwrite", &format!("{path}.frames"), warnings);
            out.frames.load = opt_string(map, "load", &format!("{path}.frames"), warnings);
        } else {
            warnings.push(format!("{path}.frames: must be an object; ignored"));
        }
    }
    out.buttons = parse_selector_map(
        obj,
        "buttons",
        path,
        Some(&["save_confirm", "save_cancel", "load_confirm", "load_cancel"]),
        warnings,
    );
    if let Some(v) = obj.get("page_digits").filter(|v| !v.is_null()) {
        match parse_string_array(v, &format!("{path}.page_digits"), 10, warnings) {
            Ok(items) => out.page_digits = items,
            Err(message) => warnings.push(format!("{message}; ignored")),
        }
    }
    if let Some(v) = obj.get("file_index_digits").filter(|v| !v.is_null()) {
        out.file_index_digits =
            parse_slot_digits(v, &format!("{path}.file_index_digits"), generation, warnings);
    }
    for (key, slot) in [
        ("file_page_digits", (&mut out.file_page_digits, 10usize)),
        ("file_date_digits", (&mut out.file_date_digits, 10)),
        ("file_time_digits", (&mut out.file_time_digits, 10)),
    ] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            *slot.0 = parse_variant_digits(v, &format!("{path}.{key}"), slot.1, warnings);
        }
    }
    for (key, slot) in [("slash", &mut out.slash), ("colon", &mut out.colon)] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            *slot = parse_variant_strings(v, &format!("{path}.{key}"), warnings);
        }
    }
    out.quick_badge = opt_string(obj, "quick_badge", path, warnings);
    out.auto_badge = opt_string(obj, "auto_badge", path, warnings);
    if let Some(v) = obj.get("message_strips").filter(|v| !v.is_null()) {
        out.message_strips = parse_optional_string_map(
            obj,
            "message_strips",
            path,
            Some(&[
                "quick_save",
                "quick_load",
                "title",
                "initial_settings",
                "exit",
                "char_select",
            ]),
            warnings,
        );
        let _ = v;
    }
    if let Some(v) = obj.get("delete_prompts").filter(|v| !v.is_null()) {
        out.delete_prompts = parse_optional_string_map(
            obj,
            "delete_prompts",
            path,
            Some(&["page_slot", "page_all", "quick_all", "auto_all"]),
            warnings,
        );
        let _ = v;
    }
    out.small_frame = opt_string(obj, "small_frame", path, warnings);
    out.large_frame = opt_string(obj, "large_frame", path, warnings);
    if let Some(v) = obj.get("yes").filter(|v| !v.is_null()) {
        out.yes = parse_selector(v, &format!("{path}.yes"), warnings);
    }
    if let Some(v) = obj.get("no").filter(|v| !v.is_null()) {
        out.no = parse_selector(v, &format!("{path}.no"), warnings);
    }
    out
}

fn parse_display_labels(value: &Value, warnings: &mut Vec<String>) -> SaveLoadDisplayLabels {
    let mut out = SaveLoadDisplayLabels::default();
    let Some(obj) = value.as_object() else {
        warnings.push("save_load.display_labels: must be a JSON object; ignored".into());
        return out;
    };
    warn_unknown_keys(
        obj,
        &[
            "save", "load", "normal", "quick", "auto", "confirm", "cancel", "delete", "yes",
            "no", "error", "page",
        ],
        "save_load.display_labels",
        warnings,
    );
    for key in [
        "save", "load", "normal", "quick", "auto", "confirm", "cancel", "delete", "yes", "no",
        "error", "page",
    ] {
        match obj.get(key) {
            None | Some(Value::Null) => {}
            Some(Value::String(s)) => {
                out.explicit.insert(key.to_string(), s.clone());
                match key {
                    "save" => out.save = s.clone(),
                    "load" => out.load = s.clone(),
                    "normal" => out.normal = s.clone(),
                    "quick" => out.quick = s.clone(),
                    "auto" => out.auto = s.clone(),
                    "confirm" => out.confirm = s.clone(),
                    "cancel" => out.cancel = s.clone(),
                    "delete" => out.delete = s.clone(),
                    "yes" => out.yes = s.clone(),
                    "no" => out.no = s.clone(),
                    "error" => out.error = s.clone(),
                    "page" => out.page = s.clone(),
                    _ => {}
                }
            }
            Some(_) => warnings.push(format!(
                "save_load.display_labels.{key}: must be a string; ignored"
            )),
        }
    }
    out
}

fn parse_save_load_config(value: &Value, warnings: &mut Vec<String>) -> SaveLoadConfigPack {
    let mut out = SaveLoadConfigPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push("save_load_config: must be a JSON object; ignored".into());
        return out;
    };
    warn_unknown_keys(
        obj,
        &[
            "ui_state_in_slot_app",
            "new_flag_key",
            "reset_new_on",
            "percentage_rounding",
        ],
        "save_load_config",
        warnings,
    );
    match obj.get("ui_state_in_slot_app") {
        None | Some(Value::Null) => {}
        Some(Value::Bool(v)) => out.ui_state_in_slot_app = *v,
        Some(_) => warnings.push(
            "save_load_config.ui_state_in_slot_app: must be a boolean; using default true".into(),
        ),
    }
    match obj.get("new_flag_key") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if !s.trim().is_empty() => out.new_flag_key = s.trim().to_string(),
        Some(_) => warnings.push(
            "save_load_config.new_flag_key: must be a non-empty string; using default is_new"
                .into(),
        ),
    }
    match obj.get("reset_new_on") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s == "load" => out.reset_new_on = NewFlagResetPolicy::Load,
        Some(Value::String(s)) if s == "view" => out.reset_new_on = NewFlagResetPolicy::View,
        Some(Value::String(s)) if s == "never" => out.reset_new_on = NewFlagResetPolicy::Never,
        Some(_) => warnings.push(
            "save_load_config.reset_new_on: expected load|view|never; using default load".into(),
        ),
    }
    match obj.get("percentage_rounding") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s == "floor" => {
            out.percentage_rounding = PercentageRoundingPolicy::Floor
        }
        Some(Value::String(s)) if s == "round" => {
            out.percentage_rounding = PercentageRoundingPolicy::Round
        }
        Some(_) => warnings.push(
            "save_load_config.percentage_rounding: expected floor|round; using default floor"
                .into(),
        ),
    }
    out
}

// ---------------------------------------------------------------------------
// Gallery section

fn parse_pair_list(value: &Value, path: &str) -> std::result::Result<Vec<[i32; 2]>, String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{path} must be an array of [x, y] pairs"));
    };
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        out.push(parse_pair(item, &format!("{path}[{index}]"))?);
    }
    Ok(out)
}

fn parse_fixed_i32_array<const N: usize>(
    value: &Value,
    path: &str,
) -> std::result::Result<[i32; N], String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{path} must be an array of {N} integers"));
    };
    if items.len() != N {
        return Err(format!(
            "{path} must contain exactly {N} integers, got {}",
            items.len()
        ));
    }
    let mut out = [0i32; N];
    for (index, item) in items.iter().enumerate() {
        out[index] = item
            .as_i64()
            .and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| format!("{path}[{index}] must be a 32-bit integer"))?;
    }
    Ok(out)
}

fn parse_gallery_section(value: &Value, warnings: &mut Vec<String>) -> GalleryPack {
    let mut out = GalleryPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push("gallery: must be a JSON object; using defaults".into());
        return out;
    };
    warn_unknown_keys(obj, &["common", "cg", "scene", "config"], "gallery", warnings);
    if let Some(common) = obj.get("common").filter(|v| !v.is_null()) {
        out.common = parse_gallery_common(common, warnings);
    }
    if let Some(cg) = obj.get("cg").filter(|v| !v.is_null()) {
        out.cg = parse_gallery_screen_pack(cg, "gallery.cg", true, warnings);
    }
    if let Some(scene) = obj.get("scene").filter(|v| !v.is_null()) {
        out.scene = parse_gallery_screen_pack(scene, "gallery.scene", false, warnings);
    }
    if let Some(config) = obj.get("config").filter(|v| !v.is_null()) {
        out.config = parse_gallery_config(config, warnings);
    }
    out
}

fn parse_gallery_common(value: &Value, warnings: &mut Vec<String>) -> GalleryCommonPack {
    let mut out = GalleryCommonPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push("gallery.common: must be a JSON object; using defaults".into());
        return out;
    };
    warn_unknown_keys(obj, &["layout", "assets"], "gallery.common", warnings);
    if let Some(layout) = obj.get("layout").filter(|v| !v.is_null()) {
        out.layout = parse_gallery_layout(layout, warnings);
    }
    if let Some(assets) = obj.get("assets").filter(|v| !v.is_null()) {
        out.assets = parse_gallery_common_assets(assets, warnings);
    }
    out
}

fn parse_gallery_layout(value: &Value, warnings: &mut Vec<String>) -> GalleryLayout {
    let mut out = GalleryLayout::default();
    let Some(obj) = value.as_object() else {
        warnings.push("gallery.common.layout: must be a JSON object; using defaults".into());
        return out;
    };
    let path = "gallery.common.layout";
    warn_unknown_keys(
        obj,
        &[
            "cell_origins",
            "cell_size",
            "cell_inner_rect",
            "selector_positions",
            "selector_page_size",
            "selector_page_prev_rect",
            "selector_page_next_rect",
            "counter_anchors",
            "recovery_digit_positions",
            "switch_positions",
        ],
        path,
        warnings,
    );
    if let Some(v) = obj.get("cell_origins").filter(|v| !v.is_null()) {
        match parse_pair_array::<9>(v, &format!("{path}.cell_origins")) {
            Ok(pairs) => out.cell_origins = pairs,
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    if let Some(v) = obj.get("cell_size").filter(|v| !v.is_null()) {
        match parse_pair(v, &format!("{path}.cell_size")) {
            Ok([w, h]) if w > 0 && h > 0 => out.cell_size = [w, h],
            Ok(_) => warnings.push(format!(
                "{path}.cell_size: dimensions must be positive; using defaults"
            )),
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    if let Some(v) = obj.get("cell_inner_rect").filter(|v| !v.is_null()) {
        match parse_rect_value(v, &format!("{path}.cell_inner_rect")) {
            Ok(rect) => out.cell_inner_rect = rect,
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    let mut selector_positions_supplied = false;
    if let Some(v) = obj.get("selector_positions").filter(|v| !v.is_null()) {
        match parse_pair_list(v, &format!("{path}.selector_positions")) {
            Ok(pairs) if !pairs.is_empty() => {
                out.selector_positions = pairs;
                selector_positions_supplied = true;
            }
            Ok(_) => warnings.push(format!(
                "{path}.selector_positions: must be a non-empty list; using defaults"
            )),
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    let page_size_present = obj
        .get("selector_page_size")
        .is_some_and(|v| !v.is_null());
    if page_size_present {
        out.selector_page_size = parse_positive_usize(
            obj,
            "selector_page_size",
            path,
            out.selector_positions.len().max(1),
            warnings,
        );
    } else if selector_positions_supplied {
        out.selector_page_size = out.selector_positions.len().max(1);
    }
    if out.selector_positions.len() < out.selector_page_size {
        warnings.push(format!(
            "{path}.selector_page_size ({}) exceeds selector_positions ({}); using {}",
            out.selector_page_size,
            out.selector_positions.len(),
            out.selector_positions.len().max(1)
        ));
        out.selector_page_size = out.selector_positions.len().max(1);
    }
    for (key, slot) in [
        ("selector_page_prev_rect", &mut out.selector_page_prev_rect),
        ("selector_page_next_rect", &mut out.selector_page_next_rect),
    ] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            match parse_rect_value(v, &format!("{path}.{key}")) {
                Ok(rect) => *slot = rect,
                Err(message) => warnings.push(format!("{message}; using defaults")),
            }
        }
    }
    if let Some(v) = obj.get("counter_anchors").filter(|v| !v.is_null()) {
        out.counter_anchors = parse_gallery_counter_anchors(v, warnings);
    }
    if let Some(v) = obj.get("recovery_digit_positions").filter(|v| !v.is_null()) {
        match parse_pair_array::<3>(v, &format!("{path}.recovery_digit_positions")) {
            Ok(pairs) => out.recovery_digit_positions = pairs,
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    if let Some(v) = obj.get("switch_positions").filter(|v| !v.is_null()) {
        match parse_pair_array::<3>(v, &format!("{path}.switch_positions")) {
            Ok(pairs) => out.switch_positions = pairs,
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    out
}

fn parse_gallery_counter_anchors(
    value: &Value,
    warnings: &mut Vec<String>,
) -> GalleryCounterAnchors {
    let mut out = GalleryCounterAnchors::default();
    let Some(obj) = value.as_object() else {
        warnings.push("gallery.common.layout.counter_anchors: must be a JSON object; using defaults".into());
        return out;
    };
    let path = "gallery.common.layout.counter_anchors";
    warn_unknown_keys(
        obj,
        &["numerator_x", "denominator_x", "slash_xy", "rows_y"],
        path,
        warnings,
    );
    for (key, slot) in [
        ("numerator_x", &mut out.numerator_x),
        ("denominator_x", &mut out.denominator_x),
        ("rows_y", &mut out.rows_y),
    ] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            match parse_fixed_i32_array::<3>(v, &format!("{path}.{key}")) {
                Ok(values) => *slot = values,
                Err(message) => warnings.push(format!("{message}; using defaults")),
            }
        }
    }
    if let Some(v) = obj.get("slash_xy").filter(|v| !v.is_null()) {
        match parse_pair_list(v, &format!("{path}.slash_xy")) {
            Ok(pairs) if !pairs.is_empty() => out.slash_xy = pairs,
            Ok(_) => warnings.push(format!(
                "{path}.slash_xy: must be a non-empty list; using defaults"
            )),
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    out
}

fn parse_gallery_string_array(
    value: &Value,
    path: &str,
    expected_len: usize,
    warnings: &mut Vec<String>,
) -> Vec<Option<String>> {
    match parse_string_array(value, path, expected_len, warnings) {
        Ok(items) => items,
        Err(message) => {
            warnings.push(format!("{message}; ignored"));
            Vec::new()
        }
    }
}

fn parse_gallery_common_assets(value: &Value, warnings: &mut Vec<String>) -> GalleryCommonAssets {
    let mut out = GalleryCommonAssets::default();
    let Some(obj) = value.as_object() else {
        warnings.push("gallery.common.assets: must be a JSON object; ignored".into());
        return out;
    };
    let path = "gallery.common.assets";
    warn_unknown_keys(
        obj,
        &[
            "state_position",
            "state_separator",
            "state_tokens",
            "cell_frame",
            "counter_digits",
            "counter_slash",
            "page_indicators",
            "page_prev",
            "page_next",
            "recovery_digits",
            "selector_page_prev",
            "selector_page_next",
            "switch_buttons",
            "selector_state_tokens",
        ],
        path,
        warnings,
    );
    match obj.get("state_position") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s == "suffix" => out.state_position = StatePosition::Suffix,
        Some(Value::String(s)) if s == "prefix" => out.state_position = StatePosition::Prefix,
        Some(_) => warnings.push(format!(
            "{path}.state_position: expected \"suffix\" or \"prefix\"; using suffix"
        )),
    }
    match obj.get("state_separator") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) => out.state_separator = s.clone(),
        Some(_) => warnings.push(format!("{path}.state_separator: must be a string; ignored")),
    }
    if let Some(v) = obj.get("state_tokens").filter(|v| !v.is_null()) {
        out.state_tokens = parse_state_map(v, &format!("{path}.state_tokens"), warnings);
    }
    if let Some(v) = obj.get("selector_state_tokens").filter(|v| !v.is_null()) {
        out.selector_state_tokens =
            parse_state_map(v, &format!("{path}.selector_state_tokens"), warnings);
    }
    if let Some(v) = obj.get("cell_frame").filter(|v| !v.is_null()) {
        if let Some(map) = v.as_object() {
            warn_unknown_keys(
                map,
                &["normal", "hover", "click"],
                &format!("{path}.cell_frame"),
                warnings,
            );
            for (key, val) in map {
                if !matches!(key.as_str(), "normal" | "hover" | "click") {
                    continue;
                }
                match val {
                    Value::String(s) if !s.is_empty() => {
                        out.cell_frame.insert(key.clone(), s.clone());
                    }
                    Value::String(_) | Value::Null => {}
                    _ => warnings.push(format!(
                        "{path}.cell_frame.{key}: must be a string; ignored"
                    )),
                }
            }
        } else {
            warnings.push(format!("{path}.cell_frame: must be an object; ignored"));
        }
    }
    if let Some(v) = obj.get("counter_digits").filter(|v| !v.is_null()) {
        out.counter_digits = parse_gallery_string_array(v, &format!("{path}.counter_digits"), 10, warnings);
    }
    out.counter_slash = opt_string(obj, "counter_slash", path, warnings);
    if let Some(v) = obj.get("page_indicators").filter(|v| !v.is_null()) {
        out.page_indicators = parse_gallery_string_array(v, &format!("{path}.page_indicators"), 3, warnings);
    }
    for (key, slot) in [
        ("page_prev", &mut out.page_prev),
        ("page_next", &mut out.page_next),
        ("selector_page_prev", &mut out.selector_page_prev),
        ("selector_page_next", &mut out.selector_page_next),
    ] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            *slot = parse_selector(v, &format!("{path}.{key}"), warnings);
        }
    }
    if let Some(v) = obj.get("recovery_digits").filter(|v| !v.is_null()) {
        out.recovery_digits = parse_gallery_string_array(v, &format!("{path}.recovery_digits"), 10, warnings);
    }
    if let Some(v) = obj.get("switch_buttons").filter(|v| !v.is_null()) {
        if let Some(map) = v.as_object() {
            warn_unknown_keys(
                map,
                &["cg", "scene", "music", "title"],
                &format!("{path}.switch_buttons"),
                warnings,
            );
            for role in ["cg", "scene", "music", "title"] {
                if let Some(sel) = map.get(role).filter(|v| !v.is_null()) {
                    out.switch_buttons.insert(
                        role.to_string(),
                        parse_selector(sel, &format!("{path}.switch_buttons.{role}"), warnings),
                    );
                }
            }
        } else {
            warnings.push(format!("{path}.switch_buttons: must be an object; ignored"));
        }
    }
    out
}

fn parse_gallery_screen_pack(
    value: &Value,
    path: &str,
    allow_detail: bool,
    warnings: &mut Vec<String>,
) -> GalleryScreenPack {
    let mut out = GalleryScreenPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    if allow_detail {
        warn_unknown_keys(
            obj,
            &[
                "group_bases",
                "selector_images",
                "thumbnail_selector",
                "cell_overlays",
                "detail",
            ],
            path,
            warnings,
        );
    } else {
        warn_unknown_keys(
            obj,
            &[
                "group_bases",
                "selector_images",
                "thumbnail_selector",
                "cell_overlays",
            ],
            path,
            warnings,
        );
    }
    if let Some(v) = obj.get("group_bases").filter(|v| !v.is_null()) {
        if let Some(map) = v.as_object() {
            for (group, sel) in map {
                match sel {
                    Value::String(s) if !s.is_empty() => {
                        out.group_bases.insert(group.clone(), s.clone());
                    }
                    Value::String(_) | Value::Null => {}
                    _ => warnings.push(format!(
                        "{path}.group_bases.{group}: must be a string; ignored"
                    )),
                }
            }
        } else {
            warnings.push(format!("{path}.group_bases: must be an object; ignored"));
        }
    }
    if let Some(v) = obj.get("selector_images").filter(|v| !v.is_null()) {
        out.selector_images = parse_selector_map(
            obj,
            "selector_images",
            path,
            None,
            warnings,
        );
        let _ = v;
    }
    if let Some(v) = obj.get("thumbnail_selector").filter(|v| !v.is_null()) {
        if let Some(map) = v.as_object() {
            for (key, sel) in map {
                match sel {
                    Value::String(s) if !s.is_empty() => {
                        out.thumbnail_selector.insert(key.clone(), s.clone());
                    }
                    Value::String(_) | Value::Null => {}
                    _ => warnings.push(format!(
                        "{path}.thumbnail_selector.{key}: must be a string; ignored"
                    )),
                }
            }
        } else {
            warnings.push(format!("{path}.thumbnail_selector: must be an object; ignored"));
        }
    }
    if let Some(v) = obj.get("cell_overlays").filter(|v| !v.is_null()) {
        if let Some(map) = v.as_object() {
            for (key, overlay) in map {
                let Some(overlay_obj) = overlay.as_object() else {
                    warnings.push(format!(
                        "{path}.cell_overlays.{key}: must be an object; ignored"
                    ));
                    continue;
                };
                let overlay_path = format!("{path}.cell_overlays.{key}");
                warn_unknown_keys(overlay_obj, &["normal", "click", "focus"], &overlay_path, warnings);
                let mut spec = GalleryCellOverlaySpec::default();
                for (state, slot) in [
                    ("normal", &mut spec.normal),
                    ("click", &mut spec.click),
                    ("focus", &mut spec.focus),
                ] {
                    *slot = opt_string(overlay_obj, state, &overlay_path, warnings);
                }
                out.cell_overlays.insert(key.clone(), spec);
            }
        } else {
            warnings.push(format!("{path}.cell_overlays: must be an object; ignored"));
        }
    }
    if allow_detail {
        if let Some(v) = obj.get("detail").filter(|v| !v.is_null()) {
            out.detail = parse_gallery_detail(v, warnings);
        }
    }
    out
}

fn parse_gallery_detail(value: &Value, warnings: &mut Vec<String>) -> GalleryDetailPack {
    let mut out = GalleryDetailPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push("gallery.cg.detail: must be a JSON object; ignored".into());
        return out;
    };
    let path = "gallery.cg.detail";
    warn_unknown_keys(
        obj,
        &[
            "panel",
            "bottom_bar",
            "page_prev",
            "page_next",
            "diff_prev",
            "diff_next",
            "frame_toggle",
            "hide_ui",
            "back",
            "value_digits",
            "value_digits_off",
            "value_button",
            "layout",
        ],
        path,
        warnings,
    );
    if let Some(v) = obj.get("layout").filter(|v| !v.is_null()) {
        out.layout = Box::new(parse_gallery_detail_layout(v, warnings));
    }
    out.panel = opt_string(obj, "panel", path, warnings);
    out.bottom_bar = opt_string(obj, "bottom_bar", path, warnings);
    for (key, slot) in [
        ("page_prev", &mut out.page_prev),
        ("page_next", &mut out.page_next),
        ("diff_prev", &mut out.diff_prev),
        ("diff_next", &mut out.diff_next),
        ("frame_toggle", &mut out.frame_toggle),
        ("hide_ui", &mut out.hide_ui),
        ("back", &mut out.back),
        ("value_button", &mut out.value_button),
    ] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            *slot = parse_selector(v, &format!("{path}.{key}"), warnings);
        }
    }
    for (key, slot) in [
        ("value_digits", &mut out.value_digits),
        ("value_digits_off", &mut out.value_digits_off),
    ] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            *slot = parse_gallery_string_array(v, &format!("{path}.{key}"), 10, warnings);
        }
    }
    out
}

fn parse_gallery_detail_layout(
    value: &Value,
    warnings: &mut Vec<String>,
) -> GalleryDetailLayout {
    let mut out = GalleryDetailLayout::default();
    let path = "gallery.cg.detail.layout";
    let Some(obj) = value.as_object() else {
        warnings.push(format!(
            "gallery.detail_layout_invalid: {path} must be a JSON object; ignored"
        ));
        return out;
    };
    warn_unknown_keys(
        obj,
        &[
            "panel",
            "bottom_bar",
            "page_prev",
            "page_next",
            "diff_prev",
            "diff_next",
            "frame_toggle",
            "hide_ui",
            "back",
            "value_button",
            "value_digit_rect",
            "value_digit_pitch",
        ],
        path,
        warnings,
    );
    const ROLES: [&str; 10] = [
        "panel",
        "bottom_bar",
        "page_prev",
        "page_next",
        "diff_prev",
        "diff_next",
        "frame_toggle",
        "hide_ui",
        "back",
        "value_button",
    ];
    const STATES: [&str; 11] = [
        "normal", "hover", "click", "range", "play", "off", "on", "target",
        "active", "inactive", "pressed",
    ];
    for (role, val) in obj {
        if role == "value_digit_rect" || role == "value_digit_pitch" {
            continue;
        }
        if !ROLES.contains(&role.as_str()) {
            warnings.push(format!(
                "gallery.detail_layout_invalid: {path}.{role}: unknown detail layout role ignored"
            ));
            continue;
        }
        if val.is_null() {
            continue;
        }
        if val.is_array() {
            let field = format!("{path}.{role}");
            match parse_rect_value(val, &field) {
                Ok(rect) => {
                    out.role_rects.insert(role.clone(), rect);
                }
                Err(message) => warnings.push(format!(
                    "gallery.detail_layout_invalid: {message}; ignored"
                )),
            }
        } else if let Some(state_map) = val.as_object() {
            for (state, rect_val) in state_map {
                if !STATES.contains(&state.as_str()) {
                    warnings.push(format!(
                        "gallery.detail_layout_invalid: {path}.{role}.{state}: unknown detail layout state ignored"
                    ));
                    continue;
                }
                if rect_val.is_null() {
                    continue;
                }
                let field = format!("{path}.{role}.{state}");
                match parse_rect_value(rect_val, &field) {
                    Ok(rect) => {
                        out.state_rects
                            .insert(format!("{role}.{state}"), rect);
                    }
                    Err(message) => warnings.push(format!(
                        "gallery.detail_layout_invalid: {message}; ignored"
                    )),
                }
            }
        } else {
            warnings.push(format!(
                "gallery.detail_layout_invalid: {path}.{role} must be a rectangle or state object; ignored"
            ));
        }
    }
    if let Some(v) = obj.get("value_digit_rect").filter(|v| !v.is_null()) {
        let field = format!("{path}.value_digit_rect");
        match parse_rect_value(v, &field) {
            Ok(rect) => out.value_digit_rect = rect,
            Err(message) => warnings.push(format!(
                "gallery.detail_layout_invalid: {message}; using default"
            )),
        }
    }
    if let Some(v) = obj.get("value_digit_pitch").filter(|v| !v.is_null()) {
        match v.as_i64().and_then(|n| i32::try_from(n).ok()) {
            Some(pitch) if pitch > 0 => out.value_digit_pitch = pitch,
            _ => warnings.push(format!(
                "gallery.detail_layout_invalid: {path}.value_digit_pitch must be a positive integer; using default 28"
            )),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Music gallery section parser

fn parse_music_section(value: &Value, warnings: &mut Vec<String>) -> MusicPack {
    let mut out = MusicPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push("music: must be a JSON object; using defaults".into());
        return out;
    };
    warn_unknown_keys(obj, &["layout", "assets", "tracks", "display_labels"], "music", warnings);
    if let Some(layout) = obj.get("layout").filter(|v| !v.is_null()) {
        out.layout = parse_music_layout(layout, warnings);
    }
    if let Some(assets) = obj.get("assets").filter(|v| !v.is_null()) {
        out.assets = parse_music_assets(assets, warnings);
    }
    if let Some(tracks) = obj.get("tracks").filter(|v| !v.is_null()) {
        out.tracks = parse_music_tracks(tracks, warnings);
    }
    if let Some(labels) = obj.get("display_labels").filter(|v| !v.is_null()) {
        out.display_labels = parse_music_display_labels(labels, warnings);
    }
    out
}

fn parse_music_layout(value: &Value, warnings: &mut Vec<String>) -> MusicLayout {
    let mut out = MusicLayout::default();
    let Some(obj) = value.as_object() else {
        warnings.push("music.layout: must be a JSON object; using defaults".into());
        return out;
    };
    let path = "music.layout";
    warn_unknown_keys(
        obj,
        &[
            "row_origins",
            "row_size",
            "icon_rect",
            "play_icon_rects",
            "title_overlay_rect",
            "switch_positions",
        ],
        path,
        warnings,
    );
    if let Some(v) = obj.get("row_origins").filter(|v| !v.is_null()) {
        match parse_pair_list(v, &format!("{path}.row_origins")) {
            Ok(pairs) if !pairs.is_empty() => out.row_origins = pairs,
            Ok(_) => warnings.push(format!("{path}.row_origins: must be a non-empty list; using defaults")),
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    if let Some(v) = obj.get("row_size").filter(|v| !v.is_null()) {
        match parse_pair(v, &format!("{path}.row_size")) {
            Ok([w, h]) if w > 0 && h > 0 => out.row_size = [w, h],
            Ok(_) => warnings.push(format!("{path}.row_size: dimensions must be positive; using defaults")),
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    for (key, slot) in [
        ("icon_rect", &mut out.icon_rect),
        ("title_overlay_rect", &mut out.title_overlay_rect),
    ] {
        if let Some(v) = obj.get(key).filter(|v| !v.is_null()) {
            match parse_rect_value(v, &format!("{path}.{key}")) {
                Ok(rect) => *slot = rect,
                Err(message) => warnings.push(format!("{message}; using defaults")),
            }
        }
    }
    if let Some(v) = obj.get("play_icon_rects").filter(|v| !v.is_null()) {
        let field = format!("{path}.play_icon_rects");
        if let Some(map) = v.as_object() {
            for (family, val) in map {
                if family != "off" && family != "on" {
                    warnings.push(format!(
                        "{field}.{family}: unknown play icon family ignored"
                    ));
                    continue;
                }
                if val.is_null() {
                    continue;
                }
                match parse_rect_value(val, &format!("{field}.{family}")) {
                    Ok(rect) => {
                        out.play_icon_rects.insert(family.clone(), rect);
                    }
                    Err(message) => warnings.push(format!(
                        "music.play_icon_rect_invalid: {message}; using fallback for this family"
                    )),
                }
            }
        } else {
            warnings.push(format!(
                "music.play_icon_rect_invalid: {field} must be an object; ignored"
            ));
        }
    }
    if let Some(v) = obj.get("switch_positions").filter(|v| !v.is_null()) {
        match parse_pair_array::<3>(v, &format!("{path}.switch_positions")) {
            Ok(pairs) => out.switch_positions = pairs,
            Err(message) => warnings.push(format!("{message}; using defaults")),
        }
    }
    out
}

fn parse_music_assets(value: &Value, warnings: &mut Vec<String>) -> MusicAssetsPack {
    let mut out = MusicAssetsPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push("music.assets: must be a JSON object; ignored".into());
        return out;
    };
    let path = "music.assets";
    warn_unknown_keys(
        obj,
        &[
            "base",
            "title_overlay",
            "row_frame",
            "selection_range",
            "play_icons",
            "switch_buttons",
            "row_states",
        ],
        path,
        warnings,
    );
    for (key, slot) in [
        ("base", &mut out.base),
        ("title_overlay", &mut out.title_overlay),
        ("row_frame", &mut out.row_frame),
        ("selection_range", &mut out.selection_range),
    ] {
        *slot = opt_string(obj, key, path, warnings);
    }
    if let Some(v) = obj.get("play_icons").filter(|v| !v.is_null()) {
        if let Some(map) = v.as_object() {
            warn_unknown_keys(map, &["off", "on"], &format!("{path}.play_icons"), warnings);
            if let Some(sel) = map.get("off").filter(|v| !v.is_null()) {
                out.play_icons_off =
                    parse_selector(sel, &format!("{path}.play_icons.off"), warnings);
            }
            if let Some(sel) = map.get("on").filter(|v| !v.is_null()) {
                out.play_icons_on = parse_selector(sel, &format!("{path}.play_icons.on"), warnings);
            }
        } else {
            warnings.push(format!("{path}.play_icons: must be an object; ignored"));
        }
    }
    if let Some(v) = obj.get("switch_buttons").filter(|v| !v.is_null()) {
        if let Some(map) = v.as_object() {
            warn_unknown_keys(
                map,
                &["cg", "scene", "title"],
                &format!("{path}.switch_buttons"),
                warnings,
            );
            for role in ["cg", "scene", "title"] {
                if let Some(sel) = map.get(role).filter(|v| !v.is_null()) {
                    out.switch_buttons.insert(
                        role.to_string(),
                        parse_selector(sel, &format!("{path}.switch_buttons.{role}"), warnings),
                    );
                }
            }
        } else {
            warnings.push(format!("{path}.switch_buttons: must be an object; ignored"));
        }
    }
    if let Some(v) = obj.get("row_states").filter(|v| !v.is_null()) {
        let field = format!("{path}.row_states");
        let Some(items) = v.as_array() else {
            warnings.push(format!(
                "music.row_states_invalid: {field} must be an array; normal rendering used"
            ));
            return out;
        };
        if items.is_empty() {
            warnings.push(format!(
                "music.row_states_empty: {field} is empty; normal rendering used"
            ));
            return out;
        }
        out.row_states_mode = true;
        for (index, item) in items.iter().enumerate() {
            let item_path = format!("{field}[{index}]");
            let mut slot = MusicRowStatePack::default();
            let Some(map) = item.as_object() else {
                warnings.push(format!(
                    "{item_path}: must be an object; leaving slot empty"
                ));
                out.row_states.push(slot);
                continue;
            };
            for (key, val) in map {
                let target = match key.as_str() {
                    "hover" => &mut slot.hover,
                    "click" => &mut slot.click,
                    "play" => &mut slot.play,
                    "hover_alternate" => &mut slot.hover_alternate,
                    _ => {
                        warnings.push(format!(
                            "{item_path}.{key}: unknown row state key ignored"
                        ));
                        continue;
                    }
                };
                match val {
                    Value::String(s) if !s.trim().is_empty() => {
                        *target = Some(s.clone());
                    }
                    Value::String(_) | Value::Null => {
                        warnings.push(format!(
                            "{item_path}.{key}: must be a non-empty selector string; ignored"
                        ));
                    }
                    _ => warnings.push(format!(
                        "{item_path}.{key}: must be a non-empty selector string; ignored"
                    )),
                }
            }
            out.row_states.push(slot);
        }
    }
    out
}

fn parse_music_tracks(value: &Value, warnings: &mut Vec<String>) -> Vec<MusicTrackPack> {
    let Some(items) = value.as_array() else {
        warnings.push("music.tracks: must be an array; ignored".into());
        return Vec::new();
    };
    let mut out = Vec::new();
    for (position, item) in items.iter().enumerate() {
        let path = format!("music.tracks[{position}]");
        let Some(obj) = item.as_object() else {
            warnings.push(format!(
                "music.track_invalid: {path}: must be a JSON object; placeholder row kept"
            ));
            out.push(MusicTrackPack {
                invalid: true,
                ..MusicTrackPack::default()
            });
            continue;
        };
        warn_unknown_keys(obj, &["index", "bgm_ref", "label"], &path, warnings);
        let index = match obj.get("index") {
            None | Some(Value::Null) => None,
            Some(Value::Number(n)) => match n.as_u64() {
                Some(v) if v <= usize::MAX as u64 => {
                    if v as usize != position {
                        warnings.push(format!(
                            "{path}.index: value {v} does not match array position {position}; position controls pairing"
                        ));
                    }
                    Some(v as usize)
                }
                _ => {
                    warnings.push(format!("{path}.index: must be a non-negative integer; ignored"));
                    None
                }
            },
            Some(_) => {
                warnings.push(format!("{path}.index: must be a non-negative integer; ignored"));
                None
            }
        };
        let mut invalid = false;
        let bgm_ref = match obj.get("bgm_ref") {
            None | Some(Value::Null) => {
                invalid = true;
                warnings.push(format!(
                    "music.track_invalid: {path}.bgm_ref is missing; placeholder row kept"
                ));
                String::new()
            }
            Some(Value::String(s)) if !s.trim().is_empty() => s.clone(),
            Some(Value::String(_)) => {
                invalid = true;
                warnings.push(format!(
                    "music.track_invalid: {path}.bgm_ref is empty; placeholder row kept"
                ));
                String::new()
            }
            Some(_) => {
                invalid = true;
                warnings.push(format!(
                    "music.track_invalid: {path}.bgm_ref: must be a string; placeholder row kept"
                ));
                String::new()
            }
        };
        let label = match obj.get("label") {
            None | Some(Value::Null) => String::new(),
            Some(Value::String(s)) => s.clone(),
            Some(_) => {
                warnings.push(format!("{path}.label: must be a string; ignored"));
                String::new()
            }
        };
        out.push(MusicTrackPack {
            index,
            bgm_ref,
            label,
            invalid,
        });
    }
    out
}

fn parse_music_display_labels(value: &Value, warnings: &mut Vec<String>) -> MusicDisplayLabelsPack {
    let mut out = MusicDisplayLabelsPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push("music.display_labels: must be a JSON object; ignored".into());
        return out;
    };
    let path = "music.display_labels";
    warn_unknown_keys(obj, &["title", "play", "stop"], path, warnings);
    if let Some(s) = opt_string(obj, "title", path, warnings) {
        out.title = s;
    }
    if let Some(s) = opt_string(obj, "play", path, warnings) {
        out.play = s;
    }
    if let Some(s) = opt_string(obj, "stop", path, warnings) {
        out.stop = s;
    }
    out
}

fn parse_gallery_config(value: &Value, warnings: &mut Vec<String>) -> GalleryConfigPack {
    let mut out = GalleryConfigPack::default();
    let Some(obj) = value.as_object() else {
        warnings.push("gallery.config: must be a JSON object; ignored".into());
        return out;
    };
    let path = "gallery.config";
    warn_unknown_keys(
        obj,
        &["unlocks_key", "unlock_update_policy", "bgm_ref"],
        path,
        warnings,
    );
    match obj.get("bgm_ref") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if !s.trim().is_empty() => {
            out.bgm_ref = Some(s.trim().to_string());
        }
        Some(_) => warnings.push(format!(
            "{path}.bgm_ref: must be a non-empty string; ignored"
        )),
    }
    match obj.get("unlocks_key") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if !s.trim().is_empty() => {
            out.unlocks_key = s.trim().to_string();
        }
        Some(_) => warnings.push(format!(
            "{path}.unlocks_key: must be a non-empty string; using default gallery_unlocks"
        )),
    }
    match obj.get("unlock_update_policy") {
        None | Some(Value::Null) => {}
        Some(Value::String(s)) if s == "on_display" => {
            out.unlock_update_policy = UnlockUpdatePolicy::OnDisplay
        }
        Some(Value::String(s)) if s == "on_replay" => {
            out.unlock_update_policy = UnlockUpdatePolicy::OnReplay
        }
        Some(Value::String(s)) if s == "explicit" => {
            out.unlock_update_policy = UnlockUpdatePolicy::Explicit
        }
        Some(_) => warnings.push(format!(
            "{path}.unlock_update_policy: expected on_display|on_replay|explicit; using default on_display"
        )),
    }
    out
}
