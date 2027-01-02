//! Engine-side translated UI label overlay for the title menu and
//! character-name dialog (clean-room native extension).
//!
//! Implements pack/runtime overlay configuration, label-source precedence,
//! deterministic runtime cleaning of baked label regions and single-line
//! translated label drawing using the existing text renderer (or the 5x7
//! fallback). No title-specific artwork, stems, labels or pixel values are
//! embedded here; all geometry comes from the role contract.

use std::collections::BTreeMap;
use std::path::Path;
use std::rc::Rc;

use serde_json::Value;

use crate::alp::Image;
use crate::binary::Diagnostic;
use crate::fonts::TextRenderer;
use crate::render::FrameBuffer;
use crate::selection_buttons;
use crate::ui::{Rect, scaled_rect};

pub const UI_TITLE_ROLES: [&str; 6] = ["start", "continue", "cg", "scene", "music", "exit"];
pub const UI_NAME_DIALOG_ROLES: [&str; 9] = [
    "heading",
    "family",
    "given",
    "show_next",
    "yes",
    "no",
    "reset",
    "confirm",
    "close",
];

pub const TITLE_OVERLAY_BUILTIN_LABELS: [(&str, &str); 6] = [
    ("start", "Start"),
    ("continue", "Continue"),
    ("cg", "CG Gallery"),
    ("scene", "Scene Gallery"),
    ("music", "Music Gallery"),
    ("exit", "Exit"),
];

pub const NAME_DIALOG_OVERLAY_BUILTIN_LABELS: [(&str, &str); 9] = [
    ("heading", "Enter your name"),
    ("family", "Last name"),
    ("given", "First name"),
    ("show_next", "Show this dialog next time"),
    ("yes", "Yes"),
    ("no", "No"),
    ("reset", "Defaults"),
    ("confirm", "Confirm"),
    ("close", "Close"),
];

pub const LIKABILITY_OVERLAY_ROLES: [&str; 34] = [
    "overview_heading",
    "item_heading",
    "memo_heading",
    "important_heading",
    "collection_heading",
    "other_heading",
    "detail_heading",
    "return",
    "close",
    "name_label",
    "occupation_label",
    "age_label",
    "name_value",
    "occupation_value",
    "age_value",
    "card_base_prose",
    "card_prose",
    "tab_0",
    "tab_1",
    "tab_2",
    "tab_3",
    "tab_4",
    "gauge_label_0",
    "gauge_label_1",
    "gauge_label_2",
    "gauge_label_3",
    "gauge_label_4",
    "gauge_label_5",
    "gauge_label_6",
    "gauge_label_7",
    "important_row_0",
    "important_row_1",
    "important_row_2",
    "important_row_3",
];

/// Built-in English defaults exist only for safe generic labels. Title-specific
/// content, tabs, values, gauge labels, prose and `return` have no defaults.
pub const LIKABILITY_OVERLAY_BUILTIN_LABELS: [(&str, &str); 10] = [
    ("overview_heading", "Status"),
    ("item_heading", "Item"),
    ("memo_heading", "Memo"),
    ("important_heading", "Important Info"),
    ("collection_heading", "Collection"),
    ("other_heading", "Other"),
    ("name_label", "Name"),
    ("occupation_label", "Job"),
    ("age_label", "Age"),
    ("close", "Close"),
];

fn builtin_label(table: &[(&str, &'static str)], role: &str) -> Option<&'static str> {
    table
        .iter()
        .find(|(key, _)| *key == role)
        .map(|(_, value)| *value)
}

pub fn builtin_likability_label(role: &str) -> Option<&'static str> {
    builtin_label(&LIKABILITY_OVERLAY_BUILTIN_LABELS, role)
}

pub const SAVE_LOAD_OVERLAY_ROLES: [&str; 34] = [
    "tab_normal",
    "tab_quick",
    "tab_auto",
    "tab_suffix",
    "tab_selected",
    "page_display",
    "switch_to_save",
    "switch_to_load",
    "title_button",
    "cancel_button",
    "bulk_delete",
    "bulk_delete_quick",
    "bulk_delete_auto",
    "confirm_heading_save",
    "confirm_heading_overwrite",
    "confirm_heading_load",
    "confirm_save",
    "confirm_save_cancel",
    "confirm_load",
    "confirm_load_cancel",
    "confirm_quick_badge",
    "confirm_auto_badge",
    "prompt_quick_save",
    "prompt_quick_load",
    "prompt_title",
    "prompt_initial_settings",
    "prompt_exit",
    "prompt_character_select",
    "delete_prompt_page_slot",
    "delete_prompt_page_all",
    "delete_prompt_quick_all",
    "delete_prompt_auto_all",
    "yes",
    "no",
];

pub const SAVE_LOAD_OVERLAY_BUILTIN_LABELS: [(&str, &str); 34] = [
    ("tab_normal", "Normal"),
    ("tab_quick", "Quick"),
    ("tab_auto", "Auto"),
    ("tab_suffix", "Save"),
    ("tab_selected", "Selected"),
    ("page_display", "Pages"),
    ("switch_to_save", "Save Screen"),
    ("switch_to_load", "Load Screen"),
    ("title_button", "Title"),
    ("cancel_button", "Cancel"),
    ("bulk_delete", "Delete Page"),
    ("bulk_delete_quick", "Delete All Quick"),
    ("bulk_delete_auto", "Delete All Auto"),
    ("confirm_heading_save", "Confirm Save"),
    ("confirm_heading_overwrite", "Confirm Overwrite"),
    ("confirm_heading_load", "Confirm Load"),
    ("confirm_save", "Save"),
    ("confirm_save_cancel", "Cancel"),
    ("confirm_load", "Load"),
    ("confirm_load_cancel", "Cancel"),
    ("confirm_quick_badge", "QUICK"),
    ("confirm_auto_badge", "AUTO"),
    ("prompt_quick_save", "Quick save?"),
    ("prompt_quick_load", "Quick load?"),
    ("prompt_title", "Return to title?"),
    ("prompt_initial_settings", "Reset settings?"),
    ("prompt_exit", "Exit game?"),
    ("prompt_character_select", "Is this OK?"),
    (
        "delete_prompt_page_slot",
        "Delete this save slot?\nAre you sure?",
    ),
    (
        "delete_prompt_page_all",
        "Delete all save data on this page?\nAre you sure?",
    ),
    (
        "delete_prompt_quick_all",
        "Delete all quick save data?\nAre you sure?",
    ),
    (
        "delete_prompt_auto_all",
        "Delete all auto save data?\nAre you sure?",
    ),
    ("yes", "Yes"),
    ("no", "No"),
];

/// Map explicit legacy `save_load.display_labels` entries to the new
/// save/load overlay roles. Empty legacy values are treated as unset.
pub const GALLERY_COMMON_OVERLAY_ROLES: [&str; 7] = [
    "page_unit",
    "page_prev",
    "page_next",
    "switch_cg",
    "switch_scene",
    "switch_music",
    "switch_title",
];

pub const GALLERY_COMMON_BUILTIN_LABELS: [(&str, &str); 7] = [
    ("page_unit", "Page"),
    ("page_prev", "Prev"),
    ("page_next", "Next"),
    ("switch_cg", "CG Gallery"),
    ("switch_scene", "Scene Gallery"),
    ("switch_music", "Music Gallery"),
    ("switch_title", "Title"),
];

pub const GALLERY_CG_OVERLAY_ROLES: [&str; 1] = ["recovery"];
pub const GALLERY_SCENE_OVERLAY_ROLES: [&str; 1] = ["recovery"];
pub const GALLERY_DETAIL_OVERLAY_ROLES: [&str; 1] = ["back"];
const GALLERY_CG_BUILTIN_LABELS: [(&str, &str); 1] = [("recovery", "CG Recovery")];
const GALLERY_SCENE_BUILTIN_LABELS: [(&str, &str); 1] = [("recovery", "Scene Recovery")];
const GALLERY_DETAIL_BUILTIN_LABELS: [(&str, &str); 1] = [("back", "Back")];

pub const COMMAND_STRIP_OVERLAY_ROLES: [&str; 12] = [
    "quick_load",
    "quick_save",
    "load",
    "save",
    "auto",
    "skip",
    "voice",
    "opacity",
    "likability",
    "title",
    "stop",
    "hide",
];

pub const COMMAND_STRIP_OVERLAY_STATES: [&str; 9] = [
    "on", "off", "target", "click", "range", "play", "play_off", "on2", "click2",
];

pub const COMMAND_STRIP_OVERLAY_BUILTIN_LABELS: [(&str, &str); 12] = [
    ("quick_load", "Quick Load"),
    ("quick_save", "Quick Save"),
    ("load", "Load"),
    ("save", "Save"),
    ("auto", "Auto"),
    ("skip", "Skip"),
    ("voice", "Voice"),
    ("opacity", "Opacity"),
    ("likability", "Status"),
    ("title", "Title"),
    ("stop", "Stop"),
    ("hide", "Hide"),
];

pub const OPACITY_POPUP_OVERLAY_ROLES: [&str; 3] = ["title", "min", "max"];

pub const OPACITY_POPUP_OVERLAY_BUILTIN_LABELS: [(&str, &str); 3] =
    [("title", "Opacity"), ("min", "0%"), ("max", "100%")];

pub const CONFIRM_OVERLAY_ROLES: [&str; 7] = [
    "quick_save",
    "quick_load",
    "title",
    "reset",
    "exit",
    "yes",
    "no",
];

pub const CONFIRM_PROMPT_OVERLAY_ROLES: [&str; 5] =
    ["quick_save", "quick_load", "title", "reset", "exit"];

pub const CONFIRM_OVERLAY_BUILTIN_LABELS: [(&str, &str); 7] = [
    ("quick_save", "Quick save?"),
    ("quick_load", "Quick load?"),
    ("title", "Return to title?"),
    ("reset", "Reset settings?"),
    ("exit", "Exit game?"),
    ("yes", "Yes"),
    ("no", "No"),
];

/// Canonical status-13 selection card/action overlay roles. `top_2` has no
/// baked name footer and is a default no-op unless an explicit box is supplied.
pub const SELECTION_OVERLAY_CARD_ROLES: [&str; 9] = [
    "top_0",
    "top_1",
    "top_2",
    "top_3",
    "top_4",
    "bottom_left",
    "bottom_middle_pre_unlock",
    "bottom_middle_unlocked",
    "bottom_right",
];

pub const SELECTION_OVERLAY_ACTION_ROLES: [&str; 2] = ["explore", "skip"];
pub const SELECTION_OVERLAY_BRANCH_ROLES: [&str; 3] = ["info_gather", "meeting", "close"];

/// Generic engine-extension action/branch defaults only. There are
/// deliberately no built-in defaults for any card/character name role.
pub const SELECTION_OVERLAY_BUILTIN_LABELS: [(&str, &str); 5] = [
    ("explore", "Explore"),
    ("skip", "Skip"),
    ("info_gather", "Gather Info"),
    ("meeting", "Meeting"),
    ("close", "Close"),
];

pub fn legacy_save_load_label_map(explicit: &BTreeMap<String, String>) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let mut insert = |role: &str, key: &str| {
        if let Some(value) = explicit.get(key).filter(|s| !s.is_empty()) {
            out.insert(role.to_string(), value.clone());
        }
    };
    insert("tab_normal", "normal");
    insert("tab_quick", "quick");
    insert("tab_auto", "auto");
    insert("tab_suffix", "save");
    insert("confirm_save", "save");
    insert("confirm_load", "load");
    insert("bulk_delete", "delete");
    insert("cancel_button", "cancel");
    insert("confirm_save_cancel", "cancel");
    insert("confirm_load_cancel", "cancel");
    insert("yes", "yes");
    insert("no", "no");
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UiLabelOverlayMode {
    #[default]
    Off,
    Overrides,
    On,
    /// Reserved explicit mode: accepted for schema compatibility, but no
    /// automatic language/OCR/pixel detection is performed; it behaves as
    /// `overrides` deterministically.
    Auto,
}

impl UiLabelOverlayMode {
    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "off" => Some(Self::Off),
            "overrides" => Some(Self::Overrides),
            "on" => Some(Self::On),
            "auto" => Some(Self::Auto),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Off => "off",
            Self::Overrides => "overrides",
            Self::On => "on",
            Self::Auto => "auto",
        }
    }

    pub fn effective(self) -> Self {
        match self {
            Self::Auto => Self::Overrides,
            other => other,
        }
    }
}

// ---------------------------------------------------------------------------
// Pack configuration (ui_label_overlay)

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiLabelStyle {
    pub font_height: Option<i32>,
    pub min_font_height: Option<i32>,
    pub reading_font_height: Option<i32>,
    pub fill: Option<[u8; 4]>,
    pub outline: Option<[u8; 4]>,
    pub outline_px: Option<i32>,
    pub max_width: Option<i32>,
    pub max_lines: Option<i32>,
    pub line_pitch: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiLabelStyles {
    pub title_button: UiLabelStyle,
    pub name_button: UiLabelStyle,
    pub name_heading: UiLabelStyle,
    pub name_field: UiLabelStyle,
    pub name_prompt: UiLabelStyle,
    pub name_radio: UiLabelStyle,
    pub save_load_tab_primary: UiLabelStyle,
    pub save_load_tab_suffix: UiLabelStyle,
    pub save_load_tab_badge: UiLabelStyle,
    pub save_load_page_display: UiLabelStyle,
    pub save_load_button: UiLabelStyle,
    pub save_load_confirm_heading: UiLabelStyle,
    pub save_load_confirm_button: UiLabelStyle,
    pub save_load_badge: UiLabelStyle,
    pub save_load_prompt: UiLabelStyle,
    pub save_load_delete_prompt: UiLabelStyle,
    pub save_load_yes_no: UiLabelStyle,
    pub save_load_bulk_delete: UiLabelStyle,
    pub switch_button: UiLabelStyle,
    pub page_unit: UiLabelStyle,
    pub page_arrow: UiLabelStyle,
    pub recovery: UiLabelStyle,
    pub group_name: UiLabelStyle,
    pub detail_back: UiLabelStyle,
    pub music_track: UiLabelStyle,
    pub command_small: UiLabelStyle,
    pub command_target: UiLabelStyle,
    pub command_click: UiLabelStyle,
    pub command_play: UiLabelStyle,
    pub command_play_off: UiLabelStyle,
    pub popup_title: UiLabelStyle,
    pub popup_endpoint: UiLabelStyle,
    pub confirm_prompt: UiLabelStyle,
    pub confirm_button: UiLabelStyle,
    pub likability: UiLabelStyle,
    pub likability_roles: BTreeMap<String, UiLabelStyle>,
    pub selection_card_footer: Box<UiLabelStyle>,
    pub selection_action_explore: Box<UiLabelStyle>,
    pub selection_action_skip: Box<UiLabelStyle>,
    pub selection_branch_button: Box<UiLabelStyle>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiLabelBoxes {
    pub title: BTreeMap<String, Rect>,
    pub name_dialog: BTreeMap<String, Rect>,
    pub save_load: BTreeMap<String, Rect>,
    /// When true, `save_load` box overrides are already local to the asset
    /// rectangle instead of logical 1280x720 screen coordinates.
    pub save_load_local_coords: bool,
    pub gallery_common: BTreeMap<String, Rect>,
    pub gallery_cg: BTreeMap<String, Rect>,
    pub gallery_scene: BTreeMap<String, Rect>,
    pub gallery_detail: BTreeMap<String, Rect>,
    /// Optional row-relative track label boxes (single box applies to all
    /// rows; multiple boxes map by row index).
    pub music_track_row: Vec<Rect>,
    pub command_strip: BTreeMap<String, Rect>,
    pub opacity_popup: BTreeMap<String, Rect>,
    pub confirm: BTreeMap<String, Rect>,
    pub likability: BTreeMap<String, Rect>,
    pub likability_logical: BTreeMap<String, Rect>,
    /// Effective likability sub-overlay mode (used for diagnostics/fallback).
    pub likability_effective_mode: UiLabelOverlayMode,
    /// Resolved command-strip / popup / confirm labels carried alongside the
    /// overlay so existing callers keep their struct layout.
    pub resolved_command_strip_labels: BTreeMap<String, String>,
    pub resolved_opacity_popup_labels: BTreeMap<String, String>,
    pub resolved_confirm_labels: BTreeMap<String, String>,
    pub command_strip_hide_label: bool,
    /// Resolved gallery/music labels carried alongside the overlay so existing
    /// title/name/save-load callers keep their struct layout.
    pub resolved_gallery_common_labels: BTreeMap<String, String>,
    pub resolved_gallery_cg_labels: BTreeMap<String, String>,
    pub resolved_gallery_scene_captions: BTreeMap<String, String>,
    pub resolved_gallery_detail_labels: BTreeMap<String, String>,
    /// Resolved runtime-group nameplates for CG/Scene galleries. Entries are
    /// present only when a non-empty `name` was supplied; an explicit present
    /// entry with an empty name opts out and is omitted.
    pub resolved_gallery_cg_group_names: BTreeMap<String, (String, Option<String>)>,
    pub resolved_gallery_scene_group_names: BTreeMap<String, (String, Option<String>)>,
    pub resolved_music_track_labels: BTreeMap<String, String>,
    pub resolved_music_track_ref_labels: BTreeMap<String, String>,
    pub resolved_external_music_track_labels: BTreeMap<String, String>,
    pub resolved_external_music_track_ref_labels: BTreeMap<String, String>,
    pub resolved_likability_labels: BTreeMap<String, String>,
    pub selection_cards: Box<BTreeMap<String, Rect>>,
    pub selection_action_roles: Box<BTreeMap<String, Rect>>,
    pub selection_branch_buttons: Box<BTreeMap<String, Rect>>,
    pub resolved_selection_card_labels: Box<BTreeMap<String, String>>,
    pub resolved_selection_action_labels: Box<BTreeMap<String, String>>,
    pub resolved_selection_branch_labels: Box<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiLabelOverlayPackSpec {
    pub mode: Option<UiLabelOverlayMode>,
    pub built_in_defaults: Option<bool>,
    pub labels_file: Option<String>,
    /// Presence-aware maps: a present empty string is an explicit opt-out
    /// that stops lower-precedence fallback for that role.
    pub title_labels: BTreeMap<String, String>,
    pub name_dialog_labels: BTreeMap<String, String>,
    pub save_load_labels: BTreeMap<String, String>,
    pub gallery_common_labels: BTreeMap<String, String>,
    pub gallery_cg_labels: BTreeMap<String, String>,
    pub gallery_scene_captions: BTreeMap<String, String>,
    pub gallery_detail_labels: BTreeMap<String, String>,
    pub gallery_cg_group_names: BTreeMap<String, (String, Option<String>)>,
    pub gallery_scene_group_names: BTreeMap<String, (String, Option<String>)>,
    pub music_track_labels: BTreeMap<String, String>,
    pub music_track_ref_labels: BTreeMap<String, String>,
    pub command_strip_labels: BTreeMap<String, String>,
    pub opacity_popup_labels: BTreeMap<String, String>,
    pub confirm_labels: BTreeMap<String, String>,
    pub likability_labels: BTreeMap<String, String>,
    pub selection_card_labels: Box<BTreeMap<String, String>>,
    pub selection_action_labels: Box<BTreeMap<String, String>>,
    pub selection_branch_labels: Box<BTreeMap<String, String>>,
    pub likability_mode: Option<UiLabelOverlayMode>,
    pub likability_built_in_defaults: Option<bool>,
    pub command_strip_hide_label: Option<bool>,
    pub styles: UiLabelStyles,
    pub boxes: UiLabelBoxes,
}

impl UiLabelStyle {
    /// Fields of `self`, completed from `fallback`.
    fn or(&self, fallback: &Self) -> Self {
        Self {
            font_height: self.font_height.or(fallback.font_height),
            min_font_height: self.min_font_height.or(fallback.min_font_height),
            reading_font_height: self.reading_font_height.or(fallback.reading_font_height),
            fill: self.fill.or(fallback.fill),
            outline: self.outline.or(fallback.outline),
            outline_px: self.outline_px.or(fallback.outline_px),
            max_width: self.max_width.or(fallback.max_width),
            max_lines: self.max_lines.or(fallback.max_lines),
            line_pitch: self.line_pitch.or(fallback.line_pitch),
        }
    }

}

impl UiLabelStyles {
    /// The single-style groups under their pack `style` names.
    fn groups_mut(&mut self) -> [(&'static str, &mut UiLabelStyle); 35] {
        [
            ("title_button", &mut self.title_button),
            ("name_button", &mut self.name_button),
            ("name_heading", &mut self.name_heading),
            ("name_field", &mut self.name_field),
            ("name_prompt", &mut self.name_prompt),
            ("name_radio", &mut self.name_radio),
            ("save_load_tab_primary", &mut self.save_load_tab_primary),
            ("save_load_tab_suffix", &mut self.save_load_tab_suffix),
            ("save_load_tab_badge", &mut self.save_load_tab_badge),
            ("save_load_page_display", &mut self.save_load_page_display),
            ("save_load_button", &mut self.save_load_button),
            ("save_load_confirm_heading", &mut self.save_load_confirm_heading),
            ("save_load_confirm_button", &mut self.save_load_confirm_button),
            ("save_load_badge", &mut self.save_load_badge),
            ("save_load_prompt", &mut self.save_load_prompt),
            ("save_load_delete_prompt", &mut self.save_load_delete_prompt),
            ("save_load_yes_no", &mut self.save_load_yes_no),
            ("save_load_bulk_delete", &mut self.save_load_bulk_delete),
            ("switch_button", &mut self.switch_button),
            ("page_unit", &mut self.page_unit),
            ("page_arrow", &mut self.page_arrow),
            ("recovery", &mut self.recovery),
            ("group_name", &mut self.group_name),
            ("detail_back", &mut self.detail_back),
            ("music_track", &mut self.music_track),
            ("command_small", &mut self.command_small),
            ("command_target", &mut self.command_target),
            ("command_click", &mut self.command_click),
            ("command_play", &mut self.command_play),
            ("command_play_off", &mut self.command_play_off),
            ("popup_title", &mut self.popup_title),
            ("popup_endpoint", &mut self.popup_endpoint),
            ("confirm_prompt", &mut self.confirm_prompt),
            ("confirm_button", &mut self.confirm_button),
            ("likability", &mut self.likability),
        ]
    }

    fn selection_groups_mut(&mut self) -> [&mut UiLabelStyle; 4] {
        [
            &mut self.selection_card_footer,
            &mut self.selection_action_explore,
            &mut self.selection_action_skip,
            &mut self.selection_branch_button,
        ]
    }

    fn merge_missing(&mut self, other: &Self) {
        let mut other = other.clone();
        for ((_, mine), (_, theirs)) in self.groups_mut().into_iter().zip(other.groups_mut()) {
            *mine = mine.or(theirs);
        }
        let theirs = other.selection_groups_mut();
        for (mine, theirs) in self.selection_groups_mut().into_iter().zip(theirs) {
            *mine = mine.or(theirs);
        }
        for (key, style) in &other.likability_roles {
            let mine = self.likability_roles.entry(key.clone()).or_default();
            *mine = mine.or(style);
        }
    }
}

/// Add the entries of `from` whose keys `into` lacks.
fn fill_missing<V: Clone>(into: &mut BTreeMap<String, V>, from: &BTreeMap<String, V>) {
    for (key, value) in from {
        into.entry(key.clone()).or_insert_with(|| value.clone());
    }
}

impl UiLabelBoxes {
    fn merge_missing(&mut self, other: &Self) {
        fill_missing(&mut self.title, &other.title);
        fill_missing(&mut self.name_dialog, &other.name_dialog);
        fill_missing(&mut self.save_load, &other.save_load);
        fill_missing(&mut self.gallery_common, &other.gallery_common);
        fill_missing(&mut self.gallery_cg, &other.gallery_cg);
        fill_missing(&mut self.gallery_scene, &other.gallery_scene);
        fill_missing(&mut self.gallery_detail, &other.gallery_detail);
        fill_missing(&mut self.command_strip, &other.command_strip);
        fill_missing(&mut self.opacity_popup, &other.opacity_popup);
        fill_missing(&mut self.confirm, &other.confirm);
        fill_missing(&mut self.likability, &other.likability);
        fill_missing(&mut self.likability_logical, &other.likability_logical);
        fill_missing(&mut self.selection_cards, &other.selection_cards);
        fill_missing(&mut self.selection_action_roles, &other.selection_action_roles);
        fill_missing(&mut self.selection_branch_buttons, &other.selection_branch_buttons);
        if self.music_track_row.is_empty() {
            self.music_track_row = other.music_track_row.clone();
        }
        if self.likability_effective_mode == UiLabelOverlayMode::Off {
            self.likability_effective_mode = other.likability_effective_mode;
        }
        self.save_load_local_coords |= other.save_load_local_coords;
        self.command_strip_hide_label |= other.command_strip_hide_label;
    }
}

impl UiLabelOverlayPackSpec {
    /// Merge lower-priority pack overlay settings into `self`, keeping any
    /// field already set on `self`.
    pub fn merge_fallback(&mut self, other: &Self) {
        self.mode = self.mode.or(other.mode);
        self.built_in_defaults = self.built_in_defaults.or(other.built_in_defaults);
        self.labels_file = self.labels_file.take().or_else(|| other.labels_file.clone());
        self.likability_mode = self.likability_mode.or(other.likability_mode);
        self.likability_built_in_defaults = self.likability_built_in_defaults.or(other.likability_built_in_defaults);
        self.command_strip_hide_label = self.command_strip_hide_label.or(other.command_strip_hide_label);
        fill_missing(&mut self.title_labels, &other.title_labels);
        fill_missing(&mut self.name_dialog_labels, &other.name_dialog_labels);
        fill_missing(&mut self.save_load_labels, &other.save_load_labels);
        fill_missing(&mut self.gallery_common_labels, &other.gallery_common_labels);
        fill_missing(&mut self.gallery_cg_labels, &other.gallery_cg_labels);
        fill_missing(&mut self.gallery_scene_captions, &other.gallery_scene_captions);
        fill_missing(&mut self.gallery_detail_labels, &other.gallery_detail_labels);
        fill_missing(&mut self.gallery_cg_group_names, &other.gallery_cg_group_names);
        fill_missing(&mut self.gallery_scene_group_names, &other.gallery_scene_group_names);
        fill_missing(&mut self.music_track_labels, &other.music_track_labels);
        fill_missing(&mut self.music_track_ref_labels, &other.music_track_ref_labels);
        fill_missing(&mut self.command_strip_labels, &other.command_strip_labels);
        fill_missing(&mut self.opacity_popup_labels, &other.opacity_popup_labels);
        fill_missing(&mut self.confirm_labels, &other.confirm_labels);
        fill_missing(&mut self.likability_labels, &other.likability_labels);
        fill_missing(&mut self.selection_card_labels, &other.selection_card_labels);
        fill_missing(&mut self.selection_action_labels, &other.selection_action_labels);
        fill_missing(&mut self.selection_branch_labels, &other.selection_branch_labels);
        self.styles.merge_missing(&other.styles);
        self.boxes.merge_missing(&other.boxes);
    }
}

fn parse_i32_value(value: &Value) -> Option<i32> {
    value.as_i64().and_then(|v| i32::try_from(v).ok())
}

fn parse_color_value(value: &Value) -> Option<[u8; 4]> {
    fn parse_hex(text: &str) -> Option<[u8; 4]> {
        let hex = text.trim().strip_prefix('#').unwrap_or(text.trim());
        let parse_pair = |start: usize| -> Option<u8> {
            u8::from_str_radix(hex.get(start..start + 2)?, 16).ok()
        };
        match hex.len() {
            6 => Some([parse_pair(0)?, parse_pair(2)?, parse_pair(4)?, 255]),
            8 => Some([
                parse_pair(0)?,
                parse_pair(2)?,
                parse_pair(4)?,
                parse_pair(6)?,
            ]),
            _ => None,
        }
    }
    match value {
        Value::String(text) if text.trim().is_empty() => None,
        Value::String(text) => parse_hex(text),
        Value::Array(items) => {
            if items.len() != 3 && items.len() != 4 {
                return None;
            }
            let mut out = [0u8; 4];
            for (index, item) in items.iter().enumerate() {
                let n = item.as_i64()?;
                if !(0..=255).contains(&n) {
                    return None;
                }
                out[index] = n as u8;
            }
            if items.len() == 3 {
                out[3] = 255;
            }
            Some(out)
        }
        _ => None,
    }
}

fn parse_rect_value_lenient(value: &Value) -> Option<Rect> {
    if let Some(items) = value.as_array() {
        if items.len() != 4 {
            return None;
        }
        let x = parse_i32_value(&items[0])?;
        let y = parse_i32_value(&items[1])?;
        let w = parse_i32_value(&items[2])?;
        let h = parse_i32_value(&items[3])?;
        if w <= 0 || h <= 0 || w > 8192 || h > 8192 {
            return None;
        }
        return Some(Rect::new(x, y, w, h));
    }
    let obj = value.as_object()?;
    for key in ["clean_box", "box", "rect", "text_box", "bbox"] {
        if let Some(inner) = obj.get(key) {
            if let Some(rect) = parse_rect_value_lenient(inner) {
                return Some(rect);
            }
        }
    }
    if let (Some(x0), Some(y0), Some(x1), Some(y1)) = (
        obj.get("x0").and_then(parse_i32_value),
        obj.get("y0").and_then(parse_i32_value),
        obj.get("x1").and_then(parse_i32_value),
        obj.get("y1").and_then(parse_i32_value),
    ) {
        let w = x1 - x0 + 1;
        let h = y1 - y0 + 1;
        if w > 0 && h > 0 && w <= 8192 && h <= 8192 {
            return Some(Rect::new(x0, y0, w, h));
        }
        return None;
    }
    let x = obj
        .get("x")
        .and_then(parse_i32_value)
        .or_else(|| obj.get("left").and_then(parse_i32_value))?;
    let y = obj
        .get("y")
        .and_then(parse_i32_value)
        .or_else(|| obj.get("top").and_then(parse_i32_value))?;
    let w = obj
        .get("width")
        .and_then(parse_i32_value)
        .or_else(|| obj.get("w").and_then(parse_i32_value))?;
    let h = obj
        .get("height")
        .and_then(parse_i32_value)
        .or_else(|| obj.get("h").and_then(parse_i32_value))?;
    if w <= 0 || h <= 0 || w > 8192 || h > 8192 {
        return None;
    }
    Some(Rect::new(x, y, w, h))
}

fn parse_role_label_map(
    value: &Value,
    allowed: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    for (key, item) in obj {
        if !allowed.iter().any(|role| *role == key) {
            warnings.push(format!("{path}.{key}: unknown role ignored"));
            continue;
        }
        match item.as_str() {
            Some(text) => {
                out.insert(key.clone(), text.to_string());
            }
            None => warnings.push(format!("{path}.{key}: label must be a string; ignored")),
        }
    }
    out
}

fn parse_style_entry(value: &Value, path: &str, warnings: &mut Vec<String>) -> UiLabelStyle {
    let mut style = UiLabelStyle::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return style;
    };
    for (key, item) in obj {
        match key.as_str() {
            "font_height" => match parse_i32_value(item) {
                Some(v) if (6..=256).contains(&v) => style.font_height = Some(v),
                _ => warnings.push(format!(
                    "{path}.font_height: must be an integer in 6..=256; ignored"
                )),
            },
            "min_font_height" => match parse_i32_value(item) {
                Some(v) if (4..=256).contains(&v) => style.min_font_height = Some(v),
                _ => warnings.push(format!(
                    "{path}.min_font_height: must be an integer in 4..=256; ignored"
                )),
            },
            "reading_font_height" => match parse_i32_value(item) {
                Some(v) if (6..=256).contains(&v) => style.reading_font_height = Some(v),
                _ => warnings.push(format!(
                    "{path}.reading_font_height: must be an integer in 6..=256; ignored"
                )),
            },
            "outline_px" => match parse_i32_value(item) {
                Some(v) if (0..=16).contains(&v) => style.outline_px = Some(v),
                _ => warnings.push(format!(
                    "{path}.outline_px: must be an integer in 0..=16; ignored"
                )),
            },
            "max_width" => match parse_i32_value(item) {
                Some(v) if (0..=8192).contains(&v) => {
                    if v > 0 {
                        style.max_width = Some(v);
                    }
                }
                _ => warnings.push(format!(
                    "{path}.max_width: must be an integer in 0..=8192; ignored"
                )),
            },
            "max_lines" => match parse_i32_value(item) {
                Some(v) if (1..=8).contains(&v) => style.max_lines = Some(v),
                _ => warnings.push(format!(
                    "{path}.max_lines: must be an integer in 1..=8; ignored"
                )),
            },
            "line_pitch" => match parse_i32_value(item) {
                Some(v) if (1..=256).contains(&v) => style.line_pitch = Some(v),
                _ => warnings.push(format!(
                    "{path}.line_pitch: must be an integer in 1..=256; ignored"
                )),
            },
            "fill" | "outline" => {
                if item
                    .as_str()
                    .is_some_and(|text| text.trim().is_empty())
                {
                    continue;
                }
                let parsed = parse_color_value(item);
                match (key.as_str(), parsed) {
                    ("fill", Some(color)) => style.fill = Some(color),
                    ("outline", Some(color)) => style.outline = Some(color),
                    (_, None) => warnings.push(format!(
                        "{path}.{key}: expected #RRGGBB/#RRGGBBAA or [r,g,b(,a)]; ignored"
                    )),
                    _ => {}
                }
            }
            other => warnings.push(format!("{path}.{other}: unknown style key ignored")),
        }
    }
    style
}

fn parse_tabs_label_array(
    item: &Value,
    path: &str,
    warnings: &mut Vec<String>,
    out: &mut BTreeMap<String, String>,
) {
    match item.as_array() {
        Some(items) => {
            for (index, value) in items.iter().enumerate().take(5) {
                match value {
                    Value::String(text) => {
                        out.insert(format!("tab_{index}"), text.clone());
                    }
                    Value::Null => {}
                    _ => warnings.push(format!(
                        "{path}.tabs[{index}]: must be a string or null; ignored"
                    )),
                }
            }
            if items.len() != 5 {
                warnings.push(format!("{path}.tabs: expected up to 5 entries"));
            }
        }
        None => warnings.push(format!("{path}.tabs: must be an array; ignored")),
    }
}

fn collect_likability_label_object(
    obj: &serde_json::Map<String, Value>,
    prefix: &str,
    path: &str,
    warnings: &mut Vec<String>,
    out: &mut BTreeMap<String, String>,
) {
    for (key, item) in obj {
        if prefix.is_empty() && key == "tabs" {
            parse_tabs_label_array(item, path, warnings, out);
            continue;
        }
        let full = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        let full_path = if prefix.is_empty() {
            format!("{path}.{key}")
        } else {
            format!("{path}.{full}")
        };
        let canonical = crate::likability::canonical_likability_role_key(&full);
        match item {
            Value::String(text) => {
                let Some(role) = canonical else {
                    warnings.push(format!(
                        "{full_path}: unknown likability role ignored"
                    ));
                    continue;
                };
                out.insert(role, text.clone());
            }
            Value::Null => {
                if canonical.is_none() {
                    warnings.push(format!(
                        "{full_path}: unknown likability role ignored"
                    ));
                }
            }
            Value::Object(inner) => {
                if canonical.is_some() {
                    warnings.push(format!(
                        "{full_path}: label must be a string or null; ignored"
                    ));
                    continue;
                }
                collect_likability_label_object(inner, &full, path, warnings, out);
            }
            _ => warnings.push(format!(
                "{full_path}: label must be a string or null; ignored"
            )),
        }
    }
}

fn parse_likability_overlay_labels(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    collect_likability_label_object(obj, "", path, warnings, &mut out);
    out
}

fn looks_like_likability_rect_value(value: &Value) -> bool {
    if value.is_array() {
        return true;
    }
    value.as_object().is_some_and(|obj| {
        obj.keys().any(|key| {
            matches!(
                key.as_str(),
                "rect"
                    | "box"
                    | "clean_box"
                    | "text_box"
                    | "bbox"
                    | "draw_box"
                    | "x0"
                    | "y0"
                    | "x1"
                    | "y1"
                    | "x"
                    | "y"
                    | "width"
                    | "height"
                    | "w"
                    | "h"
                    | "left"
                    | "top"
            )
        })
    })
}

fn likability_rect_is_logical(obj: &serde_json::Map<String, Value>) -> bool {
    obj.get("space")
        .or_else(|| obj.get("coordinates"))
        .and_then(Value::as_str)
        .is_some_and(|s| s.eq_ignore_ascii_case("logical"))
}

fn collect_likability_boxes_object(
    obj: &serde_json::Map<String, Value>,
    prefix: &str,
    inherited_logical: bool,
    path: &str,
    warnings: &mut Vec<String>,
    local: &mut BTreeMap<String, Rect>,
    logical: &mut BTreeMap<String, Rect>,
) {
    let outer_logical = inherited_logical || likability_rect_is_logical(obj);
    for (key, value) in obj {
        if matches!(key.as_str(), "space" | "coordinates") {
            continue;
        }
        let full = if prefix.is_empty() {
            key.clone()
        } else {
            format!("{prefix}.{key}")
        };
        if looks_like_likability_rect_value(value) {
            let Some(canonical) = crate::likability::canonical_likability_box_key(&full) else {
                warnings.push(format!(
                    "{path}.{full}: unknown or non-static role ignored"
                ));
                continue;
            };
            let mut bad_space = false;
            if let Some(rect_obj) = value.as_object() {
                for space_key in ["space", "coordinates"] {
                    if let Some(space_value) = rect_obj.get(space_key) {
                        match space_value.as_str() {
                            Some(text)
                                if text.eq_ignore_ascii_case("local")
                                    || text.eq_ignore_ascii_case("logical") => {}
                            _ => {
                                warnings.push(format!(
                                    "{path}.{full}.{space_key}: expected \"local\" or \"logical\"; box ignored"
                                ));
                                bad_space = true;
                            }
                        }
                    }
                }
            }
            if bad_space {
                continue;
            }
            let is_logical = outer_logical
                || value
                    .as_object()
                    .is_some_and(likability_rect_is_logical);
            let rect_source = value
                .as_object()
                .and_then(|inner| {
                    inner
                        .get("clean_box")
                        .or_else(|| inner.get("rect"))
                        .or_else(|| inner.get("box"))
                        .or_else(|| inner.get("text_box"))
                        .or_else(|| inner.get("draw_box"))
                })
                .unwrap_or(value);
            match parse_rect_value_lenient(rect_source) {
                Some(rect) => {
                    if is_logical {
                        logical.insert(canonical, rect);
                    } else {
                        local.insert(canonical, rect);
                    }
                }
                None => warnings.push(format!(
                    "{path}.{full}: expected rectangle [x,y,w,h] or box object with positive size; ignored"
                )),
            }
        } else if let Some(inner) = value.as_object() {
            if !inner
                .keys()
                .any(|k| !matches!(k.as_str(), "space" | "coordinates"))
            {
                warnings.push(format!(
                    "{path}.{full}: expected rectangle [x,y,w,h] or box object with positive size; ignored"
                ));
                continue;
            }
            collect_likability_boxes_object(
                inner,
                &full,
                outer_logical,
                path,
                warnings,
                local,
                logical,
            );
        } else {
            warnings.push(format!(
                "{path}.{full}: expected rectangle [x,y,w,h] or box object with positive size; ignored"
            ));
        }
    }
}

fn parse_likability_boxes_content(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> (BTreeMap<String, Rect>, BTreeMap<String, Rect>) {
    let mut local = BTreeMap::new();
    let mut logical = BTreeMap::new();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return (local, logical);
    };
    collect_likability_boxes_object(
        obj, "", false, path, warnings, &mut local, &mut logical,
    );
    (local, logical)
}


fn is_style_field_key(key: &str) -> bool {
    matches!(
        key,
        "font_height"
            | "min_font_height"
            | "reading_font_height"
            | "fill"
            | "outline"
            | "outline_px"
            | "max_width"
            | "max_lines"
            | "line_pitch"
    )
}

fn parse_likability_styles_value(
    value: &Value,
    path: &str,
    global: &mut UiLabelStyle,
    roles: &mut BTreeMap<String, UiLabelStyle>,
    warnings: &mut Vec<String>,
) {
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return;
    };
    if obj.keys().any(|key| is_style_field_key(key)) {
        let parsed = parse_style_entry(value, path, warnings);
        *global = parsed.or(global);
        return;
    }
    for (key, item) in obj {
        if key == "likability" {
            if item.as_object().is_some() {
                let parsed =
                    parse_style_entry(item, &format!("{path}.likability"), warnings);
                *global = parsed.or(global);
            } else {
                warnings.push(format!(
                    "{path}.likability: must be a JSON object; ignored"
                ));
            }
            continue;
        }
        let canonical = if matches!(key.as_str(), "card_prose" | "important_row") {
            Some(key.clone())
        } else {
            crate::likability::canonical_likability_role_key(key)
        };
        let Some(canonical) = canonical else {
            warnings.push(format!("{path}.{key}: unknown likability style role ignored"));
            continue;
        };
        let parsed = parse_style_entry(item, &format!("{path}.{key}"), warnings);
        let entry = roles.entry(canonical).or_default();
        *entry = parsed.or(entry);
    }
}

fn parse_boxes(value: &Value, path: &str, warnings: &mut Vec<String>) -> UiLabelBoxes {
    let mut boxes = UiLabelBoxes::default();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return boxes;
    };
    for (group, item) in obj {
        if group == "coordinate_space" {
            match item.as_str() {
                Some("local") => boxes.save_load_local_coords = true,
                Some("logical") => boxes.save_load_local_coords = false,
                Some(other) => warnings.push(format!(
                    "{path}.coordinate_space: expected \"local\" or \"logical\" (got {other:?}); ignored"
                )),
                None if item.is_null() => {}
                None => warnings.push(format!(
                    "{path}.coordinate_space: must be a string; ignored"
                )),
            }
            continue;
        }
        if group == "music" {
            let Some(group_obj) = item.as_object() else {
                warnings.push(format!("{path}.music: must be a JSON object; ignored"));
                continue;
            };
            for (role, rect_value) in group_obj {
                if role != "track_row" {
                    warnings.push(format!("{path}.music.{role}: unknown role ignored"));
                    continue;
                }
                let mut parsed_rows = Vec::new();
                let mut ok = true;
                if let Some(items) = rect_value.as_array() {
                    if items.len() == 4 && items.iter().all(|v| parse_i32_value(v).is_some()) {
                        if let Some(rect) = parse_rect_value_lenient(rect_value) {
                            parsed_rows.push(rect);
                        } else {
                            ok = false;
                        }
                    } else {
                        for (index, entry) in items.iter().enumerate() {
                            match parse_rect_value_lenient(entry) {
                                Some(rect) => parsed_rows.push(rect),
                                None => {
                                    warnings.push(format!(
                                        "{path}.music.track_row[{index}]: expected rectangle [x,y,w,h] or box object with positive size; ignored"
                                    ));
                                    ok = false;
                                }
                            }
                        }
                    }
                } else if let Some(rect) = parse_rect_value_lenient(rect_value) {
                    parsed_rows.push(rect);
                } else {
                    ok = false;
                }
                if ok && !parsed_rows.is_empty() {
                    boxes.music_track_row = parsed_rows;
                } else if !ok {
                    warnings.push(format!(
                        "{path}.music.track_row: expected rectangle or list of rectangles; ignored"
                    ));
                }
            }
            continue;
        }
        if group == "likability" {
            let likability_path = format!("{path}.likability");
            let (local, logical) =
                parse_likability_boxes_content(item, &likability_path, warnings);
            for (role, rect) in local {
                boxes.likability.insert(role, rect);
            }
            for (role, rect) in logical {
                boxes.likability_logical.insert(role, rect);
            }
            continue;
        }
        let roles: &[&str] = match group.as_str() {
            "title" => &UI_TITLE_ROLES,
            "name_dialog" => &UI_NAME_DIALOG_ROLES,
            "save_load" => &SAVE_LOAD_OVERLAY_ROLES,
            "gallery_common" => &GALLERY_COMMON_OVERLAY_ROLES,
            "gallery_cg" => &GALLERY_CG_OVERLAY_ROLES,
            "gallery_scene" => &GALLERY_SCENE_OVERLAY_ROLES,
            "gallery_detail" => &GALLERY_DETAIL_OVERLAY_ROLES,
            "command_strip" => &COMMAND_STRIP_OVERLAY_ROLES,
            "opacity_popup" => &OPACITY_POPUP_OVERLAY_ROLES,
            "confirm" => &CONFIRM_OVERLAY_ROLES,
            other => {
                warnings.push(format!("{path}.{other}: unknown boxes group ignored"));
                continue;
            }
        };
        let Some(group_obj) = item.as_object() else {
            warnings.push(format!("{path}.{group}: must be a JSON object; ignored"));
            continue;
        };
        for (role, rect_value) in group_obj {
            let role_valid = roles.iter().any(|allowed| *allowed == role)
                || ((group == "gallery_cg" || group == "gallery_scene")
                    && role == "group_name")
                || (group == "command_strip"
                    && role.split_once('.').is_some_and(|(role, state)| {
                        roles.contains(&role) && COMMAND_STRIP_OVERLAY_STATES.contains(&state)
                    }))
                || (group == "confirm"
                    && role.split_once('.').is_some_and(|(role, state)| {
                        roles.contains(&role)
                            && matches!(state, "normal" | "cursor" | "hover" | "click")
                    }));
            if !role_valid {
                warnings.push(format!("{path}.{group}.{role}: unknown role ignored"));
                continue;
            }
            match parse_rect_value_lenient(rect_value) {
                Some(rect) => {
                    match group.as_str() {
                        "title" => boxes.title.insert(role.clone(), rect),
                        "name_dialog" => boxes.name_dialog.insert(role.clone(), rect),
                        "save_load" => boxes.save_load.insert(role.clone(), rect),
                        "gallery_common" => boxes.gallery_common.insert(role.clone(), rect),
                        "gallery_cg" => boxes.gallery_cg.insert(role.clone(), rect),
                        "gallery_scene" => boxes.gallery_scene.insert(role.clone(), rect),
                        "gallery_detail" => boxes.gallery_detail.insert(role.clone(), rect),
                        "command_strip" => boxes.command_strip.insert(role.clone(), rect),
                        "opacity_popup" => boxes.opacity_popup.insert(role.clone(), rect),
                        "confirm" => boxes.confirm.insert(role.clone(), rect),
                        _ => None,
                    };
                }
                None => warnings.push(format!(
                    "{path}.{group}.{role}: expected rectangle [x,y,w,h] or box object with positive size; ignored"
                )),
            }
        }
    }
    boxes
}

fn parse_group_name_labels(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, (String, Option<String>)> {
    let mut out = BTreeMap::new();
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return out;
    };
    for (group, item) in obj {
        if group.is_empty() {
            warnings.push(format!("{path}: empty group key ignored"));
            continue;
        }
        match item {
            Value::String(name) => {
                out.insert(group.clone(), (name.clone(), None));
            }
            Value::Object(map) => {
                let mut name = String::new();
                let mut reading = None;
                for (key, value) in map {
                    match key.as_str() {
                        "name" => match value.as_str() {
                            Some(text) => name = text.to_string(),
                            None if value.is_null() => {}
                            None => warnings
                                .push(format!("{path}.{group}.name: must be a string; ignored")),
                        },
                        "reading" => match value.as_str() {
                            Some(text) => reading = Some(text.to_string()),
                            None if value.is_null() => {}
                            None => warnings
                                .push(format!("{path}.{group}.reading: must be a string; ignored")),
                        },
                        other => {
                            warnings.push(format!("{path}.{group}.{other}: unknown key ignored"))
                        }
                    }
                }
                out.insert(group.clone(), (name, reading));
            }
            Value::Null => {}
            _ => warnings.push(format!(
                "{path}.{group}: expected string or {{name, reading}} object; ignored"
            )),
        }
    }
    out
}

fn parse_music_label_maps(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
    track_labels: &mut BTreeMap<String, String>,
    track_ref_labels: &mut BTreeMap<String, String>,
) {
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return;
    };
    for (key, item) in obj {
        match key.as_str() {
            "tracks" => {
                let Some(map) = item.as_object() else {
                    warnings.push(format!("{path}.tracks: must be a JSON object; ignored"));
                    continue;
                };
                for (row, label) in map {
                    let valid_index = !row.is_empty()
                        && row.chars().all(|c| c.is_ascii_digit())
                        && row.parse::<usize>().is_ok();
                    if !valid_index {
                        warnings.push(format!(
                            "{path}.tracks.{row}: expected decimal 0-based row index; ignored"
                        ));
                        continue;
                    }
                    let normalized = row.parse::<usize>().unwrap().to_string();
                    match label.as_str() {
                        Some(text) => {
                            track_labels.insert(normalized, text.to_string());
                        }
                        None if label.is_null() => {}
                        None => warnings.push(format!(
                            "{path}.tracks.{row}: label must be a string; ignored"
                        )),
                    }
                }
            }
            "track_refs" => {
                let Some(map) = item.as_object() else {
                    warnings.push(format!("{path}.track_refs: must be a JSON object; ignored"));
                    continue;
                };
                for (reference, label) in map {
                    if reference.is_empty() {
                        warnings.push(format!("{path}.track_refs: empty reference key ignored"));
                        continue;
                    }
                    match label.as_str() {
                        Some(text) => {
                            track_ref_labels.insert(reference.clone(), text.to_string());
                        }
                        None if label.is_null() => {}
                        None => warnings.push(format!(
                            "{path}.track_refs.{reference}: label must be a string; ignored"
                        )),
                    }
                }
            }
            other => warnings.push(format!("{path}.{other}: unknown key ignored")),
        }
    }
}

fn parse_likability_overlay_value(
    value: &Value,
    path: &str,
    spec: &mut UiLabelOverlayPackSpec,
    warnings: &mut Vec<String>,
) {
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return;
    };
    let mut label_obj = serde_json::Map::new();
    for (key, item) in obj {
        match key.as_str() {
            "mode" => match item.as_str() {
                Some(text) if text.trim().eq_ignore_ascii_case("inherit") => {
                    spec.likability_mode = None;
                }
                Some(text) => match UiLabelOverlayMode::parse(text) {
                    Some(mode) => spec.likability_mode = Some(mode),
                    None => warnings.push(format!(
                        "{path}.mode: expected inherit|off|overrides|on|auto (got {text:?}); ignored"
                    )),
                },
                None if item.is_null() => {}
                None => warnings.push(format!(
                    "{path}.mode: must be a string inherit|off|overrides|on|auto; ignored"
                )),
            },
            "built_in_defaults" => match item.as_bool() {
                Some(flag) => spec.likability_built_in_defaults = Some(flag),
                None if item.is_null() => {}
                None => warnings.push(format!(
                    "{path}.built_in_defaults: must be a boolean; ignored"
                )),
            },
            "labels" | "display_labels" => {
                let parsed =
                    parse_likability_overlay_labels(item, &format!("{path}.{key}"), warnings);
                for (role, label) in parsed {
                    spec.likability_labels.insert(role, label);
                }
            }
            "boxes" => {
                let (local, logical) = parse_likability_boxes_content(
                    item,
                    &format!("{path}.boxes"),
                    warnings,
                );
                for (role, rect) in local {
                    spec.boxes.likability.insert(role, rect);
                }
                for (role, rect) in logical {
                    spec.boxes.likability_logical.insert(role, rect);
                }
            }
            "style" | "styles" => {
                parse_likability_styles_value(
                    item,
                    &format!("{path}.{key}"),
                    &mut spec.styles.likability,
                    &mut spec.styles.likability_roles,
                    warnings,
                );
            }
            _ => {
                label_obj.insert(key.clone(), item.clone());
            }
        }
    }
    if !label_obj.is_empty() {
        let parsed = parse_likability_overlay_labels(
            &Value::Object(label_obj),
            path,
            warnings,
        );
        for (role, label) in parsed {
            spec.likability_labels.insert(role, label);
        }
    }
}

fn parse_selection_overlay_value(
    value: &Value,
    path: &str,
    spec: &mut UiLabelOverlayPackSpec,
    warnings: &mut Vec<String>,
) {
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return;
    };
    for (key, item) in obj {
        match key.as_str() {
            "card_roles" => {
                spec.selection_card_labels = Box::new(parse_role_label_map(
                    item,
                    &SELECTION_OVERLAY_CARD_ROLES,
                    &format!("{path}.card_roles"),
                    warnings,
                ));
            }
            "action_roles" => {
                spec.selection_action_labels = Box::new(parse_role_label_map(
                    item,
                    &SELECTION_OVERLAY_ACTION_ROLES,
                    &format!("{path}.action_roles"),
                    warnings,
                ));
            }
            "branch_buttons" => {
                spec.selection_branch_labels = Box::new(parse_role_label_map(
                    item,
                    &SELECTION_OVERLAY_BRANCH_ROLES,
                    &format!("{path}.branch_buttons"),
                    warnings,
                ));
            }
            "style" => {
                let Some(style_obj) = item.as_object() else {
                    warnings.push(format!("{path}.style: must be a JSON object; ignored"));
                    continue;
                };
                for (style_key, style_item) in style_obj {
                    let target = match style_key.as_str() {
                        "card_footer" => &mut *spec.styles.selection_card_footer,
                        "action_explore" => &mut *spec.styles.selection_action_explore,
                        "action_skip" => &mut *spec.styles.selection_action_skip,
                        "branch_button" => &mut *spec.styles.selection_branch_button,
                        other => {
                            warnings.push(format!(
                                "{path}.style.{other}: unknown selection style group ignored"
                            ));
                            continue;
                        }
                    };
                    *target = parse_style_entry(
                        style_item,
                        &format!("{path}.style.{style_key}"),
                        warnings,
                    );
                }
            }
            "boxes" => {
                let Some(boxes_obj) = item.as_object() else {
                    warnings.push(format!("{path}.boxes: must be a JSON object; ignored"));
                    continue;
                };
                for (group, group_item) in boxes_obj {
                    let Some(group_obj) = group_item.as_object() else {
                        warnings.push(format!(
                            "{path}.boxes.{group}: must be a JSON object; ignored"
                        ));
                        continue;
                    };
                    let (allowed, target, aliases): (
                        &[&str],
                        &mut BTreeMap<String, Rect>,
                        &[(&str, &str)],
                    ) = match group.as_str() {
                        "cards" => (
                            &SELECTION_OVERLAY_CARD_ROLES,
                            &mut *spec.boxes.selection_cards,
                            &[],
                        ),
                        "action_roles" => (
                            &SELECTION_OVERLAY_ACTION_ROLES,
                            &mut *spec.boxes.selection_action_roles,
                            &[("action_explore", "explore"), ("action_skip", "skip")],
                        ),
                        "branch_buttons" => (
                            &SELECTION_OVERLAY_BRANCH_ROLES,
                            &mut *spec.boxes.selection_branch_buttons,
                            &[],
                        ),
                        other => {
                            warnings.push(format!(
                                "{path}.boxes.{other}: unknown selection boxes group ignored"
                            ));
                            continue;
                        }
                    };
                    for (role, rect_value) in group_obj {
                        let normalized = if allowed.iter().any(|a| *a == role) {
                            role.clone()
                        } else if let Some((_, canonical)) =
                            aliases.iter().find(|(alias, _)| *alias == role)
                        {
                            (*canonical).to_string()
                        } else {
                            warnings.push(format!(
                                "{path}.boxes.{group}.{role}: unknown role ignored"
                            ));
                            continue;
                        };
                        match parse_rect_value_lenient(rect_value) {
                            Some(rect) => {
                                target.insert(normalized, rect);
                            }
                            None => warnings.push(format!(
                                "{path}.boxes.{group}.{role}: expected rectangle [x,y,w,h] or box object with positive size; ignored"
                            )),
                        }
                    }
                }
            }
            other => warnings.push(format!("{path}.{other}: unknown key ignored")),
        }
    }
}

fn parse_flag(target: &mut Option<bool>, item: &Value, path: &str, warnings: &mut Vec<String>) {
    match item.as_bool() {
        Some(flag) => *target = Some(flag),
        None if item.is_null() => {}
        None => warnings.push(format!("{path}: must be a boolean; ignored")),
    }
}

/// Each struct's `role_group` gives the roles of a label group and where the
/// struct keeps that group's labels.
impl UiLabelOverlayPackSpec {
    fn role_group(
        &mut self,
        group: &str,
    ) -> Option<(&'static [&'static str], &mut BTreeMap<String, String>)> {
        Some(match group {
            "title" => (&UI_TITLE_ROLES, &mut self.title_labels),
            "name_dialog" => (&UI_NAME_DIALOG_ROLES, &mut self.name_dialog_labels),
            "save_load" => (&SAVE_LOAD_OVERLAY_ROLES, &mut self.save_load_labels),
            "gallery_common" => (&GALLERY_COMMON_OVERLAY_ROLES, &mut self.gallery_common_labels),
            "gallery_cg" => (&GALLERY_CG_OVERLAY_ROLES, &mut self.gallery_cg_labels),
            "gallery_scene" => (&GALLERY_SCENE_OVERLAY_ROLES, &mut self.gallery_scene_captions),
            "gallery_detail" => (&GALLERY_DETAIL_OVERLAY_ROLES, &mut self.gallery_detail_labels),
            "command_strip" => (&COMMAND_STRIP_OVERLAY_ROLES, &mut self.command_strip_labels),
            "opacity_popup" => (&OPACITY_POPUP_OVERLAY_ROLES, &mut self.opacity_popup_labels),
            "confirm" => (&CONFIRM_OVERLAY_ROLES, &mut self.confirm_labels),
            _ => return None,
        })
    }
}

pub fn parse_ui_label_overlay(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> UiLabelOverlayPackSpec {
    if value.is_null() {
        return UiLabelOverlayPackSpec::default();
    }
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be a JSON object; ignored"));
        return UiLabelOverlayPackSpec::default();
    };
    let mut spec = UiLabelOverlayPackSpec::default();
    for (key, item) in obj {
        match key.as_str() {
            "mode" => match item.as_str() {
                Some(text) => match UiLabelOverlayMode::parse(text) {
                    Some(mode) => spec.mode = Some(mode),
                    None => warnings.push(format!(
                        "{path}.mode: expected off|overrides|on|auto (got {text:?}); ignored"
                    )),
                },
                None if item.is_null() => {}
                None => warnings.push(format!(
                    "{path}.mode: must be a string off|overrides|on|auto; ignored"
                )),
            },
            "built_in_defaults" => parse_flag(
                &mut spec.built_in_defaults,
                item,
                &format!("{path}.{key}"),
                warnings,
            ),
            "labels_file" => match item.as_str() {
                Some(text) if text.is_empty() => {}
                Some(text) => spec.labels_file = Some(text.to_string()),
                None if item.is_null() => {}
                None => warnings.push(format!(
                    "{path}.labels_file: must be a string path; ignored"
                )),
            },
            "title" | "name_dialog" | "save_load" | "gallery_common" | "gallery_detail"
            | "opacity_popup" | "confirm" => {
                if let Some((roles, labels)) = spec.role_group(key) {
                    *labels = parse_role_label_map(item, roles, &format!("{path}.{key}"), warnings);
                }
            }
            "gallery_cg" | "gallery_scene" => {
                let Some(obj) = item.as_object() else {
                    warnings.push(format!(
                        "{path}.{key}: must be a JSON object; ignored"
                    ));
                    continue;
                };
                let mut role_map = serde_json::Map::new();
                for (inner_key, inner_value) in obj {
                    if inner_key == "group_names" {
                        let parsed = parse_group_name_labels(
                            inner_value,
                            &format!("{path}.{key}.group_names"),
                            warnings,
                        );
                        if key == "gallery_cg" {
                            spec.gallery_cg_group_names = parsed;
                        } else {
                            spec.gallery_scene_group_names = parsed;
                        }
                    } else {
                        role_map.insert(inner_key.clone(), inner_value.clone());
                    }
                }
                if let Some((roles, labels)) = spec.role_group(key) {
                    let value = Value::Object(role_map);
                    *labels =
                        parse_role_label_map(&value, roles, &format!("{path}.{key}"), warnings);
                }
            }
            "music" => {
                parse_music_label_maps(
                    item,
                    &format!("{path}.music"),
                    warnings,
                    &mut spec.music_track_labels,
                    &mut spec.music_track_ref_labels,
                );
            }
            "command_strip" => {
                let mut filtered = item.clone();
                if let Some(obj) = item.as_object() {
                    let mut rest = serde_json::Map::new();
                    for (inner_key, inner_value) in obj {
                        if matches!(
                            inner_key.as_str(),
                            "hide_label"
                                | "draw_hide_label"
                                | "command_strip_hide_label"
                                | "show_hide_label"
                        ) {
                            parse_flag(
                                &mut spec.command_strip_hide_label,
                                inner_value,
                                &format!("{path}.command_strip.{inner_key}"),
                                warnings,
                            );
                        } else {
                            rest.insert(inner_key.clone(), inner_value.clone());
                        }
                    }
                    filtered = Value::Object(rest);
                }
                spec.command_strip_labels = parse_role_label_map(
                    &filtered,
                    &COMMAND_STRIP_OVERLAY_ROLES,
                    &format!("{path}.command_strip"),
                    warnings,
                );
            }
            "likability" => {
                parse_likability_overlay_value(
                    item,
                    &format!("{path}.likability"),
                    &mut spec,
                    warnings,
                );
            }
            "selection" => {
                parse_selection_overlay_value(
                    item,
                    &format!("{path}.selection"),
                    &mut spec,
                    warnings,
                );
            }
            "hide_label" | "command_strip_hide_label" | "draw_hide_label"
            | "show_hide_label" => parse_flag(
                &mut spec.command_strip_hide_label,
                item,
                &format!("{path}.{key}"),
                warnings,
            ),
            "coordinate_space" => match item.as_str() {
                Some("local") => spec.boxes.save_load_local_coords = true,
                Some("logical") => spec.boxes.save_load_local_coords = false,
                Some(other) => warnings.push(format!(
                    "{path}.coordinate_space: expected \"local\" or \"logical\" (got {other:?}); ignored"
                )),
                None if item.is_null() => {}
                None => warnings.push(format!(
                    "{path}.coordinate_space: must be a string; ignored"
                )),
            },
            "style" => match item.as_object() {
                Some(style_obj) => {
                    for (style_key, style_item) in style_obj {
                        let mut groups = spec.styles.groups_mut().into_iter();
                        let Some((_, target)) = groups.find(|(name, _)| name == style_key) else {
                            warnings.push(format!(
                                "{path}.style.{style_key}: unknown style group ignored"
                            ));
                            continue;
                        };
                        *target = parse_style_entry(
                            style_item,
                            &format!("{path}.style.{style_key}"),
                            warnings,
                        );
                    }
                }
                None if item.is_null() => {}
                None => warnings.push(format!("{path}.style: must be a JSON object; ignored")),
            },
            "boxes" => {
                let local_coords = spec.boxes.save_load_local_coords;
                let mut parsed = parse_boxes(item, &format!("{path}.boxes"), warnings);
                if local_coords {
                    parsed.save_load_local_coords = true;
                }
                spec.boxes = parsed;
            }
            other => warnings.push(format!("{path}.{other}: unknown key ignored")),
        }
    }
    spec
}

// ---------------------------------------------------------------------------
// External label files

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ExternalUiLabels {
    pub title: BTreeMap<String, String>,
    pub name_dialog: BTreeMap<String, String>,
    pub save_load: BTreeMap<String, String>,
    pub gallery_common: BTreeMap<String, String>,
    pub gallery_cg: BTreeMap<String, String>,
    pub gallery_scene: BTreeMap<String, String>,
    pub gallery_cg_group_names: BTreeMap<String, (String, Option<String>)>,
    pub gallery_scene_group_names: BTreeMap<String, (String, Option<String>)>,
    pub gallery_detail: BTreeMap<String, String>,
    pub music_tracks: BTreeMap<String, String>,
    pub music_track_refs: BTreeMap<String, String>,
    pub command_strip: BTreeMap<String, String>,
    pub opacity_popup: BTreeMap<String, String>,
    pub confirm: BTreeMap<String, String>,
    pub likability: BTreeMap<String, String>,
    pub likability_local_boxes: BTreeMap<String, Rect>,
    pub likability_logical_boxes: BTreeMap<String, Rect>,
    pub likability_style: UiLabelStyle,
    pub likability_role_styles: BTreeMap<String, UiLabelStyle>,
    pub selection_cards: BTreeMap<String, String>,
    pub selection_actions: BTreeMap<String, String>,
    pub selection_branch: BTreeMap<String, String>,
    pub warnings: Vec<String>,
}

/// The non-null `likability` member of a `boxes` or `style` object.
fn likability_member(item: &Value) -> Option<&Value> {
    item.as_object()?.get("likability").filter(|v| !v.is_null())
}

/// A decimal 0-based row index in canonical form.
fn decimal_row_index(row: &str) -> Option<String> {
    let digits = !row.is_empty() && row.chars().all(|c| c.is_ascii_digit());
    let index = row.parse::<usize>().ok().filter(|_| digits)?;
    Some(index.to_string())
}

impl ExternalUiLabels {
    fn role_group(
        &mut self,
        group: &str,
    ) -> Option<(&'static [&'static str], &mut BTreeMap<String, String>)> {
        Some(match group {
            "title" => (&UI_TITLE_ROLES, &mut self.title),
            "name_dialog" => (&UI_NAME_DIALOG_ROLES, &mut self.name_dialog),
            "save_load" => (&SAVE_LOAD_OVERLAY_ROLES, &mut self.save_load),
            "gallery_common" => (&GALLERY_COMMON_OVERLAY_ROLES, &mut self.gallery_common),
            "gallery_cg" => (&GALLERY_CG_OVERLAY_ROLES, &mut self.gallery_cg),
            "gallery_scene" => (&GALLERY_SCENE_OVERLAY_ROLES, &mut self.gallery_scene),
            "gallery_detail" => (&GALLERY_DETAIL_OVERLAY_ROLES, &mut self.gallery_detail),
            "command_strip" => (&COMMAND_STRIP_OVERLAY_ROLES, &mut self.command_strip),
            "opacity_popup" => (&OPACITY_POPUP_OVERLAY_ROLES, &mut self.opacity_popup),
            "confirm" => (&CONFIRM_OVERLAY_ROLES, &mut self.confirm),
            "selection.card_roles" => (&SELECTION_OVERLAY_CARD_ROLES, &mut self.selection_cards),
            "selection.action_roles" => (&SELECTION_OVERLAY_ACTION_ROLES, &mut self.selection_actions),
            "selection.branch_buttons" => (&SELECTION_OVERLAY_BRANCH_ROLES, &mut self.selection_branch),
            _ => return None,
        })
    }
}

fn parse_external_likability_table(
    table: &Value,
    path: &str,
    out: &mut ExternalUiLabels,
) -> std::result::Result<(), String> {
    let Some(obj) = table.as_object() else {
        return Err(format!("UI labels {path} must be a JSON object"));
    };
    let structured = obj.keys().any(|key| {
        matches!(
            key.as_str(),
            "labels"
                | "display_labels"
                | "boxes"
                | "styles"
                | "style"
                | "mode"
                | "built_in_defaults"
        )
    });
    if !structured {
        let mut parsed =
            parse_likability_overlay_labels(table, &format!("UI labels {path}"), &mut out.warnings);
        out.likability.append(&mut parsed);
        return Ok(());
    }
    let mut direct = serde_json::Map::new();
    for (key, item) in obj {
        match key.as_str() {
            "mode" | "built_in_defaults" => {}
            "labels" | "display_labels" => {
                let path = format!("UI labels {path}.{key}");
                out.likability
                    .extend(parse_likability_overlay_labels(item, &path, &mut out.warnings));
            }
            "boxes" => out.add_likability_boxes(item, &format!("UI labels {path}.boxes")),
            "styles" | "style" => {
                parse_likability_styles_value(
                    item,
                    &format!("UI labels {path}.{key}"),
                    &mut out.likability_style,
                    &mut out.likability_role_styles,
                    &mut out.warnings,
                );
            }
            _ => {
                direct.insert(key.clone(), item.clone());
            }
        }
    }
    if !direct.is_empty() {
        let path = format!("UI labels {path}");
        out.likability.extend(parse_likability_overlay_labels(
            &Value::Object(direct),
            &path,
            &mut out.warnings,
        ));
    }
    Ok(())
}

impl ExternalUiLabels {
    pub fn from_json_str(text: &str) -> std::result::Result<Self, String> {
        let value: Value =
            serde_json::from_str(text).map_err(|e| format!("invalid UI labels JSON: {e}"))?;
        Self::from_value(&value)
    }

    pub fn from_value(value: &Value) -> std::result::Result<Self, String> {
        let Some(root) = value.as_object() else {
            return Err("UI labels file must be a JSON object".into());
        };
        let mut out = ExternalUiLabels::default();
        for (key, item) in root {
            match key.as_str() {
                "selection" => {
                    let Some(obj) = item.as_object() else {
                        return Err("UI labels selection must be a JSON object".into());
                    };
                    for (inner_key, inner_value) in obj {
                        if matches!(inner_key.as_str(), "style" | "boxes") {
                            continue;
                        }
                        let group = format!("selection.{inner_key}");
                        if out.role_group(&group).is_none() {
                            out.warnings
                                .push(format!("UI labels {group}: unknown key ignored"));
                            continue;
                        }
                        let Some(map) = inner_value.as_object() else {
                            out.warnings
                                .push(format!("UI labels {group} must be a JSON object; ignored"));
                            continue;
                        };
                        for (role, value) in map {
                            out.add_role_label(&group, role, &format!("{group}.{role}"), value);
                        }
                    }
                }
                "title" | "name_dialog" | "save_load" | "gallery_common" | "gallery_cg"
                | "gallery_scene" | "gallery_detail" | "command_strip" | "opacity_popup"
                | "confirm" => {
                    let Some(obj) = item.as_object() else {
                        return Err(format!(
                            "UI labels {key} must be a JSON object of role -> string"
                        ));
                    };
                    for (role, value) in obj {
                        let names = match key.as_str() {
                            "gallery_cg" => Some(&mut out.gallery_cg_group_names),
                            "gallery_scene" => Some(&mut out.gallery_scene_group_names),
                            _ => None,
                        };
                        if let Some(names) = names.filter(|_| role == "group_names") {
                            let path = format!("UI labels {key}.group_names");
                            *names = parse_group_name_labels(value, &path, &mut out.warnings);
                            continue;
                        }
                        out.add_role_label(key, role, &format!("{key}.{role}"), value);
                    }
                }
                "likability" => {
                    parse_external_likability_table(item, "likability", &mut out)?;
                }
                "boxes" => {
                    if let Some(inner) = likability_member(item) {
                        out.add_likability_boxes(inner, "UI labels boxes.likability");
                    }
                }
                "styles" | "style" => {
                    if let Some(inner) = likability_member(item) {
                        out.add_likability_styles(inner, "UI labels style.likability");
                    }
                }
                "ui_label_overlay" => {
                    let Some(overlay_obj) = item.as_object() else {
                        out.warnings.push(
                            "UI labels ui_label_overlay must be a JSON object; ignored".into(),
                        );
                        continue;
                    };
                    for (inner_key, inner_value) in overlay_obj {
                        match inner_key.as_str() {
                            "likability" => {
                                parse_external_likability_table(
                                    inner_value,
                                    "ui_label_overlay.likability",
                                    &mut out,
                                )?;
                            }
                            "boxes" => {
                                if let Some(inner) = likability_member(inner_value) {
                                    out.add_likability_boxes(
                                        inner,
                                        "UI labels ui_label_overlay.boxes.likability",
                                    );
                                }
                            }
                            "styles" | "style" => {
                                if let Some(inner) = likability_member(inner_value) {
                                    out.add_likability_styles(
                                        inner,
                                        "UI labels ui_label_overlay.style.likability",
                                    );
                                }
                            }
                            "mode" | "built_in_defaults" | "labels_file"
                            | "title" | "name_dialog" | "save_load" | "gallery_common"
                            | "gallery_cg" | "gallery_scene" | "gallery_detail" | "music"
                            | "command_strip" | "opacity_popup" | "confirm" | "selection" => {}
                            other => out.warnings.push(format!(
                                "UI labels ui_label_overlay.{other}: unknown key ignored"
                            )),
                        }
                    }
                }
                "music" => {
                    let Some(obj) = item.as_object() else {
                        return Err("UI labels music must be a JSON object".into());
                    };
                    for (inner_key, inner_value) in obj {
                        let Some(map) = inner_value.as_object() else {
                            return Err(format!(
                                "UI labels music.{inner_key} must be a JSON object"
                            ));
                        };
                        match inner_key.as_str() {
                            "tracks" => {
                                for (row, value) in map {
                                    let Some(row_index) = decimal_row_index(row) else {
                                        out.warnings.push(format!(
                                            "UI labels music.tracks.{row}: expected decimal 0-based row index; ignored"
                                        ));
                                        continue;
                                    };
                                    match value.as_str() {
                                        Some(text) => {
                                            out.music_tracks.insert(row_index, text.to_string());
                                        }
                                        None => out.warnings.push(format!(
                                            "UI labels music.tracks.{row}: label must be a string; ignored"
                                        )),
                                    }
                                }
                            }
                            "track_refs" => {
                                for (reference, value) in map {
                                    match value.as_str() {
                                        Some(text) => {
                                            out.music_track_refs
                                                .insert(reference.clone(), text.to_string());
                                        }
                                        None => out.warnings.push(format!(
                                            "UI labels music.track_refs.{reference}: label must be a string; ignored"
                                        )),
                                    }
                                }
                            }
                            other => out
                                .warnings
                                .push(format!("UI labels music.{other}: unknown key ignored")),
                        }
                    }
                }
                other => out.add_dotted_label(other, item),
            }
        }
        Ok(out)
    }

    fn add_likability_boxes(&mut self, content: &Value, path: &str) {
        let (local, logical) = parse_likability_boxes_content(content, path, &mut self.warnings);
        self.likability_local_boxes.extend(local);
        self.likability_logical_boxes.extend(logical);
    }

    fn add_likability_styles(&mut self, content: &Value, path: &str) {
        parse_likability_styles_value(
            content,
            path,
            &mut self.likability_style,
            &mut self.likability_role_styles,
            &mut self.warnings,
        );
    }

    /// Store one role label of a group; `name` identifies it in warnings.
    fn add_role_label(&mut self, group: &str, role: &str, name: &str, value: &Value) {
        let known = self
            .role_group(group)
            .filter(|(roles, _)| roles.contains(&role));
        let problem = match (known, value.as_str()) {
            (Some((_, labels)), Some(text)) => {
                labels.insert(role.to_string(), text.to_string());
                return;
            }
            (Some(_), None) => "label must be a string; ignored",
            (None, _) => "unknown role ignored",
        };
        self.warnings.push(format!("UI labels {name}: {problem}"));
    }

    /// A top-level `group.role` key, or a bare title or name dialog role.
    fn add_dotted_label(&mut self, key: &str, item: &Value) {
        if let Some(rest) = key.strip_prefix("selection.") {
            if let Some((list, role)) = rest.split_once('.') {
                let group = format!("selection.{list}");
                if self.role_group(&group).is_some() {
                    return self.add_role_label(&group, role, key, item);
                }
            }
            // Flat `selection.<role>` shorthand for the unique canonical
            // selection role names.
            let group = [
                "selection.card_roles",
                "selection.action_roles",
                "selection.branch_buttons",
            ]
            .into_iter()
            .find(|group| {
                self.role_group(group)
                    .is_some_and(|(roles, _)| roles.contains(&rest))
            });
            return match group {
                Some(group) => self.add_role_label(group, rest, key, item),
                None => self
                    .warnings
                    .push(format!("UI labels {key}: unknown key ignored")),
            };
        }
        if let Some(role) = key.strip_prefix("likability.") {
            let canonical = crate::likability::canonical_likability_role_key(role);
            match (canonical, item) {
                (Some(key), Value::String(text)) => {
                    self.likability.insert(key, text.clone());
                }
                (Some(_), Value::Null) => {}
                (Some(_), _) => self.warnings.push(format!(
                    "UI labels {key}: label must be a string or null; ignored"
                )),
                (None, _) => self
                    .warnings
                    .push(format!("UI labels {key}: unknown role ignored")),
            }
        } else if let Some(row) = key.strip_prefix("music.tracks.") {
            match (decimal_row_index(row), item.as_str()) {
                (Some(row), Some(text)) => {
                    self.music_tracks.insert(row, text.to_string());
                }
                (Some(_), None) => self.warnings.push(format!(
                    "UI labels {key}: label must be a string; ignored"
                )),
                (None, _) => self
                    .warnings
                    .push(format!("UI labels {key}: invalid row index ignored")),
            }
        } else if let Some(reference) = key.strip_prefix("music.track_refs.") {
            match item.as_str() {
                Some(text) => {
                    self.music_track_refs
                        .insert(reference.to_string(), text.to_string());
                }
                None => self.warnings.push(format!(
                    "UI labels {key}: label must be a string; ignored"
                )),
            }
        } else if let Some((group, role)) = key
            .split_once('.')
            .filter(|(group, _)| self.role_group(group).is_some())
        {
            self.add_role_label(group, role, key, item);
        } else if let Some(group) = ["title", "name_dialog"].into_iter().find(|group| {
            self.role_group(group)
                .is_some_and(|(roles, _)| roles.contains(&key))
        }) {
            self.add_role_label(group, key, key, item);
        } else {
            self.warnings
                .push(format!("UI labels {key}: unknown key ignored"));
        }
    }

    pub fn load_file(path: impl AsRef<Path>) -> std::result::Result<Self, String> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("could not read UI labels file {}: {e}", path.display()))?;
        Self::from_json_str(&text)
            .map_err(|e| format!("invalid UI labels file {}: {e}", path.display()))
    }
}

// ---------------------------------------------------------------------------
// Resolution / precedence

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct UiLabelRuntimeSources {
    pub cli_mode: Option<UiLabelOverlayMode>,
    pub cli_labels_path: Option<String>,
    pub config_mode: Option<String>,
    pub config_labels_path: Option<String>,
    pub pack_source_path: Option<std::path::PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedUiLabelOverlay {
    pub mode: UiLabelOverlayMode,
    pub effective_mode: UiLabelOverlayMode,
    pub built_in_defaults: bool,
    pub labels_file: Option<String>,
    pub title_labels: BTreeMap<String, String>,
    pub name_dialog_labels: BTreeMap<String, String>,
    pub save_load_labels: BTreeMap<String, String>,
    pub styles: UiLabelStyles,
    pub boxes: UiLabelBoxes,
}

impl Default for ResolvedUiLabelOverlay {
    fn default() -> Self {
        Self {
            mode: UiLabelOverlayMode::Off,
            effective_mode: UiLabelOverlayMode::Off,
            built_in_defaults: false,
            labels_file: None,
            title_labels: BTreeMap::new(),
            name_dialog_labels: BTreeMap::new(),
            save_load_labels: BTreeMap::new(),
            styles: UiLabelStyles::default(),
            boxes: UiLabelBoxes::default(),
        }
    }
}

/// A resolved label; empty entries mean the role opted out.
fn label_in<'a>(labels: &'a BTreeMap<String, String>, role: &str) -> Option<&'a str> {
    labels
        .get(role)
        .map(String::as_str)
        .filter(|s| !s.is_empty())
}

fn group_name_in<'a>(
    names: &'a BTreeMap<String, (String, Option<String>)>,
    group: &str,
) -> Option<(&'a str, Option<&'a str>)> {
    let (name, reading) = names.get(group)?;
    (!name.is_empty()).then(|| (name.as_str(), reading.as_deref()))
}

impl ResolvedUiLabelOverlay {
    pub fn is_enabled(&self) -> bool {
        self.effective_mode != UiLabelOverlayMode::Off
    }

    pub fn title_label(&self, role: &str) -> Option<&str> {
        label_in(&self.title_labels, role)
    }

    pub fn name_dialog_label(&self, role: &str) -> Option<&str> {
        label_in(&self.name_dialog_labels, role)
    }

    pub fn save_load_label(&self, role: &str) -> Option<&str> {
        label_in(&self.save_load_labels, role)
    }

    pub fn title_box(&self, role: &str) -> Option<Rect> {
        self.boxes.title.get(role).copied()
    }

    pub fn name_dialog_box(&self, role: &str) -> Option<Rect> {
        self.boxes.name_dialog.get(role).copied()
    }

    pub fn command_strip_label(&self, role: &str) -> Option<&str> {
        label_in(&self.boxes.resolved_command_strip_labels, role)
    }

    pub fn opacity_popup_label(&self, key: &str) -> Option<&str> {
        label_in(&self.boxes.resolved_opacity_popup_labels, key)
    }

    pub fn confirm_label(&self, role: &str) -> Option<&str> {
        label_in(&self.boxes.resolved_confirm_labels, role)
    }

    pub fn likability_label(&self, role: &str) -> Option<&str> {
        label_in(&self.boxes.resolved_likability_labels, role)
    }

    pub fn selection_card_label(&self, role: &str) -> Option<&str> {
        label_in(&self.boxes.resolved_selection_card_labels, role)
    }

    pub fn selection_action_label(&self, role: &str) -> Option<&str> {
        let normalized = match role {
            "action_explore" => "explore",
            "action_skip" => "skip",
            other => other,
        };
        label_in(&self.boxes.resolved_selection_action_labels, normalized)
    }

    pub fn selection_branch_label(&self, role: &str) -> Option<&str> {
        label_in(&self.boxes.resolved_selection_branch_labels, role)
    }

    pub fn gallery_common_label(&self, role: &str) -> Option<&str> {
        label_in(&self.boxes.resolved_gallery_common_labels, role)
    }

    pub fn gallery_cg_label(&self, role: &str) -> Option<&str> {
        label_in(&self.boxes.resolved_gallery_cg_labels, role)
    }

    pub fn gallery_scene_caption(&self, role: &str) -> Option<&str> {
        label_in(&self.boxes.resolved_gallery_scene_captions, role)
    }

    pub fn gallery_detail_label(&self, role: &str) -> Option<&str> {
        label_in(&self.boxes.resolved_gallery_detail_labels, role)
    }

    /// Resolved runtime-group nameplate label for a CG/Scene gallery group:
    /// `(name, optional reading)`. Missing keys and explicit empty `name`
    /// opt-outs both return `None` so baked nameplate art remains.
    pub fn gallery_cg_group_name(&self, group: &str) -> Option<(&str, Option<&str>)> {
        group_name_in(&self.boxes.resolved_gallery_cg_group_names, group)
    }

    pub fn gallery_scene_group_name(&self, group: &str) -> Option<(&str, Option<&str>)> {
        group_name_in(&self.boxes.resolved_gallery_scene_group_names, group)
    }

    /// Resolve one music track label with presence-aware precedence:
    /// external row-index > external track-ref > pack row-index > pack
    /// track-ref > legacy pack `music.tracks[].label`. Explicit empty strings
    /// opt out and stop lower-precedence fallback.
    pub fn music_track_label(
        &self,
        row_index: usize,
        reference_keys: &[&str],
        legacy_label: Option<&str>,
    ) -> Option<String> {
        if !self.is_enabled() {
            return None;
        }
        let row_key = row_index.to_string();
        let refs = reference_keys.iter().copied().filter(|key| !key.is_empty());
        for map in [
            &self.boxes.resolved_external_music_track_labels,
            &self.boxes.resolved_external_music_track_ref_labels,
            &self.boxes.resolved_music_track_labels,
            &self.boxes.resolved_music_track_ref_labels,
        ] {
            let mut keys = std::iter::once(row_key.as_str()).chain(refs.clone());
            if let Some(value) = keys.find_map(|key| map.get(key)) {
                return Some(value.clone()).filter(|value| !value.is_empty());
            }
        }
        legacy_label
            .filter(|text| !text.is_empty())
            .map(str::to_string)
    }
}

/// The first layer that names a role is final, so an explicit "" opts out. A
/// role no layer names takes the built-in default when defaults are enabled.
fn resolve_role_group<'a, 'r>(
    target: &mut BTreeMap<String, String>,
    roles: impl IntoIterator<Item = &'r str>,
    external: &BTreeMap<String, String>,
    pack: &BTreeMap<String, String>,
    legacy: impl Fn(&str) -> Option<&'a String>,
    builtins: &[(&str, &'static str)],
    use_defaults: bool,
) {
    for role in roles {
        let text = match external
            .get(role)
            .or_else(|| pack.get(role))
            .or_else(|| legacy(role))
        {
            Some(text) => Some(text.as_str()),
            None => builtin_label(builtins, role).filter(|_| use_defaults),
        };
        if let Some(text) = text.filter(|text| !text.is_empty()) {
            target.insert(role.to_string(), text.to_string());
        }
    }
}

/// Labels taken from older pack formats, by control.
#[derive(Debug, Clone, Default)]
pub struct LegacyLabels {
    pub title: BTreeMap<String, String>,
    pub name_dialog: BTreeMap<String, String>,
    pub save_load: BTreeMap<String, String>,
    pub command_strip: BTreeMap<String, String>,
    pub opacity_popup: BTreeMap<String, String>,
    pub confirm: BTreeMap<String, String>,
    pub likability: BTreeMap<String, String>,
    pub selection_cards: BTreeMap<String, String>,
    pub selection_actions: BTreeMap<String, String>,
    pub selection_branches: BTreeMap<String, String>,
}

impl LegacyLabels {
    /// Add the command strip, popup, confirmation and selection entries of a
    /// legacy `display_labels` value (or a selection pack section carrying its
    /// own nested `display_labels`). Later values replace earlier ones.
    pub fn add_display_labels(&mut self, value: &Value) {
        collect_command_labels(value, self);
        collect_selection_labels(value, self);
    }
}

fn collect_command_labels(value: &Value, out: &mut LegacyLabels) {
    fn collect_object(obj: &serde_json::Map<String, Value>, out: &mut LegacyLabels) {
        for (key, item) in obj {
            let (target, allowed): (&mut BTreeMap<String, String>, &[&str]) = match key.as_str() {
                "command_strip" | "command_roles" | "command_labels" => {
                    (&mut out.command_strip, &COMMAND_STRIP_OVERLAY_ROLES)
                }
                "opacity_popup" | "transparency_popup" => (&mut out.opacity_popup, &OPACITY_POPUP_OVERLAY_ROLES),
                "confirm" | "confirm_roles" => (&mut out.confirm, &CONFIRM_OVERLAY_ROLES),
                _ => continue,
            };
            let Some(map) = item.as_object() else {
                continue;
            };
            for (role, label) in map {
                if !allowed.contains(&role.as_str()) {
                    continue;
                }
                if let Some(text) = label.as_str() {
                    if !text.is_empty() {
                        target.insert(role.clone(), text.to_string());
                    }
                }
            }
        }
    }
    if let Some(obj) = value.as_object() {
        collect_object(obj, out);
        if let Some(inner) = obj.get("display_labels").and_then(Value::as_object) {
            collect_object(inner, out);
        }
        for (key, value) in obj {
            if let Some(role) = key.strip_prefix("command_strip.") {
                if COMMAND_STRIP_OVERLAY_ROLES.contains(&role) {
                    if let Some(text) = value.as_str().filter(|s| !s.is_empty()) {
                        out.command_strip.insert(role.to_string(), text.to_string());
                    }
                }
            } else if let Some(role) = key.strip_prefix("opacity_popup.") {
                if OPACITY_POPUP_OVERLAY_ROLES.contains(&role) {
                    if let Some(text) = value.as_str().filter(|s| !s.is_empty()) {
                        out.opacity_popup.insert(role.to_string(), text.to_string());
                    }
                }
            } else if let Some(role) = key.strip_prefix("confirm.") {
                if CONFIRM_OVERLAY_ROLES.contains(&role) {
                    if let Some(text) = value.as_str().filter(|s| !s.is_empty()) {
                        out.confirm.insert(role.to_string(), text.to_string());
                    }
                }
            }
        }
    }
}

fn collect_selection_labels(value: &Value, out: &mut LegacyLabels) {
    fn collect(obj: &serde_json::Map<String, Value>, out: &mut LegacyLabels) {
        let allowed_cards = [
            "top_0",
            "top_1",
            "top_2",
            "top_3",
            "top_4",
            "bottom_left",
            "bottom_middle",
            "bottom_middle_pre_unlock",
            "bottom_middle_unlocked",
            "bottom_right",
        ];
        for (key, item) in obj {
            let (target, allowed): (&mut BTreeMap<String, String>, &[&str]) = match key.as_str() {
                "card_roles" | "card_labels" => (&mut out.selection_cards, &allowed_cards),
                "action_roles" | "action_labels" => {
                    (&mut out.selection_actions, &SELECTION_OVERLAY_ACTION_ROLES)
                }
                "branch_buttons" | "branch_labels" => {
                    (&mut out.selection_branches, &SELECTION_OVERLAY_BRANCH_ROLES)
                }
                _ => continue,
            };
            let Some(map) = item.as_object() else {
                continue;
            };
            for (role, label) in map {
                if !allowed.contains(&role.as_str()) {
                    continue;
                }
                if let Some(text) = label.as_str() {
                    target.insert(role.clone(), text.to_string());
                }
            }
        }
    }
    if let Some(obj) = value.as_object() {
        collect(obj, out);
        if let Some(inner) = obj.get("display_labels").and_then(Value::as_object) {
            collect(inner, out);
        }
    }
}

pub fn resolve_ui_overlay(
    spec: &UiLabelOverlayPackSpec,
    legacy: &LegacyLabels,
    sources: &UiLabelRuntimeSources,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedUiLabelOverlay {
    let config_mode_parsed = match sources.config_mode.as_deref() {
        None => None,
        Some(text) if text.trim().is_empty() => None,
        Some(text) => match UiLabelOverlayMode::parse(text) {
            Some(mode) => Some(mode),
            None => {
                diagnostics.push(Diagnostic::new(
                    "warning",
                    "ui_label_overlay.config_mode_invalid",
                    format!(
                        "config ui_label_overlay value {text:?} is not off|overrides|on|auto; ignored"
                    ),
                    None,
                ));
                None
            }
        },
    };

    let cli_labels_path = sources
        .cli_labels_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let config_labels_path = sources
        .config_labels_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let (labels_path, labels_path_origin) = if let Some(path) = cli_labels_path {
        (Some(path.to_string()), "cli")
    } else if let Some(path) = config_labels_path {
        (Some(path.to_string()), "config")
    } else if let Some(path) = spec.labels_file.as_deref() {
        let resolved = if Path::new(path).is_absolute() {
            path.to_string()
        } else if let Some(pack_path) = sources.pack_source_path.as_deref() {
            pack_path
                .parent()
                .map(|parent| parent.join(path).to_string_lossy().into_owned())
                .unwrap_or_else(|| path.to_string())
        } else {
            path.to_string()
        };
        (Some(resolved), "pack")
    } else {
        (None, "")
    };

    let mode = if let Some(mode) = sources.cli_mode {
        mode
    } else if cli_labels_path.is_some() {
        UiLabelOverlayMode::Overrides
    } else if config_labels_path.is_some() && config_mode_parsed.is_none() {
        UiLabelOverlayMode::Overrides
    } else if let Some(mode) = spec.mode {
        mode
    } else if let Some(mode) = config_mode_parsed {
        mode
    } else if labels_path.is_some() {
        UiLabelOverlayMode::Overrides
    } else {
        UiLabelOverlayMode::Off
    };
    let effective_mode = mode.effective();
    if mode == UiLabelOverlayMode::Auto {
        diagnostics.push(Diagnostic::new(
            "info",
            "ui_label_overlay.auto_reserved",
            "ui_label_overlay mode \"auto\" is reserved; no OCR/language/pixel detection is performed and deterministic overrides semantics are used",
            None,
        ));
    }

    let use_defaults = effective_mode != UiLabelOverlayMode::Off
        && spec
            .built_in_defaults
            .unwrap_or(effective_mode == UiLabelOverlayMode::On);

    let mut external = ExternalUiLabels::default();
    if let Some(path) = labels_path.as_deref() {
        match ExternalUiLabels::load_file(path) {
            Ok(loaded) => {
                for warning in &loaded.warnings {
                    diagnostics.push(Diagnostic::new(
                        "warning",
                        "ui_label_overlay.labels_warning",
                        format!("UI labels ({labels_path_origin}): {warning}"),
                        None,
                    ));
                }
                external = loaded;
            }
            Err(message) => {
                diagnostics.push(Diagnostic::new(
                    "warning",
                    "ui_label_overlay.labels_file_error",
                    format!("{message}; continuing without external UI labels"),
                    None,
                ));
            }
        }
    }

    let likability_mode = if let Some(cli) = sources.cli_mode {
        cli
    } else if let Some(local) = spec.likability_mode {
        local
    } else {
        mode
    };
    let likability_effective_mode = likability_mode.effective();
    if likability_mode == UiLabelOverlayMode::Auto && mode != UiLabelOverlayMode::Auto {
        diagnostics.push(Diagnostic::new(
            "info",
            "ui_label_overlay.auto_reserved",
            "likability ui_label_overlay mode \"auto\" is reserved; no OCR/language/pixel detection is performed and deterministic overrides semantics are used",
            None,
        ));
    }
    let likability_defaults_flag = spec
        .likability_built_in_defaults
        .or(spec.built_in_defaults)
        .unwrap_or(likability_effective_mode == UiLabelOverlayMode::On);
    let likability_use_defaults =
        likability_effective_mode == UiLabelOverlayMode::On && likability_defaults_flag;
    let mut boxes = spec.boxes.clone();
    for (role, rect) in &external.likability_local_boxes {
        boxes.likability.insert(role.clone(), *rect);
        boxes.likability_logical.remove(role);
    }
    for (role, rect) in &external.likability_logical_boxes {
        boxes.likability_logical.insert(role.clone(), *rect);
        boxes.likability.remove(role);
    }
    let mut styles = spec.styles.clone();
    if external.likability_style != UiLabelStyle::default() {
        styles.likability = external.likability_style.or(&styles.likability);
        for role_style in styles.likability_roles.values_mut() {
            *role_style = external.likability_style.or(role_style);
        }
    }
    for (role, style) in &external.likability_role_styles {
        let entry = styles.likability_roles.entry(role.clone()).or_default();
        *entry = style.or(entry);
    }
    boxes.likability_effective_mode = likability_effective_mode;
    boxes.resolved_gallery_common_labels.clear();
    boxes.resolved_gallery_cg_labels.clear();
    boxes.resolved_gallery_scene_captions.clear();
    boxes.resolved_gallery_detail_labels.clear();
    boxes.resolved_gallery_cg_group_names.clear();
    boxes.resolved_gallery_scene_group_names.clear();
    boxes.resolved_music_track_labels.clear();
    boxes.resolved_music_track_ref_labels.clear();
    boxes.resolved_external_music_track_labels.clear();
    boxes.resolved_external_music_track_ref_labels.clear();
    boxes.resolved_command_strip_labels.clear();
    boxes.resolved_opacity_popup_labels.clear();
    boxes.resolved_confirm_labels.clear();
    boxes.resolved_likability_labels.clear();
    boxes.resolved_selection_card_labels.clear();
    boxes.resolved_selection_action_labels.clear();
    boxes.resolved_selection_branch_labels.clear();
    let mut title_labels = BTreeMap::new();
    let mut name_dialog_labels = BTreeMap::new();
    let mut save_load_labels = BTreeMap::new();
    if effective_mode != UiLabelOverlayMode::Off {
        resolve_role_group(
            &mut title_labels,
            UI_TITLE_ROLES,
            &external.title,
            &spec.title_labels,
            |role| legacy.title.get(role).filter(|text| !text.is_empty()),
            &TITLE_OVERLAY_BUILTIN_LABELS,
            use_defaults,
        );
        resolve_role_group(
            &mut name_dialog_labels,
            UI_NAME_DIALOG_ROLES,
            &external.name_dialog,
            &spec.name_dialog_labels,
            |role| legacy.name_dialog.get(role).filter(|text| !text.is_empty()),
            &NAME_DIALOG_OVERLAY_BUILTIN_LABELS,
            use_defaults,
        );
        resolve_role_group(
            &mut save_load_labels,
            SAVE_LOAD_OVERLAY_ROLES,
            &external.save_load,
            &spec.save_load_labels,
            |role| legacy.save_load.get(role).filter(|text| !text.is_empty()),
            &SAVE_LOAD_OVERLAY_BUILTIN_LABELS,
            use_defaults,
        );
        resolve_role_group(
            &mut boxes.resolved_gallery_common_labels,
            GALLERY_COMMON_OVERLAY_ROLES,
            &external.gallery_common,
            &spec.gallery_common_labels,
            |_| None,
            &GALLERY_COMMON_BUILTIN_LABELS,
            use_defaults,
        );
        resolve_role_group(
            &mut boxes.resolved_gallery_cg_labels,
            GALLERY_CG_OVERLAY_ROLES,
            &external.gallery_cg,
            &spec.gallery_cg_labels,
            |_| None,
            &GALLERY_CG_BUILTIN_LABELS,
            use_defaults,
        );
        resolve_role_group(
            &mut boxes.resolved_gallery_scene_captions,
            GALLERY_SCENE_OVERLAY_ROLES,
            &external.gallery_scene,
            &spec.gallery_scene_captions,
            |_| None,
            &GALLERY_SCENE_BUILTIN_LABELS,
            use_defaults,
        );
        resolve_role_group(
            &mut boxes.resolved_gallery_detail_labels,
            GALLERY_DETAIL_OVERLAY_ROLES,
            &external.gallery_detail,
            &spec.gallery_detail_labels,
            |_| None,
            &GALLERY_DETAIL_BUILTIN_LABELS,
            use_defaults,
        );
        fn resolve_group_names(
            external: &BTreeMap<String, (String, Option<String>)>,
            pack: &BTreeMap<String, (String, Option<String>)>,
            target: &mut BTreeMap<String, (String, Option<String>)>,
        ) {
            let mut keys: std::collections::BTreeSet<&String> = external.keys().collect();
            keys.extend(pack.keys());
            for group in keys {
                // Presence is authoritative per source layer: an explicit key
                // in the higher-priority layer (even with name:"") stops
                // fallback to the lower layer.
                let chosen = external
                    .get(group)
                    .or_else(|| pack.get(group));
                if let Some((name, reading)) = chosen {
                    if !name.trim().is_empty() {
                        let reading = reading
                            .as_deref()
                            .filter(|text| !text.trim().is_empty())
                            .map(str::to_string);
                        target.insert(group.clone(), (name.clone(), reading));
                    }
                }
            }
        }
        resolve_group_names(
            &external.gallery_cg_group_names,
            &spec.gallery_cg_group_names,
            &mut boxes.resolved_gallery_cg_group_names,
        );
        resolve_group_names(
            &external.gallery_scene_group_names,
            &spec.gallery_scene_group_names,
            &mut boxes.resolved_gallery_scene_group_names,
        );
        boxes.resolved_music_track_labels = spec.music_track_labels.clone();
        boxes.resolved_music_track_ref_labels = spec.music_track_ref_labels.clone();
        boxes.resolved_external_music_track_labels = external.music_tracks.clone();
        boxes.resolved_external_music_track_ref_labels = external.music_track_refs.clone();
        resolve_role_group(
            &mut boxes.resolved_command_strip_labels,
            COMMAND_STRIP_OVERLAY_ROLES,
            &external.command_strip,
            &spec.command_strip_labels,
            |role| legacy.command_strip.get(role).filter(|text| !text.is_empty()),
            &COMMAND_STRIP_OVERLAY_BUILTIN_LABELS,
            use_defaults,
        );
        resolve_role_group(
            &mut boxes.resolved_opacity_popup_labels,
            OPACITY_POPUP_OVERLAY_ROLES,
            &external.opacity_popup,
            &spec.opacity_popup_labels,
            |role| legacy.opacity_popup.get(role).filter(|text| !text.is_empty()),
            &OPACITY_POPUP_OVERLAY_BUILTIN_LABELS,
            use_defaults,
        );
        resolve_role_group(
            &mut boxes.resolved_confirm_labels,
            CONFIRM_OVERLAY_ROLES,
            &external.confirm,
            &spec.confirm_labels,
            |role| legacy.confirm.get(role).filter(|text| !text.is_empty()),
            &CONFIRM_OVERLAY_BUILTIN_LABELS,
            use_defaults,
        );
        // For selection roles an empty legacy value is final too. Both
        // bottom-middle variants fall back to the shared legacy entry.
        resolve_role_group(
            &mut boxes.resolved_selection_card_labels,
            SELECTION_OVERLAY_CARD_ROLES,
            &external.selection_cards,
            &spec.selection_card_labels,
            |role| {
                legacy.selection_cards.get(role).or_else(|| {
                    let shared = role.starts_with("bottom_middle_");
                    legacy.selection_cards.get("bottom_middle").filter(|_| shared)
                })
            },
            &[],
            use_defaults,
        );
        resolve_role_group(
            &mut boxes.resolved_selection_action_labels,
            SELECTION_OVERLAY_ACTION_ROLES,
            &external.selection_actions,
            &spec.selection_action_labels,
            |role| legacy.selection_actions.get(role),
            &SELECTION_OVERLAY_BUILTIN_LABELS,
            use_defaults,
        );
        resolve_role_group(
            &mut boxes.resolved_selection_branch_labels,
            SELECTION_OVERLAY_BRANCH_ROLES,
            &external.selection_branch,
            &spec.selection_branch_labels,
            |role| legacy.selection_branches.get(role),
            &SELECTION_OVERLAY_BUILTIN_LABELS,
            use_defaults,
        );
    }
    if likability_effective_mode != UiLabelOverlayMode::Off {
        resolve_likability_overlay_labels(
            &external.likability,
            &spec.likability_labels,
            &legacy.likability,
            likability_use_defaults,
            &mut boxes.resolved_likability_labels,
        );
    }
    boxes.command_strip_hide_label = spec.command_strip_hide_label.unwrap_or(false);

    ResolvedUiLabelOverlay {
        mode,
        effective_mode,
        built_in_defaults: use_defaults,
        labels_file: labels_path,
        title_labels,
        name_dialog_labels,
        save_load_labels,
        styles,
        boxes,
    }
}

fn likability_source_lookup(
    map: &BTreeMap<String, String>,
    scopes: &[String],
    empty_is_opt_out: bool,
) -> Option<Option<String>> {
    for key in scopes {
        if let Some(value) = map.get(key) {
            if value.is_empty() {
                if empty_is_opt_out {
                    return Some(None);
                }
                continue;
            }
            return Some(Some(value.clone()));
        }
    }
    None
}

fn resolve_likability_scoped_label(
    base_role: &str,
    scopes: &[String],
    external: &BTreeMap<String, String>,
    pack: &BTreeMap<String, String>,
    legacy: &BTreeMap<String, String>,
    builtin: Option<&'static str>,
    use_defaults: bool,
) -> Option<String> {
    if let Some(result) = likability_source_lookup(external, scopes, true) {
        return result;
    }
    if let Some(result) = likability_source_lookup(pack, scopes, true) {
        return result;
    }
    if !base_role.starts_with("tab_")
        && let Some(result) = likability_source_lookup(legacy, scopes, false)
    {
        return result;
    }
    if use_defaults {
        return builtin.map(str::to_string);
    }
    None
}

fn resolve_likability_overlay_labels(
    external: &BTreeMap<String, String>,
    pack: &BTreeMap<String, String>,
    legacy: &BTreeMap<String, String>,
    use_defaults: bool,
    target: &mut BTreeMap<String, String>,
) {
    let mut resolve = |base_role: &str, scopes: Vec<String>| {
        let builtin = if use_defaults {
            builtin_likability_label(base_role)
        } else {
            None
        };
        if let Some(text) = resolve_likability_scoped_label(
            base_role,
            &scopes,
            external,
            pack,
            legacy,
            builtin,
            use_defaults,
        ) {
            if !text.is_empty() {
                target.insert(scopes[0].clone(), text);
            }
        } else if scopes.iter().any(|key| {
            external.get(key).is_some_and(String::is_empty)
                || pack.get(key).is_some_and(String::is_empty)
        }) {
            target.insert(scopes[0].clone(), String::new());
        }
    };
    for role in LIKABILITY_OVERLAY_ROLES {
        resolve(role, vec![role.to_string()]);
    }
    for page in 0..=5usize {
        for role in LIKABILITY_OVERLAY_ROLES {
            resolve(
                role,
                vec![format!("page{page}.{role}"), role.to_string()],
            );
        }
    }
    for page in 1..=5usize {
        for card in 1..=6usize {
            for role in ["card_base_prose", "card_prose"] {
                resolve(
                    role,
                    vec![
                        format!("page{page}.card{card}.{role}"),
                        format!("page{page}.{role}"),
                        role.to_string(),
                    ],
                );
            }
        }
    }
    for card in 1..=3usize {
        for role in [
            "name_label",
            "occupation_label",
            "age_label",
            "name_value",
            "occupation_value",
            "age_value",
        ] {
            resolve(
                role,
                vec![
                    format!("page5.card{card}.{role}"),
                    format!("page5.{role}"),
                    role.to_string(),
                ],
            );
        }
    }
}

// ---------------------------------------------------------------------------
// Style resolution

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLabelKind {
    TitleButton,
    NameButton,
    NameHeading,
    NameField,
    NamePrompt,
    NameRadio,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiLabelDrawStyle {
    pub font_height: i32,
    pub min_font_height: i32,
    pub fill: [u8; 4],
    pub outline: [u8; 4],
    pub outline_px: i32,
    pub max_width: Option<i32>,
    pub max_lines: i32,
    pub line_pitch: Option<i32>,
}

impl UiLabelDrawStyle {
    /// A single-line style; callers adjust the rarer fields.
    fn new(
        (font_height, min_font_height): (i32, i32),
        fill: [u8; 4],
        outline: [u8; 4],
        outline_px: i32,
        max_width: Option<i32>,
    ) -> Self {
        Self {
            font_height,
            min_font_height,
            fill,
            outline,
            outline_px,
            max_width,
            max_lines: 1,
            line_pitch: None,
        }
    }

    pub fn for_kind(kind: UiLabelKind) -> Self {
        let white = [255, 255, 255, 255];
        match kind {
            UiLabelKind::TitleButton => {
                Self::new((34, 16), white, [38, 22, 42, 255], 2, Some(215))
            }
            UiLabelKind::NameButton => Self::new((21, 12), white, [50, 32, 40, 255], 2, None),
            UiLabelKind::NameHeading => {
                Self::new((30, 16), white, [46, 27, 39, 255], 2, Some(350))
            }
            UiLabelKind::NameField => {
                let fill = [255, 254, 254, 255];
                Self::new((22, 12), fill, [49, 30, 57, 255], 2, None)
            }
            UiLabelKind::NamePrompt => {
                Self::new((22, 14), white, [49, 30, 57, 255], 2, Some(365))
            }
            UiLabelKind::NameRadio => Self::new((19, 12), white, [23, 6, 12, 255], 1, Some(75)),
        }
    }

    /// Apply a pack or external style override.
    fn apply(&mut self, group: &UiLabelStyle) {
        if let Some(height) = group.font_height {
            self.font_height = height;
            self.min_font_height = self.min_font_height.min(height);
        }
        if let Some(min) = group.min_font_height {
            self.min_font_height = min.min(self.font_height);
        }
        self.fill = group.fill.unwrap_or(self.fill);
        self.outline = group.outline.unwrap_or(self.outline);
        self.outline_px = group.outline_px.unwrap_or(self.outline_px);
        self.max_width = group.max_width.or(self.max_width);
        self.max_lines = group.max_lines.unwrap_or(self.max_lines);
        self.line_pitch = group.line_pitch.or(self.line_pitch);
    }

    fn with(mut self, group: &UiLabelStyle) -> Self {
        self.apply(group);
        self
    }
}

pub fn resolve_label_style(
    overlay: &ResolvedUiLabelOverlay,
    kind: UiLabelKind,
    locked: bool,
    sampled: Option<([u8; 4], [u8; 4])>,
) -> UiLabelDrawStyle {
    let mut style = UiLabelDrawStyle::for_kind(kind);
    if let Some((bright, dark)) = sampled {
        style.fill = [bright[0], bright[1], bright[2], 255];
        style.outline = [dark[0], dark[1], dark[2], 255];
    }
    if kind == UiLabelKind::TitleButton && locked && sampled.is_none() {
        style.fill = [210, 210, 210, 255];
        style.outline = [70, 70, 70, 255];
    }
    let group = match kind {
        UiLabelKind::TitleButton => &overlay.styles.title_button,
        UiLabelKind::NameButton => &overlay.styles.name_button,
        UiLabelKind::NameHeading => &overlay.styles.name_heading,
        UiLabelKind::NameField => &overlay.styles.name_field,
        UiLabelKind::NamePrompt => &overlay.styles.name_prompt,
        UiLabelKind::NameRadio => &overlay.styles.name_radio,
    };
    style.with(group)
}

// ---------------------------------------------------------------------------
// Role geometry

pub fn title_role_text_box(role: &str) -> Rect {
    match role {
        "start" => Rect::new(57, 0, 186, 43),
        "continue" => Rect::new(56, 0, 190, 43),
        "cg" => Rect::new(58, 0, 150, 46),
        "scene" => Rect::new(60, 0, 206, 46),
        "music" => Rect::new(55, 0, 166, 46),
        "exit" => Rect::new(60, 0, 179, 46),
        _ => Rect::new(57, 0, 186, 43),
    }
}

pub fn title_role_default_stripe_top(role: &str) -> i32 {
    match role {
        "start" | "continue" => 43,
        "cg" | "scene" | "music" | "exit" => 46,
        _ => 43,
    }
}

/// Default local baked text box for name-dialog roles.
/// - `heading`, `family`, `given`: base/logical coordinates.
/// - `show_next`: local strip prompt region.
/// - `yes`, `no`: local radio-pill coordinates.
/// - `reset`, `confirm`, `close`: local pill coordinates (base normal art
///   shifts this box by the button rect origin).
pub fn name_dialog_role_text_box(role: &str) -> Rect {
    match role {
        "heading" => Rect::new(475, 221, 330, 34),
        "family" => Rect::new(423, 282, 56, 31),
        "given" => Rect::new(656, 283, 57, 31),
        "show_next" => Rect::new(0, 0, 347, 32),
        "yes" => Rect::new(24, 5, 44, 22),
        "no" => Rect::new(17, 5, 61, 22),
        "reset" => Rect::new(22, 9, 106, 30),
        "confirm" => Rect::new(67, 9, 56, 30),
        "close" => Rect::new(37, 10, 76, 29),
        _ => Rect::new(0, 0, 1, 1),
    }
}

pub fn name_strip_pill_text_box(role: &str) -> Option<Rect> {
    match role {
        "yes" => Some(Rect::new(396, 6, 38, 19)),
        "no" => Some(Rect::new(507, 6, 55, 19)),
        _ => None,
    }
}

fn name_dialog_button_rect(role: &str) -> Rect {
    match role {
        "reset" => Rect::new(363, 440, 153, 47),
        "confirm" => Rect::new(543, 440, 194, 47),
        "close" => Rect::new(763, 440, 153, 47),
        _ => Rect::new(0, 0, 1, 1),
    }
}

fn name_dialog_radio_rect(role: &str) -> Rect {
    match role {
        "yes" => Rect::new(718, 392, 93, 32),
        "no" => Rect::new(836, 392, 93, 32),
        _ => Rect::new(0, 0, 1, 1),
    }
}

fn name_dialog_button_safe_local(role: &str) -> Option<Rect> {
    match role {
        "reset" | "close" => Some(Rect::new(16, 8, 121, 31)),
        "confirm" => Some(Rect::new(48, 8, 96, 31)),
        _ => None,
    }
}

fn name_dialog_radio_safe_local() -> Rect {
    Rect::new(4, 3, 85, 26)
}

fn name_strip_pill_safe_absolute(role: &str) -> Option<Rect> {
    match role {
        "yes" => Some(Rect::new(378, 4, 75, 23)),
        "no" => Some(Rect::new(496, 4, 75, 23)),
        _ => None,
    }
}

fn clamp_rect_to_image(rect: Rect, image: &Image) -> Option<Rect> {
    let w = image.width as i32;
    let h = image.height as i32;
    if w <= 0 || h <= 0 {
        return None;
    }
    let x0 = rect.x.max(0);
    let y0 = rect.y.max(0);
    let x1 = (rect.x + rect.width - 1).min(w - 1);
    let y1 = (rect.y + rect.height - 1).min(h - 1);
    if x0 > x1 || y0 > y1 {
        return None;
    }
    Some(Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

fn intersect_rect(a: Rect, b: Rect) -> Option<Rect> {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = (a.x + a.width - 1).min(b.x + b.width - 1);
    let y1 = (a.y + a.height - 1).min(b.y + b.height - 1);
    if x0 > x1 || y0 > y1 {
        return None;
    }
    Some(Rect::new(x0, y0, x1 - x0 + 1, y1 - y0 + 1))
}

fn expand_rect(rect: Rect, amount: i32) -> Rect {
    Rect::new(
        rect.x - amount,
        rect.y - amount,
        rect.width + amount * 2,
        rect.height + amount * 2,
    )
}

fn pixel_offset(width: usize, x: usize, y: usize) -> usize {
    (y * width + x) * 4
}

fn read_pixel(rgba: &[u8], width: usize, x: usize, y: usize) -> [u8; 4] {
    let o = pixel_offset(width, x, y);
    [rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]]
}

fn write_pixel(rgba: &mut [u8], width: usize, x: usize, y: usize, px: [u8; 4]) {
    let o = pixel_offset(width, x, y);
    rgba[o..o + 4].copy_from_slice(&px);
}

fn lerp_pixel(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    let t = t.clamp(0.0, 1.0);
    let mix = |x: u8, y: u8| -> u8 {
        (f64::from(x) + (f64::from(y) - f64::from(x)) * f64::from(t)).round() as u8
    };
    [
        mix(a[0], b[0]),
        mix(a[1], b[1]),
        mix(a[2], b[2]),
        mix(a[3], b[3]),
    ]
}

fn luminance(color: [u8; 4]) -> i32 {
    (299 * i32::from(color[0]) + 587 * i32::from(color[1]) + 114 * i32::from(color[2])) / 1000
}

pub fn sample_text_colors_opt(image: &Image, rect: Rect) -> Option<([u8; 4], [u8; 4])> {
    let rect = clamp_rect_to_image(rect, image)?;
    let width = image.width;
    let mut brightest: Option<([u8; 4], i32)> = None;
    let mut darkest: Option<([u8; 4], i32)> = None;
    for y in rect.y as usize..(rect.y + rect.height) as usize {
        for x in rect.x as usize..(rect.x + rect.width) as usize {
            let px = read_pixel(&image.rgba, width, x, y);
            if px[3] < 32 {
                continue;
            }
            let lum = luminance(px);
            match brightest {
                Some((_, best)) if lum <= best => {}
                _ => brightest = Some((px, lum)),
            }
            match darkest {
                Some((_, best)) if lum >= best => {}
                _ => darkest = Some((px, lum)),
            }
        }
    }
    Some((brightest?.0, darkest?.0))
}

// ---------------------------------------------------------------------------
// Deterministic runtime cleaning

/// Per-row horizontal fill: samples the clean pixels immediately outside the
/// region on each row and linearly interpolates between them. Because the
/// panel/pill/strip/radio backgrounds are horizontally uniform per row, this
/// removes baked text while preserving vertical gradients, gloss bands,
/// rounded borders and adjacent decorations.
fn clean_rowwise_region(image: &mut Image, rect: Rect) {
    let Some(rect) = clamp_rect_to_image(rect, image) else {
        return;
    };
    let width = image.width;
    let x0 = rect.x as usize;
    let x1 = (rect.x + rect.width - 1) as usize;
    let y0 = rect.y as usize;
    let y1 = (rect.y + rect.height - 1) as usize;
    for y in y0..=y1 {
        let left = if x0 > 0 {
            Some(read_pixel(&image.rgba, width, x0 - 1, y))
        } else {
            None
        };
        let right = if x1 + 1 < width {
            Some(read_pixel(&image.rgba, width, x1 + 1, y))
        } else {
            None
        };
        for x in x0..=x1 {
            let px = match (left, right) {
                (Some(l), Some(r)) => {
                    if l == r {
                        l
                    } else {
                        let t = (x - x0) as f32 / (x1 - x0 + 1).max(1) as f32;
                        lerp_pixel(l, r, t)
                    }
                }
                (Some(l), None) => l,
                (None, Some(r)) => r,
                (None, None) => [0, 0, 0, 0],
            };
            write_pixel(&mut image.rgba, width, x, y, px);
        }
    }
}

struct TitleProfile {
    bar_top: i32,
    bar_bottom: i32,
    stripe_rows: Vec<i32>,
    reference_rgb_row: Option<i32>,
}

fn title_margin_columns(width: usize, box_x: i32) -> Vec<usize> {
    let max_col = (box_x.max(4) - 2).min(width as i32) as usize;
    let start = 1.min(width.saturating_sub(1));
    let end = max_col.max(start + 1).min(width);
    if start >= end {
        (0..width.min(4)).collect()
    } else {
        (start..end).take(8).collect()
    }
}

fn title_profile(image: &Image, text_box: Rect) -> TitleProfile {
    let width = image.width;
    let height = image.height;
    let cols = title_margin_columns(width, text_box.x);
    let mut row_rep: Vec<[u8; 4]> = Vec::with_capacity(height);
    for y in 0..height {
        let mut sum = [0u32; 4];
        for &x in &cols {
            let px = read_pixel(&image.rgba, width, x, y);
            for c in 0..4 {
                sum[c] += u32::from(px[c]);
            }
        }
        let n = cols.len().max(1) as u32;
        row_rep.push([
            (sum[0] / n) as u8,
            (sum[1] / n) as u8,
            (sum[2] / n) as u8,
            (sum[3] / n) as u8,
        ]);
    }
    let bar_top = row_rep
        .iter()
        .position(|px| px[3] > 0)
        .map(|y| y as i32)
        .unwrap_or(0);
    let bar_bottom = row_rep
        .iter()
        .rposition(|px| px[3] > 0)
        .map(|y| y as i32)
        .unwrap_or(height as i32 - 1);
    // Stay in signed rows: with no rows at all, `bar_bottom` is -1.
    let mut alphas: Vec<u8> = (bar_top..=bar_bottom)
        .filter_map(|y| row_rep.get(y as usize).map(|px| px[3]))
        .collect();
    alphas.sort_unstable();
    let body_alpha = alphas.get(alphas.len() / 2).copied().unwrap_or(0);
    let max_alpha = alphas.last().copied().unwrap_or(body_alpha);
    let middle = bar_top + (bar_bottom - bar_top) / 2;
    let mut stripe_rows = Vec::new();
    if max_alpha > body_alpha.saturating_add(8) {
        for y in middle..=bar_bottom {
            if let Some(px) = row_rep.get(y as usize) {
                if px[3] >= max_alpha.saturating_sub(2) {
                    stripe_rows.push(y);
                }
            }
        }
        if stripe_rows.len() > 3 {
            let keep = stripe_rows.len() - 2;
            stripe_rows.drain(0..keep);
        }
    }
    if stripe_rows.is_empty() {
        // Fallback: detect a bright highlight stripe by margin luminance even
        // when alpha is identical across rows.
        let body_rows: Vec<i32> = (bar_top..=bar_bottom)
            .filter(|y| !(*y < bar_top + 2 || *y > bar_bottom - 2))
            .collect();
        let mut lums: Vec<i32> = body_rows
            .iter()
            .filter_map(|y| row_rep.get(*y as usize).map(|px| luminance(*px)))
            .collect();
        lums.sort_unstable();
        if let Some(&median_lum) = lums.get(lums.len() / 2) {
            let mut candidate = Vec::new();
            for y in middle..=bar_bottom {
                if let Some(px) = row_rep.get(y as usize) {
                    if luminance(*px) > median_lum + 18 && px[3] > 0 {
                        candidate.push(y);
                    }
                }
            }
            if !candidate.is_empty() && candidate.len() <= 4 {
                stripe_rows = candidate;
            }
        }
    }
    let box_bottom = text_box.y + text_box.height - 1;
    let stripe_bottom = stripe_rows.last().copied().unwrap_or(-1);
    let min_ref_y = box_bottom.max(stripe_bottom) + 1;
    let reference_rgb_row = (min_ref_y..=bar_bottom)
        .filter(|y| !stripe_rows.contains(y))
        .find(|y| *y <= bar_bottom);
    TitleProfile {
        bar_top,
        bar_bottom,
        stripe_rows,
        reference_rgb_row,
    }
}

pub fn detect_title_stripe_top(image: &Image, role: &str) -> i32 {
    let profile = title_profile(image, title_role_text_box(role));
    profile
        .stripe_rows
        .first()
        .copied()
        .unwrap_or_else(|| title_role_default_stripe_top(role))
}

pub fn clean_title_button_image(image: &Image, role: &str, box_override: Option<Rect>) -> Image {
    let mut out = image.clone();
    if image.width == 0 || image.height == 0 {
        return out;
    }
    let text_box = box_override.unwrap_or_else(|| title_role_text_box(role));
    let roi = clamp_rect_to_image(expand_rect(text_box, 2), image)
        .or_else(|| clamp_rect_to_image(text_box, image))
        .unwrap_or(Rect::new(0, 0, 1, 1));
    let profile = title_profile(image, text_box);
    let width = image.width;
    let height = image.height;
    let rx0 = roi.x.max(0) as usize;
    let rx1 = (roi.x + roi.width - 1).min(width as i32 - 1).max(0) as usize;
    let ry0 = roi.y.max(0) as usize;
    let ry1 = (roi.y + roi.height - 1).min(height as i32 - 1).max(0) as usize;
    if rx0 > rx1 || ry0 > ry1 {
        return out;
    }
    let roi_w = rx1 - rx0 + 1;
    let roi_h = ry1 - ry0 + 1;
    let index = |x: usize, y: usize| -> usize { (y - ry0) * roi_w + (x - rx0) };
    let mut mask = vec![false; roi_w * roi_h];

    // Clear transparent-above-bar text/glow inside the ROI.
    for y in ry0..=ry1 {
        if (y as i32) < profile.bar_top {
            for x in rx0..=rx1 {
                write_pixel(&mut out.rgba, width, x, y, [0, 0, 0, 0]);
            }
        }
    }

    for y in ry0..=ry1 {
        let yi = y as i32;
        if yi < profile.bar_top || yi > profile.bar_bottom || profile.stripe_rows.contains(&yi) {
            continue;
        }
        let left = if rx0 > 0 {
            read_pixel(&image.rgba, width, rx0 - 1, y)
        } else {
            [0, 0, 0, 0]
        };
        let right = if rx1 + 1 < width {
            read_pixel(&image.rgba, width, rx1 + 1, y)
        } else {
            [0, 0, 0, 0]
        };
        let span = (rx1 + 1) as f32 - rx0 as f32;
        for x in rx0..=rx1 {
            let t = (x - rx0) as f32 / span.max(1.0);
            let mut bg = lerp_pixel(left, right, t);
            if let Some(ref_row) = profile.reference_rgb_row {
                let ref_px = read_pixel(&image.rgba, width, x, ref_row as usize);
                bg[0] = ref_px[0];
                bg[1] = ref_px[1];
                bg[2] = ref_px[2];
            }
            let px = read_pixel(&image.rgba, width, x, y);
            let rgb_dev = (0..3)
                .map(|c| (i32::from(px[c]) - i32::from(bg[c])).abs())
                .max()
                .unwrap_or(0);
            let alpha_dev = (i32::from(px[3]) - i32::from(bg[3])).abs();
            if rgb_dev > 8 || alpha_dev > 6 {
                mask[index(x, y)] = true;
            }
        }
    }

    // Dilate 2 px to cover halos/outline AA, never into stripe rows.
    let original = mask.clone();
    let lookup = |x: usize, y: usize, data: &[bool]| -> bool {
        if x < rx0 || x > rx1 || y < ry0 || y > ry1 {
            return false;
        }
        data[(y - ry0) * roi_w + (x - rx0)]
    };
    for y in ry0..=ry1 {
        let yi = y as i32;
        if yi < profile.bar_top || yi > profile.bar_bottom || profile.stripe_rows.contains(&yi) {
            continue;
        }
        for x in rx0..=rx1 {
            if lookup(x, y, &original) {
                for dy in -2i32..=2 {
                    for dx in -2i32..=2 {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx < rx0 as i32 || nx > rx1 as i32 || ny < ry0 as i32 || ny > ry1 as i32
                        {
                            continue;
                        }
                        if ny < profile.bar_top
                            || ny > profile.bar_bottom
                            || profile.stripe_rows.contains(&ny)
                        {
                            continue;
                        }
                        mask[index(nx as usize, ny as usize)] = true;
                    }
                }
            }
        }
    }

    // Inpaint each contiguous masked run row-by-row from nearest clean pixels.
    for y in ry0..=ry1 {
        let yi = y as i32;
        if yi < profile.bar_top || yi > profile.bar_bottom || profile.stripe_rows.contains(&yi) {
            continue;
        }
        let mut x = rx0;
        while x <= rx1 {
            if !mask[index(x, y)] {
                x += 1;
                continue;
            }
            let run_start = x;
            while x <= rx1 && mask[index(x, y)] {
                x += 1;
            }
            let run_end = x - 1;
            let left_px = if run_start > 0 {
                Some(read_pixel(&image.rgba, width, run_start - 1, y))
            } else {
                None
            };
            let right_px = if run_end + 1 < width {
                Some(read_pixel(&image.rgba, width, run_end + 1, y))
            } else {
                None
            };
            match (left_px, right_px) {
                (Some(l), Some(r)) if l[3] != 0 || r[3] != 0 => {
                    let span = (run_end - run_start + 2) as f32;
                    for xx in run_start..=run_end {
                        let t = (xx - run_start + 1) as f32 / span;
                        let px = lerp_pixel(l, r, t);
                        write_pixel(&mut out.rgba, width, xx, y, px);
                    }
                }
                (Some(l), None) => {
                    for xx in run_start..=run_end {
                        write_pixel(&mut out.rgba, width, xx, y, l);
                    }
                }
                (None, Some(r)) => {
                    for xx in run_start..=run_end {
                        write_pixel(&mut out.rgba, width, xx, y, r);
                    }
                }
                _ => {
                    for xx in run_start..=run_end {
                        write_pixel(&mut out.rgba, width, xx, y, [0, 0, 0, 0]);
                    }
                }
            }
        }
    }
    out
}

pub fn sample_title_role_colors(
    image: &Image,
    role: &str,
    box_override: Option<Rect>,
) -> Option<([u8; 4], [u8; 4])> {
    let box_rect = box_override.unwrap_or_else(|| title_role_text_box(role));
    sample_text_colors_opt(image, box_rect)
}

/// The role's text box, honouring a pack override.
fn name_dialog_role_box(role: &str, boxes: &UiLabelBoxes) -> Rect {
    let found = boxes.name_dialog.get(role).copied();
    found.unwrap_or_else(|| name_dialog_role_text_box(role))
}

/// The area to erase for a pill label: the box with a 2 px margin, kept inside
/// the pill's flat interior unless a pack supplied the box.
fn name_erase_rect(text_box: Rect, role: &str, safe: Option<Rect>, boxes: &UiLabelBoxes) -> Rect {
    let expanded = expand_rect(text_box, 2);
    if boxes.name_dialog.contains_key(role) {
        return expanded;
    }
    safe.and_then(|safe| intersect_rect(expanded, safe))
        .unwrap_or(expanded)
}

/// The prompt strip's `yes`/`no` text box. A pack override is given relative
/// to the radio overlay, so it is moved to strip coordinates.
fn name_strip_pill_box(role: &str, boxes: &UiLabelBoxes) -> Rect {
    match boxes.name_dialog.get(role) {
        Some(found) => {
            let radio = name_dialog_radio_rect(role);
            let strip = Rect::new(349, 392, 579, 32);
            Rect::new(
                found.x + (radio.x - strip.x),
                found.y + (radio.y - strip.y),
                found.width,
                found.height,
            )
        }
        None => name_strip_pill_text_box(role).unwrap_or(Rect::new(0, 0, 1, 1)),
    }
}

fn clean_name_base_role(image: &mut Image, role: &str, boxes: &UiLabelBoxes) {
    let text_box = name_dialog_role_box(role, boxes);
    match role {
        "heading" | "family" | "given" => clean_rowwise_region(image, expand_rect(text_box, 2)),
        "reset" | "confirm" | "close" => {
            let safe = name_dialog_button_safe_local(role);
            let local = name_erase_rect(text_box, role, safe, boxes);
            let button = name_dialog_button_rect(role);
            clean_rowwise_region(image, offset_rect(local, button.x, button.y));
        }
        _ => {}
    }
}

fn clean_name_strip_role(image: &mut Image, role: &str, boxes: &UiLabelBoxes) {
    match role {
        "show_next" => {
            let rect = match boxes.name_dialog.get("show_next").copied() {
                Some(rect) => expand_rect(rect, 1),
                None => Rect::new(0, 0, 347, image.height as i32),
            };
            clear_rect_transparent(image, rect);
        }
        "yes" | "no" => {
            let safe = name_strip_pill_safe_absolute(role);
            let rect = name_erase_rect(name_strip_pill_box(role, boxes), role, safe, boxes);
            clean_rowwise_region(image, rect);
        }
        _ => {}
    }
}

/// Clean active baked-text regions on the name-dialog base image.
/// `active_roles` contains any of `heading`, `family`, `given`, `reset`,
/// `confirm`, `close`.
pub fn clean_name_base_image(image: &Image, active_roles: &[&str], boxes: &UiLabelBoxes) -> Image {
    let mut out = image.clone();
    if image.width == 0 || image.height == 0 {
        return out;
    }
    for role in active_roles {
        clean_name_base_role(&mut out, role, boxes);
    }
    out
}

/// Clean active baked-text regions on a name-dialog strip image (`show_next`
/// prompt and/or unselected grey `yes`/`no` pills). Slash/decorative art is
/// left untouched.
pub fn clean_name_strip_image(image: &Image, active_roles: &[&str], boxes: &UiLabelBoxes) -> Image {
    let mut out = image.clone();
    if image.width == 0 || image.height == 0 {
        return out;
    }
    for role in active_roles {
        if *role == "show_next" || *role == "yes" || *role == "no" {
            clean_name_strip_role(&mut out, role, boxes);
        }
    }
    out
}

/// Clean the baked label on a name-dialog radio overlay image (`yes`/`no`,
/// any state). Preserves gloss bands and rounded border.
pub fn clean_name_radio_image(image: &Image, role: &str, boxes: &UiLabelBoxes) -> Image {
    let mut out = image.clone();
    if image.width == 0 || image.height == 0 || (role != "yes" && role != "no") {
        return out;
    }
    let text_box = name_dialog_role_box(role, boxes);
    let safe = Some(name_dialog_radio_safe_local());
    clean_rowwise_region(&mut out, name_erase_rect(text_box, role, safe, boxes));
    out
}

/// Clean the baked label on a name-dialog target/click button image
/// (`reset`/`confirm`/`close`). Hitcheck images must not be passed here.
pub fn clean_name_button_image(image: &Image, role: &str, boxes: &UiLabelBoxes) -> Image {
    let mut out = image.clone();
    if image.width == 0 || image.height == 0 {
        return out;
    }
    if !matches!(role, "reset" | "confirm" | "close") {
        return out;
    }
    let text_box = name_dialog_role_box(role, boxes);
    let safe = name_dialog_button_safe_local(role);
    clean_rowwise_region(&mut out, name_erase_rect(text_box, role, safe, boxes));
    out
}

pub fn sample_name_base_role_colors(
    image: &Image,
    role: &str,
    boxes: &UiLabelBoxes,
) -> Option<([u8; 4], [u8; 4])> {
    let mut rect = name_dialog_role_box(role, boxes);
    if matches!(role, "reset" | "confirm" | "close") {
        let button = name_dialog_button_rect(role);
        rect = offset_rect(rect, button.x, button.y);
    }
    sample_text_colors_opt(image, rect)
}

pub fn sample_name_strip_role_colors(
    image: &Image,
    role: &str,
    boxes: &UiLabelBoxes,
) -> Option<([u8; 4], [u8; 4])> {
    let rect = match role {
        "show_next" => boxes
            .name_dialog
            .get("show_next")
            .copied()
            .unwrap_or_else(|| Rect::new(0, 1, 345, 30)),
        "yes" | "no" => name_strip_pill_box(role, boxes),
        _ => return None,
    };
    sample_text_colors_opt(image, rect)
}

pub fn sample_name_button_role_colors(
    image: &Image,
    role: &str,
    boxes: &UiLabelBoxes,
) -> Option<([u8; 4], [u8; 4])> {
    sample_text_colors_opt(image, name_dialog_role_box(role, boxes))
}

// ---------------------------------------------------------------------------
// Save/load overlay geometry, cleaning and drawing

/// The size and screen origin an asset is expected to have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AssetGeometry {
    pub width: i32,
    pub height: i32,
    pub origin_x: i32,
    pub origin_y: i32,
}

impl AssetGeometry {
    fn new(width: i32, height: i32, origin_x: i32, origin_y: i32) -> Self {
        Self {
            width,
            height,
            origin_x,
            origin_y,
        }
    }

    /// Whether `image` has this size and, when positioned, this origin.
    fn matches(self, image: &Image) -> bool {
        image.width as i32 == self.width
            && image.height as i32 == self.height
            && (!image.positioned
                || (image.offset_x == self.origin_x && image.offset_y == self.origin_y))
    }

    fn mismatch(self, what: &str, image: &Image) -> String {
        format!(
            "{what} geometry {}x{}@({},{}) does not match expected {}x{}@({},{})",
            image.width,
            image.height,
            image.offset_x,
            image.offset_y,
            self.width,
            self.height,
            self.origin_x,
            self.origin_y
        )
    }
}

/// Expected `[width, height, origin_x, origin_y]` of an asset per state.
type StateGeometry = &'static [(&'static str, [i32; 4])];

const PAGE_STATES: StateGeometry = &[
    ("normal", [170, 67, 1036, 114]),
    ("off", [170, 66, 1036, 114]),
    ("hover", [176, 73, 1033, 111]),
    ("click", [179, 72, 1031, 110]),
];
const SWITCH_STATES: StateGeometry = &[
    ("normal", [263, 77, 12, 634]),
    ("off", [263, 77, 12, 634]),
    ("hover", [273, 87, 7, 629]),
    ("click", [273, 84, 7, 629]),
];
const TITLE_STATES: StateGeometry = &[
    ("normal", [227, 77, 489, 634]),
    ("off", [227, 77, 489, 634]),
    ("hover", [237, 87, 484, 629]),
    ("click", [236, 83, 484, 629]),
];
const CANCEL_STATES: StateGeometry = &[
    ("normal", [190, 77, 745, 634]),
    ("hover", [200, 87, 740, 629]),
    ("click", [200, 84, 740, 629]),
];
const BULK_DELETE_STATES: StateGeometry = &[
    ("normal", [154, 48, 1046, 664]),
    ("off", [154, 48, 1046, 664]),
    ("hover", [160, 54, 1043, 661]),
    ("click", [168, 59, 1039, 657]),
];
const YES_STATES: StateGeometry = &[
    ("normal", [153, 48, 473, 360]),
    ("hover", [153, 48, 473, 360]),
    ("click", [153, 48, 473, 360]),
];
const NO_STATES: StateGeometry = &[
    ("normal", [153, 48, 654, 360]),
    ("hover", [153, 48, 654, 360]),
    ("click", [153, 48, 654, 360]),
];

/// Stateful button assets by key prefix, with the role baked into each.
const SAVE_LOAD_BUTTONS: [(&str, &str, StateGeometry); 15] = [
    ("page.display_button.", "page_display", PAGE_STATES),
    ("switch.to_save.", "switch_to_save", SWITCH_STATES),
    ("switch.to_load.", "switch_to_load", SWITCH_STATES),
    ("title.save.", "title_button", TITLE_STATES),
    ("title.load.", "title_button", TITLE_STATES),
    ("cancel.save.", "cancel_button", CANCEL_STATES),
    ("cancel.load.", "cancel_button", CANCEL_STATES),
    ("bulk_delete.save.", "bulk_delete", BULK_DELETE_STATES),
    ("bulk_delete.load.", "bulk_delete", BULK_DELETE_STATES),
    ("confirm.button.save_confirm.", "confirm_save", &[]),
    ("confirm.button.save_cancel.", "confirm_save_cancel", &[]),
    ("confirm.button.load_confirm.", "confirm_load", &[]),
    ("confirm.button.load_cancel.", "confirm_load_cancel", &[]),
    ("confirm.yes.", "yes", YES_STATES),
    ("confirm.no.", "no", NO_STATES),
];

/// Single-image assets: key, baked role and geometry.
const SAVE_LOAD_PANELS: [(&str, &str, [i32; 4]); 15] = [
    ("confirm.frame.save", "confirm_heading_save", [556, 413, 378, 116]),
    ("confirm.frame.overwrite", "confirm_heading_overwrite", [556, 413, 378, 116]),
    ("confirm.frame.load", "confirm_heading_load", [556, 413, 378, 116]),
    ("confirm.quick_badge", "confirm_quick_badge", [100, 37, 501, 189]),
    ("confirm.auto_badge", "confirm_auto_badge", [100, 37, 501, 189]),
    ("confirm.message_strip.quick_save", "prompt_quick_save", [318, 31, 480, 315]),
    ("confirm.message_strip.quick_load", "prompt_quick_load", [318, 30, 480, 316]),
    ("confirm.message_strip.title", "prompt_title", [293, 30, 492, 316]),
    ("confirm.message_strip.initial_settings", "prompt_initial_settings", [295, 30, 489, 316]),
    ("confirm.message_strip.exit", "prompt_exit", [294, 31, 491, 315]),
    ("confirm.message_strip.char_select", "prompt_character_select", [314, 26, 494, 327]),
    ("confirm.delete_prompt.page_slot", "delete_prompt_page_slot", [560, 65, 366, 281]),
    ("confirm.delete_prompt.page_all", "delete_prompt_page_all", [576, 65, 366, 281]),
    ("confirm.delete_prompt.quick_all", "delete_prompt_quick_all", [616, 65, 332, 281]),
    ("confirm.delete_prompt.auto_all", "delete_prompt_auto_all", [578, 65, 350, 281]),
];

/// Tab row, its primary role and its top edge.
const SAVE_LOAD_TABS: [(&str, &str, i32); 3] = [
    ("normal", "tab_normal", 176),
    ("quick", "tab_quick", 299),
    ("auto", "tab_auto", 422),
];

fn tab_family_y0(family: &str) -> Option<i32> {
    SAVE_LOAD_TABS
        .iter()
        .find(|(name, ..)| *name == family)
        .map(|&(_, _, y0)| y0)
}

fn tab_family_from_key(asset_key: &str) -> Option<&str> {
    let rest = asset_key.strip_prefix("tab.")?;
    let mut parts = rest.split('.');
    let family = parts.next()?;
    let state = parts.next()?;
    if parts.next().is_some() || !matches!(state, "normal" | "selected" | "hover" | "click") {
        return None;
    }
    tab_family_y0(family).map(|_| family)
}

/// Determine the state encoded in an asset key, falling back to the renderer
/// state for single-image assets.
pub fn save_load_asset_state<'a>(asset_key: &'a str, fallback: &'a str) -> &'a str {
    let suffix = SAVE_LOAD_BUTTONS
        .iter()
        .find_map(|(prefix, ..)| asset_key.strip_prefix(prefix))
        .filter(|state| matches!(*state, "normal" | "off" | "selected" | "hover" | "click"));
    if let Some(state) = suffix {
        return state;
    }
    if tab_family_from_key(asset_key).is_some() {
        if let Some(state) = asset_key.rsplit('.').next() {
            return state;
        }
    }
    fallback
}

pub fn save_load_expected_geometry(asset_key: &str, state: &str) -> Option<AssetGeometry> {
    let state = save_load_asset_state(asset_key, state);
    let in_state = |states: StateGeometry| {
        let found = states.iter().find(|(name, _)| *name == state);
        found.map(|&(_, geometry)| geometry)
    };
    let geometry = if let Some(family) = tab_family_from_key(asset_key) {
        let y0 = tab_family_y0(family)?;
        match state {
            "normal" => Some([119, 85, 0, y0]),
            "hover" => Some([128, 99, 0, y0 - 7]),
            "click" => Some([128, 96, 0, y0 - 7]),
            "selected" => Some([131, 105, 0, y0 - 10]),
            _ => None,
        }
    } else if asset_key.starts_with("confirm.button.") {
        let x = if asset_key.contains("cancel") {
            666
        } else {
            434
        };
        matches!(state, "normal" | "hover" | "click").then_some([200, 47, x, 458])
    } else if let Some((.., states)) = SAVE_LOAD_BUTTONS
        .iter()
        .find(|(prefix, ..)| asset_key.starts_with(prefix))
    {
        in_state(states)
    } else {
        SAVE_LOAD_PANELS
            .iter()
            .find(|(key, ..)| *key == asset_key)
            .map(|&(.., geometry)| geometry)
    };
    geometry.map(|[width, height, origin_x, origin_y]| {
        AssetGeometry::new(width, height, origin_x, origin_y)
    })
}

/// Roles that can have baked label pixels on a given asset key/state.
pub fn save_load_asset_roles(asset_key: &str, state: &str) -> Vec<&'static str> {
    let state = save_load_asset_state(asset_key, state);
    if asset_key.starts_with("bulk_delete.quick_all.") {
        return vec!["bulk_delete_quick"];
    }
    if asset_key.starts_with("bulk_delete.auto_all.") {
        return vec!["bulk_delete_auto"];
    }
    if let Some(family) = tab_family_from_key(asset_key) {
        let Some(&(_, primary, _)) = SAVE_LOAD_TABS.iter().find(|(name, ..)| *name == family)
        else {
            return Vec::new();
        };
        let mut roles = vec![primary, "tab_suffix"];
        if state == "selected" {
            roles.push("tab_selected");
        }
        return roles;
    }
    let button = SAVE_LOAD_BUTTONS
        .iter()
        .find(|(prefix, ..)| asset_key.starts_with(prefix));
    let panel = || SAVE_LOAD_PANELS.iter().find(|(key, ..)| *key == asset_key);
    button
        .map(|&(_, role, _)| role)
        .or_else(|| panel().map(|&(_, role, _)| role))
        .into_iter()
        .collect()
}

/// How the baked label of a save/load role is erased.
#[derive(Debug, Clone, Copy)]
enum SaveLoadCleaning {
    /// Clear the heading band at the top of the confirmation frame.
    ClearBand,
    /// Clear the whole asset.
    ClearFull,
    /// Fill the badge with its flat colour.
    FlatBadge,
    /// Fill the label box with the badge blue.
    FlatBlue,
    /// Inpaint only the pixels that differ from their row background.
    Mask,
}

/// Cleaning and default typography shared by a kind of save/load label.
#[derive(Debug, Clone, Copy)]
struct SaveLoadClass {
    cleaning: SaveLoadCleaning,
    font: (i32, i32),
    outline_px: i32,
    max_width: i32,
    max_lines: i32,
    line_pitch: Option<i32>,
    style_group: fn(&UiLabelStyles) -> &UiLabelStyle,
}

use SaveLoadCleaning::{ClearBand, ClearFull, FlatBadge, FlatBlue, Mask};

/// A single-line class.
const fn sl_class(
    cleaning: SaveLoadCleaning,
    font: (i32, i32),
    outline_px: i32,
    max_width: i32,
    style_group: fn(&UiLabelStyles) -> &UiLabelStyle,
) -> SaveLoadClass {
    SaveLoadClass {
        cleaning,
        font,
        outline_px,
        max_width,
        max_lines: 1,
        line_pitch: None,
        style_group,
    }
}

const SL_TAB: SaveLoadClass = sl_class(Mask, (22, 12), 1, 102, |s| &s.save_load_tab_primary);
const SL_SUFFIX: SaveLoadClass = sl_class(Mask, (13, 9), 1, 46, |s| &s.save_load_tab_suffix);
const SL_TAB_BADGE: SaveLoadClass = sl_class(FlatBlue, (13, 9), 1, 46, |s| &s.save_load_tab_badge);
const SL_PAGE: SaveLoadClass = sl_class(Mask, (26, 14), 1, 156, |s| &s.save_load_page_display);
const SL_SWITCH: SaveLoadClass = sl_class(Mask, (28, 14), 1, 170, |s| &s.save_load_button);
const SL_TITLE: SaveLoadClass = SaveLoadClass {
    max_lines: 2,
    line_pitch: Some(32),
    ..sl_class(Mask, (28, 12), 1, 132, |s| &s.save_load_button)
};
const SL_CANCEL: SaveLoadClass = sl_class(Mask, (22, 12), 1, 114, |s| &s.save_load_button);
const SL_BULK: SaveLoadClass = SaveLoadClass {
    max_lines: 2,
    line_pitch: Some(13),
    ..sl_class(Mask, (13, 8), 1, 100, |s| &s.save_load_bulk_delete)
};
const SL_HEADING: SaveLoadClass =
    sl_class(ClearBand, (32, 14), 2, 500, |s| &s.save_load_confirm_heading);
const SL_CONFIRM: SaveLoadClass = sl_class(Mask, (23, 12), 1, 150, |s| &s.save_load_confirm_button);
const SL_BADGE: SaveLoadClass = sl_class(FlatBadge, (19, 10), 1, 88, |s| &s.save_load_badge);
const SL_PROMPT: SaveLoadClass = sl_class(ClearFull, (22, 12), 2, 430, |s| &s.save_load_prompt);
const SL_CHARACTER_PROMPT: SaveLoadClass =
    sl_class(ClearFull, (20, 12), 1, 300, |s| &s.save_load_prompt);
const SL_DELETE: SaveLoadClass = SaveLoadClass {
    max_lines: 2,
    line_pitch: Some(31),
    ..sl_class(ClearFull, (22, 12), 2, 600, |s| &s.save_load_delete_prompt)
};
const SL_YES_NO: SaveLoadClass = sl_class(Mask, (26, 14), 1, 118, |s| &s.save_load_yes_no);
/// Typography of a role the table does not know; it is never cleaned.
const SL_UNKNOWN: SaveLoadClass = sl_class(Mask, (22, 12), 1, 160, |s| &s.save_load_button);

/// Per-role facts. Boxes are `[x, y, width, height]` on the 1280x720 screen;
/// for tab roles `y` is relative to the top of the tab's row.
struct SaveLoadRole {
    role: &'static str,
    class: &'static SaveLoadClass,
    on_tab: bool,
    /// Area erased by default.
    clean: [i32; 4],
    /// Area the replacement label is drawn in by default.
    safe: [i32; 4],
}

const fn save_load_row(
    role: &'static str,
    class: &'static SaveLoadClass,
    clean: [i32; 4],
    safe: [i32; 4],
) -> SaveLoadRole {
    SaveLoadRole {
        role,
        class,
        on_tab: false,
        clean,
        safe,
    }
}

const fn save_load_tab_row(
    role: &'static str,
    class: &'static SaveLoadClass,
    clean: [i32; 4],
    safe: [i32; 4],
) -> SaveLoadRole {
    let mut row = save_load_row(role, class, clean, safe);
    row.on_tab = true;
    row
}

const SAVE_LOAD_ROLE_TABLE: [SaveLoadRole; 34] = [
    save_load_tab_row("tab_normal", &SL_TAB, [4, 9, 102, 25], [2, 8, 102, 27]),
    save_load_tab_row("tab_quick", &SL_TAB, [1, 8, 106, 28], [2, 8, 102, 27]),
    save_load_tab_row("tab_auto", &SL_TAB, [14, 7, 77, 28], [2, 8, 102, 27]),
    save_load_tab_row("tab_suffix", &SL_SUFFIX, [48, 41, 46, 16], [48, 41, 46, 16]),
    save_load_tab_row("tab_selected", &SL_TAB_BADGE, [48, 60, 46, 18], [48, 60, 46, 18]),
    save_load_row("page_display", &SL_PAGE, [1040, 122, 158, 33], [1040, 122, 158, 33]),
    save_load_row("switch_to_save", &SL_SWITCH, [42, 639, 176, 41], [44, 641, 173, 38]),
    save_load_row("switch_to_load", &SL_SWITCH, [44, 642, 174, 38], [44, 641, 173, 38]),
    save_load_row("title_button", &SL_TITLE, [549, 642, 136, 57], [551, 644, 133, 53]),
    save_load_row("cancel_button", &SL_CANCEL, [807, 657, 116, 25], [807, 657, 117, 25]),
    save_load_row("bulk_delete", &SL_BULK, [1091, 671, 104, 27], [1091, 671, 104, 27]),
    save_load_row(
        "bulk_delete_quick",
        &SL_BULK,
        [1141, 153, 120, 30],
        [1141, 153, 120, 30],
    ),
    save_load_row(
        "bulk_delete_auto",
        &SL_BULK,
        [1141, 153, 120, 30],
        [1141, 153, 120, 30],
    ),
    save_load_row("confirm_heading_save", &SL_HEADING, [499, 116, 308, 57], [406, 116, 501, 57]),
    save_load_row(
        "confirm_heading_overwrite",
        &SL_HEADING,
        [423, 116, 461, 57],
        [406, 116, 501, 57],
    ),
    save_load_row("confirm_heading_load", &SL_HEADING, [505, 116, 298, 57], [406, 116, 501, 57]),
    save_load_row("confirm_save", &SL_CONFIRM, [480, 466, 113, 30], [456, 465, 157, 34]),
    save_load_row("confirm_save_cancel", &SL_CONFIRM, [700, 467, 142, 28], [688, 465, 157, 34]),
    save_load_row("confirm_load", &SL_CONFIRM, [470, 467, 139, 27], [456, 465, 157, 34]),
    save_load_row("confirm_load_cancel", &SL_CONFIRM, [700, 468, 141, 27], [688, 465, 157, 34]),
    save_load_row("confirm_quick_badge", &SL_BADGE, [501, 189, 100, 37], [507, 197, 88, 21]),
    save_load_row("confirm_auto_badge", &SL_BADGE, [501, 189, 100, 37], [507, 197, 88, 21]),
    save_load_row("prompt_quick_save", &SL_PROMPT, [480, 315, 318, 31], [418, 315, 441, 32]),
    save_load_row("prompt_quick_load", &SL_PROMPT, [480, 316, 318, 30], [418, 315, 441, 32]),
    save_load_row("prompt_title", &SL_PROMPT, [492, 316, 293, 30], [418, 315, 441, 32]),
    save_load_row("prompt_initial_settings", &SL_PROMPT, [489, 316, 295, 30], [418, 315, 441, 32]),
    save_load_row("prompt_exit", &SL_PROMPT, [491, 315, 294, 31], [418, 315, 441, 32]),
    save_load_row(
        "prompt_character_select",
        &SL_CHARACTER_PROMPT,
        [494, 327, 314, 26],
        [494, 327, 314, 27],
    ),
    save_load_row("delete_prompt_page_slot", &SL_DELETE, [366, 281, 560, 65], [325, 281, 631, 65]),
    save_load_row("delete_prompt_page_all", &SL_DELETE, [366, 281, 576, 65], [325, 281, 631, 65]),
    save_load_row("delete_prompt_quick_all", &SL_DELETE, [332, 281, 616, 65], [325, 281, 631, 65]),
    save_load_row("delete_prompt_auto_all", &SL_DELETE, [350, 281, 578, 65], [325, 281, 631, 65]),
    save_load_row("yes", &SL_YES_NO, [517, 367, 69, 34], [485, 366, 129, 36]),
    save_load_row("no", &SL_YES_NO, [684, 367, 98, 34], [666, 366, 129, 36]),
];

fn save_load_role(role: &str) -> Option<&'static SaveLoadRole> {
    SAVE_LOAD_ROLE_TABLE.iter().find(|row| row.role == role)
}

/// A role's default box on a particular asset; tab roles exist only on tabs.
fn save_load_role_box(row: &SaveLoadRole, [x, y, w, h]: [i32; 4], asset_key: &str) -> Option<Rect> {
    let top = if row.on_tab {
        tab_family_from_key(asset_key).and_then(tab_family_y0)?
    } else {
        0
    };
    Some(Rect::new(x, top + y, w, h))
}

pub fn save_load_role_default_clean_box(role: &str, asset_key: &str) -> Option<Rect> {
    let row = save_load_role(role)?;
    save_load_role_box(row, row.clean, asset_key)
}

/// Safe logical drawing rectangle for a save/load role, honoring pack box
/// overrides (logical by default, or local when coordinate_space is local).
pub fn save_load_role_safe_box(
    role: &str,
    asset_key: &str,
    state: &str,
    boxes: &UiLabelBoxes,
) -> Option<Rect> {
    if let Some(rect) = boxes.save_load.get(role).copied() {
        if boxes.save_load_local_coords {
            let geom = save_load_expected_geometry(asset_key, state)?;
            return Some(Rect::new(
                rect.x + geom.origin_x,
                rect.y + geom.origin_y,
                rect.width,
                rect.height,
            ));
        }
        return Some(rect);
    }
    let row = save_load_role(role)?;
    save_load_role_box(row, row.safe, asset_key)
}

fn clean_box_local_for_role(
    role: &str,
    asset_key: &str,
    _state: &str,
    image: &Image,
    boxes: &UiLabelBoxes,
) -> Option<(Rect, bool)> {
    let origin = if image.positioned {
        (image.offset_x, image.offset_y)
    } else {
        (0, 0)
    };
    if let Some(rect) = boxes.save_load.get(role).copied() {
        if boxes.save_load_local_coords {
            return Some((rect, true));
        }
        return Some((
            Rect::new(
                rect.x - origin.0,
                rect.y - origin.1,
                rect.width,
                rect.height,
            ),
            true,
        ));
    }
    let logical = save_load_role_default_clean_box(role, asset_key)?;
    Some((
        Rect::new(
            logical.x - origin.0,
            logical.y - origin.1,
            logical.width,
            logical.height,
        ),
        false,
    ))
}

fn fill_rect_opaque(image: &mut Image, rect: Rect, color: [u8; 4]) {
    let Some(rect) = clamp_rect_to_image(rect, image) else {
        return;
    };
    let width = image.width;
    for y in rect.y as usize..(rect.y + rect.height) as usize {
        for x in rect.x as usize..(rect.x + rect.width) as usize {
            write_pixel(&mut image.rgba, width, x, y, color);
        }
    }
}

fn clear_rect_transparent(image: &mut Image, rect: Rect) {
    let Some(rect) = clamp_rect_to_image(rect, image) else {
        return;
    };
    let width = image.width;
    for y in rect.y as usize..(rect.y + rect.height) as usize {
        for x in rect.x as usize..(rect.x + rect.width) as usize {
            write_pixel(&mut image.rgba, width, x, y, [0, 0, 0, 0]);
        }
    }
}

/// Mask-based row-wise cleaning: build a per-row background model from clean
/// pixels immediately left/right of the effect box, mask only deviating
/// glyph/AA pixels inside the box (plus a 1 px dilation), and inpaint each
/// masked run from the nearest clean pixels on that row. Pixels outside the
/// box (and outside the mask) stay byte-identical, including alpha levels.
fn clean_save_load_mask_region(image: &mut Image, rect: Rect) {
    let Some(rect) = clamp_rect_to_image(rect, image) else {
        return;
    };
    let width = image.width;
    let height = image.height;
    let x0 = rect.x as usize;
    let x1 = (rect.x + rect.width - 1) as usize;
    let y0 = rect.y as usize;
    let y1 = (rect.y + rect.height - 1) as usize;
    let roi_w = x1 - x0 + 1;
    let roi_h = y1 - y0 + 1;
    let index = |x: usize, y: usize| -> usize { (y - y0) * roi_w + (x - x0) };
    let mut mask = vec![false; roi_w * roi_h];
    let source = image.rgba.clone();
    for y in y0..=y1 {
        let left_px = if x0 > 0 {
            Some(read_pixel(&source, width, x0 - 1, y))
        } else {
            None
        };
        let right_px = if x1 + 1 < width {
            Some(read_pixel(&source, width, x1 + 1, y))
        } else {
            None
        };
        let bg_at = |x: usize| -> [u8; 4] {
            match (left_px, right_px) {
                (Some(l), Some(r)) => {
                    if l == r {
                        l
                    } else {
                        let span = (x1 - x0 + 1).max(1) as f32;
                        let t = (x - x0) as f32 / span;
                        lerp_pixel(l, r, t)
                    }
                }
                (Some(l), None) => l,
                (None, Some(r)) => r,
                (None, None) => [0, 0, 0, 0],
            }
        };
        for x in x0..=x1 {
            let px = read_pixel(&source, width, x, y);
            let bg = bg_at(x);
            let rgb_dev = (0..3)
                .map(|c| (i32::from(px[c]) - i32::from(bg[c])).abs())
                .max()
                .unwrap_or(0);
            let alpha_dev = (i32::from(px[3]) - i32::from(bg[3])).abs();
            if rgb_dev > 20 || alpha_dev > 16 {
                mask[index(x, y)] = true;
            }
        }
    }
    // Dilate 1 px inside the effect box to cover AA/halo pixels.
    let original_mask = mask.clone();
    let lookup = |x: usize, y: usize, data: &[bool]| -> bool {
        if x < x0 || x > x1 || y < y0 || y > y1 {
            return false;
        }
        data[(y - y0) * roi_w + (x - x0)]
    };
    for y in y0..=y1 {
        for x in x0..=x1 {
            if lookup(x, y, &original_mask) {
                for dy in -1i32..=1 {
                    for dx in -1i32..=1 {
                        let nx = x as i32 + dx;
                        let ny = y as i32 + dy;
                        if nx < x0 as i32 || nx > x1 as i32 || ny < y0 as i32 || ny > y1 as i32 {
                            continue;
                        }
                        mask[index(nx as usize, ny as usize)] = true;
                    }
                }
            }
        }
    }
    let _ = height;
    for y in y0..=y1 {
        let mut x = x0;
        while x <= x1 {
            if !mask[index(x, y)] {
                x += 1;
                continue;
            }
            let run_start = x;
            while x <= x1 && mask[index(x, y)] {
                x += 1;
            }
            let run_end = x - 1;
            let left_px = if run_start > 0 {
                Some(read_pixel(&source, width, run_start - 1, y))
            } else {
                None
            };
            let right_px = if run_end + 1 < width {
                Some(read_pixel(&source, width, run_end + 1, y))
            } else {
                None
            };
            match (left_px, right_px) {
                (Some(l), Some(r)) => {
                    if l[3] == 0 && r[3] == 0 {
                        for xx in run_start..=run_end {
                            write_pixel(&mut image.rgba, width, xx, y, [0, 0, 0, 0]);
                        }
                    } else {
                        let span = (run_end - run_start + 2) as f32;
                        for xx in run_start..=run_end {
                            let t = (xx - run_start + 1) as f32 / span;
                            write_pixel(&mut image.rgba, width, xx, y, lerp_pixel(l, r, t));
                        }
                    }
                }
                (Some(l), None) => {
                    for xx in run_start..=run_end {
                        write_pixel(&mut image.rgba, width, xx, y, l);
                    }
                }
                (None, Some(r)) => {
                    for xx in run_start..=run_end {
                        write_pixel(&mut image.rgba, width, xx, y, r);
                    }
                }
                _ => {
                    for xx in run_start..=run_end {
                        write_pixel(&mut image.rgba, width, xx, y, [0, 0, 0, 0]);
                    }
                }
            }
        }
    }
}

/// Produce a cleaned copy of a save/load asset for the active overlay roles.
/// Returns `Err` with a diagnostic message when the asset geometry is not
/// supported (or no active role could be cleaned), leaving the caller to draw
/// the original image unchanged.
pub fn clean_save_load_asset_image(
    image: &Image,
    asset_key: &str,
    state: &str,
    active_roles: &[&str],
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    let state = save_load_asset_state(asset_key, state);
    let expected = save_load_expected_geometry(asset_key, state)
        .ok_or_else(|| format!("unsupported save/load asset key {asset_key:?} state {state:?}"))?;
    let roles: Vec<&str> = active_roles
        .iter()
        .copied()
        .filter(|role| save_load_role(role).is_some())
        .collect();
    if roles.is_empty() {
        return Err(format!(
            "no active save/load label role applies to {asset_key:?} state {state:?}"
        ));
    }
    let geometry_ok = expected.matches(image);
    if !geometry_ok {
        let any_override = roles.iter().any(|role| boxes.save_load.contains_key(*role));
        if !any_override {
            let what = format!("save/load asset {asset_key:?} state {state:?}");
            return Err(expected.mismatch(&what, image));
        }
    }
    let mut out = image.clone();
    if out.width == 0 || out.height == 0 {
        return Err(format!("save/load asset {asset_key:?} is empty"));
    }
    let mut cleaned_any = false;
    for role in roles {
        if !geometry_ok && !boxes.save_load.contains_key(role) {
            continue;
        }
        let Some(row) = save_load_role(role) else {
            continue;
        };
        let local_box = clean_box_local_for_role(role, asset_key, state, image, boxes);
        match row.class.cleaning {
            SaveLoadCleaning::ClearFull => {
                out.rgba.fill(0);
                cleaned_any = true;
            }
            SaveLoadCleaning::ClearBand => {
                let width = out.width;
                let height = out.height;
                let band_y1 = 56.min(height as i32 - 1);
                if band_y1 >= 0 {
                    let has_override = boxes.save_load.contains_key(role);
                    if has_override {
                        if let Some((rect_box, _)) = local_box {
                            let y0 = rect_box.y.max(0);
                            let y1 = (rect_box.y + rect_box.height).min(band_y1 + 1);
                            let rect = Rect::new(rect_box.x, y0, rect_box.width, (y1 - y0).max(0));
                            if rect.width > 0 && rect.height > 0 {
                                clear_rect_transparent(&mut out, rect);
                                cleaned_any = true;
                            }
                        }
                    } else {
                        let rect = Rect::new(0, 0, width as i32, band_y1 + 1);
                        clear_rect_transparent(&mut out, rect);
                        cleaned_any = true;
                    }
                }
            }
            SaveLoadCleaning::FlatBadge => {
                if let Some((rect_box, is_override)) = local_box {
                    if is_override {
                        fill_rect_opaque(&mut out, rect_box, [164, 152, 248, 255]);
                    } else {
                        let full = Rect::new(0, 0, out.width as i32, out.height as i32);
                        fill_rect_opaque(&mut out, full, [164, 152, 248, 255]);
                    }
                    cleaned_any = true;
                }
            }
            SaveLoadCleaning::FlatBlue => {
                if let Some((rect_box, _)) = local_box {
                    let clamped = clamp_rect_to_image(rect_box, &out);
                    if let Some(rect) = clamped {
                        fill_rect_opaque(&mut out, rect, [83, 134, 255, 255]);
                        cleaned_any = true;
                    }
                }
            }
            SaveLoadCleaning::Mask => {
                if let Some((rect_box, _)) = local_box {
                    let clamped = clamp_rect_to_image(rect_box, &out);
                    if let Some(rect) = clamped {
                        clean_save_load_mask_region(&mut out, rect);
                        cleaned_any = true;
                    }
                }
            }
        }
    }
    if !cleaned_any {
        return Err(format!(
            "no save/load label role could be cleaned on {asset_key:?} state {state:?} (box outside image or unsupported geometry)"
        ));
    }
    Ok(out)
}

/// Erase the baked label of `role` on a v5.7 picture. The older screen's art
/// has no table of label boxes, so the caller gives the area (local to the
/// image). Returns `None` if the area misses the image or the role is unknown.
pub(crate) fn clean_older_save_load_image(image: &Image, role: &str, area: Rect) -> Option<Image> {
    let class = save_load_role(role)?.class;
    clamp_rect_to_image(area, image)?;
    let mut out = image.clone();
    let full = Rect::new(0, 0, out.width as i32, out.height as i32);
    match class.cleaning {
        SaveLoadCleaning::ClearFull => out.rgba.fill(0),
        SaveLoadCleaning::ClearBand => clear_rect_transparent(&mut out, area),
        SaveLoadCleaning::FlatBadge => fill_rect_opaque(&mut out, full, [164, 152, 248, 255]),
        SaveLoadCleaning::FlatBlue => fill_rect_opaque(&mut out, area, [83, 134, 255, 255]),
        SaveLoadCleaning::Mask => clean_save_load_mask_region(&mut out, area),
    }
    Some(out)
}

fn detect_vivid_color(image: &Image) -> Option<[u8; 4]> {
    let width = image.width;
    let height = image.height;
    let mut best: Option<([u8; 4], i32)> = None;
    for y in 0..height {
        for x in 0..width {
            let px = read_pixel(&image.rgba, width, x, y);
            if px[3] < 32 {
                continue;
            }
            let max = px[0].max(px[1]).max(px[2]) as i32;
            let min = px[0].min(px[1]).min(px[2]) as i32;
            let sat = max - min;
            if sat < 60 {
                continue;
            }
            if best.map(|(_, s)| sat > s).unwrap_or(true) {
                best = Some(([px[0], px[1], px[2], 255], sat));
            }
        }
    }
    best.map(|(c, _)| c)
}

fn with_alpha(color: [u8; 4], alpha: u8) -> [u8; 4] {
    [color[0], color[1], color[2], alpha]
}

pub fn save_load_state_palette(
    role: &str,
    asset_key: &str,
    state: &str,
    image: Option<&Image>,
) -> ([u8; 4], [u8; 4]) {
    let state = save_load_asset_state(asset_key, state);
    let blue = [83u8, 134u8, 255u8, 255u8];
    let pink = [255u8, 56u8, 171u8, 255u8];
    let white = [255u8, 255u8, 255u8, 255u8];
    let (fill, outline) = match role {
        "tab_normal" | "tab_quick" | "tab_auto" | "tab_suffix" => {
            if state == "click" {
                (white, blue)
            } else {
                (blue, white)
            }
        }
        "tab_selected" => (white, blue),
        "page_display" => {
            let vivid =
                image
                    .and_then(detect_vivid_color)
                    .unwrap_or(if asset_key.contains(".load") {
                        blue
                    } else {
                        pink
                    });
            if state == "click" || state == "off" {
                (white, vivid)
            } else {
                (vivid, white)
            }
        }
        "switch_to_save" => {
            if state == "click" || state == "off" {
                (white, blue)
            } else {
                (blue, white)
            }
        }
        "switch_to_load" => {
            if state == "click" || state == "off" {
                (white, pink)
            } else {
                (pink, white)
            }
        }
        "title_button" | "cancel_button" | "bulk_delete" | "bulk_delete_quick"
        | "bulk_delete_auto" => {
            let vivid = if asset_key.contains(".load") {
                blue
            } else {
                pink
            };
            if state == "click" {
                (white, vivid)
            } else {
                (vivid, white)
            }
        }
        "confirm_save" | "confirm_save_cancel" => match state {
            "click" => (white, [224, 60, 151, 255]),
            "hover" => ([248, 96, 180, 255], white),
            _ => ([248, 152, 205, 255], white),
        },
        "confirm_load" | "confirm_load_cancel" => match state {
            "click" => (white, [81, 60, 224, 255]),
            "hover" => ([116, 96, 248, 255], white),
            _ => ([164, 152, 248, 255], white),
        },
        "confirm_heading_save" | "confirm_heading_overwrite" => ([255, 76, 174, 255], white),
        "confirm_heading_load" => ([100, 76, 255, 255], white),
        "confirm_quick_badge" | "confirm_auto_badge" => (white, [120, 110, 200, 255]),
        "prompt_quick_save"
        | "prompt_quick_load"
        | "prompt_title"
        | "prompt_initial_settings"
        | "prompt_exit"
        | "delete_prompt_page_slot"
        | "delete_prompt_page_all"
        | "delete_prompt_quick_all"
        | "delete_prompt_auto_all" => (white, [87, 46, 84, 255]),
        "prompt_character_select" => (white, [255, 255, 255, 160]),
        "yes" => match state {
            "hover" => ([255, 126, 196, 255], white),
            _ => (white, [251, 82, 174, 255]),
        },
        "no" => match state {
            "hover" => ([94, 163, 240, 255], white),
            _ => (white, [62, 130, 232, 255]),
        },
        _ => (white, [38, 22, 42, 255]),
    };
    if state == "off"
        && matches!(
            role,
            "page_display"
                | "switch_to_save"
                | "switch_to_load"
                | "title_button"
                | "bulk_delete"
                | "bulk_delete_quick"
                | "bulk_delete_auto"
        )
    {
        (with_alpha(fill, 77), with_alpha(outline, 77))
    } else {
        (fill, outline)
    }
}

pub fn save_load_state_shadow(role: &str) -> Option<([u8; 4], i32, i32)> {
    match role {
        "confirm_heading_save" | "confirm_heading_overwrite" => Some(([54, 26, 40, 204], 1, 1)),
        "confirm_heading_load" => Some(([32, 26, 54, 204], 1, 1)),
        _ => None,
    }
}

pub fn resolve_save_load_label_style(
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    asset_key: &str,
    state: &str,
    image: Option<&Image>,
) -> UiLabelDrawStyle {
    let state = save_load_asset_state(asset_key, state);
    let class = save_load_role(role).map(|row| row.class);
    let class = class.unwrap_or(&SL_UNKNOWN);
    let (fill, outline) = save_load_state_palette(role, asset_key, state, image);
    let group = (class.style_group)(&overlay.styles);
    let mut style = UiLabelDrawStyle::new(
        class.font,
        fill,
        outline,
        class.outline_px,
        Some(class.max_width),
    );
    style.max_lines = class.max_lines;
    style.line_pitch = class.line_pitch;
    style.apply(group);
    // A box override without a style width makes the box the width limit.
    if group.max_width.is_none() && overlay.boxes.save_load.contains_key(role) {
        if let Some(safe) = save_load_role_safe_box(role, asset_key, state, &overlay.boxes) {
            style.max_width = Some(safe.width.max(1));
        }
    }
    if state == "off"
        && matches!(
            role,
            "page_display" | "switch_to_save" | "switch_to_load" | "title_button" | "bulk_delete"
        )
    {
        style.fill[3] = style.fill[3].min(77);
        style.outline[3] = style.outline[3].min(77);
    }
    style
}

fn sanitize_line(text: &str) -> String {
    let mut out = String::new();
    for ch in text.chars() {
        if ch == '\r' || ch == '\n' || ch == '\t' {
            out.push(' ');
        } else if (ch as u32) >= 0x20 && ch != '\u{7f}' {
            out.push(ch);
        }
    }
    out
}

fn split_label_lines(text: &str, max_lines: usize) -> Vec<String> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines: Vec<String> = normalized.split('\n').map(sanitize_line).collect();
    if lines.is_empty() {
        lines.push(String::new());
    }
    if max_lines <= 1 {
        let joined = lines
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(" ");
        return vec![joined];
    }
    if lines.len() > max_lines {
        let tail = lines.split_off(max_lines - 1).join(" ");
        lines.push(tail);
    }
    lines
}

fn ellipsize_fixed_width(
    text: &str,
    height: i32,
    max_width: i32,
    mut width_of: impl FnMut(&str, i32) -> i32,
) -> String {
    if width_of(text, height) <= max_width {
        return text.to_string();
    }
    let ellipsis = "...";
    let chars: Vec<char> = text.chars().collect();
    for keep in (0..=chars.len()).rev() {
        let prefix: String = chars[..keep].iter().collect();
        let candidate = if keep == chars.len() {
            prefix
        } else {
            format!("{prefix}{ellipsis}")
        };
        if width_of(&candidate, height) <= max_width {
            return candidate;
        }
    }
    String::new()
}

fn wrap_words_to_width(
    lines: Vec<String>,
    max_lines: usize,
    height: i32,
    max_width: i32,
    mut width_of: impl FnMut(&str, i32) -> i32,
) -> Vec<String> {
    if max_lines <= 1 {
        return lines;
    }
    let mut out: Vec<String> = Vec::new();
    for line in lines {
        if out.len() >= max_lines {
            let last = out.last_mut().unwrap();
            if !last.is_empty() {
                last.push(' ');
            }
            last.push_str(&line);
            continue;
        }
        if width_of(&line, height) <= max_width || !line.contains(' ') {
            out.push(line);
            continue;
        }
        let words: Vec<&str> = line.split(' ').filter(|w| !w.is_empty()).collect();
        if words.is_empty() {
            out.push(String::new());
            continue;
        }
        let mut current = String::new();
        for word in words {
            let candidate = if current.is_empty() {
                word.to_string()
            } else {
                format!("{current} {word}")
            };
            if !current.is_empty()
                && width_of(&candidate, height) > max_width
                && out.len() + 1 < max_lines
            {
                out.push(current);
                current = word.to_string();
            } else {
                current = candidate;
            }
        }
        if !current.is_empty() {
            out.push(current);
        }
    }
    out.truncate(max_lines);
    out
}

/// Width of `text` in the built-in bitmap font used without a text renderer.
fn fallback_text_width(text: &str, height: i32) -> i32 {
    text.chars().count() as i32 * 6 * fallback_scale_for_height(height)
}

/// The largest height in `min_height..=start_height` at which every line fits,
/// or the floor when none does.
fn shrink_to_width(
    lines: &[String],
    start_height: i32,
    min_height: i32,
    max_width: i32,
    mut width_of: impl FnMut(&str, i32) -> i32,
) -> i32 {
    let mut height = start_height.max(1);
    let floor = min_height.clamp(1, height);
    while height > floor && lines.iter().any(|line| width_of(line, height) > max_width) {
        height -= 1;
    }
    height
}

/// Shrink, then word-wrap, then ellipsize lines until they fit.
fn fit_lines(
    mut lines: Vec<String>,
    start_height: i32,
    min_height: i32,
    max_width: i32,
    max_lines: usize,
    mut width_of: impl FnMut(&str, i32) -> i32,
) -> (Vec<String>, i32) {
    let height = shrink_to_width(&lines, start_height, min_height, max_width, &mut width_of);
    if lines.iter().any(|line| width_of(line, height) > max_width) {
        lines = wrap_words_to_width(lines, max_lines, height, max_width, &mut width_of);
    }
    let lines = lines
        .into_iter()
        .map(|line| ellipsize_fixed_width(&line, height, max_width, &mut width_of))
        .collect();
    (lines, height)
}

pub fn fit_save_load_label(
    renderer: Option<&mut TextRenderer>,
    text: &str,
    start_height: i32,
    min_height: i32,
    max_width: i32,
    max_lines: i32,
) -> (Vec<String>, i32) {
    let max_lines = max_lines.max(1) as usize;
    let lines = split_label_lines(text, max_lines);
    match renderer {
        Some(renderer) => fit_lines(
            lines,
            start_height,
            min_height,
            max_width,
            max_lines,
            |line, height| renderer.measure_styled(line, height, 0, 0).0,
        ),
        None => fit_lines(
            lines,
            start_height,
            min_height,
            max_width,
            max_lines,
            fallback_text_width,
        ),
    }
}

#[derive(Debug, Clone)]
pub struct SaveLoadLabelDrawSpec<'a> {
    pub text: &'a str,
    pub safe: Rect,
    pub align_x: UiLabelAlignX,
    pub align_y: UiLabelAlignY,
    pub font_height: i32,
    pub min_font_height: i32,
    pub max_width: i32,
    pub max_lines: i32,
    pub line_pitch: Option<i32>,
    pub fill: [u8; 4],
    pub outline: [u8; 4],
    pub outline_px: i32,
    pub shadow: Option<([u8; 4], i32, i32)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLoadLabelDrawResult {
    pub lines: Vec<String>,
    pub font_height: i32,
    pub draw_rect: Rect,
}

pub fn draw_save_load_label(
    frame: &mut FrameBuffer,
    spec: &SaveLoadLabelDrawSpec<'_>,
    renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    draw_save_load_label_weighted(frame, spec, 400, renderer)
}

pub fn draw_save_load_label_weighted(
    frame: &mut FrameBuffer,
    spec: &SaveLoadLabelDrawSpec<'_>,
    weight: i32,
    mut renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    if spec.text.trim().is_empty() || spec.safe.width <= 0 || spec.safe.height <= 0 {
        return None;
    }
    let sx = frame.width as f32 / 1280.0;
    let sy = frame.height as f32 / 720.0;
    let target = scaled_rect(spec.safe, frame.width, frame.height);
    if target.width <= 0 || target.height <= 0 {
        return None;
    }
    let font_px = ((spec.font_height as f32) * sy).round().max(1.0) as i32;
    let min_px = ((spec.min_font_height as f32) * sy).round().max(1.0) as i32;
    let outline_px = ((spec.outline_px.max(0) as f32) * sy).round() as i32;
    let max_width_px = ((spec.max_width as f32) * sx).round().max(1.0) as i32;
    let available_width = (max_width_px - outline_px * 2).max(1);
    let (initial_lines, initial_height) = fit_save_load_label(
        renderer.as_deref_mut(),
        spec.text,
        font_px,
        min_px,
        available_width,
        spec.max_lines,
    );
    if initial_lines.is_empty() || initial_lines.iter().all(|line| line.is_empty()) {
        return None;
    }
    let lines = initial_lines;
    let mut fitted_height = initial_height.max(1);
    let limit_width = max_width_px.min(target.width).max(1);
    let shadow = spec.shadow.map(|(color, dx, dy)| {
        (
            color,
            (dx as f32 * sx).round() as i32,
            (dy as f32 * sy).round() as i32,
        )
    });
    let shadow_dx = shadow.map(|(_, dx, _)| dx.abs()).unwrap_or(0);
    let shadow_dy = shadow.map(|(_, _, dy)| dy.abs()).unwrap_or(0);

    // Extra shrink beyond the style floor when needed so complete glyph ink
    // (bearing + outline + shadow) fits inside the safe box without clipping.
    loop {
        let pitch = spec
            .line_pitch
            .map(|pitch| ((pitch as f32) * sy).round().max(1.0) as i32)
            .unwrap_or(fitted_height + 2);
        let line_count = lines.len().max(1) as i32;
        let fits = if let Some(r) = renderer.as_deref_mut() {
            let mut max_w = 0i32;
            let mut min_y = i32::MAX;
            let mut max_y = i32::MIN;
            for (index, line) in lines.iter().enumerate() {
                if line.is_empty() {
                    continue;
                }
                let (l, t, rr, b) = r.styled_ink_bounds_weighted(
                    line,
                    0,
                    0,
                    fitted_height,
                    0,
                    0,
                    outline_px,
                    weight,
                );
                max_w = max_w.max(rr - l);
                if let Some((_, sdx, sdy)) = shadow {
                    let sl = l + sdx;
                    let srr = rr + sdx;
                    let st = t + sdy;
                    let sb = b + sdy;
                    max_w = max_w.max(srr - sl);
                    min_y = min_y.min((index as i32) * pitch + st);
                    max_y = max_y.max((index as i32) * pitch + sb);
                }
                min_y = min_y.min((index as i32) * pitch + t);
                max_y = max_y.max((index as i32) * pitch + b);
            }
            let block_h = if min_y <= max_y { max_y - min_y } else { 0 };
            max_w <= limit_width && block_h <= target.height
        } else {
            let scale = fallback_scale_for_height(fitted_height);
            let max_w = lines
                .iter()
                .map(|line| fallback_text_width(line, fitted_height))
                .max()
                .unwrap_or(0)
                + outline_px * 2
                + shadow_dx
                + if weight >= 600 { 1 } else { 0 };
            let block_h = 7 * scale
                + (line_count - 1).max(0) * pitch
                + outline_px * 2
                + shadow_dy;
            max_w <= limit_width && block_h <= target.height
        };
        if fits || fitted_height <= 1 {
            break;
        }
        fitted_height -= 1;
    }
    let mut pitch_px = spec
        .line_pitch
        .map(|pitch| ((pitch as f32) * sy).round().max(1.0) as i32)
        .unwrap_or(fitted_height + 2);
    let line_count = lines.len() as i32;
    if line_count > 1 && spec.line_pitch.is_none() {
        let max_pitch = ((target.height - fitted_height) / (line_count - 1)).max(1);
        if pitch_px > max_pitch {
            pitch_px = max_pitch;
        }
    }

    let mut temp = if let Some(renderer) = renderer.as_deref_mut() {
        // Measure the complete block ink including outline/shadow, render into
        // a padded scratch buffer, then blit the measured ink aligned in safe.
        let mut ink_left = i32::MAX;
        let mut ink_top = i32::MAX;
        let mut ink_right = i32::MIN;
        let mut ink_bottom = i32::MIN;
        let mut line_bounds = Vec::with_capacity(lines.len());
        for (index, line) in lines.iter().enumerate() {
            if line.is_empty() {
                line_bounds.push((0, 0, 0, 0));
                continue;
            }
            let (l, t, r, b) = renderer.styled_ink_bounds_weighted(
                line,
                0,
                index as i32 * pitch_px,
                fitted_height,
                0,
                0,
                outline_px,
                weight,
            );
            line_bounds.push((l, t, r, b));
            ink_left = ink_left.min(l);
            ink_top = ink_top.min(t);
            ink_right = ink_right.max(r);
            ink_bottom = ink_bottom.max(b);
            if let Some((_, sdx, sdy)) = shadow {
                ink_left = ink_left.min(l + sdx);
                ink_top = ink_top.min(t + sdy);
                ink_right = ink_right.max(r + sdx);
                ink_bottom = ink_bottom.max(b + sdy);
            }
        }
        if ink_left > ink_right || ink_top > ink_bottom {
            return None;
        }
        let ink_w = (ink_right - ink_left).max(1);
        let ink_h = (ink_bottom - ink_top).max(1);
        let pad = 2 + outline_px + shadow_dx.max(shadow_dy);
        let scratch_w = (ink_w + pad * 2).max(1);
        let scratch_h = (ink_h + pad * 2).max(1);
        let mut temp = FrameBuffer::new(scratch_w, scratch_h).ok()?;
        let base_x = pad - ink_left;
        let base_y = pad - ink_top;
        for (index, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let ly = base_y + index as i32 * pitch_px;
            if let Some((shadow_color, sdx, sdy)) = shadow {
                renderer.draw_styled_antialiased_outlined_weighted(
                    &mut temp,
                    line,
                    base_x + sdx,
                    ly + sdy,
                    fitted_height,
                    weight,
                    shadow_color,
                    shadow_color,
                    outline_px,
                );
            }
            renderer.draw_styled_antialiased_outlined_weighted(
                &mut temp,
                line,
                base_x,
                ly,
                fitted_height,
                weight,
                spec.fill,
                spec.outline,
                outline_px,
            );
        }
        temp
    } else {
        let scale = fallback_scale_for_height(fitted_height);
        let draw_weighted = |target: &mut FrameBuffer,
                             line: &str,
                             x: i32,
                             y: i32,
                             color: [u8; 4]| {
            crate::render::draw_text(target, line, x, y, color, scale, 0);
            if weight >= 600 {
                crate::render::draw_text(target, line, x + 1, y, color, scale, 0);
            }
        };
        let max_line_w = lines
            .iter()
            .map(|line| fallback_text_width(line, fitted_height))
            .max()
            .unwrap_or(0);
        let line_h = 7 * scale;
        let block_h = line_h + (line_count - 1).max(0) * pitch_px;
        let pad = 2 + outline_px + shadow_dx.max(shadow_dy);
        let mut temp =
            FrameBuffer::new((max_line_w + pad * 2).max(1), (block_h + pad * 2).max(1)).ok()?;
        for (index, line) in lines.iter().enumerate() {
            if line.is_empty() {
                continue;
            }
            let ly = pad + index as i32 * pitch_px;
            if let Some((shadow_color, sdx, sdy)) = shadow {
                draw_weighted(&mut temp, line, pad + sdx, ly + sdy, shadow_color);
            }
            if outline_px > 0 && spec.outline[3] != 0 {
                for (dx, dy) in outline_offsets(outline_px) {
                    draw_weighted(&mut temp, line, pad + dx, ly + dy, spec.outline);
                }
            }
            draw_weighted(&mut temp, line, pad, ly, spec.fill);
        }
        temp
    };
    let max_label_alpha = spec.fill[3]
        .max(spec.outline[3])
        .max(spec.shadow.map(|(c, _, _)| c[3]).unwrap_or(0));
    if max_label_alpha < 255 {
        for chunk in temp.rgba.chunks_exact_mut(4) {
            if chunk[3] > max_label_alpha {
                chunk[3] = max_label_alpha;
            }
        }
    }
    let Some((x0, y0, x1, y1)) = image_alpha_bounds(&temp) else {
        return None;
    };
    let actual_w = x1 - x0 + 1;
    let actual_h = y1 - y0 + 1;
    let desired_x = match spec.align_x {
        UiLabelAlignX::Left => target.x + outline_px.min((target.width - actual_w).max(0)),
        UiLabelAlignX::Center => target.x + ((target.width - actual_w) / 2).max(0),
        UiLabelAlignX::Right => {
            target.x + (target.width - actual_w - outline_px).max(0)
        }
    };
    let desired_y = match spec.align_y {
        UiLabelAlignY::Center => target.y + ((target.height - actual_h) / 2).max(0),
        UiLabelAlignY::Bottom => {
            target.y + (target.height - actual_h - outline_px).max(0)
        }
    };
    let frame_x = desired_x - x0;
    let frame_y = desired_y - y0;
    let temp_stride = temp.width as usize * 4;
    for ty in 0..temp.height {
        let dy = frame_y + ty;
        if dy < target.y || dy >= target.y + target.height {
            continue;
        }
        for tx in 0..temp.width {
            let dx = frame_x + tx;
            if dx < target.x || dx >= target.x + target.width {
                continue;
            }
            let s = ty as usize * temp_stride + tx as usize * 4;
            let sa = temp.rgba[s + 3];
            if sa == 0 {
                continue;
            }
            frame.blend_pixel_at(
                dx,
                dy,
                temp.rgba[s],
                temp.rgba[s + 1],
                temp.rgba[s + 2],
                sa,
            );
        }
    }
    let draw_rect = Rect::new(
        (frame_x + x0).clamp(target.x, target.right().saturating_sub(1).max(target.x)),
        (frame_y + y0).clamp(target.y, target.bottom().saturating_sub(1).max(target.y)),
        actual_w,
        actual_h,
    );
    Some(SaveLoadLabelDrawResult {
        lines,
        font_height: fitted_height,
        draw_rect,
    })
}

fn image_alpha_bounds(image: &FrameBuffer) -> Option<(i32, i32, i32, i32)> {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for y in 0..image.height {
        for x in 0..image.width {
            let o = ((y * image.width + x) * 4) as usize;
            if image.rgba[o + 3] != 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x > max_x || min_y > max_y {
        None
    } else {
        Some((min_x, min_y, max_x, max_y))
    }
}

// ---------------------------------------------------------------------------
// Command-strip / opacity-popup / confirm overlay geometry, cleaning, drawing

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandStripStateFamily {
    Small,
    Target,
    Click,
    Play,
    PlayOff,
    Range,
    Hide,
}

pub fn command_strip_role_states(role: &str) -> Option<&'static [&'static str]> {
    const REGULAR: [&str; 5] = ["on", "off", "target", "click", "range"];
    const AUTO: [&str; 8] = [
        "on", "off", "target", "click", "range", "play", "on2", "click2",
    ];
    const SKIP: [&str; 7] = ["on", "off", "target", "click", "range", "play", "play_off"];
    match role {
        "quick_load" | "quick_save" | "load" | "save" | "voice" | "opacity" | "likability"
        | "title" | "stop" | "hide" => Some(&REGULAR),
        "auto" => Some(&AUTO),
        "skip" => Some(&SKIP),
        _ => None,
    }
}

pub fn command_strip_state_family(role: &str, state: &str) -> Option<CommandStripStateFamily> {
    let states = command_strip_role_states(role)?;
    if !states.contains(&state) {
        return None;
    }
    if state == "range" {
        return Some(CommandStripStateFamily::Range);
    }
    if role == "hide" {
        return Some(CommandStripStateFamily::Hide);
    }
    match state {
        "on" | "off" => Some(CommandStripStateFamily::Small),
        "target" => Some(CommandStripStateFamily::Target),
        "click" => Some(CommandStripStateFamily::Click),
        "play" | "on2" | "click2" => Some(CommandStripStateFamily::Play),
        "play_off" => Some(CommandStripStateFamily::PlayOff),
        _ => None,
    }
}

pub fn command_strip_expected_geometry(
    role: &str,
    state: &str,
) -> Option<AssetGeometry> {
    command_strip_state_family(role, state)?;
    let geometry = AssetGeometry::new;
    let g = match (role, state) {
        ("quick_load", "on" | "off") => geometry(77, 20, 54, 695),
        ("quick_save", "on" | "off") => geometry(76, 20, 169, 695),
        ("load", "on") => geometry(75, 20, 279, 695),
        ("load", "off") => geometry(75, 19, 279, 695),
        ("save", "on") => geometry(76, 19, 393, 696),
        ("save", "off") => geometry(76, 17, 393, 697),
        ("auto", "on" | "off") => geometry(81, 20, 511, 695),
        ("skip", "on" | "off") => geometry(94, 21, 633, 695),
        ("voice", "on" | "off") => geometry(83, 21, 762, 695),
        ("opacity", "on" | "off") => geometry(87, 20, 883, 695),
        ("likability", "on" | "off") => geometry(96, 20, 1011, 695),
        ("title", "on" | "off") => geometry(49, 19, 1145, 695),
        ("stop", "on" | "off") => geometry(45, 19, 1146, 695),
        ("hide", "on" | "off") => geometry(18, 19, 1246, 696),
        ("quick_load", "target") => geometry(103, 24, 41, 693),
        ("quick_load", "click") => geometry(111, 30, 37, 690),
        ("quick_load", "range") => geometry(105, 29, 40, 691),
        ("quick_save", "target") => geometry(97, 24, 157, 693),
        ("quick_save", "click") => geometry(104, 30, 154, 690),
        ("quick_save", "range") => geometry(99, 29, 156, 691),
        ("load", "target") => geometry(101, 24, 266, 693),
        ("load", "click") => geometry(108, 29, 263, 691),
        ("load", "range") => geometry(103, 29, 265, 691),
        ("save", "target") => geometry(103, 24, 379, 693),
        ("save", "click") => geometry(110, 30, 376, 690),
        ("save", "range") => geometry(105, 29, 378, 691),
        ("auto", "target") => geometry(110, 24, 497, 693),
        ("auto", "click" | "on2" | "click2") => geometry(121, 30, 491, 690),
        ("auto", "play") => geometry(118, 30, 493, 690),
        ("auto", "range") => geometry(112, 29, 496, 691),
        ("skip", "target" | "play_off") => geometry(117, 24, 620, 693),
        ("skip", "click") => geometry(128, 30, 614, 690),
        ("skip", "play") => geometry(145, 30, 617, 690),
        ("skip", "range") => geometry(119, 29, 619, 691),
        ("voice", "target") => geometry(104, 24, 750, 693),
        ("voice", "click") => geometry(112, 30, 746, 690),
        ("voice", "range") => geometry(106, 29, 749, 691),
        ("opacity", "target") => geometry(106, 24, 874, 693),
        ("opacity", "click") => geometry(114, 30, 870, 690),
        ("opacity", "range") => geometry(108, 30, 873, 690),
        ("likability", "target") => geometry(119, 24, 998, 693),
        ("likability", "click") => geometry(126, 30, 994, 690),
        ("likability", "range") => geometry(121, 29, 997, 691),
        ("title", "target") => geometry(81, 24, 1128, 693),
        ("title", "click") => geometry(87, 30, 1125, 690),
        ("title", "range") => geometry(83, 29, 1127, 691),
        ("stop", "target") => geometry(81, 24, 1128, 693),
        ("stop", "click") => geometry(87, 30, 1125, 690),
        ("stop", "range") => geometry(83, 29, 1127, 691),
        ("hide", "target" | "click") => geometry(28, 28, 1241, 691),
        ("hide", "range") => geometry(28, 29, 1241, 691),
        _ => return None,
    };
    Some(g)
}

pub fn command_strip_default_text_box(role: &str, state: &str) -> Option<Rect> {
    let _family = command_strip_state_family(role, state)?;
    let box_ = match (role, state) {
        (_, "range") => return None,
        ("hide", _) => return None,
        ("quick_load", "on" | "off") => Rect::new(0, 0, 77, 20),
        ("quick_save", "on" | "off") => Rect::new(0, 0, 76, 20),
        ("load", "on" | "off") => Rect::new(29, 0, 46, 19),
        ("save", "on") => Rect::new(26, 3, 50, 15),
        ("save", "off") => Rect::new(26, 2, 50, 15),
        ("auto", "on" | "off") => Rect::new(30, 1, 51, 18),
        ("skip", "on" | "off") => Rect::new(44, 0, 50, 20),
        ("voice", "on" | "off") => Rect::new(29, 0, 54, 19),
        ("opacity", "on" | "off") => Rect::new(0, 0, 87, 20),
        ("likability", "on" | "off") => Rect::new(0, 0, 96, 20),
        ("title", "on" | "off") => Rect::new(0, 0, 49, 19),
        ("stop", "on" | "off") => Rect::new(0, 0, 45, 19),
        ("quick_load", "target") => Rect::new(13, 2, 77, 20),
        ("quick_load", "click") => Rect::new(16, 5, 80, 20),
        ("quick_save", "target") => Rect::new(12, 2, 76, 20),
        ("quick_save", "click") => Rect::new(10, 5, 81, 20),
        ("load", "target") => Rect::new(42, 2, 46, 19),
        ("load", "click") => Rect::new(39, 5, 52, 18),
        ("save", "target") => Rect::new(40, 6, 50, 15),
        ("save", "click") => Rect::new(38, 9, 56, 15),
        ("auto", "target") => Rect::new(44, 3, 51, 18),
        ("auto", "click" | "on2" | "click2") => Rect::new(46, 5, 58, 20),
        ("auto", "play") => Rect::new(45, 5, 57, 20),
        ("skip", "target" | "play_off") => Rect::new(57, 2, 50, 20),
        ("skip", "click") => Rect::new(59, 5, 58, 20),
        ("skip", "play") => Rect::new(57, 5, 56, 20),
        ("voice", "target") => Rect::new(41, 2, 54, 19),
        ("voice", "click") => Rect::new(41, 5, 62, 20),
        ("opacity", "target") => Rect::new(9, 2, 87, 20),
        ("opacity", "click") => Rect::new(8, 5, 96, 20),
        ("likability", "target") => Rect::new(13, 2, 96, 20),
        ("likability", "click") => Rect::new(12, 5, 105, 20),
        ("title", "target") => Rect::new(17, 2, 49, 19),
        ("title", "click") => Rect::new(15, 5, 58, 20),
        ("stop", "target") => Rect::new(18, 2, 45, 19),
        ("stop", "click") => Rect::new(15, 5, 56, 20),
        _ => return None,
    };
    Some(box_)
}

pub fn command_strip_icon_safe_rect(role: &str, state: &str) -> Option<Rect> {
    let family = command_strip_state_family(role, state)?;
    if role == "hide" {
        let g = command_strip_expected_geometry(role, state)?;
        return Some(Rect::new(0, 0, g.width, g.height));
    }
    let rect = match (role, state) {
        ("load", "on") => Rect::new(0, 1, 18, 19),
        ("load", "off") => Rect::new(0, 2, 17, 17),
        ("save", "on") => Rect::new(0, 0, 18, 19),
        ("save", "off") => Rect::new(0, 0, 17, 17),
        ("auto", "on" | "off") => Rect::new(0, 0, 25, 20),
        ("skip", "on" | "off") => Rect::new(0, 0, 40, 21),
        ("voice", "on" | "off") => Rect::new(0, 1, 22, 20),
        ("load", "target") => Rect::new(13, 2, 18, 20),
        ("load", "click") => Rect::new(11, 6, 23, 18),
        ("save", "target") => Rect::new(14, 3, 18, 19),
        ("save", "click") => Rect::new(12, 5, 24, 20),
        ("auto", "target") => Rect::new(10, 3, 27, 18),
        ("auto", "click" | "on2" | "click2") => Rect::new(10, 5, 33, 20),
        ("auto", "play") => Rect::new(10, 5, 32, 20),
        ("skip", "target") => Rect::new(10, 2, 41, 20),
        ("skip", "click") => Rect::new(10, 5, 48, 20),
        ("skip", "play") => Rect::new(12, 5, 44, 20),
        ("skip", "play_off") => Rect::new(14, 2, 38, 20),
        ("voice", "target") => Rect::new(13, 2, 21, 20),
        ("voice", "click") => Rect::new(11, 5, 27, 20),
        _ => return None,
    };
    let _ = family;
    Some(rect)
}

pub fn command_strip_box_override(role: &str, state: &str, boxes: &UiLabelBoxes) -> Option<Rect> {
    boxes
        .command_strip
        .get(&format!("{role}.{state}"))
        .copied()
        .or_else(|| boxes.command_strip.get(role).copied())
}

pub fn command_strip_safe_box(role: &str, state: &str, boxes: &UiLabelBoxes) -> Option<Rect> {
    command_strip_box_override(role, state, boxes)
        .or_else(|| command_strip_default_text_box(role, state))
}

pub fn command_strip_effective_state_for_image(
    role: &str,
    requested_state: &str,
    image: &Image,
) -> String {
    let matches = |state: &str| {
        command_strip_expected_geometry(role, state).is_some_and(|g| g.matches(image))
    };
    if matches(requested_state) {
        return requested_state.to_string();
    }
    if let Some(states) = command_strip_role_states(role) {
        for state in states {
            if matches(state) {
                return (*state).to_string();
            }
        }
    }
    requested_state.to_string()
}

pub fn opacity_popup_role_clean_box(role: &str) -> Option<Rect> {
    match role {
        "title" => Some(Rect::new(104, 37, 92, 22)),
        "min" => Some(Rect::new(38, 9, 27, 21)),
        "max" => Some(Rect::new(232, 9, 40, 21)),
        _ => None,
    }
}

pub fn opacity_popup_safe_box(role: &str, boxes: &UiLabelBoxes) -> Option<Rect> {
    boxes
        .opacity_popup
        .get(role)
        .copied()
        .or_else(|| opacity_popup_role_clean_box(role))
}

pub fn confirm_prompt_expected_geometry(role: &str) -> Option<AssetGeometry> {
    let (w, h, ox, oy) = match role {
        "quick_save" => (318, 31, 480, 315),
        "quick_load" => (318, 30, 480, 316),
        "title" => (293, 30, 492, 316),
        "reset" => (295, 30, 489, 316),
        "exit" => (294, 31, 491, 315),
        _ => return None,
    };
    Some(AssetGeometry::new(w, h, ox, oy))
}

pub fn confirm_prompt_text_box(role: &str) -> Option<Rect> {
    let g = confirm_prompt_expected_geometry(role)?;
    Some(Rect::new(0, 0, g.width, g.height))
}

pub fn confirm_prompt_safe_box(role: &str, boxes: &UiLabelBoxes) -> Option<Rect> {
    boxes
        .confirm
        .get(role)
        .copied()
        .or_else(|| confirm_prompt_text_box(role))
}

pub fn normalize_confirm_button_state(state: &str) -> &'static str {
    match state {
        "normal" | "on" | "off" => "normal",
        "cursor" | "hover" | "target" => "cursor",
        "click" | "pressed" => "click",
        _ => "normal",
    }
}

pub fn confirm_button_expected_geometry(
    role: &str,
    _state: &str,
) -> Option<AssetGeometry> {
    let ox = match role {
        "yes" => 473,
        "no" => 654,
        _ => return None,
    };
    Some(AssetGeometry::new(153, 48, ox, 360))
}

pub fn confirm_button_text_box(role: &str, state: &str) -> Option<Rect> {
    let state = normalize_confirm_button_state(state);
    match (role, state) {
        ("yes", "click") => Some(Rect::new(43, 8, 70, 32)),
        ("yes", _) => Some(Rect::new(47, 9, 62, 30)),
        ("no", "click") => Some(Rect::new(28, 8, 102, 32)),
        ("no", _) => Some(Rect::new(31, 8, 96, 32)),
        _ => None,
    }
}

pub fn confirm_role_default_safe_box(role: &str, state: &str) -> Option<Rect> {
    if role == "yes" || role == "no" {
        // Symmetric pill interior centred on local (76.5, 24).
        return Some(Rect::new(9, 6, 135, 36));
    }
    let _ = state;
    confirm_prompt_text_box(role)
}

pub fn confirm_label_safe_box(role: &str, state: &str, boxes: &UiLabelBoxes) -> Option<Rect> {
    let state = normalize_confirm_button_state(state);
    if role == "yes" || role == "no" {
        boxes
            .confirm
            .get(&format!("{role}.{state}"))
            .copied()
            .or_else(|| boxes.confirm.get(role).copied())
            .or_else(|| confirm_role_default_safe_box(role, state))
    } else {
        confirm_prompt_safe_box(role, boxes)
    }
}

fn clamp_x_clip_rect(rect: Rect, image: &Image, min_x: i32, max_x: i32) -> Option<Rect> {
    let clipped = clamp_rect_to_image(rect, image)?;
    let x0 = clipped.x.max(min_x).max(0);
    let x1 = (clipped.x + clipped.width - 1)
        .min(max_x)
        .min(image.width as i32 - 1);
    if x0 > x1 {
        return None;
    }
    Some(Rect::new(x0, clipped.y, x1 - x0 + 1, clipped.height))
}

fn median_rgba(samples: &[[u8; 4]], fallback: [u8; 4]) -> [u8; 4] {
    if samples.is_empty() {
        return fallback;
    }
    let mut out = [0u8; 4];
    for c in 0..4 {
        let mut values: Vec<u8> = samples.iter().map(|px| px[c]).collect();
        values.sort_unstable();
        out[c] = values[values.len() / 2];
    }
    if out[3] == 0 { [0, 0, 0, 0] } else { out }
}

/// Row-wise fill for glass pills: the interior background is horizontally
/// constant per row inside the text ROI (including top/bottom glow rows), so
/// sampling clean columns immediately outside the text box reconstructs the
/// row background exactly while preserving border/caps/glow/icon regions.
fn clean_glass_text_box(image: &mut Image, rect: Rect, icon: Option<Rect>) {
    let Some(rect) = clamp_rect_to_image(rect, image) else {
        return;
    };
    let width = image.width;
    let x0 = rect.x;
    let x1 = rect.x + rect.width - 1;
    let icon_expanded = icon.map(|r| expand_rect(r, 1));
    let in_icon = |x: i32| -> bool {
        icon_expanded
            .map(|r| x >= r.x && x < r.x + r.width)
            .unwrap_or(false)
    };
    for y in rect.y..(rect.y + rect.height) {
        let yu = y as usize;
        let mut samples = Vec::new();
        for dx in 1..=2 {
            for x in [x0 - dx, x1 + dx] {
                if x < 0 || x >= width as i32 || in_icon(x) {
                    continue;
                }
                samples.push(read_pixel(&image.rgba, width, x as usize, yu));
            }
        }
        let bg = median_rgba(&samples, [0, 0, 0, 0]);
        for x in rect.x..(rect.x + rect.width) {
            if icon
                .map(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
                .unwrap_or(false)
            {
                continue;
            }
            write_pixel(&mut image.rgba, width, x as usize, yu, bg);
        }
    }
}

fn clean_row_fill_from_columns(image: &mut Image, rect: Rect, sample_ranges: &[(i32, i32)]) {
    let Some(rect) = clamp_rect_to_image(rect, image) else {
        return;
    };
    let width = image.width;
    let height = image.height as i32;
    for y in rect.y..(rect.y + rect.height) {
        let yu = y as usize;
        let mut samples = Vec::new();
        for (start, end) in sample_ranges {
            for x in *start..=*end {
                if x < 0 || x >= width as i32 || x < rect.x || x > rect.x + rect.width - 1 {
                    continue;
                }
                // Sample range may overlap rect only if caller chose a custom
                // box; in that case prefer pixels outside the rect.
                if x >= rect.x && x <= rect.x + rect.width - 1 {
                    continue;
                }
                let _ = y;
                samples.push(read_pixel(&image.rgba, width, x as usize, yu));
            }
        }
        if samples.is_empty() {
            // Fallback to samples immediately outside the clean box.
            if rect.x > 0 {
                samples.push(read_pixel(&image.rgba, width, (rect.x - 1) as usize, yu));
            }
            let rx = rect.x + rect.width;
            if rx < width as i32 {
                samples.push(read_pixel(&image.rgba, width, rx as usize, yu));
            }
        }
        let bg = median_rgba(&samples, [0, 0, 0, 0]);
        for x in rect.x..(rect.x + rect.width) {
            write_pixel(&mut image.rgba, width, x as usize, yu, bg);
        }
        let _ = height;
    }
}

/// Clean one baked command-strip asset by role/state. Returns `Err` when the
/// image geometry is not the expected asset for this role/state (unless a
/// pack box override is supplied). `range` masks and `hide` icons are returned
/// byte-identical.
pub fn clean_command_strip_asset_image(
    image: &Image,
    role: &str,
    state: &str,
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    let family = command_strip_state_family(role, state)
        .ok_or_else(|| format!("unsupported command-strip role/state {role:?}/{state:?}"))?;
    if matches!(
        family,
        CommandStripStateFamily::Range | CommandStripStateFamily::Hide
    ) {
        return Ok(image.clone());
    }
    let expected = command_strip_expected_geometry(role, state)
        .ok_or_else(|| format!("no geometry for command-strip {role:?}/{state:?}"))?;
    let override_box = command_strip_box_override(role, state, boxes);
    if override_box.is_none() && !expected.matches(image) {
        return Err(expected.mismatch(&format!("command-strip asset {role}/{state}"), image));
    }
    if image.width == 0 || image.height == 0 {
        return Err("command-strip asset is empty".into());
    }
    let mut out = image.clone();
    let text_box = override_box.unwrap_or_else(|| {
        command_strip_default_text_box(role, state).unwrap_or(Rect::new(0, 0, 1, 1))
    });
    let icon = command_strip_icon_safe_rect(role, state);
    match family {
        CommandStripStateFamily::Small
        | CommandStripStateFamily::Target
        | CommandStripStateFamily::PlayOff => {
            let min_x = icon.map(|r| r.x + r.width + 1).unwrap_or(0).max(0);
            let max_x = image.width as i32 - 1;
            if let Some(rect) = clamp_x_clip_rect(text_box, &out, min_x, max_x) {
                clear_rect_transparent(&mut out, rect);
            }
        }
        CommandStripStateFamily::Click | CommandStripStateFamily::Play => {
            let min_x = icon.map(|r| r.x + r.width + 1).unwrap_or(0).max(0);
            let max_x = image.width as i32 - 1;
            let rect =
                clamp_x_clip_rect(text_box, &out, min_x, max_x).unwrap_or(Rect::new(0, 0, 1, 1));
            clean_glass_text_box(&mut out, rect, icon);
        }
        CommandStripStateFamily::Range | CommandStripStateFamily::Hide => {}
    }
    Ok(out)
}

fn validate_popup_geometry(image: &Image, has_override: bool) -> Result<(), String> {
    let expected = AssetGeometry::new(282, 68, 778, 652);
    if has_override || expected.matches(image) {
        return Ok(());
    }
    Err(expected.mismatch("opacity popup", image))
}

/// Clean active popup label roles on a 282x68 opacity popup image. Only roles
/// present in `active_roles` are cleaned; other text stays byte-identical.
pub fn clean_opacity_popup_asset_image(
    image: &Image,
    active_roles: &[&str],
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    let has_override = active_roles
        .iter()
        .any(|role| boxes.opacity_popup.contains_key(*role));
    validate_popup_geometry(image, has_override)?;
    if image.width == 0 || image.height == 0 {
        return Err("opacity popup asset is empty".into());
    }
    let mut out = image.clone();
    for role in active_roles {
        let clean = boxes
            .opacity_popup
            .get(*role)
            .copied()
            .or_else(|| opacity_popup_role_clean_box(role));
        let Some(rect) = clean else {
            continue;
        };
        clean_rowwise_region(&mut out, rect);
    }
    Ok(out)
}

pub fn clean_confirm_prompt_image(
    image: &Image,
    role: &str,
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    let expected = confirm_prompt_expected_geometry(role)
        .ok_or_else(|| format!("unsupported confirm prompt role {role:?}"))?;
    let has_override = boxes.confirm.contains_key(role);
    if !has_override && !expected.matches(image) {
        return Err(expected.mismatch(&format!("confirm prompt {role:?}"), image));
    }
    if image.width == 0 || image.height == 0 {
        return Err("confirm prompt asset is empty".into());
    }
    let mut out = image.clone();
    // Transparent prompt strips have no background/border; clear all pixels.
    out.rgba.clear();
    out.rgba.resize(image.width * image.height * 4, 0);
    Ok(out)
}

pub fn clean_confirm_button_image(
    image: &Image,
    role: &str,
    state: &str,
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    let state = normalize_confirm_button_state(state);
    let expected = confirm_button_expected_geometry(role, state)
        .ok_or_else(|| format!("unsupported confirm button role {role:?}"))?;
    let override_box = boxes
        .confirm
        .get(&format!("{role}.{state}"))
        .copied()
        .or_else(|| boxes.confirm.get(role).copied());
    if override_box.is_none() && !expected.matches(image) {
        return Err(expected.mismatch(&format!("confirm button {role}/{state}"), image));
    }
    if image.width == 0 || image.height == 0 {
        return Err("confirm button asset is empty".into());
    }
    let mut out = image.clone();
    let rect = match override_box {
        Some(rect) => rect,
        None => confirm_button_text_box(role, state)
            .map(|r| expand_rect(r, 1))
            .unwrap_or(Rect::new(0, 0, 1, 1)),
    };
    // Clean interior columns away from border/text; row fill preserves border
    // ring, rounded corners, highlights/rim bands and click-state palette.
    let width = out.width as i32;
    let ranges = if width >= 150 {
        [(15, 25), (132, 141)]
    } else {
        [(4, (width / 4).max(5)), ((width * 3 / 4).max(6), width - 5)]
    };
    clean_row_fill_from_columns(&mut out, rect, &ranges);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Command-strip / popup / confirm style resolution

pub fn resolve_command_strip_label_style(
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
    _image: Option<&Image>,
) -> UiLabelDrawStyle {
    let family =
        command_strip_state_family(role, state).unwrap_or(CommandStripStateFamily::Small);
    let (font_height, min_font_height, default_fill, default_outline, outline_px) = match family {
        CommandStripStateFamily::Small => {
            if state == "off" {
                (15, 10, [120, 122, 123, 192], [80, 69, 59, 192], 1)
            } else {
                (15, 10, [228, 231, 232, 178], [78, 66, 57, 178], 1)
            }
        }
        CommandStripStateFamily::Target => (19, 12, [255, 255, 255, 255], [73, 44, 22, 255], 1),
        CommandStripStateFamily::Click => (20, 12, [255, 255, 255, 255], [73, 44, 22, 255], 1),
        CommandStripStateFamily::Play => (20, 12, [255, 255, 255, 255], [73, 44, 22, 255], 1),
        CommandStripStateFamily::PlayOff => (19, 12, [115, 113, 114, 255], [55, 35, 18, 255], 1),
        CommandStripStateFamily::Range | CommandStripStateFamily::Hide => {
            (15, 10, [255, 255, 255, 255], [73, 44, 22, 255], 1)
        }
    };
    let style = UiLabelDrawStyle::new(
        (font_height, min_font_height),
        default_fill,
        default_outline,
        outline_px,
        None,
    );
    let group = match family {
        CommandStripStateFamily::Small => &overlay.styles.command_small,
        CommandStripStateFamily::Target => &overlay.styles.command_target,
        CommandStripStateFamily::Click => &overlay.styles.command_click,
        CommandStripStateFamily::Play => &overlay.styles.command_play,
        CommandStripStateFamily::PlayOff => &overlay.styles.command_play_off,
        CommandStripStateFamily::Range | CommandStripStateFamily::Hide => {
            &overlay.styles.command_small
        }
    };
    style.with(group)
}

pub fn resolve_opacity_popup_label_style(
    overlay: &ResolvedUiLabelOverlay,
    key: &str,
    _image: Option<&Image>,
) -> UiLabelDrawStyle {
    let (font_height, min_font_height, max_width, fill, outline) = match key {
        "title" => (
            17,
            10,
            Some(90),
            [8, 73, 150, 255],
            [56, 99, 163, 255],
        ),
        "min" => (
            13,
            8,
            None,
            [51, 89, 213, 255],
            [107, 132, 222, 255],
        ),
        _ => (
            13,
            8,
            None,
            [30, 59, 152, 255],
            [68, 89, 165, 255],
        ),
    };
    let style = UiLabelDrawStyle::new(
        (font_height, min_font_height),
        fill,
        outline,
        0,
        max_width,
    );
    let group = if key == "title" {
        &overlay.styles.popup_title
    } else {
        &overlay.styles.popup_endpoint
    };
    style.with(group)
}

pub fn resolve_confirm_label_style(
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
    _image: Option<&Image>,
) -> UiLabelDrawStyle {
    let state = normalize_confirm_button_state(state);
    let is_button = role == "yes" || role == "no";
    let (font_height, min_font_height, fill, outline, outline_px, max_width) = if is_button {
        let (normal_color, rim_color) = if role == "yes" {
            ([255, 126, 196, 255], [251, 82, 174, 255])
        } else {
            ([94, 163, 240, 255], [62, 130, 232, 255])
        };
        match state {
            "cursor" => (27, 16, normal_color, [255, 255, 255, 255], 2, Some(118)),
            "click" => (27, 16, [255, 255, 255, 255], rim_color, 2, Some(118)),
            _ => (27, 16, [255, 255, 255, 255], normal_color, 2, Some(118)),
        }
    } else {
        (
            27,
            16,
            [255, 255, 255, 255],
            [87, 46, 84, 255],
            2,
            Some(560),
        )
    };
    let style = UiLabelDrawStyle::new(
        (font_height, min_font_height),
        fill,
        outline,
        outline_px,
        max_width,
    );
    let group = if is_button {
        &overlay.styles.confirm_button
    } else {
        &overlay.styles.confirm_prompt
    };
    style.with(group)
}

#[derive(Debug, Clone)]
pub struct CommandStripLabelDrawSpec {
    pub text: String,
    pub safe: Rect,
    pub font_height: i32,
    pub min_font_height: i32,
    pub max_width: i32,
    pub fill: [u8; 4],
    pub outline: [u8; 4],
    pub outline_px: i32,
}

/// Draw a single-line role label centred vertically in a logical safe box.
fn draw_role_text(
    frame: &mut FrameBuffer,
    text: &str,
    safe_logical: Rect,
    style: &UiLabelDrawStyle,
    align_x: UiLabelAlignX,
    min_font_height: i32,
    weight: i32,
    renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    if text.trim().is_empty() || safe_logical.width <= 0 || safe_logical.height <= 0 {
        return None;
    }
    let max_width = style
        .max_width
        .unwrap_or(safe_logical.width)
        .min(safe_logical.width)
        .max(1);
    let spec = SaveLoadLabelDrawSpec {
        text,
        safe: safe_logical,
        align_x,
        align_y: UiLabelAlignY::Center,
        font_height: style.font_height,
        min_font_height,
        max_width,
        max_lines: 1,
        line_pitch: None,
        fill: style.fill,
        outline: style.outline,
        outline_px: style.outline_px,
        shadow: None,
    };
    draw_save_load_label_weighted(frame, &spec, weight, renderer)
}

fn offset_rect(local: Rect, x: i32, y: i32) -> Rect {
    Rect::new(x + local.x, y + local.y, local.width, local.height)
}

/// Command strip, popup and confirmation labels shrink further than their
/// preferred floor rather than clipping glyph edges in tight safe boxes.
fn draw_control_text(
    frame: &mut FrameBuffer,
    text: &str,
    safe: Rect,
    style: &UiLabelDrawStyle,
    renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    let center = UiLabelAlignX::Center;
    draw_role_text(frame, text, safe, style, center, 1, 400, renderer)
}

pub fn draw_command_strip_label(
    frame: &mut FrameBuffer,
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
    text: &str,
    origin_x: i32,
    origin_y: i32,
    image: Option<&Image>,
    renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    let local = command_strip_safe_box(role, state, &overlay.boxes)?;
    let safe = offset_rect(local, origin_x, origin_y);
    let style = resolve_command_strip_label_style(overlay, role, state, image);
    draw_control_text(frame, text, safe, &style, renderer)
}

pub fn draw_opacity_popup_label(
    frame: &mut FrameBuffer,
    overlay: &ResolvedUiLabelOverlay,
    key: &str,
    text: &str,
    origin_x: i32,
    origin_y: i32,
    image: Option<&Image>,
    renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    let local = opacity_popup_safe_box(key, &overlay.boxes)?;
    let safe = offset_rect(local, origin_x, origin_y);
    let style = resolve_opacity_popup_label_style(overlay, key, image);
    draw_control_text(frame, text, safe, &style, renderer)
}

pub fn draw_confirm_label(
    frame: &mut FrameBuffer,
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
    text: &str,
    origin_x: i32,
    origin_y: i32,
    image: Option<&Image>,
    renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    let local = confirm_label_safe_box(role, state, &overlay.boxes)?;
    let safe = offset_rect(local, origin_x, origin_y);
    let style = resolve_confirm_label_style(overlay, role, state, image);
    draw_control_text(frame, text, safe, &style, renderer)
}

/// Draw a confirm role label inside an explicit logical safe box (used for
/// clean-room fallback controls whose geometry differs from the baked asset).
pub fn draw_confirm_label_in_rect(
    frame: &mut FrameBuffer,
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
    text: &str,
    safe: Rect,
    image: Option<&Image>,
    renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    let style = resolve_confirm_label_style(overlay, role, state, image);
    draw_control_text(frame, text, safe, &style, renderer)
}

// ---------------------------------------------------------------------------
// Status-13 selection label overlay geometry, cleaning and drawing

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionLabelFamily {
    Card,
    Action,
    Branch,
}

/// Facts about one selection control. Boxes are `[x, y, width, height]` local
/// to the control's image.
struct SelectionRole {
    family: SelectionLabelFamily,
    role: &'static str,
    /// Expected `[width, height, origin_x, origin_y]`.
    geometry: [i32; 4],
    /// Baked glyphs in the idle (on/lock), target and click states.
    effect: Option<[[i32; 4]; 3]>,
    /// Area erased by default. `None` means there is no baked label.
    clean: Option<[i32; 4]>,
    /// Default label area, idle and bold (target/click).
    safe: Option<[[i32; 4]; 2]>,
}

const fn selection_row(
    family: SelectionLabelFamily,
    role: &'static str,
    geometry: [i32; 4],
    effect: Option<[[i32; 4]; 3]>,
    clean: Option<[i32; 4]>,
    safe: Option<[[i32; 4]; 2]>,
) -> SelectionRole {
    SelectionRole {
        family,
        role,
        geometry,
        effect,
        clean,
        safe,
    }
}

use SelectionLabelFamily::{Action, Branch, Card};

#[rustfmt::skip]
const SELECTION_ROLE_TABLE: [SelectionRole; 14] = [
    selection_row(Card, "top_0", [145, 238, 212, 210],
        Some([[60, 211, 63, 22], [59, 211, 65, 22], [59, 211, 65, 22]]),
        Some([2, 205, 141, 32]), Some([[6, 205, 118, 32], [6, 205, 118, 32]])),
    selection_row(Card, "top_1", [146, 238, 379, 210],
        Some([[79, 212, 43, 20], [79, 212, 44, 21], [79, 212, 44, 21]]),
        Some([2, 205, 142, 32]), Some([[6, 205, 119, 32], [6, 205, 119, 32]])),
    selection_row(Card, "top_2", [176, 229, 553, 215],
        None,
        None, None),
    selection_row(Card, "top_3", [146, 237, 754, 212],
        Some([[80, 210, 41, 21], [80, 210, 42, 22], [80, 210, 42, 22]]),
        Some([2, 205, 142, 31]), Some([[6, 205, 119, 31], [6, 205, 119, 31]])),
    selection_row(Card, "top_4", [146, 237, 922, 212],
        Some([[79, 210, 43, 21], [79, 210, 44, 21], [79, 210, 44, 21]]),
        Some([2, 205, 142, 31]), Some([[6, 205, 119, 31], [6, 205, 119, 31]])),
    selection_row(Card, "bottom_left", [142, 155, 402, 463],
        Some([[78, 133, 38, 19], [78, 133, 39, 20], [78, 133, 38, 19]]),
        Some([2, 128, 138, 26]), Some([[6, 128, 115, 26], [6, 128, 115, 26]])),
    selection_row(Card, "bottom_middle_pre_unlock", [142, 155, 568, 463],
        Some([[80, 132, 36, 19], [80, 132, 36, 19], [80, 132, 36, 19]]),
        Some([2, 128, 138, 26]), Some([[6, 128, 115, 26], [6, 128, 115, 26]])),
    selection_row(Card, "bottom_middle_unlocked", [142, 155, 568, 463],
        Some([[81, 132, 38, 21], [81, 132, 39, 21], [81, 132, 38, 21]]),
        Some([2, 128, 138, 26]), Some([[6, 128, 115, 26], [6, 128, 115, 26]])),
    selection_row(Card, "bottom_right", [142, 155, 735, 463],
        Some([[83, 131, 37, 20], [83, 131, 38, 21], [83, 131, 37, 20]]),
        Some([2, 128, 138, 26]), Some([[6, 128, 115, 26], [6, 128, 115, 26]])),
    selection_row(Action, "explore", [327, 123, 477, 76],
        Some([[81, 79, 165, 29], [77, 76, 173, 33], [77, 76, 173, 33]]),
        Some([81, 79, 165, 29]), Some([[70, 80, 185, 27]; 2])),
    selection_row(Action, "skip", [127, 63, 951, 530],
        Some([[31, 33, 70, 19], [30, 33, 72, 20], [30, 33, 72, 20]]),
        Some([29, 33, 74, 21]), Some([[30, 34, 71, 19]; 2])),
    selection_row(Branch, "info_gather", [193, 137, 695, 210],
        Some([[45, 87, 107, 34]; 3]),
        Some([43, 87, 112, 34]), Some([[35, 89, 127, 29]; 2])),
    selection_row(Branch, "meeting", [193, 138, 695, 374],
        Some([[68, 93, 57, 31]; 3]),
        Some([68, 93, 59, 34]), Some([[47, 95, 101, 29]; 2])),
    selection_row(Branch, "close", [47, 38, 901, 156],
        None,
        None, None),
];

/// Look up a role; actions also accept their `action_` asset names.
fn selection_role(family: SelectionLabelFamily, role: &str) -> Option<&'static SelectionRole> {
    let role = match (family, role) {
        (Action, "action_explore") => "explore",
        (Action, "action_skip") => "skip",
        _ => role,
    };
    SELECTION_ROLE_TABLE
        .iter()
        .find(|row| row.family == family && row.role == role)
}

/// Branch buttons have no locked state.
fn selection_state_exists(family: SelectionLabelFamily, state: &str) -> bool {
    matches!(state, "on" | "target" | "click") || (state == "lock" && family != Branch)
}

fn rect_of([x, y, width, height]: [i32; 4]) -> Rect {
    Rect::new(x, y, width, height)
}

pub fn selection_expected_geometry(
    family: SelectionLabelFamily,
    role: &str,
    state: &str,
) -> Option<AssetGeometry> {
    let row = selection_role(family, role)?;
    if !selection_state_exists(family, state) {
        return None;
    }
    let [width, height, origin_x, origin_y] = row.geometry;
    Some(AssetGeometry::new(width, height, origin_x, origin_y))
}

/// Where the baked glyphs sit. Branch buttons are the same in every state.
pub fn selection_effect_box(
    family: SelectionLabelFamily,
    role: &str,
    state: &str,
) -> Option<Rect> {
    let row = selection_role(family, role)?;
    if family != Branch && !selection_state_exists(family, state) {
        return None;
    }
    let [idle, target, click] = row.effect?;
    Some(rect_of(match state {
        "target" => target,
        "click" => click,
        _ => idle,
    }))
}

pub fn selection_default_clean_box(family: SelectionLabelFamily, role: &str) -> Option<Rect> {
    selection_role(family, role)?.clean.map(rect_of)
}

/// Card label areas do not depend on the state.
pub fn selection_default_safe_box(
    family: SelectionLabelFamily,
    role: &str,
    state: &str,
) -> Option<Rect> {
    let row = selection_role(family, role)?;
    if family != Card && !selection_state_exists(family, state) {
        return None;
    }
    let [idle, bold] = row.safe?;
    let bolder = state == "target" || state == "click";
    Some(rect_of(if bolder { bold } else { idle }))
}

pub fn selection_box_override(
    family: SelectionLabelFamily,
    role: &str,
    boxes: &UiLabelBoxes,
) -> Option<Rect> {
    let role = selection_role(family, role)?.role;
    let overrides = match family {
        Card => &boxes.selection_cards,
        Action => &boxes.selection_action_roles,
        Branch => &boxes.selection_branch_buttons,
    };
    overrides.get(role).copied()
}

pub fn selection_clean_box(
    family: SelectionLabelFamily,
    role: &str,
    boxes: &UiLabelBoxes,
) -> Option<Rect> {
    selection_box_override(family, role, boxes)
        .or_else(|| selection_default_clean_box(family, role))
}

/// The local box a selection label is drawn in.
pub fn selection_safe_box(
    family: SelectionLabelFamily,
    role: &str,
    state: &str,
    boxes: &UiLabelBoxes,
) -> Option<Rect> {
    selection_box_override(family, role, boxes)
        .or_else(|| selection_default_safe_box(family, role, state))
}

/// What a selection eraser needs once the request has been checked.
struct SelectionCleanRequest {
    role: &'static str,
    overridden: bool,
    clean: Rect,
}

/// Check a selection clean request. `None` means the role has no baked label,
/// so the image is left alone.
fn check_selection_clean(
    family: SelectionLabelFamily,
    image: &Image,
    role: &str,
    state: &str,
    boxes: &UiLabelBoxes,
) -> Result<Option<SelectionCleanRequest>, String> {
    let (kind, noun) = match family {
        Card => ("card", "card"),
        Action => ("action", "action"),
        Branch => ("branch", "branch button"),
    };
    let row = selection_role(family, role)
        .ok_or_else(|| format!("unsupported selection {kind} role {role:?}"))?;
    let role = row.role;
    let expected = selection_expected_geometry(family, role, state)
        .ok_or_else(|| format!("unsupported selection {kind} state {role:?}/{state:?}"))?;
    if row.clean.is_none() {
        return Ok(None);
    }
    let overridden = selection_box_override(family, role, boxes).is_some();
    if !overridden && !expected.matches(image) {
        return Err(expected.mismatch(&format!("selection {noun} {role}/{state}"), image));
    }
    if image.width == 0 || image.height == 0 {
        return Err(format!("selection {noun} asset is empty"));
    }
    let clean = selection_clean_box(family, role, boxes).unwrap_or(Rect::new(0, 0, 1, 1));
    let clean = clamp_rect_to_image(clean, image)
        .ok_or_else(|| format!("selection {noun} clean box is outside the image"))?;
    Ok(Some(SelectionCleanRequest {
        role,
        overridden,
        clean,
    }))
}

/// Exact row-wise background reconstruction for a named card footer.
pub fn clean_selection_card_image(
    image: &Image,
    role: &str,
    state: &str,
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    let Some(request) = check_selection_clean(Card, image, role, state, boxes)? else {
        return Ok(image.clone());
    };
    let SelectionCleanRequest {
        role,
        overridden,
        clean,
    } = request;
    let effect = selection_effect_box(Card, role, state);
    let effect_for_exclusion = if overridden {
        Some(clean)
    } else {
        effect.and_then(|r| clamp_rect_to_image(r, image))
    };
    let mut out = image.clone();
    let width = image.width;
    let x0 = clean.x;
    let x1 = clean.x + clean.width - 1;
    let y0 = clean.y;
    let y1 = clean.y + clean.height - 1;
    let margin_left = 2.min(width as i32 - 1);
    let margin_right = (width as i32 - 3).max(margin_left);
    for y in y0..=y1 {
        let mut samples = Vec::new();
        let exclude_x = effect_for_exclusion.and_then(|r| {
            let ey0 = r.y;
            let ey1 = r.y + r.height - 1;
            if y >= ey0 && y <= ey1 {
                Some((r.x, r.x + r.width - 1))
            } else {
                None
            }
        });
        for x in margin_left..=margin_right {
            if let Some((ex0, ex1)) = exclude_x {
                if x >= ex0 && x <= ex1 {
                    continue;
                }
            }
            if x < 0 || x >= width as i32 {
                continue;
            }
            samples.push(read_pixel(&image.rgba, width, x as usize, y as usize));
        }
        if samples.is_empty() {
            if x0 >= 0 && x0 < width as i32 {
                samples.push(read_pixel(&image.rgba, width, x0 as usize, y as usize));
            } else if x1 >= 0 && x1 < width as i32 {
                samples.push(read_pixel(&image.rgba, width, x1 as usize, y as usize));
            }
        }
        let bg = median_rgba(&samples, [255, 255, 255, 255]);
        for x in x0..=x1 {
            if x >= 0 && x < width as i32 {
                write_pixel(&mut out.rgba, width, x as usize, y as usize, bg);
            }
        }
    }
    Ok(out)
}

/// Rebuild the background and hidden icon parts of an action button with the
/// built-in art. Label boxes move only the label, so they do not apply here.
pub fn clean_selection_action_image(
    image: &Image,
    role: &str,
    state: &str,
    _boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    rebuild_selection_button(Action, image, role, state)
}

/// The same for the branch buttons; `close` has no baked label.
pub fn clean_selection_branch_button_image(
    image: &Image,
    role: &str,
    state: &str,
    _boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    rebuild_selection_button(Branch, image, role, state)
}

fn rebuild_selection_button(
    family: SelectionLabelFamily,
    image: &Image,
    role: &str,
    state: &str,
) -> Result<Image, String> {
    let row = selection_role(family, role)
        .filter(|_| selection_state_exists(family, state))
        .ok_or_else(|| format!("unsupported selection button {role:?}/{state:?}"))?;
    if row.clean.is_none() {
        return Ok(image.clone());
    }
    selection_buttons::rebuild(row.role, state, image)
}

/// Whether the built-in button geometry applies to a role, judged by its `on`
/// image.
pub(crate) fn selection_button_art_matches(role: &str, on: &Image) -> bool {
    selection_role(Action, role)
        .or_else(|| selection_role(Branch, role))
        .is_some_and(|row| selection_buttons::art_matches(row.role, on))
}

/// A `boxes` entry of a button, if it lies inside the image of that role.
pub(crate) fn selection_button_box(
    family: SelectionLabelFamily,
    role: &str,
    width: i32,
    height: i32,
    boxes: &UiLabelBoxes,
) -> Option<Rect> {
    selection_box_override(family, role, boxes).filter(|b| {
        b.x >= 0
            && b.y >= 0
            && b.width > 0
            && b.height > 0
            && b.x + b.width <= width
            && b.y + b.height <= height
    })
}

/// The fill and outline colours of a baked label. The box has some margin, so
/// its border shows background; the label is what differs from it, and of its
/// two extreme colours the outline is the one nearer to the background. `None`
/// when the label does not show two distinct colours.
fn sample_baked_label(image: &Image, rect: Rect) -> Option<([u8; 4], [u8; 4])> {
    let (width, height) = (rect.width as usize, rect.height as usize);
    let pixels: Vec<[u8; 4]> = (0..width * height)
        .map(|i| {
            let (x, y) = (rect.x as usize + i % width, rect.y as usize + i / width);
            read_pixel(&image.rgba, image.width, x, y)
        })
        .collect();
    let near = |a: [u8; 4], b: [u8; 4]| (0..3).all(|c| a[c].abs_diff(b[c]) <= 32);
    let on_border = |i: usize| {
        i < width || i + width >= pixels.len() || i % width == 0 || i % width == width - 1
    };
    let border: Vec<[u8; 4]> = (0..pixels.len())
        .filter(|&i| on_border(i))
        .map(|i| pixels[i])
        .collect();
    // Steps from the background, spreading inwards through the label.
    let mut depth: Vec<usize> = pixels
        .iter()
        .map(|&p| {
            if border.iter().any(|&b| near(p, b)) {
                0
            } else {
                usize::MAX
            }
        })
        .collect();
    let mut queue: Vec<usize> = (0..depth.len()).filter(|&i| depth[i] == 0).collect();
    let mut next = 0;
    while let Some(&i) = queue.get(next) {
        next += 1;
        let (x, y) = (i % width, i / width);
        let neighbours = [
            (x > 0).then(|| i - 1),
            (x + 1 < width).then(|| i + 1),
            (y > 0).then(|| i - width),
            (y + 1 < height).then(|| i + width),
        ];
        for n in neighbours.into_iter().flatten() {
            if depth[n] == usize::MAX {
                depth[n] = depth[i] + 1;
                queue.push(n);
            }
        }
    }
    let label = || (0..pixels.len()).filter(|&i| depth[i] > 0).map(|i| (pixels[i], depth[i]));
    let light = label().max_by_key(|&(p, _)| luminance(p))?.0;
    let dark = label().min_by_key(|&(p, _)| luminance(p))?.0;
    if luminance(light) - luminance(dark) < 48 {
        return None;
    }
    let mean_depth = |colour: [u8; 4]| {
        let (sum, count) = label()
            .filter(|&(p, _)| near(p, colour))
            .fold((0, 0), |(sum, count), (_, d)| (sum + d, count + 1));
        sum as f32 / count.max(1) as f32
    };
    Some(if mean_depth(light) > mean_depth(dark) {
        (light, dark)
    } else {
        (dark, light)
    })
}

/// Colours of the caption plate and its text: from the style, else sampled from
/// the baked label, else white on dark grey.
fn selection_plate_colours(
    overlay: &ResolvedUiLabelOverlay,
    family: SelectionLabelFamily,
    image: &Image,
    baked: Rect,
) -> ([u8; 4], [u8; 4]) {
    let style = match family {
        Action => &overlay.styles.selection_action_explore,
        _ => &overlay.styles.selection_branch_button,
    };
    let (text, plate) =
        sample_baked_label(image, baked).unwrap_or(([255; 4], [60, 60, 60, 255]));
    (style.outline.unwrap_or(plate), style.fill.unwrap_or(text))
}

/// Font height that fits a plate label into its box.
fn selection_plate_style(
    family: SelectionLabelFamily,
    role: &str,
    baked: Rect,
    fill: [u8; 4],
    overlay: &ResolvedUiLabelOverlay,
) -> UiLabelDrawStyle {
    let mut style = match family {
        Action => resolve_selection_action_label_style(overlay, role, "on", None),
        _ => resolve_selection_branch_label_style(overlay, role, "on", None),
    };
    let ratio = selection_buttons::button(role)
        .map_or(0.72, selection_buttons::LabelStyle::cap_ratio_of);
    let tallest = (((baked.height - 4) as f32 / ratio) as i32).max(1);
    style.font_height = style.font_height.min(tallest);
    style.min_font_height = style.min_font_height.min(style.font_height);
    style.fill = fill;
    style.outline_px = 0;
    style.max_width = Some((baked.width - 4).max(1));
    style
}

/// Fit a button label and draw it centred on `centre`, a logical pixel.
#[allow(clippy::too_many_arguments)]
fn draw_selection_button_text(
    frame: &mut FrameBuffer,
    role: &str,
    text: &str,
    style: &UiLabelDrawStyle,
    rim: i32,
    thickest: (i32, i32),
    centre: (f32, f32),
    limits: Option<(i32, i32)>,
    mut renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    let art = selection_buttons::button(role)?;
    let line = [sanitize_line(text)];
    if line[0].trim().is_empty() {
        return None;
    }
    let paint = selection_buttons::LabelStyle {
        cap_ratio: selection_buttons::LabelStyle::cap_ratio_of(art),
        fill: style.fill,
        outline: style.outline,
        outline_px: style.outline_px,
        rim,
    };
    // Fitted with the thickest outline, so that no state differs.
    let thick = selection_buttons::LabelStyle {
        outline_px: thickest.0,
        rim: thickest.1,
        ..paint
    };
    let max_width = style.max_width.unwrap_or(art.max_width);
    let mut width_of =
        |text: &str, height: i32| thick.width(renderer.as_deref_mut(), text, height);
    let height = shrink_to_width(
        &line,
        style.font_height,
        style.min_font_height,
        max_width,
        &mut width_of,
    );
    let fitted = ellipsize_fixed_width(&line[0], height, max_width, width_of);
    let (height, raise) = limits.map_or((height, 0), |limits| {
        let sizes = (height, style.min_font_height);
        selection_buttons::fit_rows(
            renderer.as_deref_mut(),
            &fitted,
            sizes,
            &thick,
            centre.1,
            limits,
        )
    });
    let centre = (centre.0, centre.1 - raise as f32);
    let draw_rect = selection_buttons::draw_label(
        frame, renderer, &fitted, height, &paint, thickest, centre, limits,
    )?;
    Some(SaveLoadLabelDrawResult {
        lines: vec![fitted],
        font_height: height,
        draw_rect,
    })
}

/// Draw the label of a caption plate, centred on the baked label's box.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_selection_plate_label(
    frame: &mut FrameBuffer,
    overlay: &ResolvedUiLabelOverlay,
    family: SelectionLabelFamily,
    role: &str,
    text: &str,
    origin: (i32, i32),
    baked: Rect,
    image: &Image,
    renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    let role = selection_role(family, role)?.role;
    let (_, fill) = selection_plate_colours(overlay, family, image, baked);
    let style = selection_plate_style(family, role, baked, fill, overlay);
    let centre = (
        (origin.0 + baked.x) as f32 + (baked.width - 1) as f32 / 2.0,
        (origin.1 + baked.y) as f32 + (baked.height - 1) as f32 / 2.0,
    );
    let outline = (style.outline_px, 0);
    draw_selection_button_text(frame, role, text, &style, 0, outline, centre, None, renderer)
}

/// The widest outline and rim among a button's states.
fn selection_thickest_outline(
    overlay: &ResolvedUiLabelOverlay,
    family: SelectionLabelFamily,
    role: &str,
) -> (i32, i32) {
    ["on", "target", "click"]
        .map(|state| {
            let style = resolve_selection_label_style(overlay, family, role, state, None);
            (style.outline_px, selection_buttons::label_rim(role, state))
        })
        .into_iter()
        .max_by_key(|&(outline, rim)| outline + rim)
        .unwrap_or_default()
}

fn selection_sample_fill_bright(image: &Image, rect: Rect) -> Option<([u8; 4], [u8; 4])> {
    let rect = clamp_rect_to_image(rect, image)?;
    let width = image.width;
    let mut brightest: Option<([u8; 4], i32)> = None;
    let mut darkest: Option<([u8; 4], i32)> = None;
    for y in rect.y as usize..(rect.y + rect.height) as usize {
        for x in rect.x as usize..(rect.x + rect.width) as usize {
            let px = read_pixel(&image.rgba, width, x, y);
            if px[3] < 32 {
                continue;
            }
            let lum = luminance(px);
            if brightest.map(|(_, b)| lum > b).unwrap_or(true) {
                brightest = Some((px, lum));
            }
            if darkest.map(|(_, d)| lum < d).unwrap_or(true) {
                darkest = Some((px, lum));
            }
        }
    }
    Some((brightest?.0, darkest?.0))
}

fn selection_sample_fill_dark(image: &Image, rect: Rect) -> Option<([u8; 4], [u8; 4])> {
    let (bright, dark) = selection_sample_fill_bright(image, rect)?;
    Some((dark, bright))
}

pub fn resolve_selection_card_label_style(
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
    image: Option<&Image>,
) -> UiLabelDrawStyle {
    let row = selection_role(Card, role).unwrap_or(&SELECTION_ROLE_TABLE[0]);
    let role = row.role;
    let bolder = state == "target" || state == "click";
    let default_max_width = (row.geometry[0] - 28).max(1);
    let sampled = image
        .and_then(|img| selection_effect_box(Card, role, state).and_then(|r| selection_sample_fill_dark(img, r)));
    let (fill, outline) = sampled.unwrap_or((
        if state == "lock" {
            [81, 81, 81, 255]
        } else {
            [66, 66, 66, 255]
        },
        if state == "lock" {
            [205, 205, 205, 255]
        } else {
            [255, 255, 255, 255]
        },
    ));
    let style = UiLabelDrawStyle::new(
        (19, 11),
        fill,
        outline,
        if bolder { 2 } else { 1 },
        Some(default_max_width),
    );
    style.with(&overlay.styles.selection_card_footer)
}

pub fn resolve_selection_action_label_style(
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
    _image: Option<&Image>,
) -> UiLabelDrawStyle {
    let role = selection_role(Action, role).map_or("explore", |row| row.role);
    let group = if role == "explore" {
        &overlay.styles.selection_action_explore
    } else {
        &overlay.styles.selection_action_skip
    };
    selection_button_style(role, state).with(group)
}

pub fn resolve_selection_branch_label_style(
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
    _image: Option<&Image>,
) -> UiLabelDrawStyle {
    let role = selection_role(Branch, role).map_or("info_gather", |row| row.role);
    selection_button_style(role, state).with(&overlay.styles.selection_branch_button)
}

fn selection_button_style(role: &str, state: &str) -> UiLabelDrawStyle {
    let art = selection_buttons::button(role).unwrap_or(&selection_buttons::BUTTONS[0]);
    let colours = selection_buttons::label_colours(art.role, state);
    UiLabelDrawStyle::new(
        (art.font_height, art.min_font_height),
        colours.fill,
        colours.outline,
        colours.outline_px,
        Some(art.max_width),
    )
}

fn resolve_selection_label_style(
    overlay: &ResolvedUiLabelOverlay,
    family: SelectionLabelFamily,
    role: &str,
    state: &str,
    image: Option<&Image>,
) -> UiLabelDrawStyle {
    match family {
        Card => resolve_selection_card_label_style(overlay, role, state, image),
        Action => resolve_selection_action_label_style(overlay, role, state, image),
        Branch => resolve_selection_branch_label_style(overlay, role, state, image),
    }
}

/// Draw a selection label in the role's safe box, relative to the control.
#[allow(clippy::too_many_arguments)]
pub fn draw_selection_label(
    frame: &mut FrameBuffer,
    overlay: &ResolvedUiLabelOverlay,
    family: SelectionLabelFamily,
    role: &str,
    state: &str,
    text: &str,
    origin_x: i32,
    origin_y: i32,
    image: Option<&Image>,
    renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    if family == Card {
        let local = selection_safe_box(family, role, state, &overlay.boxes)?;
        let safe = offset_rect(local, origin_x, origin_y);
        return draw_selection_label_in_rect(
            frame, overlay, family, role, state, text, safe, image, renderer,
        );
    }
    let row = selection_role(family, role).filter(|row| row.clean.is_some());
    let art = row.and_then(|row| selection_buttons::button(row.role));
    let (width, height) = art.map_or((0, 0), |art| art.size);
    let custom = selection_button_box(family, role, width, height, &overlay.boxes);
    let mut style = resolve_selection_label_style(overlay, family, role, state, image);
    // A box moves the label and limits its width; otherwise the label sits at
    // the measured centre and keeps the row limits below it.
    let (centre, limits, role) = match (custom, art) {
        (Some(b), _) => {
            style.max_width = Some(b.width);
            let centre = (
                b.x as f32 + (b.width - 1) as f32 / 2.0,
                b.y as f32 + (b.height - 1) as f32 / 2.0,
            );
            (centre, None, selection_role(family, role)?.role)
        }
        (None, Some(art)) => (
            (art.centre.0 as f32, art.centre.1 as f32),
            Some((origin_y + art.row_limits.0, origin_y + art.row_limits.1)),
            art.role,
        ),
        // `close` draws only with an explicit box.
        (None, None) => return None,
    };
    let centre = (centre.0 + origin_x as f32, centre.1 + origin_y as f32);
    let rim = selection_buttons::label_rim(role, state);
    let thickest = selection_thickest_outline(overlay, family, role);
    draw_selection_button_text(
        frame, role, text, &style, rim, thickest, centre, limits, renderer,
    )
}

/// Draw a selection overlay label in an explicit logical safe box (used by
/// clean-room fallback geometry).
#[allow(clippy::too_many_arguments)]
pub fn draw_selection_label_in_rect(
    frame: &mut FrameBuffer,
    overlay: &ResolvedUiLabelOverlay,
    family: SelectionLabelFamily,
    role: &str,
    state: &str,
    text: &str,
    safe: Rect,
    image: Option<&Image>,
    renderer: Option<&mut TextRenderer>,
) -> Option<SaveLoadLabelDrawResult> {
    let style = resolve_selection_label_style(overlay, family, role, state, image);
    if family == Card {
        let floor = style.min_font_height;
        let align = UiLabelAlignX::Right;
        return draw_role_text(frame, text, safe, &style, align, floor, 700, renderer);
    }
    // Buttons: centred on the safe box, which spans the width limit.
    let role = selection_role(family, role)?.role;
    let centre = (
        safe.x as f32 + (safe.width - 1) as f32 / 2.0,
        safe.y as f32 + (safe.height - 1) as f32 / 2.0,
    );
    let rim = selection_buttons::label_rim(role, state);
    let thickest = selection_thickest_outline(overlay, family, role);
    draw_selection_button_text(
        frame, role, text, &style, rim, thickest, centre, None, renderer,
    )
}

// ---------------------------------------------------------------------------
// Shared immutable cleaned-image cache

/// Everything that selects a distinct cleaned image.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct OverlayCacheKey {
    kind: &'static str,
    asset: String,
    role: String,
    state: String,
    label: String,
    style: String,
    box_override: Option<(i32, i32, i32, i32)>,
    mode: &'static str,
}

impl OverlayCacheKey {
    fn new(
        kind: &'static str,
        asset: &str,
        role: &str,
        state: &str,
        label: &str,
        style: &UiLabelDrawStyle,
        box_override: Option<Rect>,
        overlay: &ResolvedUiLabelOverlay,
    ) -> Self {
        Self {
            kind,
            asset: asset.to_string(),
            role: role.to_string(),
            state: state.to_string(),
            label: label.to_string(),
            style: format!("{style:?}"),
            box_override: box_override.map(|r| (r.x, r.y, r.width, r.height)),
            mode: overlay.effective_mode.as_str(),
        }
    }
}

/// Cleaned images of the command strip, opacity popup, confirmation and
/// selection controls.
#[derive(Debug, Clone, Default)]
pub struct CommandStripOverlayCache {
    entries: BTreeMap<OverlayCacheKey, Rc<Image>>,
    builds: u64,
}

impl CommandStripOverlayCache {
    pub fn clear(&mut self) {
        self.entries.clear();
        self.builds = 0;
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn build_count(&self) -> u64 {
        self.builds
    }

    fn get_or_clean(
        &mut self,
        key: OverlayCacheKey,
        clean: impl FnOnce() -> Result<Image, String>,
    ) -> Result<Rc<Image>, String> {
        if let Some(cached) = self.entries.get(&key) {
            return Ok(cached.clone());
        }
        let cleaned = Rc::new(clean()?);
        self.entries.insert(key, cleaned.clone());
        self.builds += 1;
        Ok(cleaned)
    }

    pub fn clean_command_strip(
        &mut self,
        asset_key: &str,
        raw: &Image,
        role: &str,
        requested_state: &str,
        label: &str,
        overlay: &ResolvedUiLabelOverlay,
        boxes: &UiLabelBoxes,
    ) -> Result<Rc<Image>, String> {
        let state = command_strip_effective_state_for_image(role, requested_state, raw);
        let style = resolve_command_strip_label_style(overlay, role, &state, Some(raw));
        let key = OverlayCacheKey::new(
            "command_strip",
            asset_key,
            role,
            &state,
            label,
            &style,
            command_strip_box_override(role, &state, boxes),
            overlay,
        );
        self.get_or_clean(key, || {
            clean_command_strip_asset_image(raw, role, &state, boxes)
        })
    }

    pub fn clean_opacity_popup(
        &mut self,
        asset_key: &str,
        raw: &Image,
        active_roles: &[&str],
        key_label: &str,
        overlay: &ResolvedUiLabelOverlay,
        boxes: &UiLabelBoxes,
    ) -> Result<Rc<Image>, String> {
        let mut roles: Vec<&str> = active_roles.to_vec();
        roles.sort_unstable();
        roles.dedup();
        let roles_key = roles.join(",");
        let style = resolve_opacity_popup_label_style(overlay, key_label, Some(raw));
        let label_key = roles
            .iter()
            .map(|role| {
                format!(
                    "{role}={}",
                    overlay.opacity_popup_label(role).unwrap_or_default()
                )
            })
            .collect::<Vec<_>>()
            .join("|");
        // Every active role's style matters, not only the representative one.
        let role_styles: Vec<String> = roles
            .iter()
            .map(|role| {
                let style = resolve_opacity_popup_label_style(overlay, role, Some(raw));
                format!("{style:?}")
            })
            .collect();
        let box_override = roles
            .iter()
            .find_map(|role| boxes.opacity_popup.get(*role).copied());
        let mut key = OverlayCacheKey::new(
            "opacity_popup",
            asset_key,
            &roles_key,
            "",
            &label_key,
            &style,
            box_override,
            overlay,
        );
        key.style = format!("{};{}", key.style, role_styles.join(";"));
        self.get_or_clean(key, || clean_opacity_popup_asset_image(raw, &roles, boxes))
    }

    pub fn clean_confirm_prompt(
        &mut self,
        asset_key: &str,
        raw: &Image,
        role: &str,
        label: &str,
        overlay: &ResolvedUiLabelOverlay,
        boxes: &UiLabelBoxes,
    ) -> Result<Rc<Image>, String> {
        let style = resolve_confirm_label_style(overlay, role, "normal", Some(raw));
        let key = OverlayCacheKey::new(
            "confirm_prompt",
            asset_key,
            role,
            "normal",
            label,
            &style,
            boxes.confirm.get(role).copied(),
            overlay,
        );
        self.get_or_clean(key, || clean_confirm_prompt_image(raw, role, boxes))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn clean_selection(
        &mut self,
        family: SelectionLabelFamily,
        asset_key: &str,
        raw: &Image,
        role: &str,
        state: &str,
        label: &str,
        overlay: &ResolvedUiLabelOverlay,
        boxes: &UiLabelBoxes,
    ) -> Result<Rc<Image>, String> {
        let role = selection_role(family, role).map_or(role, |row| row.role);
        let style = resolve_selection_label_style(overlay, family, role, state, Some(raw));
        let kind = match family {
            Card => "selection_card",
            Action => "selection_action",
            Branch => "selection_branch",
        };
        let key = OverlayCacheKey::new(
            kind,
            asset_key,
            role,
            state,
            label,
            &style,
            selection_box_override(family, role, boxes),
            overlay,
        );
        self.get_or_clean(key, || match family {
            Card => clean_selection_card_image(raw, role, state, boxes),
            Action => clean_selection_action_image(raw, role, state, boxes),
            Branch => clean_selection_branch_button_image(raw, role, state, boxes),
        })
    }

    /// The image with the caption plate over the baked label.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn plate_selection(
        &mut self,
        family: SelectionLabelFamily,
        asset_key: &str,
        raw: &Image,
        role: &str,
        state: &str,
        baked: Rect,
        overlay: &ResolvedUiLabelOverlay,
    ) -> Result<Rc<Image>, String> {
        let (plate, fill) = selection_plate_colours(overlay, family, raw, baked);
        let style = selection_plate_style(family, role, baked, fill, overlay);
        let mut key = OverlayCacheKey::new(
            "selection_plate",
            asset_key,
            role,
            state,
            "",
            &style,
            Some(baked),
            overlay,
        );
        key.style = format!("{};{plate:?}", key.style);
        self.get_or_clean(key, || {
            let mut out = raw.clone();
            selection_buttons::paint_plate(&mut out, baked, plate);
            Ok(out)
        })
    }

    pub fn clean_confirm_button(
        &mut self,
        asset_key: &str,
        raw: &Image,
        role: &str,
        state: &str,
        label: &str,
        overlay: &ResolvedUiLabelOverlay,
        boxes: &UiLabelBoxes,
    ) -> Result<Rc<Image>, String> {
        let state = normalize_confirm_button_state(state).to_string();
        let style = resolve_confirm_label_style(overlay, role, &state, Some(raw));
        let key = OverlayCacheKey::new(
            "confirm_button",
            asset_key,
            role,
            &state,
            label,
            &style,
            boxes
                .confirm
                .get(&format!("{role}.{state}"))
                .or_else(|| boxes.confirm.get(role))
                .copied(),
            overlay,
        );
        self.get_or_clean(key, || clean_confirm_button_image(raw, role, &state, boxes))
    }
}

// ---------------------------------------------------------------------------
// Gallery / music label overlay geometry, cleaning and drawing

/// Default title-overlay-local effect bboxes for the 18 music rows
/// (inclusive bbox converted to x/y/w/h).
pub const MUSIC_OVERLAY_ROW_BBOXES: [Rect; 18] = [
    Rect::new(117, 0, 91, 28),
    Rect::new(643, 0, 145, 28),
    Rect::new(104, 55, 148, 28),
    Rect::new(628, 55, 109, 28),
    Rect::new(89, 110, 91, 29),
    Rect::new(612, 110, 205, 29),
    Rect::new(74, 166, 239, 29),
    Rect::new(597, 166, 153, 29),
    Rect::new(59, 222, 155, 28),
    Rect::new(583, 222, 48, 28),
    Rect::new(44, 277, 195, 28),
    Rect::new(568, 277, 183, 28),
    Rect::new(30, 333, 90, 28),
    Rect::new(554, 333, 155, 28),
    Rect::new(14, 389, 151, 28),
    Rect::new(538, 389, 185, 28),
    Rect::new(0, 443, 118, 28),
    Rect::new(522, 443, 247, 28),
];

fn music_row_override_box(row_index: usize, boxes: &UiLabelBoxes) -> Option<Rect> {
    if boxes.music_track_row.is_empty() {
        return None;
    }
    if boxes.music_track_row.len() == 1 {
        boxes.music_track_row.first().copied()
    } else {
        boxes.music_track_row.get(row_index).copied()
    }
}

/// Clean the active rows of the transparent music title overlay to
/// `(0,0,0,0)`. Unselected rows stay byte-identical.
pub fn clean_music_title_overlay_with_layout(
    image: &Image,
    active_rows: &[usize],
    row_origins: &[[i32; 2]],
    overlay_origin: (i32, i32),
    boxes: &UiLabelBoxes,
) -> Image {
    let mut out = image.clone();
    if image.width == 0 || image.height == 0 {
        return out;
    }
    let mut seen = std::collections::BTreeSet::new();
    for &row_index in active_rows {
        if !seen.insert(row_index) {
            continue;
        }
        let local = if let Some(override_box) = music_row_override_box(row_index, boxes) {
            let origin = row_origins.get(row_index).copied().unwrap_or([0, 0]);
            Some(Rect::new(
                origin[0] + override_box.x - overlay_origin.0,
                origin[1] + override_box.y - overlay_origin.1,
                override_box.width,
                override_box.height,
            ))
        } else {
            MUSIC_OVERLAY_ROW_BBOXES.get(row_index).copied()
        };
        if let Some(rect) = local {
            clear_rect_transparent(&mut out, expand_rect(rect, 2));
        }
    }
    out
}

/// Default-layout wrapper for [`clean_music_title_overlay_with_layout`].
pub fn clean_music_title_overlay_image(
    image: &Image,
    active_rows: &[usize],
    boxes: &UiLabelBoxes,
) -> Image {
    clean_music_title_overlay_with_layout(
        image,
        active_rows,
        &crate::ui_pack::MUSIC_DEFAULT_ROW_ORIGINS,
        (101, 151),
        boxes,
    )
}

pub const GALLERY_SWITCH_BUTTON_SIZE: [i32; 2] = [219, 39];

fn normalize_switch_role(role: &str) -> Option<&str> {
    match role {
        "cg" | "switch_cg" => Some("cg"),
        "scene" | "switch_scene" => Some("scene"),
        "music" | "switch_music" => Some("music"),
        "title" | "switch_title" => Some("title"),
        _ => None,
    }
}

fn normalize_switch_state(state: &str) -> &str {
    match state {
        "hover" | "target" => "hover",
        "click" | "pressed" => "click",
        _ => "normal",
    }
}

fn switch_effect_span(role: &str, state: &str) -> Option<(i32, i32)> {
    let role = normalize_switch_role(role)?;
    let state = normalize_switch_state(state);
    match (role, state) {
        ("cg", "click") => Some((75, 177)),
        ("scene", "click") => Some((46, 176)),
        ("music", "click") => Some((68, 177)),
        ("title", "click") => Some((76, 177)),
        ("cg", _) => Some((77, 175)),
        ("scene", _) => Some((47, 175)),
        ("music", _) => Some((70, 175)),
        ("title", _) => Some((77, 175)),
        _ => None,
    }
}

fn switch_icon_left(role: &str, state: &str) -> Option<i32> {
    let role = normalize_switch_role(role)?;
    let state = normalize_switch_state(state);
    match (role, state) {
        ("cg", "click") => Some(180),
        ("scene", "click") => Some(185),
        ("music", "click") => Some(184),
        ("title", "click") => Some(177),
        ("cg", _) => Some(182),
        ("scene", _) => Some(187),
        ("music", _) => Some(186),
        ("title", _) => Some(178),
        _ => None,
    }
}

fn switch_box_override(role: &str, boxes: &UiLabelBoxes) -> Option<Rect> {
    let key = match normalize_switch_role(role)? {
        "cg" => "switch_cg",
        "scene" => "switch_scene",
        "music" => "switch_music",
        "title" => "switch_title",
        _ => return None,
    };
    boxes.gallery_common.get(key).copied()
}

/// Clean the baked destination label from a 219x39 gallery switch button
/// image, preserving the left alpha fade, border rows, right edge and icon
/// bytes.
pub fn clean_gallery_switch_button_image(
    image: &Image,
    role: &str,
    state: &str,
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    let normalized_role =
        normalize_switch_role(role).ok_or_else(|| format!("unsupported switch role {role:?}"))?;
    let normalized_state = normalize_switch_state(state);
    if image.width != GALLERY_SWITCH_BUTTON_SIZE[0] as usize
        || image.height != GALLERY_SWITCH_BUTTON_SIZE[1] as usize
    {
        return Err(format!(
            "switch button {normalized_role:?}/{normalized_state:?} geometry {}x{} does not match expected {}x{}",
            image.width, image.height, GALLERY_SWITCH_BUTTON_SIZE[0], GALLERY_SWITCH_BUTTON_SIZE[1]
        ));
    }
    let icon_left = switch_icon_left(normalized_role, normalized_state).unwrap_or(178);
    let (clean_left, clean_right, y0, y1) = if let Some(override_rect) =
        switch_box_override(normalized_role, boxes)
    {
        let x0 = override_rect.x.max(0);
        let y0 = override_rect.y.max(0);
        let x1 = (override_rect.x + override_rect.width - 1)
            .min(image.width as i32 - 1)
            .min(icon_left - 1);
        let y1 = (override_rect.y + override_rect.height - 1).min(image.height as i32 - 1);
        if x0 > x1 || y0 > y1 {
            return Err(format!(
                "switch button {normalized_role:?}/{normalized_state:?} box override is outside the image or overlaps the icon"
            ));
        }
        (x0, x1, y0, y1)
    } else {
        let (effect_x0, effect_x1) =
            switch_effect_span(normalized_role, normalized_state).unwrap_or((47, 175));
        let left = if normalized_role == "title" && normalized_state == "click" {
            75
        } else {
            (effect_x0 - 2).max(0)
        };
        let requested_right = if normalized_role == "title" && normalized_state == "click" {
            176
        } else {
            177
        };
        let right = requested_right.min(effect_x1 + 2).min(icon_left - 1);
        (left, right.max(left), 0, image.height as i32 - 1)
    };
    let mut out = image.clone();
    let width = image.width;
    for y in y0..=y1 {
        let yu = y as usize;
        let left_x = clean_left - 1;
        let right_x = icon_left - 1;
        let left_sample = if clean_left > 0 {
            Some(read_pixel(&image.rgba, width, left_x as usize, yu))
        } else {
            None
        };
        let right_sample = if right_x > clean_right {
            Some(read_pixel(&image.rgba, width, right_x as usize, yu))
        } else {
            None
        };
        let prev_sample = if left_x > 0 {
            Some(read_pixel(&image.rgba, width, (left_x - 1) as usize, yu))
        } else {
            None
        };
        let full_alpha = match (left_sample, right_sample) {
            (Some(l), Some(r)) => l[3].max(r[3]),
            (Some(l), None) => l[3],
            (None, Some(r)) => r[3],
            (None, None) => 0,
        };
        // Locate a linear left alpha ramp when the clean box starts inside
        // the x~0..55 fade region (e.g. Scene click/normal).
        let ramp = match (prev_sample, left_sample) {
            (Some(prev), Some(left)) if left[3] > prev[3] && left_x > 0 => {
                let slope = (left[3] as f32 - prev[3] as f32).max(0.0);
                if slope > 0.0 {
                    let zero_x = left_x as f32 - left[3] as f32 / slope;
                    Some((zero_x, slope))
                } else {
                    None
                }
            }
            _ => None,
        };
        for x in clean_left..=clean_right {
            let bg = match (left_sample, right_sample) {
                (Some(l), Some(r)) => {
                    let (r8, g8, b8) = if l == r || right_x <= left_x {
                        (l[0], l[1], l[2])
                    } else {
                        let t = (x - left_x) as f32 / (right_x - left_x) as f32;
                        let mixed = lerp_pixel(l, r, t);
                        (mixed[0], mixed[1], mixed[2])
                    };
                    let alpha = if let Some((zero_x, slope)) = ramp {
                        let value = ((x as f32 - zero_x) * slope).round();
                        value.clamp(0.0, full_alpha as f32) as u8
                    } else if l[3] == r[3] {
                        l[3]
                    } else {
                        let t = (x - left_x) as f32 / (right_x - left_x).max(1) as f32;
                        lerp_pixel(l, r, t)[3]
                    };
                    [r8, g8, b8, alpha]
                }
                (Some(l), None) => {
                    let alpha = if let Some((zero_x, slope)) = ramp {
                        let value = ((x as f32 - zero_x) * slope).round();
                        value.clamp(0.0, l[3] as f32) as u8
                    } else {
                        l[3]
                    };
                    [l[0], l[1], l[2], alpha]
                }
                (None, Some(r)) => r,
                (None, None) => [0, 0, 0, 0],
            };
            write_pixel(&mut out.rgba, width, x as usize, yu, bg);
        }
    }
    Ok(out)
}

pub fn resolve_gallery_switch_label_style(
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
) -> UiLabelDrawStyle {
    let _ = role;
    let state = normalize_switch_state(state);
    let (fill, outline) = match state {
        "hover" => ([255, 254, 226, 255], [215, 157, 46, 255]),
        "click" => ([242, 255, 254, 255], [98, 228, 217, 255]),
        _ => ([255, 255, 255, 255], [255, 193, 134, 255]),
    };
    let style = UiLabelDrawStyle::new(
        (23, 14),
        fill,
        outline,
        2,
        Some(140),
    );
    style.with(&overlay.styles.switch_button)
}

/// Safe label drawing rectangle local to a 219x39 switch button. Default is
/// x=36..176, vertically centred at y~19.5.
pub fn gallery_switch_label_safe_box(role: &str, _state: &str, boxes: &UiLabelBoxes) -> Rect {
    switch_box_override(role, boxes).unwrap_or(Rect::new(36, 4, 140, 31))
}

pub fn resolve_music_track_label_style(overlay: &ResolvedUiLabelOverlay) -> UiLabelDrawStyle {
    let style = UiLabelDrawStyle::new(
        (22, 12),
        [255, 255, 255, 255],
        [99, 77, 67, 255],
        2,
        Some(330),
    );
    style.with(&overlay.styles.music_track)
}

/// Row-relative safe label box for one music track title. Default is
/// `(55, 9, 330, 32)` relative to the row origin.
pub fn music_track_label_box(row_index: usize, row_origin: [i32; 2], boxes: &UiLabelBoxes) -> Rect {
    if let Some(rel) = music_row_override_box(row_index, boxes) {
        Rect::new(
            row_origin[0] + rel.x,
            row_origin[1] + rel.y,
            rel.width,
            rel.height,
        )
    } else {
        Rect::new(row_origin[0] + 55, row_origin[1] + 9, 330, 32)
    }
}

// ---------------------------------------------------------------------------
// CG / Scene gallery role overlay geometry, cleaning and styles

pub const GALLERY_RECOVERY_CLEAN_BOX: Rect = Rect::new(10, 689, 167, 30);
pub const GALLERY_GROUP_NAME_CLEAN_BOX: Rect = Rect::new(495, 31, 354, 73);
pub const GALLERY_PAGE_UNIT_CLEAN_BOX: Rect = Rect::new(6, 58, 62, 22);
pub const GALLERY_PAGE_PREV_CLEAN_BOX: Rect = Rect::new(22, 55, 46, 24);
pub const GALLERY_PAGE_NEXT_CLEAN_BOX: Rect = Rect::new(10, 55, 49, 24);
pub const GALLERY_DETAIL_BACK_82X57_CLEAN_BOX: Rect = Rect::new(13, 9, 58, 42);
pub const GALLERY_DETAIL_BACK_81X54_CLEAN_BOX: Rect = Rect::new(9, 6, 66, 43);
pub const GALLERY_PAGE_STICKER_WHITE: [u8; 4] = [255, 251, 248, 255];
pub const GALLERY_PANEL_WHITE: [u8; 4] = [255, 255, 255, 255];

fn gallery_screen_box(kind: &str, role: &str, boxes: &UiLabelBoxes) -> Option<Rect> {
    match kind {
        "scene" => boxes.gallery_scene.get(role).copied(),
        _ => boxes.gallery_cg.get(role).copied(),
    }
}

pub fn gallery_recovery_clean_box(kind: &str, boxes: &UiLabelBoxes) -> Rect {
    gallery_screen_box(kind, "recovery", boxes).unwrap_or(GALLERY_RECOVERY_CLEAN_BOX)
}

pub fn gallery_recovery_draw_box(kind: &str, boxes: &UiLabelBoxes) -> Rect {
    gallery_screen_box(kind, "recovery", boxes).unwrap_or(Rect::new(8, 691, 164, 26))
}

pub fn gallery_group_name_clean_box(kind: &str, boxes: &UiLabelBoxes) -> Rect {
    gallery_screen_box(kind, "group_name", boxes).unwrap_or(GALLERY_GROUP_NAME_CLEAN_BOX)
}

/// Main and optional reading-line safe boxes for a group nameplate. Default
/// anchors match the centred layout (reading centre y~43, main
/// centre y~77). A pack `group_name` box override contains both lines.
pub fn gallery_group_name_draw_boxes(
    kind: &str,
    has_reading: bool,
    reading_font_height: i32,
    boxes: &UiLabelBoxes,
) -> (Rect, Option<Rect>) {
    if let Some(rect) = gallery_screen_box(kind, "group_name", boxes) {
        if has_reading && rect.height >= 2 {
            let reading_h = (reading_font_height.max(6) + 2).min((rect.height / 2).max(1));
            let main = Rect::new(
                rect.x,
                rect.y + reading_h,
                rect.width,
                (rect.height - reading_h).max(1),
            );
            let reading = Rect::new(rect.x, rect.y, rect.width, reading_h);
            return (main, Some(reading));
        }
        return (rect, None);
    }
    let main = Rect::new(501, 60, 340, 35);
    let reading = has_reading.then(|| Rect::new(501, 34, 340, 18));
    (main, reading)
}

pub fn gallery_page_unit_clean_box(boxes: &UiLabelBoxes) -> Rect {
    boxes
        .gallery_common
        .get("page_unit")
        .copied()
        .unwrap_or(GALLERY_PAGE_UNIT_CLEAN_BOX)
}

pub fn gallery_page_unit_draw_box(boxes: &UiLabelBoxes) -> Rect {
    boxes
        .gallery_common
        .get("page_unit")
        .copied()
        .unwrap_or(Rect::new(8, 59, 59, 20))
}

fn normalize_page_arrow_role(role: &str) -> Option<&'static str> {
    match role {
        "prev" | "page_prev" => Some("prev"),
        "next" | "page_next" => Some("next"),
        _ => None,
    }
}

fn normalize_gallery_state(state: &str) -> &'static str {
    match state {
        "hover" | "target" => "hover",
        "click" | "pressed" => "click",
        _ => "normal",
    }
}

pub fn gallery_page_arrow_clean_box(role: &str, boxes: &UiLabelBoxes) -> Option<Rect> {
    let role = normalize_page_arrow_role(role)?;
    let key = if role == "prev" {
        "page_prev"
    } else {
        "page_next"
    };
    Some(
        boxes
            .gallery_common
            .get(key)
            .copied()
            .unwrap_or(if role == "prev" {
                GALLERY_PAGE_PREV_CLEAN_BOX
            } else {
                GALLERY_PAGE_NEXT_CLEAN_BOX
            }),
    )
}

pub fn gallery_page_arrow_draw_box(role: &str, boxes: &UiLabelBoxes) -> Option<Rect> {
    let role = normalize_page_arrow_role(role)?;
    let key = if role == "prev" {
        "page_prev"
    } else {
        "page_next"
    };
    Some(
        boxes
            .gallery_common
            .get(key)
            .copied()
            .unwrap_or(if role == "prev" {
                Rect::new(22, 56, 45, 22)
            } else {
                Rect::new(10, 56, 48, 22)
            }),
    )
}

fn normalize_detail_back_state(state: &str) -> &'static str {
    match state.to_ascii_lowercase().as_str() {
        "off" => "off",
        "hover" | "target" => "hover",
        "click" | "pressed" => "click",
        _ => "normal",
    }
}

/// Detail back button state palette `(interior fill, text, rim)`.
pub fn gallery_detail_back_state_palette(state: &str) -> ([u8; 4], [u8; 4], [u8; 4]) {
    match normalize_detail_back_state(state) {
        "off" => (
            [216, 216, 216, 124],
            [89, 89, 89, 232],
            [198, 198, 198, 255],
        ),
        "hover" => (
            [168, 168, 168, 255],
            [255, 255, 255, 255],
            [198, 198, 198, 255],
        ),
        "click" => (
            [255, 255, 255, 255],
            [216, 216, 216, 255],
            [237, 237, 237, 255],
        ),
        _ => (
            [216, 216, 216, 53],
            [255, 255, 255, 179],
            [198, 198, 198, 255],
        ),
    }
}

fn detail_back_expected_size(state: &str) -> (usize, usize) {
    match normalize_detail_back_state(state) {
        "hover" | "click" => (81, 54),
        _ => (82, 57),
    }
}

pub fn gallery_detail_back_clean_box(state: &str, boxes: &UiLabelBoxes) -> Rect {
    if let Some(rect) = boxes.gallery_detail.get("back").copied() {
        return rect;
    }
    match normalize_detail_back_state(state) {
        "hover" | "click" => GALLERY_DETAIL_BACK_81X54_CLEAN_BOX,
        _ => GALLERY_DETAIL_BACK_82X57_CLEAN_BOX,
    }
}

pub fn gallery_detail_back_draw_box(state: &str, boxes: &UiLabelBoxes) -> Rect {
    if let Some(rect) = boxes.gallery_detail.get("back").copied() {
        return rect;
    }
    match normalize_detail_back_state(state) {
        "hover" | "click" => Rect::new(10, 9, 60, 36),
        _ => Rect::new(13, 10, 55, 36),
    }
}

fn gallery_validate_geometry(
    image: &Image,
    expected: Option<(usize, usize)>,
    has_override: bool,
    asset_label: &str,
) -> Result<(), String> {
    if image.width == 0 || image.height == 0 {
        return Err(format!("{asset_label} has zero dimensions"));
    }
    if let Some((w, h)) = expected {
        if !has_override && (image.width != w || image.height != h) {
            return Err(format!(
                "{asset_label} geometry {}x{} does not match expected {w}x{h}",
                image.width, image.height
            ));
        }
    }
    Ok(())
}

/// Clean the recovery and/or group-nameplate regions of a full-screen
/// CG/Scene base BMP. Both regions have flat white interiors; only the
/// requested regions are filled white, leaving borders, heading/logo art,
/// recovery `%`/digits and portrait/background art byte-identical.
pub fn clean_gallery_base_bmp_image(
    image: &Image,
    kind: &str,
    recovery_active: bool,
    group_name_active: bool,
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    if !recovery_active && !group_name_active {
        return Ok(image.clone());
    }
    let recovery_override = gallery_screen_box(kind, "recovery", boxes).is_some();
    let group_override = gallery_screen_box(kind, "group_name", boxes).is_some();
    let any_override = (recovery_active && recovery_override)
        || (group_name_active && group_override);
    gallery_validate_geometry(
        image,
        Some((1280, 720)),
        any_override,
        &format!("gallery {kind} base"),
    )?;
    let mut out = image.clone();
    if recovery_active {
        fill_rect_opaque(
            &mut out,
            gallery_recovery_clean_box(kind, boxes),
            GALLERY_PANEL_WHITE,
        );
    }
    if group_name_active {
        fill_rect_opaque(
            &mut out,
            gallery_group_name_clean_box(kind, boxes),
            GALLERY_PANEL_WHITE,
        );
    }
    Ok(out)
}

/// Clear the baked page unit word from a page indicator image with sticker
/// white, preserving the numeral and cloud outline.
pub fn clean_gallery_page_unit_image(
    image: &Image,
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    let has_override = boxes.gallery_common.contains_key("page_unit");
    gallery_validate_geometry(
        image,
        Some((75, 89)),
        has_override,
        "gallery page indicator",
    )?;
    let mut out = image.clone();
    fill_rect_opaque(
        &mut out,
        gallery_page_unit_clean_box(boxes),
        GALLERY_PAGE_STICKER_WHITE,
    );
    Ok(out)
}

/// Clear the baked page prev/next word from an 80x89 arrow image with sticker
/// white, preserving the arrow icon and cloud outline.
pub fn clean_gallery_page_arrow_image(
    image: &Image,
    role: &str,
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    let role = normalize_page_arrow_role(role)
        .ok_or_else(|| format!("unsupported gallery page arrow role {role:?}"))?;
    let key = if role == "prev" {
        "page_prev"
    } else {
        "page_next"
    };
    let has_override = boxes.gallery_common.contains_key(key);
    gallery_validate_geometry(
        image,
        Some((80, 89)),
        has_override,
        &format!("gallery page {role} arrow"),
    )?;
    let rect = gallery_page_arrow_clean_box(role, boxes)
        .ok_or_else(|| format!("missing page {role} arrow clean box"))?;
    let mut out = image.clone();
    fill_rect_opaque(&mut out, rect, GALLERY_PAGE_STICKER_WHITE);
    Ok(out)
}

/// Clear the baked label from a detail Back button using its flat state
/// interior colour, preserving the rounded border/rim/bevel bytes.
pub fn clean_gallery_detail_back_image(
    image: &Image,
    state: &str,
    boxes: &UiLabelBoxes,
) -> Result<Image, String> {
    let has_override = boxes.gallery_detail.contains_key("back");
    let expected = detail_back_expected_size(state);
    gallery_validate_geometry(
        image,
        Some(expected),
        has_override,
        &format!("gallery detail back {state:?}"),
    )?;
    let (bg, _, _) = gallery_detail_back_state_palette(state);
    let mut out = image.clone();
    fill_rect_opaque(&mut out, gallery_detail_back_clean_box(state, boxes), bg);
    Ok(out)
}

fn gallery_rgb_distance(a: [u8; 4], b: [u8; 4]) -> i32 {
    (0..4)
        .map(|c| (i32::from(a[c]) - i32::from(b[c])).abs())
        .max()
        .unwrap_or(0)
}

/// Sample dominant fill and darkest outline from a role ROI while ignoring
/// pixels close to the known flat background colour (white panel or state
/// interior). This avoids sampling the white panel itself as the label fill.
fn sample_gallery_text_colors_against_bg(
    image: &Image,
    rect: Rect,
    background: [u8; 4],
) -> Option<([u8; 4], [u8; 4])> {
    let rect = clamp_rect_to_image(rect, image)?;
    let width = image.width;
    let mut bins: BTreeMap<(u8, u8, u8, u8), (u32, u64, u64, u64, u64)> = BTreeMap::new();
    let mut darkest: Option<([u8; 4], i32)> = None;
    for y in rect.y as usize..(rect.y + rect.height) as usize {
        for x in rect.x as usize..(rect.x + rect.width) as usize {
            let px = read_pixel(&image.rgba, width, x, y);
            if px[3] < 24 || gallery_rgb_distance(px, background) <= 22 {
                continue;
            }
            let key = (px[0] >> 4, px[1] >> 4, px[2] >> 4, px[3] >> 4);
            let entry = bins.entry(key).or_insert((0, 0, 0, 0, 0));
            entry.0 += 1;
            entry.1 += u64::from(px[0]);
            entry.2 += u64::from(px[1]);
            entry.3 += u64::from(px[2]);
            entry.4 += u64::from(px[3]);
            let lum = luminance(px);
            if darkest.map(|(_, best)| lum < best).unwrap_or(true) {
                darkest = Some((px, lum));
            }
        }
    }
    let mut best: Option<((u32, i32), [u8; 4])> = None;
    for (_, (count, r, g, b, a)) in bins {
        let fill = [
            (r / u64::from(count.max(1))) as u8,
            (g / u64::from(count.max(1))) as u8,
            (b / u64::from(count.max(1))) as u8,
            (a / u64::from(count.max(1))) as u8,
        ];
        let score = (count, luminance(fill));
        if best.map(|(best_score, _)| score > best_score).unwrap_or(true) {
            best = Some((score, fill));
        }
    }
    let (_, fill) = best?;
    let (outline, _) = darkest?;
    Some((fill, outline))
}

fn darken_color(color: [u8; 4]) -> [u8; 4] {
    [
        (color[0] / 2).max(0),
        (color[1] / 2).max(0),
        (color[2] / 2).max(0),
        color[3],
    ]
}

fn resolve_gallery_style(
    mut style: UiLabelDrawStyle,
    group: &UiLabelStyle,
    safe_width: i32,
    default_max_width: Option<i32>,
) -> UiLabelDrawStyle {
    style.apply(group);
    let max_width = style
        .max_width
        .or(default_max_width)
        .unwrap_or(safe_width);
    style.max_width = Some(max_width.max(1).min(safe_width.max(1)));
    style
}

pub fn resolve_gallery_page_unit_style(
    overlay: &ResolvedUiLabelOverlay,
    image: Option<&Image>,
) -> UiLabelDrawStyle {
    let sampled = image.and_then(|img| {
        sample_gallery_text_colors_against_bg(
            img,
            gallery_page_unit_clean_box(&overlay.boxes),
            GALLERY_PAGE_STICKER_WHITE,
        )
    });
    let (fill, outline) = sampled.unwrap_or(([255, 238, 157, 255], [178, 125, 82, 255]));
    let draw_box = gallery_page_unit_draw_box(&overlay.boxes);
    let style = UiLabelDrawStyle::new(
        (17, 10),
        fill,
        outline,
        2,
        Some(58),
    );
    resolve_gallery_style(
        style,
        &overlay.styles.page_unit,
        draw_box.width,
        Some(58),
    )
}

pub fn resolve_gallery_page_arrow_style(
    overlay: &ResolvedUiLabelOverlay,
    role: &str,
    state: &str,
    image: Option<&Image>,
) -> UiLabelDrawStyle {
    let state = normalize_gallery_state(state);
    let fallback = match state {
        "hover" => ([35, 134, 51, 255], [20, 86, 32, 255]),
        "click" => ([194, 112, 99, 255], [132, 72, 63, 255]),
        _ => ([134, 72, 35, 255], [92, 50, 22, 255]),
    };
    let clean_box = gallery_page_arrow_clean_box(role, &overlay.boxes);
    let sampled = image.and_then(|img| {
        clean_box.and_then(|rect| {
            sample_gallery_text_colors_against_bg(img, rect, GALLERY_PAGE_STICKER_WHITE)
        })
    });
    let (fill, outline) = sampled.unwrap_or(fallback);
    let draw_box = gallery_page_arrow_draw_box(role, &overlay.boxes);
    let safe_width = draw_box.map(|r| r.width).unwrap_or(45);
    let style = UiLabelDrawStyle::new(
        (17, 10),
        fill,
        outline,
        1,
        None,
    );
    resolve_gallery_style(style, &overlay.styles.page_arrow, safe_width, None)
}

pub fn resolve_gallery_recovery_style(
    overlay: &ResolvedUiLabelOverlay,
    kind: &str,
    image: Option<&Image>,
) -> UiLabelDrawStyle {
    let sampled = image.and_then(|img| {
        let rect = gallery_recovery_clean_box(kind, &overlay.boxes);
        sample_gallery_text_colors_against_bg(img, rect, GALLERY_PANEL_WHITE)
    });
    let (fill, outline) = sampled.unwrap_or(([255, 238, 157, 255], [103, 62, 21, 255]));
    let draw_box = gallery_recovery_draw_box(kind, &overlay.boxes);
    let style = UiLabelDrawStyle::new(
        (22, 12),
        fill,
        outline,
        2,
        Some(164),
    );
    resolve_gallery_style(style, &overlay.styles.recovery, draw_box.width, Some(164))
}

pub fn resolve_gallery_group_name_styles(
    overlay: &ResolvedUiLabelOverlay,
    kind: &str,
    image: Option<&Image>,
    has_reading: bool,
) -> (UiLabelDrawStyle, Option<UiLabelDrawStyle>) {
    let clean_box = gallery_group_name_clean_box(kind, &overlay.boxes);
    let (main_sample_rect, reading_sample_rect) =
        if gallery_screen_box(kind, "group_name", &overlay.boxes).is_some() {
            (clean_box, clean_box)
        } else {
            (
                Rect::new(495, 55, 354, 49),
                Rect::new(495, 34, 354, 19),
            )
        };
    let main_sample = image.and_then(|img| {
        sample_gallery_text_colors_against_bg(img, main_sample_rect, GALLERY_PANEL_WHITE)
    });
    let reading_sample = image.and_then(|img| {
        sample_gallery_text_colors_against_bg(img, reading_sample_rect, GALLERY_PANEL_WHITE)
    });
    let (main_fill, main_outline) =
        main_sample.unwrap_or(([249, 81, 161, 255], [160, 38, 104, 255]));
    let (reading_fill, reading_outline) =
        reading_sample.unwrap_or(([212, 29, 161, 255], [130, 18, 100, 255]));
    let (main_box, reading_box) =
        gallery_group_name_draw_boxes(kind, has_reading, 17, &overlay.boxes);
    let main_style = UiLabelDrawStyle::new(
        (34, 16),
        main_fill,
        main_outline,
        0,
        Some(340),
    );
    let main = resolve_gallery_style(
        main_style,
        &overlay.styles.group_name,
        main_box.width,
        Some(340),
    );
    let reading = if has_reading {
        let reading_h = overlay
            .styles
            .group_name
            .reading_font_height
            .unwrap_or(17)
            .max(6);
        let mut reading_style = UiLabelDrawStyle::new(
            (reading_h, (reading_h / 2).max(7)),
            reading_fill,
            reading_outline,
            0,
            Some(340),
        );
        // The reading line has its own height and is always a single line.
        reading_style.apply(&UiLabelStyle {
            font_height: None,
            max_lines: None,
            line_pitch: None,
            ..overlay.styles.group_name.clone()
        });
        let safe_width = reading_box.map(|r| r.width).unwrap_or(main_box.width);
        reading_style.max_width = Some(
            reading_style
                .max_width
                .unwrap_or(340)
                .max(1)
                .min(safe_width.max(1)),
        );
        Some(reading_style)
    } else {
        None
    };
    (main, reading)
}

pub fn resolve_gallery_detail_back_style(
    overlay: &ResolvedUiLabelOverlay,
    state: &str,
    image: Option<&Image>,
) -> UiLabelDrawStyle {
    let state = normalize_detail_back_state(state);
    let (bg, text, _) = gallery_detail_back_state_palette(state);
    let sample_rect = gallery_detail_back_clean_box(state, &overlay.boxes);
    let sampled = image.and_then(|img| {
        sample_gallery_text_colors_against_bg(img, sample_rect, bg)
    });
    let (fill, outline) = sampled.unwrap_or((text, darken_color(text)));
    let draw_box = gallery_detail_back_draw_box(state, &overlay.boxes);
    let style = UiLabelDrawStyle::new(
        (30, 16),
        fill,
        outline,
        0,
        Some(54),
    );
    resolve_gallery_style(
        style,
        &overlay.styles.detail_back,
        draw_box.width,
        Some(54),
    )
}

// ---------------------------------------------------------------------------
// Label fitting and drawing

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLabelAlignX {
    Left,
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiLabelAlignY {
    Center,
    Bottom,
}

#[derive(Debug, Clone)]
pub struct UiLabelDrawSpec<'a> {
    pub text: &'a str,
    /// Logical 1280x720 safe rectangle; drawing is clipped to this box.
    pub safe: Rect,
    pub align_x: UiLabelAlignX,
    pub align_y: UiLabelAlignY,
    pub font_height: i32,
    pub min_font_height: i32,
    pub max_width: i32,
    pub fill: [u8; 4],
    pub outline: [u8; 4],
    pub outline_px: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UiLabelDrawResult {
    pub text: String,
    pub font_height: i32,
    pub draw_rect: Rect,
}

fn fallback_scale_for_height(height_px: i32) -> i32 {
    ((height_px.max(7) as f32) / 7.0).round().max(1.0) as i32
}

/// Pixel offsets of a round outline of radius `px`, excluding the centre.
pub(crate) fn outline_offsets(px: i32) -> impl Iterator<Item = (i32, i32)> {
    (-px..=px)
        .flat_map(move |dy| (-px..=px).map(move |dx| (dx, dy)))
        .filter(move |&(dx, dy)| (dx, dy) != (0, 0) && dx * dx + dy * dy <= px * px + px)
}

/// Single-line truncation for the bitmap font, which counts characters.
fn truncate_fallback_text(text: &str, height: i32, max_width: i32) -> String {
    let scale = fallback_scale_for_height(height);
    let max_chars = (max_width / (6 * scale).max(1)).max(0) as usize;
    if max_chars <= 3 {
        return text.chars().take(max_chars).collect();
    }
    let mut out: String = text.chars().take(max_chars - 3).collect();
    out.push_str("...");
    out
}

pub fn fit_label_text(
    renderer: Option<&mut TextRenderer>,
    text: &str,
    start_height: i32,
    min_height: i32,
    max_width: i32,
) -> (String, i32) {
    let line = [sanitize_line(text)];
    if line[0].is_empty() {
        return (String::new(), start_height.max(1));
    }
    let [single] = &line;
    if let Some(renderer) = renderer {
        let mut width_of = |s: &str, h: i32| renderer.measure_styled(s, h, 0, 0).0;
        let height = shrink_to_width(&line, start_height, min_height, max_width, &mut width_of);
        let fitted = ellipsize_fixed_width(single, height, max_width, width_of);
        (fitted, height)
    } else {
        let height = shrink_to_width(
            &line,
            start_height,
            min_height,
            max_width,
            fallback_text_width,
        );
        let fitted = if fallback_text_width(single, height) <= max_width {
            single.clone()
        } else {
            truncate_fallback_text(single, height, max_width)
        };
        (fitted, height)
    }
}

pub fn draw_label(
    frame: &mut FrameBuffer,
    spec: &UiLabelDrawSpec<'_>,
    mut renderer: Option<&mut TextRenderer>,
) -> Option<UiLabelDrawResult> {
    if spec.text.is_empty() || spec.safe.width <= 0 || spec.safe.height <= 0 {
        return None;
    }
    let sx = frame.width as f32 / 1280.0;
    let sy = frame.height as f32 / 720.0;
    let target = scaled_rect(spec.safe, frame.width, frame.height);
    if target.width <= 0 || target.height <= 0 {
        return None;
    }
    let font_px = ((spec.font_height as f32) * sy).round().max(1.0) as i32;
    let min_px = ((spec.min_font_height as f32) * sy).round().max(1.0) as i32;
    let outline_px = ((spec.outline_px.max(0) as f32) * sy).round() as i32;
    let max_width_px = ((spec.max_width as f32) * sx).round().max(1.0) as i32;
    let available_width = (max_width_px - outline_px * 2).max(1);
    let (fitted, fitted_height) = fit_label_text(
        renderer.as_deref_mut(),
        spec.text,
        font_px,
        min_px,
        available_width,
    );
    if fitted.is_empty() {
        return None;
    }
    let mut temp = FrameBuffer::new(target.width, target.height).ok()?;
    let draw_rect;
    if let Some(renderer) = renderer {
        let (text_width, _) = renderer.measure_styled(&fitted, fitted_height, 0, 0);
        let draw_x = match spec.align_x {
            UiLabelAlignX::Left => outline_px,
            UiLabelAlignX::Center => ((target.width - text_width) / 2).max(0),
            UiLabelAlignX::Right => (target.width - text_width - outline_px).max(0),
        };
        let draw_y = match spec.align_y {
            UiLabelAlignY::Bottom => (target.height - outline_px - fitted_height).max(0),
            UiLabelAlignY::Center => ((target.height - fitted_height) / 2).max(0),
        };
        renderer.draw_styled_outlined(
            &mut temp,
            &fitted,
            draw_x,
            draw_y,
            fitted_height,
            spec.fill,
            spec.outline,
            outline_px,
            1,
        );
        draw_rect = Rect::new(
            target.x + draw_x,
            target.y + draw_y,
            text_width.max(1),
            fitted_height.max(1),
        );
    } else {
        let scale = fallback_scale_for_height(fitted_height);
        let text_width = fallback_text_width(&fitted, fitted_height);
        let text_height = 7 * scale;
        let draw_x = match spec.align_x {
            UiLabelAlignX::Left => outline_px.max(0),
            UiLabelAlignX::Center => ((target.width - text_width) / 2).max(0),
            UiLabelAlignX::Right => (target.width - text_width - outline_px).max(0),
        };
        let draw_y = match spec.align_y {
            UiLabelAlignY::Bottom => (target.height - outline_px - text_height).max(0),
            UiLabelAlignY::Center => ((target.height - text_height) / 2).max(0),
        };
        if outline_px > 0 && spec.outline[3] != 0 {
            for (dx, dy) in outline_offsets(outline_px) {
                crate::render::draw_text(
                    &mut temp,
                    &fitted,
                    draw_x + dx,
                    draw_y + dy,
                    spec.outline,
                    scale,
                    0,
                );
            }
        }
        crate::render::draw_text(&mut temp, &fitted, draw_x, draw_y, spec.fill, scale, 0);
        draw_rect = Rect::new(
            target.x + draw_x,
            target.y + draw_y,
            text_width.max(1),
            text_height.max(1),
        );
    }
    // Composite the clipped temporary label buffer onto the destination.
    let temp_stride = temp.width as usize * 4;
    for ty in 0..temp.height {
        let dy = target.y + ty;
        if dy < 0 || dy >= frame.height {
            continue;
        }
        for tx in 0..temp.width {
            let dx = target.x + tx;
            if dx < 0 || dx >= frame.width {
                continue;
            }
            let s = ty as usize * temp_stride + tx as usize * 4;
            let sa = temp.rgba[s + 3];
            if sa == 0 {
                continue;
            }
            frame.blend_pixel_at(dx, dy, temp.rgba[s], temp.rgba[s + 1], temp.rgba[s + 2], sa);
        }
    }
    Some(UiLabelDrawResult {
        text: fitted,
        font_height: fitted_height,
        draw_rect,
    })
}
