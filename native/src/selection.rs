//! Status-13 modal route selection screen (build C/D).
//!
//! Implements the selection-title-pack contract:
//! runtime title-pack parsing, deterministic `vrm.arc` header discovery,
//! predicate/result state machine, command strip and z-ordered rendering.
//! No title-specific stems, labels, variable names or artwork data live here.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::rc::Rc;

use serde_json::{Map, Value};

use crate::alp::Image;
use crate::binary::{Diagnostic, KaguyaError, Result};
use crate::fonts::TextRenderer;
use crate::game::Game;
use crate::render::{FrameBuffer, MenuHitRegion, draw_text};
use crate::scr::{Instruction, parse_script_with_text_config};
use crate::screen_assets::{
    IndexedImage, draw_in_design_rect, entry_stem, find_vrm_archive, index_vrm_images,
    load_cached_image,
};
use crate::screen_util::{as_object, optional_string_field, push_diag};
use crate::ui::{COMMAND_BUTTONS, FULLSCREEN_BASE, Rect, scaled_rect};
use crate::ui_labels::{
    CommandStripOverlayCache, CommandStripStateFamily, ResolvedUiLabelOverlay, SelectionLabelFamily,
    UiLabelOverlayPackSpec, UiLabelRuntimeSources, command_strip_box_override,
    command_strip_default_text_box, command_strip_effective_state_for_image,
    command_strip_expected_geometry, command_strip_state_family, draw_command_strip_label,
    LegacyLabels, draw_selection_label_in_rect, parse_ui_label_overlay, resolve_ui_overlay,
    selection_box_override, selection_expected_geometry, draw_selection_label, selection_safe_box,
    draw_selection_plate_label, selection_button_art_matches, selection_button_box,
};
use crate::variables::{MAX_PACK_VARIABLE_INDEX, ScriptVariable, VariableStore};

pub const SELECTION_SCHEMA_VERSION: u64 = 1;

pub const SELECTION_CARD_ROLE_KEYS: [&str; 11] = [
    "top_0",
    "top_1",
    "top_2",
    "top_3",
    "top_4",
    "bottom_left",
    "bottom_middle_pre_unlock",
    "bottom_middle_unlocked",
    "bottom_right",
    "action_explore",
    "action_skip",
];

pub const SELECTION_BRANCH_BUTTON_KEYS: [&str; 3] = ["info_gather", "meeting", "close"];
pub const SELECTION_MAIN_ICON_KEYS: [&str; 4] = [
    "event_occurrence",
    "normal_event",
    "h_event",
    "individual_route",
];
pub const SELECTION_BRANCH_ICON_KEYS: [&str; 5] = [
    "info_normal",
    "info_h",
    "meeting_normal",
    "meeting_h",
    "meeting_individual_route",
];
pub const SELECTION_COMMAND_STATE_KEYS: [&str; 9] = [
    "on", "off", "target", "click", "range", "play", "play_off", "on2", "click2",
];
pub const SELECTION_COMMAND_BUTTON_ROLES: [&str; 12] = [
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
/// Visual command-strip slot order (no far-right hide control on status 13).
pub const SELECTION_COMMAND_SLOT_ROLES: [&str; 10] = [
    "quick_load",
    "quick_save",
    "load",
    "save",
    "auto",
    "skip",
    "voice",
    "opacity",
    "likability",
    "title_stop",
];

pub const SELECTION_CARD_RECTS: [Rect; 11] = [
    Rect::new(212, 210, 145, 238), // top_0
    Rect::new(379, 210, 146, 238), // top_1
    Rect::new(553, 215, 176, 229), // top_2 extra card
    Rect::new(754, 212, 146, 237), // top_3
    Rect::new(922, 212, 146, 237), // top_4
    Rect::new(402, 463, 142, 155), // bottom_left
    Rect::new(568, 463, 142, 155), // bottom_middle_pre_unlock
    Rect::new(568, 463, 142, 155), // bottom_middle_unlocked
    Rect::new(735, 463, 142, 155), // bottom_right
    Rect::new(477, 76, 327, 123),  // action_explore
    Rect::new(951, 530, 127, 63),  // action_skip
];

pub const SELECTION_BRANCH_BUTTON_RECTS: [Rect; 3] = [
    Rect::new(695, 210, 193, 137), // info_gather
    Rect::new(695, 374, 193, 138), // meeting
    Rect::new(901, 156, 47, 38),   // close
];

pub const SELECTION_TIME_RECTS: [Rect; 3] = [
    Rect::new(52, 98, 107, 53),
    Rect::new(51, 98, 108, 53),
    Rect::new(27, 97, 149, 57),
];
pub const SELECTION_DATE_ONES_RECT: Rect = Rect::new(125, 42, 49, 55);
pub const SELECTION_DATE_TENS_RECT: Rect = Rect::new(83, 49, 49, 55);
pub const SELECTION_ICON_SIZE: i32 = 48;
pub const SELECTION_TOP_OCCURRENCE_ICON_POSITIONS: [(i32, i32); 4] =
    [(192, 411), (367, 411), (741, 411), (917, 411)];
pub const SELECTION_BOTTOM_LEFT_ICON_POSITION: (i32, i32) = (381, 581);
pub const SELECTION_BOTTOM_MIDDLE_ICON_POSITION: (i32, i32) = (557, 581);
pub const SELECTION_BOTTOM_RIGHT_ICON_POSITION: (i32, i32) = (726, 581);
pub const SELECTION_EXPLORE_ICON_POSITION: (i32, i32) = (469, 156);
pub const SELECTION_BRANCH_INFO_ICON_POSITION: (i32, i32) = (848, 208);
pub const SELECTION_BRANCH_MEETING_ICON_POSITION: (i32, i32) = (848, 369);

pub const SELECTION_COMMAND_UNDERLAY_RECT: Rect = Rect::new(0, 690, 1280, 30);
/// Ten logical status-13 command-strip buttons; none can be hidden.
pub const SELECTION_COMMAND_BUTTON_RECTS: [Rect; 10] = [
    Rect::new(37, 690, 111, 30),
    Rect::new(154, 690, 104, 30),
    Rect::new(263, 691, 108, 29),
    Rect::new(376, 690, 110, 30),
    Rect::new(491, 690, 121, 30),
    Rect::new(614, 690, 128, 30),
    Rect::new(746, 690, 112, 30),
    Rect::new(870, 690, 114, 30),
    Rect::new(994, 690, 126, 30),
    Rect::new(1125, 690, 87, 30),
];
pub const SELECTION_COMMAND_FALLBACK_LABELS: [&str; 10] = [
    "Quick Load",
    "Quick Save",
    "Load",
    "Save",
    "Auto",
    "Skip",
    "Voice",
    "Transparency",
    "Likability",
    "Title",
];

pub const SELECTION_HIT_MAIN_BASE: i32 = 0;
pub const SELECTION_HIT_MAIN_TOP_0: i32 = 0;
pub const SELECTION_HIT_MAIN_TOP_1: i32 = 1;
pub const SELECTION_HIT_MAIN_TOP_2: i32 = 2;
pub const SELECTION_HIT_MAIN_TOP_3: i32 = 3;
pub const SELECTION_HIT_MAIN_TOP_4: i32 = 4;
pub const SELECTION_HIT_MAIN_BOTTOM_LEFT: i32 = 5;
pub const SELECTION_HIT_MAIN_BOTTOM_MIDDLE: i32 = 6;
pub const SELECTION_HIT_MAIN_BOTTOM_RIGHT: i32 = 7;
pub const SELECTION_HIT_MAIN_EXPLORE: i32 = 8;
pub const SELECTION_HIT_MAIN_SKIP: i32 = 9;
pub const SELECTION_HIT_BRANCH_INFO: i32 = 20;
pub const SELECTION_HIT_BRANCH_MEETING: i32 = 21;
pub const SELECTION_HIT_BRANCH_CLOSE: i32 = 22;
pub const SELECTION_HIT_COMMAND_BASE: i32 = 100;


/// Branch page order maps to top slots 0, 1, 3, 4.
pub const SELECTION_BRANCH_CARD_SLOTS: [usize; 4] = [0, 1, 3, 4];
pub const SELECTION_BRANCH_PAGE_FOR_SLOT: [Option<usize>; 10] = [
    Some(0),
    Some(1),
    None,
    Some(2),
    Some(3),
    None,
    None,
    None,
    None,
    None,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SelectionLayoutKind {
    #[default]
    GroupedRoute,
    FiveCard,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FiveCardSpec {
    pub variable: Option<i32>,
    pub result: Option<u8>,
    pub icon_variable: Option<i32>,
    pub asset: Option<String>,
    pub card: PackCardSpec,
    pub icons: [Option<String>; 4],
    pub rect: Option<Rect>,
    pub icon_rect: Option<Rect>,
    /// Picture whose opaque pixels are the card's hit area.
    pub hit_mask: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FiveCardSkipSpec {
    /// Any 32-bit value outside the card results 0..4; 5 when omitted.
    pub result: Option<i32>,
    pub states: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionPackFiveCard {
    pub cards: Vec<FiveCardSpec>,
    pub date_ones: Option<(i32, i32)>,
    pub date_tens: Option<(i32, i32)>,
    pub time_rects: [Option<Rect>; 2],
    pub time_positions: [Option<(i32, i32)>; 2],
    /// Month number (1..12) to overlay picture.
    pub month_overlays: BTreeMap<u8, String>,
    pub skip: Option<FiveCardSkipSpec>,
}

impl Default for SelectionPackFiveCard {
    fn default() -> Self {
        Self {
            cards: Vec::new(),
            date_ones: None,
            date_tens: None,
            time_rects: [None, None],
            time_positions: [None, None],
            month_overlays: BTreeMap::new(),
            skip: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionPack {
    pub schema_version: u64,
    pub engine_family: Option<String>,
    pub layout: Option<SelectionLayoutKind>,
    pub five_card: Option<Box<SelectionPackFiveCard>>,
    pub variables: SelectionPackVariables,
    pub assets: SelectionPackAssets,
    pub display_labels: SelectionDisplayLabels,
    /// The screen's music by time of day; one entry serves every time.
    pub bgm_ref: Vec<Option<String>>,
    /// `variables.replay`, which title data may take from this pack.
    pub replay_variable: Option<i32>,
    /// Root keys no reader knows.
    pub unknown_root_keys: Vec<String>,
    pub ui_label_overlay: Box<UiLabelOverlayPackSpec>,
    pub warnings: Vec<String>,
    pub source_path: Option<PathBuf>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BranchCardVarSpec {
    pub char_event_type: Option<i32>,
    pub main_event_type: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionPackVariables {
    pub result: Option<i32>,
    pub time: Option<i32>,
    pub date: Option<i32>,
    pub month: Option<i32>,
    pub appearance_flag: Option<i32>,
    pub branch_cards: [BranchCardVarSpec; 4],
    pub extra_card_event_type: Option<i32>,
    pub direct_bottom_left: Option<i32>,
    pub direct_bottom_middle_pair: Option<i32>,
    pub direct_bottom_right: Option<i32>,
    pub explore_event_type: Option<i32>,
}

pub use crate::ui_pack::StatePosition;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PackCardSpec {
    pub stem: Option<String>,
    pub states: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PackButtonSpec {
    pub states: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionPackSelectionAssets {
    pub family_prefix: Option<String>,
    pub base: Option<String>,
    pub underlay: Option<String>,
    pub branch_backgrounds: [Option<String>; 4],
    pub state_position: StatePosition,
    pub state_tokens: BTreeMap<String, String>,
    pub cards: BTreeMap<String, PackCardSpec>,
    pub branch_buttons: BTreeMap<String, PackButtonSpec>,
    pub main_icons: BTreeMap<String, String>,
    pub branch_icons: BTreeMap<String, String>,
    pub time_overlays: [Option<String>; 3],
    pub date_digits: [Option<String>; 10],
}

impl Default for SelectionPackSelectionAssets {
    fn default() -> Self {
        Self {
            family_prefix: None,
            base: None,
            underlay: None,
            branch_backgrounds: [None, None, None, None],
            state_position: StatePosition::Suffix,
            state_tokens: BTreeMap::new(),
            cards: BTreeMap::new(),
            branch_buttons: BTreeMap::new(),
            main_icons: BTreeMap::new(),
            branch_icons: BTreeMap::new(),
            time_overlays: [None, None, None],
            date_digits: std::array::from_fn(|_| None),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionPackCommandStripAssets {
    pub underlay: Option<String>,
    pub state_tokens: BTreeMap<String, String>,
    pub buttons: BTreeMap<String, BTreeMap<String, String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionPackAssets {
    pub selection: SelectionPackSelectionAssets,
    pub command_strip: SelectionPackCommandStripAssets,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionDisplayLabels {
    pub screen_title: Option<String>,
    pub card_roles: BTreeMap<String, String>,
    pub action_roles: BTreeMap<String, String>,
    pub branch_buttons: BTreeMap<String, String>,
    pub command_strip: BTreeMap<String, String>,
    pub opacity_popup: BTreeMap<String, String>,
    pub confirm: BTreeMap<String, String>,
}

impl SelectionPack {
    pub fn from_json_str(text: &str) -> std::result::Result<Self, String> {
        let value: Value =
            serde_json::from_str(text).map_err(|e| format!("invalid selection pack JSON: {e}"))?;
        Self::from_value(&value)
    }

    pub fn load_file(path: impl AsRef<Path>) -> std::result::Result<Self, String> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("could not read selection pack {}: {e}", path.display()))?;
        let mut pack = Self::from_json_str(&text)
            .map_err(|e| format!("invalid selection pack {}: {e}", path.display()))?;
        pack.source_path = Some(path.to_path_buf());
        Ok(pack)
    }

    /// True when no title pack sections were supplied (default/empty pack).
    /// Such packs run generic vrm.arc discovery with permissive missing-role
    /// fallback; schema_version alone does not make a pack non-empty.
    pub fn is_empty(&self) -> bool {
        self.engine_family.is_none()
            && self.layout.is_none()
            && self.five_card.is_none()
            && self.variables == SelectionPackVariables::default()
            && self.assets == SelectionPackAssets::default()
            && self.display_labels == SelectionDisplayLabels::default()
            && *self.ui_label_overlay == UiLabelOverlayPackSpec::default()
    }

    pub fn from_value(value: &Value) -> std::result::Result<Self, String> {
        let root = as_object(value, "selection pack")?;
        let schema_version = match root.get("schema_version") {
            None | Some(Value::Null) => SELECTION_SCHEMA_VERSION,
            Some(Value::Number(n)) => {
                let Some(v) = n.as_u64() else {
                    return Err("schema_version must be the integer 1".into());
                };
                if v != SELECTION_SCHEMA_VERSION {
                    return Err(format!(
                        "unsupported schema_version {v}; expected {SELECTION_SCHEMA_VERSION}"
                    ));
                }
                v
            }
            Some(_) => return Err("schema_version must be the integer 1".into()),
        };
        let engine_family = match root.get("engine_family") {
            None | Some(Value::Null) => None,
            Some(Value::String(s)) if s.is_empty() => None,
            Some(Value::String(s)) => Some(s.clone()),
            Some(_) => return Err("engine_family must be a string".into()),
        };
        let mut layout = match root.get("layout") {
            None | Some(Value::Null) => None,
            Some(v) => Some(parse_layout_kind(v, "layout")?),
        };
        let mut pack_warnings = Vec::new();
        let five_card = match root.get("five_card").or_else(|| root.get("five_cards")) {
            None | Some(Value::Null) => None,
            Some(v) if v.is_string() => {
                layout = Some(parse_layout_kind(v, "five_card")?);
                None
            }
            Some(v) if v.is_array() => {
                layout = Some(SelectionLayoutKind::FiveCard);
                let wrapped = serde_json::json!({"cards": v});
                Some(Box::new(parse_five_card(&wrapped, &mut pack_warnings)?))
            }
            Some(v) => {
                layout = Some(SelectionLayoutKind::FiveCard);
                Some(Box::new(parse_five_card(v, &mut pack_warnings)?))
            }
        };
        let variables = match root.get("variables") {
            None | Some(Value::Null) => SelectionPackVariables::default(),
            Some(v) => {
                let parsed = parse_variables(v)?;
                if let Some(obj) = v.as_object() {
                    if layout.is_none() {
                        if let Some(kind) = obj.get("layout") {
                            layout = Some(parse_layout_kind(kind, "variables.layout")?);
                        }
                    }
                }
                parsed
            }
        };
        let assets = match root.get("assets") {
            None | Some(Value::Null) => SelectionPackAssets::default(),
            Some(v) => {
                let parsed = parse_assets(v)?;
                if layout.is_none() {
                    if let Some(obj) = v.get("selection").and_then(Value::as_object) {
                        if let Some(kind) = obj.get("layout") {
                            layout = Some(parse_layout_kind(kind, "assets.selection.layout")?);
                        }
                    }
                }
                parsed
            }
        };
        let display_labels = match root.get("display_labels") {
            None | Some(Value::Null) => SelectionDisplayLabels::default(),
            Some(v) => parse_display_labels(v)?,
        };
        let unknown_root_keys =
            crate::pack_file::note_unknown_root_keys(root, &mut pack_warnings);
        let replay_variable = crate::pack_file::replay_variable_of(root);
        let ui_label_overlay = match root.get("ui_label_overlay") {
            None | Some(Value::Null) => Box::new(UiLabelOverlayPackSpec::default()),
            Some(v) => {
                let mut warnings = Vec::new();
                let parsed = Box::new(parse_ui_label_overlay(v, "ui_label_overlay", &mut warnings));
                pack_warnings.extend(warnings);
                parsed
            }
        };
        let mut bgm_ref =
            parse_selection_music(root.get("bgm_ref"), "bgm_ref", &mut pack_warnings);
        if bgm_ref.is_empty() {
            bgm_ref = parse_selection_music(
                root.get("selection").and_then(|v| v.get("bgm_ref")),
                "selection.bgm_ref",
                &mut pack_warnings,
            );
        }
        Ok(Self {
            schema_version,
            engine_family,
            layout,
            five_card,
            variables,
            assets,
            display_labels,
            bgm_ref,
            ui_label_overlay,
            replay_variable,
            unknown_root_keys,
            warnings: pack_warnings,
            source_path: None,
        })
    }
}

/// `bgm_ref` of the selection title data: one sound name, or a list with one
/// per time of day (0, 1, 2). Bad entries are reported and name no track.
pub fn parse_selection_music(
    value: Option<&Value>,
    path: &str,
    warnings: &mut Vec<String>,
) -> Vec<Option<String>> {
    let name = |value: &Value| {
        let name = value.as_str()?.trim();
        (!name.is_empty()).then(|| name.to_string())
    };
    match value {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(items)) if (1..=3).contains(&items.len()) => items
            .iter()
            .enumerate()
            .map(|(index, item)| {
                let track = name(item);
                if track.is_none() {
                    warnings.push(format!(
                        "{path}[{index}]: must be a non-empty string; ignored"
                    ));
                }
                track
            })
            .collect(),
        Some(value) => match name(value) {
            Some(track) => vec![Some(track)],
            None => {
                warnings.push(format!(
                    "{path}: must be a non-empty string or a list of up to 3; ignored"
                ));
                Vec::new()
            }
        },
    }
}

fn as_string(value: &Value, path: &str) -> std::result::Result<String, String> {
    value
        .as_str()
        .map(|s| s.to_string())
        .ok_or_else(|| format!("{path} must be a string"))
}

fn parse_variable_index(value: &Value, path: &str) -> std::result::Result<i32, String> {
    if !value.is_u64() {
        return Err(format!(
            "{path} must be a non-negative integer variable index"
        ));
    }
    let index = value.as_u64().unwrap();
    if index > MAX_PACK_VARIABLE_INDEX as u64 {
        return Err(format!(
            "{path} index {index} exceeds maximum supported variable index {MAX_PACK_VARIABLE_INDEX}"
        ));
    }
    Ok(index as i32)
}

fn parse_five_card_variable_index(
    value: &Value,
    path: &str,
) -> std::result::Result<i32, String> {
    if !value.is_u64() {
        return Err(format!(
            "{path} must be a non-negative integer variable index"
        ));
    }
    let index = value.as_u64().unwrap();
    if index > 511 {
        return Err(format!("{path} index {index} is outside 0 to 511"));
    }
    Ok(index as i32)
}

fn parse_five_card_index_field(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
) -> std::result::Result<Option<i32>, String> {
    let full = format!("{path}.{key}");
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(ref_obj)) => match ref_obj.get("index") {
            // A reference without an index is handled like a missing entry.
            None => Ok(None),
            Some(index_val) => Ok(Some(parse_five_card_variable_index(
                index_val,
                &format!("{full}.index"),
            )?)),
        },
        Some(v) => Ok(Some(parse_five_card_variable_index(v, &full)?)),
    }
}

fn parse_variable_ref_object(
    ref_obj: &Map<String, Value>,
    full: &str,
) -> std::result::Result<Option<i32>, String> {
    match ref_obj.get("index") {
        // A reference without an index is handled like a missing entry.
        None => Ok(None),
        Some(index_val) => {
            let index = parse_variable_index(index_val, &format!("{full}.index"))?;
            Ok(Some(index))
        }
    }
}

fn parse_optional_index_field(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
) -> std::result::Result<Option<i32>, String> {
    let full = format!("{path}.{key}");
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(ref_obj)) => parse_variable_ref_object(ref_obj, &full),
        Some(v) => Ok(Some(parse_variable_index(v, &full)?)),
    }
}

fn parse_layout_kind(value: &Value, path: &str) -> std::result::Result<SelectionLayoutKind, String> {
    let text = as_string(value, path)?;
    match text.trim().to_ascii_lowercase().as_str() {
        "grouped" | "grouped_route" | "grouped-route" | "route" => {
            Ok(SelectionLayoutKind::GroupedRoute)
        }
        "five_card" | "five-card" | "fivecard" | "five" => Ok(SelectionLayoutKind::FiveCard),
        other => Err(format!(
            "{path} must be \"grouped_route\" or \"five_card\", got {other:?}"
        )),
    }
}

fn parse_xy(value: &Value, path: &str) -> std::result::Result<Option<(i32, i32)>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let arr = value
        .as_array()
        .ok_or_else(|| format!("{path} must be an [x, y] integer array"))?;
    if arr.len() != 2 {
        return Err(format!("{path} must contain exactly 2 integers"));
    }
    let x = arr[0]
        .as_i64()
        .ok_or_else(|| format!("{path}[0] must be an integer"))? as i32;
    let y = arr[1]
        .as_i64()
        .ok_or_else(|| format!("{path}[1] must be an integer"))? as i32;
    Ok(Some((x, y)))
}

fn parse_rect_value(value: &Value, path: &str) -> std::result::Result<Option<Rect>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let arr = value
        .as_array()
        .ok_or_else(|| format!("{path} must be an [x, y, width, height] integer array"))?;
    if arr.len() != 4 {
        return Err(format!("{path} must contain exactly 4 integers"));
    }
    let mut nums = [0i32; 4];
    for (index, item) in arr.iter().enumerate() {
        let value = item
            .as_i64()
            .ok_or_else(|| format!("{path}[{index}] must be an integer"))?;
        nums[index] = i32::try_from(value)
            .map_err(|_| format!("{path}[{index}] is outside 32-bit integer range"))?;
    }
    if nums[2] <= 0 || nums[3] <= 0 {
        return Err(format!("{path} width and height must be positive"));
    }
    Ok(Some(Rect::new(nums[0], nums[1], nums[2], nums[3])))
}

/// Record a warning for each key of a `five_card` object nothing reads.
fn warn_five_card_keys(
    obj: &Map<String, Value>,
    known: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) {
    for key in obj.keys().filter(|key| !known.contains(&key.as_str())) {
        warnings.push(format!("{path}.{key}: unknown key ignored"));
    }
}

const FIVE_CARD_STATES: [&str; 4] = ["on", "lock", "target", "click"];
const FIVE_CARD_SKIP_STATES: [&str; 3] = ["on", "target", "click"];

fn parse_five_card_states(
    value: &Value,
    allowed: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<BTreeMap<String, String>, String> {
    let obj = as_object(value, path)?;
    warn_five_card_keys(obj, allowed, path, warnings);
    let mut out = BTreeMap::new();
    for (key, value) in obj.iter().filter(|(key, _)| allowed.contains(&key.as_str())) {
        let selector = as_string(value, &format!("{path}.{key}"))?;
        if !selector.is_empty() {
            out.insert(key.clone(), selector);
        }
    }
    Ok(out)
}

fn parse_month_overlays(
    value: &Value,
    warnings: &mut Vec<String>,
) -> std::result::Result<BTreeMap<u8, String>, String> {
    let path = "five_card.month_overlays";
    let mut out = BTreeMap::new();
    if value.is_null() {
        return Ok(out);
    }
    for (key, item) in as_object(value, path)? {
        // Only the plain spellings "1" to "12" name a month.
        let month = (1..=12u8).find(|month| month.to_string() == *key);
        let Some(month) = month else {
            warnings.push(format!("{path}.{key}: unknown key ignored"));
            continue;
        };
        let selector = as_string(item, &format!("{path}.{key}"))?;
        if !selector.is_empty() {
            out.insert(month, selector);
        }
    }
    Ok(out)
}

fn parse_five_card_skip(
    value: &Value,
    warnings: &mut Vec<String>,
) -> std::result::Result<Option<FiveCardSkipSpec>, String> {
    let path = "five_card.skip";
    if value.is_null() {
        return Ok(None);
    }
    let obj = as_object(value, path)?;
    warn_five_card_keys(obj, &["result", "states"], path, warnings);
    let mut out = FiveCardSkipSpec::default();
    if let Some(value) = obj.get("result").filter(|value| !value.is_null()) {
        let result = value
            .as_i64()
            .and_then(|raw| i32::try_from(raw).ok())
            .ok_or_else(|| format!("{path}.result must be a 32-bit integer"))?;
        if (0..=4).contains(&result) {
            return Err(format!("{path}.result must be outside 0..4, got {result}"));
        }
        out.result = Some(result);
    }
    if let Some(states) = obj.get("states") {
        out.states = parse_five_card_states(
            states,
            &FIVE_CARD_SKIP_STATES,
            &format!("{path}.states"),
            warnings,
        )?;
    }
    Ok(Some(out))
}

fn parse_five_card(
    value: &Value,
    warnings: &mut Vec<String>,
) -> std::result::Result<SelectionPackFiveCard, String> {
    let obj = as_object(value, "five_card")?;
    let mut out = SelectionPackFiveCard::default();
    warn_five_card_keys(
        obj,
        &[
            "cards",
            "layout",
            "date_ones",
            "date_tens",
            "time_overlays",
            "time_rects",
            "month_overlays",
            "skip",
        ],
        "five_card",
        warnings,
    );
    if let Some(v) = obj.get("month_overlays") {
        out.month_overlays = parse_month_overlays(v, warnings)?;
    }
    if let Some(v) = obj.get("skip") {
        out.skip = parse_five_card_skip(v, warnings)?;
    }
    if let Some(v) = obj.get("date_ones") {
        out.date_ones = parse_xy(v, "five_card.date_ones")?;
    }
    if let Some(v) = obj.get("date_tens") {
        out.date_tens = parse_xy(v, "five_card.date_tens")?;
    }
    if let Some(v) = obj.get("time_rects") {
        let arr = v
            .as_array()
            .ok_or_else(|| "five_card.time_rects must be an array".to_string())?;
        for (index, item) in arr.iter().enumerate().take(2) {
            out.time_rects[index] = parse_rect_value(item, &format!("five_card.time_rects[{index}]"))?;
        }
    }
    if let Some(v) = obj.get("time_overlays") {
        let arr = v
            .as_array()
            .ok_or_else(|| "five_card.time_overlays must be an array".to_string())?;
        for (index, item) in arr.iter().enumerate().take(2) {
            if let Some(entry) = item.as_object() {
                warn_five_card_keys(
                    entry,
                    &["position", "rect"],
                    &format!("five_card.time_overlays[{index}]"),
                    warnings,
                );
                if let Some(pos) = entry.get("position") {
                    out.time_positions[index] = parse_xy(pos, &format!("five_card.time_overlays[{index}].position"))?;
                }
                if let Some(rect) = entry.get("rect") {
                    out.time_rects[index] = parse_rect_value(rect, &format!("five_card.time_overlays[{index}].rect"))?;
                }
            } else if item.is_array() {
                if let Some(rect) = parse_rect_value(item, &format!("five_card.time_overlays[{index}]"))? {
                    out.time_rects[index] = Some(rect);
                }
            } else if !item.is_null() {
                // Accepted in the past, so not an error now.
                warnings.push(format!(
                    "five_card.time_overlays[{index}]: not an object or rectangle; ignored"
                ));
            }
        }
    }
    if let Some(cards_val) = obj.get("cards") {
        let cards = cards_val
            .as_array()
            .ok_or_else(|| "five_card.cards must be an array".to_string())?;
        if cards.len() > 5 {
            return Err(format!(
                "five_card.cards must contain at most 5 entries, got {}",
                cards.len()
            ));
        }
        for (index, item) in cards.iter().enumerate() {
            let path = format!("five_card.cards[{index}]");
            let entry = as_object(item, &path)?;
            warn_five_card_keys(
                entry,
                &[
                    "variable",
                    "result",
                    "icon_variable",
                    "asset",
                    "selector",
                    "stem",
                    "states",
                    "card",
                    "icons",
                    "rect",
                    "icon_rect",
                    "name",
                    "hit_mask",
                ],
                &path,
                warnings,
            );
            let mut spec = FiveCardSpec::default();
            spec.variable = parse_five_card_index_field(entry, "variable", &path)?;
            if let Some(result) = entry.get("result") {
                if result.is_null() {
                    spec.result = None;
                } else {
                    let raw = result
                        .as_u64()
                        .ok_or_else(|| format!("{path}.result must be an integer 0..4"))?;
                    if raw > 4 {
                        return Err(format!("{path}.result must be 0..4, got {raw}"));
                    }
                    spec.result = Some(raw as u8);
                }
            }
            spec.icon_variable =
                parse_five_card_index_field(entry, "icon_variable", &path)?;
            spec.asset = optional_string_field(entry, "asset", &path)?
                .or(optional_string_field(entry, "selector", &path)?);
            if let Some(card_val) = entry.get("card") {
                match card_val {
                    Value::String(s) if !s.is_empty() => {
                        spec.card.stem = Some(s.clone());
                    }
                    Value::Object(card_obj) => {
                        warn_five_card_keys(
                            card_obj,
                            &["stem", "states"],
                            &format!("{path}.card"),
                            warnings,
                        );
                        spec.card.stem = optional_string_field(card_obj, "stem", &format!("{path}.card"))?;
                        if let Some(states) = card_obj.get("states") {
                            spec.card.states = parse_five_card_states(
                                states,
                                &FIVE_CARD_STATES,
                                &format!("{path}.card.states"),
                                warnings,
                            )?;
                        }
                    }
                    Value::Null => {}
                    _ => return Err(format!("{path}.card must be a string or object")),
                }
            }
            if let Some(stem) = optional_string_field(entry, "stem", &path)? {
                spec.card.stem = Some(stem);
            }
            if let Some(states) = entry.get("states") {
                spec.card.states = parse_five_card_states(
                    states,
                    &FIVE_CARD_STATES,
                    &format!("{path}.states"),
                    warnings,
                )?;
            }
            if let Some(icons) = entry.get("icons") {
                let arr = icons
                    .as_array()
                    .ok_or_else(|| format!("{path}.icons must be an array of 4 selectors"))?;
                if arr.len() != 4 {
                    return Err(format!("{path}.icons must contain exactly 4 entries"));
                }
                for (icon_index, icon) in arr.iter().enumerate() {
                    let selector = as_string(icon, &format!("{path}.icons[{icon_index}]"))?;
                    if !selector.is_empty() {
                        spec.icons[icon_index] = Some(selector);
                    }
                }
            }
            spec.hit_mask =
                optional_string_field(entry, "hit_mask", &path)?.filter(|name| !name.is_empty());
            if let Some(rect) = entry.get("rect") {
                spec.rect = parse_rect_value(rect, &format!("{path}.rect"))?;
            }
            if let Some(rect) = entry.get("icon_rect") {
                spec.icon_rect = parse_rect_value(rect, &format!("{path}.icon_rect"))?;
            }
            out.cards.push(spec);
        }
    }
    Ok(out)
}

fn parse_variable_ref(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
) -> std::result::Result<Option<i32>, String> {
    let full = format!("{path}.{key}");
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Object(ref_obj)) => parse_variable_ref_object(ref_obj, &full),
        Some(_) => Err(format!("{full} must be an object with an index field")),
    }
}

fn parse_variables(value: &Value) -> std::result::Result<SelectionPackVariables, String> {
    let obj = as_object(value, "variables")?;
    let mut vars = SelectionPackVariables::default();
    let result = parse_variable_ref(obj, "result", "variables")?;
    vars.result = result;
    let time = parse_variable_ref(obj, "time", "variables")?;
    vars.time = time;
    let date = parse_variable_ref(obj, "date", "variables")?;
    vars.date = date;
    let month = parse_variable_ref(obj, "month", "variables")?;
    vars.month = month;
    vars.appearance_flag = parse_optional_index_field(obj, "appearance_flag", "variables")?;
    if let Some(cards_val) = obj.get("branch_cards") {
        let cards = cards_val
            .as_array()
            .ok_or_else(|| "variables.branch_cards must be an array of 4 entries".to_string())?;
        if cards.len() != 4 {
            return Err(format!(
                "variables.branch_cards must contain exactly 4 entries, got {}",
                cards.len()
            ));
        }
        for (index, item) in cards.iter().enumerate() {
            let path = format!("variables.branch_cards[{index}]");
            let entry = as_object(item, &path)?;
            vars.branch_cards[index].char_event_type =
                parse_optional_index_field(entry, "char_event_type", &path)?;
            vars.branch_cards[index].main_event_type =
                parse_optional_index_field(entry, "main_event_type", &path)?;
        }
    }
    vars.extra_card_event_type =
        parse_optional_index_field(obj, "extra_card_event_type", "variables")?;
    if let Some(direct_val) = obj.get("direct_card_event_types") {
        let direct = as_object(direct_val, "variables.direct_card_event_types")?;
        vars.direct_bottom_left =
            parse_optional_index_field(direct, "bottom_left", "variables.direct_card_event_types")?;
        vars.direct_bottom_middle_pair = parse_optional_index_field(
            direct,
            "bottom_middle_pair",
            "variables.direct_card_event_types",
        )?;
        vars.direct_bottom_right = parse_optional_index_field(
            direct,
            "bottom_right",
            "variables.direct_card_event_types",
        )?;
    }
    vars.explore_event_type = parse_optional_index_field(obj, "explore_event_type", "variables")?;
    Ok(vars)
}

fn parse_state_map(
    obj: &Map<String, Value>,
    allowed: &[&str],
    path: &str,
) -> std::result::Result<BTreeMap<String, String>, String> {
    let mut out = BTreeMap::new();
    for (key, value) in obj {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{path}.{key} is not a recognized state token"));
        }
        let selector = as_string(value, &format!("{path}.{key}"))?;
        if !selector.is_empty() {
            out.insert(key.clone(), selector);
        }
    }
    Ok(out)
}

fn parse_selector_array<const N: usize>(
    value: &Value,
    path: &str,
) -> std::result::Result<[Option<String>; N], String> {
    let array = value
        .as_array()
        .ok_or_else(|| format!("{path} must be an array of {N} strings"))?;
    if array.len() != N {
        return Err(format!(
            "{path} must contain exactly {N} entries, got {}",
            array.len()
        ));
    }
    let mut out: [Option<String>; N] = std::array::from_fn(|_| None);
    for (index, item) in array.iter().enumerate() {
        let selector = as_string(item, &format!("{path}[{index}]"))?;
        if !selector.is_empty() {
            out[index] = Some(selector);
        }
    }
    Ok(out)
}

fn parse_selector_string_map(
    value: &Value,
    allowed: &[&str],
    path: &str,
) -> std::result::Result<BTreeMap<String, String>, String> {
    let obj = as_object(value, path)?;
    let mut out = BTreeMap::new();
    for (key, item) in obj {
        if !allowed.contains(&key.as_str()) {
            return Err(format!("{path}.{key} is not a recognized role"));
        }
        let selector = as_string(item, &format!("{path}.{key}"))?;
        if !selector.is_empty() {
            out.insert(key.clone(), selector);
        }
    }
    Ok(out)
}

fn parse_selection_assets(
    value: &Value,
) -> std::result::Result<SelectionPackSelectionAssets, String> {
    let obj = as_object(value, "assets.selection")?;
    let mut out = SelectionPackSelectionAssets::default();
    out.family_prefix = optional_string_field(obj, "family_prefix", "assets.selection")?;
    out.base = optional_string_field(obj, "base", "assets.selection")?;
    out.underlay = optional_string_field(obj, "underlay", "assets.selection")?;
    if let Some(v) = obj.get("branch_backgrounds") {
        out.branch_backgrounds = parse_selector_array(v, "assets.selection.branch_backgrounds")?;
    }
    if let Some(v) = obj.get("state_position") {
        let text = as_string(v, "assets.selection.state_position")?;
        out.state_position = match text.as_str() {
            "suffix" => StatePosition::Suffix,
            "prefix" => StatePosition::Prefix,
            other => {
                return Err(format!(
                    "assets.selection.state_position must be \"suffix\" or \"prefix\", got {other:?}"
                ));
            }
        };
    }
    if let Some(v) = obj.get("state_tokens") {
        out.state_tokens = parse_state_map(
            as_object(v, "assets.selection.state_tokens")?,
            &["on", "lock", "target", "click"],
            "assets.selection.state_tokens",
        )?;
    }
    if let Some(cards_val) = obj.get("cards") {
        let cards = as_object(cards_val, "assets.selection.cards")?;
        for (role, card_val) in cards {
            if !SELECTION_CARD_ROLE_KEYS.contains(&role.as_str()) {
                return Err(format!(
                    "assets.selection.cards.{role} is not a recognized card/action role"
                ));
            }
            let path = format!("assets.selection.cards.{role}");
            let card = as_object(card_val, &path)?;
            for key in card.keys() {
                if !matches!(key.as_str(), "stem" | "states") {
                    return Err(format!("{path}.{key} is not a recognized card field"));
                }
            }
            let stem = optional_string_field(card, "stem", &path)?;
            let states = match card.get("states") {
                None | Some(Value::Null) => BTreeMap::new(),
                Some(v) => parse_state_map(
                    as_object(v, &format!("{path}.states"))?,
                    &["on", "lock", "target", "click"],
                    &format!("{path}.states"),
                )?,
            };
            out.cards
                .insert(role.clone(), PackCardSpec { stem, states });
        }
    }
    if let Some(buttons_val) = obj.get("branch_buttons") {
        let buttons = as_object(buttons_val, "assets.selection.branch_buttons")?;
        for (role, button_val) in buttons {
            if !SELECTION_BRANCH_BUTTON_KEYS.contains(&role.as_str()) {
                return Err(format!(
                    "assets.selection.branch_buttons.{role} is not a recognized branch button role"
                ));
            }
            let path = format!("assets.selection.branch_buttons.{role}");
            let button = as_object(button_val, &path)?;
            for key in button.keys() {
                if key != "states" {
                    return Err(format!("{path}.{key} is not a recognized button field"));
                }
            }
            let states = match button.get("states") {
                None | Some(Value::Null) => BTreeMap::new(),
                Some(v) => parse_state_map(
                    as_object(v, &format!("{path}.states"))?,
                    &["on", "target", "click"],
                    &format!("{path}.states"),
                )?,
            };
            out.branch_buttons
                .insert(role.clone(), PackButtonSpec { states });
        }
    }
    if let Some(v) = obj.get("main_icons") {
        out.main_icons =
            parse_selector_string_map(v, &SELECTION_MAIN_ICON_KEYS, "assets.selection.main_icons")?;
    }
    if let Some(v) = obj.get("branch_icons") {
        out.branch_icons = parse_selector_string_map(
            v,
            &SELECTION_BRANCH_ICON_KEYS,
            "assets.selection.branch_icons",
        )?;
    }
    if let Some(v) = obj.get("time_overlays") {
        out.time_overlays = parse_selector_array(v, "assets.selection.time_overlays")?;
    }
    if let Some(v) = obj.get("date_digits") {
        out.date_digits = parse_selector_array(v, "assets.selection.date_digits")?;
    }
    Ok(out)
}

fn parse_command_strip_assets(
    value: &Value,
) -> std::result::Result<SelectionPackCommandStripAssets, String> {
    let obj = as_object(value, "assets.command_strip")?;
    let mut out = SelectionPackCommandStripAssets::default();
    out.underlay = optional_string_field(obj, "underlay", "assets.command_strip")?;
    if let Some(v) = obj.get("state_tokens") {
        let map = as_object(v, "assets.command_strip.state_tokens")?;
        for (key, item) in map {
            if !SELECTION_COMMAND_STATE_KEYS.contains(&key.as_str()) {
                return Err(format!(
                    "assets.command_strip.state_tokens.{key} is not a recognized state token"
                ));
            }
            let token = as_string(item, &format!("assets.command_strip.state_tokens.{key}"))?;
            if !token.is_empty() {
                out.state_tokens.insert(key.clone(), token);
            }
        }
    }
    if let Some(buttons_val) = obj.get("buttons") {
        let buttons = as_object(buttons_val, "assets.command_strip.buttons")?;
        for (role, button_val) in buttons {
            if !SELECTION_COMMAND_BUTTON_ROLES.contains(&role.as_str()) {
                return Err(format!(
                    "assets.command_strip.buttons.{role} is not a recognized command role"
                ));
            }
            let path = format!("assets.command_strip.buttons.{role}");
            let button = as_object(button_val, &path)?;
            let states = if role == "hide" {
                parse_state_map(
                    button,
                    &["on", "off", "target", "click", "range"],
                    &path,
                )?
            } else {
                parse_state_map(button, &SELECTION_COMMAND_STATE_KEYS, &path)?
            };
            out.buttons.insert(role.clone(), states);
        }
    }
    Ok(out)
}

fn parse_assets(value: &Value) -> std::result::Result<SelectionPackAssets, String> {
    let obj = as_object(value, "assets")?;
    let mut out = SelectionPackAssets::default();
    if let Some(v) = obj.get("selection") {
        out.selection = parse_selection_assets(v)?;
    }
    if let Some(v) = obj.get("command_strip") {
        out.command_strip = parse_command_strip_assets(v)?;
    }
    Ok(out)
}

fn parse_display_labels(value: &Value) -> std::result::Result<SelectionDisplayLabels, String> {
    let obj = as_object(value, "display_labels")?;
    let mut out = SelectionDisplayLabels::default();
    out.screen_title = optional_string_field(obj, "screen_title", "display_labels")?;
    if let Some(v) = obj.get("card_roles") {
        let map = as_object(v, "display_labels.card_roles")?;
        for (key, item) in map {
            if !matches!(
                key.as_str(),
                "top_0"
                    | "top_1"
                    | "top_2"
                    | "top_3"
                    | "top_4"
                    | "bottom_left"
                    | "bottom_middle"
                    | "bottom_middle_pre_unlock"
                    | "bottom_middle_unlocked"
                    | "bottom_right"
            ) {
                return Err(format!(
                    "display_labels.card_roles.{key} is not a recognized card role"
                ));
            }
            let text = as_string(item, &format!("display_labels.card_roles.{key}"))?;
            // Presence-aware: retain explicit "" so the overlay resolver can
            // treat it as an opt-out instead of falling through.
            out.card_roles.insert(key.clone(), text);
        }
    }
    if let Some(v) = obj.get("action_roles") {
        let map = as_object(v, "display_labels.action_roles")?;
        for (key, item) in map {
            if !matches!(key.as_str(), "explore" | "skip") {
                return Err(format!(
                    "display_labels.action_roles.{key} is not a recognized action role"
                ));
            }
            let text = as_string(item, &format!("display_labels.action_roles.{key}"))?;
            out.action_roles.insert(key.clone(), text);
        }
    }
    if let Some(v) = obj.get("branch_buttons") {
        let map = as_object(v, "display_labels.branch_buttons")?;
        for (key, item) in map {
            if !SELECTION_BRANCH_BUTTON_KEYS.contains(&key.as_str()) {
                return Err(format!(
                    "display_labels.branch_buttons.{key} is not a recognized branch button role"
                ));
            }
            let text = as_string(item, &format!("display_labels.branch_buttons.{key}"))?;
            out.branch_buttons.insert(key.clone(), text);
        }
    }
    let parse_optional_label_map =
        |keys: &[&str], allowed: &[&str], target: &mut BTreeMap<String, String>| {
            for key in keys {
                let Some(map) = obj.get(*key).and_then(Value::as_object) else {
                    continue;
                };
                for (role, item) in map {
                    if !allowed.contains(&role.as_str()) {
                        continue;
                    }
                    if let Some(text) = item.as_str() {
                        if !text.is_empty() {
                            target.insert(role.clone(), text.to_string());
                        }
                    }
                }
            }
        };
    parse_optional_label_map(
        &["command_strip", "command_roles", "command_labels"],
        &crate::ui_labels::COMMAND_STRIP_OVERLAY_ROLES,
        &mut out.command_strip,
    );
    parse_optional_label_map(
        &["opacity_popup", "transparency_popup"],
        &crate::ui_labels::OPACITY_POPUP_OVERLAY_ROLES,
        &mut out.opacity_popup,
    );
    parse_optional_label_map(
        &["confirm", "confirm_roles"],
        &crate::ui_labels::CONFIRM_OVERLAY_ROLES,
        &mut out.confirm,
    );
    Ok(out)
}

pub use crate::screen_assets::AssetRef as SelectionAssetRef;

fn asset_archive_identity(asset: &SelectionAssetRef) -> Option<(usize, usize)> {
    match asset {
        SelectionAssetRef::Archive {
            archive_index,
            entry_index,
            ..
        } => Some((*archive_index, *entry_index)),
        SelectionAssetRef::Loose { .. } => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionStateImages {
    pub on: Option<SelectionAssetRef>,
    pub lock: Option<SelectionAssetRef>,
    pub target: Option<SelectionAssetRef>,
    pub click: Option<SelectionAssetRef>,
}

impl SelectionStateImages {
    pub fn get(&self, state: &str) -> Option<&SelectionAssetRef> {
        match state {
            "on" => self.on.as_ref(),
            "lock" => self.lock.as_ref(),
            "target" => self.target.as_ref(),
            "click" => self.click.as_ref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionCommandButtonAssets {
    pub on: Option<SelectionAssetRef>,
    pub off: Option<SelectionAssetRef>,
    pub target: Option<SelectionAssetRef>,
    pub click: Option<SelectionAssetRef>,
    pub range: Option<SelectionAssetRef>,
    pub play: Option<SelectionAssetRef>,
    pub play_off: Option<SelectionAssetRef>,
    pub on2: Option<SelectionAssetRef>,
    pub click2: Option<SelectionAssetRef>,
}

impl SelectionCommandButtonAssets {
    pub fn get(&self, state: &str) -> Option<&SelectionAssetRef> {
        match state {
            "on" => self.on.as_ref(),
            "off" => self.off.as_ref(),
            "target" => self.target.as_ref(),
            "click" => self.click.as_ref(),
            "range" => self.range.as_ref(),
            "play" => self.play.as_ref(),
            "play_off" => self.play_off.as_ref(),
            "on2" => self.on2.as_ref(),
            "click2" => self.click2.as_ref(),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionCommandStripAssets {
    pub underlay: Option<SelectionAssetRef>,
    pub buttons: BTreeMap<String, SelectionCommandButtonAssets>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionAssets {
    pub base: Option<SelectionAssetRef>,
    pub underlay: Option<SelectionAssetRef>,
    pub branch_backgrounds: [Option<SelectionAssetRef>; 4],
    pub cards: BTreeMap<String, SelectionStateImages>,
    pub branch_buttons: BTreeMap<String, SelectionStateImages>,
    pub main_icons: BTreeMap<String, SelectionAssetRef>,
    pub branch_icons: BTreeMap<String, SelectionAssetRef>,
    pub time_overlays: [Option<SelectionAssetRef>; 3],
    pub date_digits: [Option<SelectionAssetRef>; 10],
    pub command_strip: SelectionCommandStripAssets,
    /// True only when a title pack supplied at least one explicit icon role.
    /// Archive-order icon fallbacks are advisory and never drawn as semantic
    /// art for a pack-less screen.
    pub icon_roles_explicit: bool,
}

impl Default for SelectionAssets {
    fn default() -> Self {
        Self {
            base: None,
            underlay: None,
            branch_backgrounds: [None, None, None, None],
            cards: BTreeMap::new(),
            branch_buttons: BTreeMap::new(),
            main_icons: BTreeMap::new(),
            branch_icons: BTreeMap::new(),
            time_overlays: [None, None, None],
            date_digits: std::array::from_fn(|_| None),
            command_strip: SelectionCommandStripAssets::default(),
            icon_roles_explicit: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionRoles {
    pub result: i32,
    pub time: i32,
    pub date: i32,
    pub month: Option<i32>,
    pub appearance_flag: Option<i32>,
    pub branch_cards: [BranchCardVarSpec; 4],
    pub extra_card_event_type: Option<i32>,
    pub direct_bottom_left: Option<i32>,
    pub direct_bottom_middle_pair: Option<i32>,
    pub direct_bottom_right: Option<i32>,
    pub explore_event_type: Option<i32>,
    pub missing_roles: Vec<String>,
}

impl SelectionRoles {
    /// True when every title-specific visibility/appearance role has a pack
    /// variable index. Time/date engine layout defaults are not title-specific
    /// locks, so they do not affect this completeness check.
    pub fn visibility_roles_complete(&self) -> bool {
        self.appearance_flag.is_some()
            && self
                .branch_cards
                .iter()
                .all(|card| card.char_event_type.is_some() && card.main_event_type.is_some())
            && self.extra_card_event_type.is_some()
            && self.direct_bottom_left.is_some()
            && self.direct_bottom_middle_pair.is_some()
            && self.direct_bottom_right.is_some()
            && self.explore_event_type.is_some()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionValues {
    pub result: i32,
    pub time: i32,
    pub date: i32,
    pub month: i32,
    pub appearance_flag: i32,
    pub branch_main_event: [i32; 4],
    pub branch_char_event: [i32; 4],
    pub extra_card: i32,
    pub bottom_left: i32,
    pub bottom_middle: i32,
    pub bottom_right: i32,
    pub explore: i32,
    /// Presence flags distinguish pack-configured roles from omitted roles.
    /// Manually constructed values default to present (exact predicates);
    /// `SelectionValues::read` clears them for roles with no configured index.
    pub appearance_flag_provided: bool,
    pub branch_main_event_provided: [bool; 4],
    pub branch_char_event_provided: [bool; 4],
    pub extra_card_provided: bool,
    pub bottom_left_provided: bool,
    pub bottom_middle_provided: bool,
    pub bottom_right_provided: bool,
    pub explore_provided: bool,
    /// Raw values of the five-card layout availability variables and icon
    /// selector variables, indexed by card position (0..4).
    pub five_card_values: Vec<i32>,
    pub five_card_icon_values: Vec<i32>,
}

impl Default for SelectionValues {
    fn default() -> Self {
        Self {
            result: 0,
            time: 0,
            date: 0,
            month: 0,
            appearance_flag: 0,
            branch_main_event: [-1; 4],
            branch_char_event: [-1; 4],
            extra_card: -1,
            bottom_left: -1,
            bottom_middle: -1,
            bottom_right: -1,
            explore: -1,
            appearance_flag_provided: true,
            branch_main_event_provided: [true; 4],
            branch_char_event_provided: [true; 4],
            extra_card_provided: true,
            bottom_left_provided: true,
            bottom_middle_provided: true,
            bottom_right_provided: true,
            explore_provided: true,
            five_card_values: Vec::new(),
            five_card_icon_values: Vec::new(),
        }
    }
}

impl SelectionValues {
    /// Effective appearance flag: omitted `appearance_flag` defaults to 0
    /// (pre-unlock variant visible); a configured index keeps its exact value.
    pub fn effective_appearance_flag(&self) -> i32 {
        if self.appearance_flag_provided {
            self.appearance_flag
        } else {
            0
        }
    }
}

fn read_index(vars: &VariableStore, index: i32) -> i32 {
    if index < 0 {
        return 0;
    }
    vars.values.get(index as usize).copied().unwrap_or(0)
}

fn read_optional_index(vars: &VariableStore, index: Option<i32>, missing: i32) -> i32 {
    match index {
        Some(index) => read_index(vars, index),
        None => missing,
    }
}

impl SelectionValues {
    pub fn read(vars: &VariableStore, roles: &SelectionRoles) -> Self {
        let mut values = Self::default();
        values.result = read_index(vars, roles.result);
        values.time = read_index(vars, roles.time);
        values.date = read_index(vars, roles.date);
        values.month = read_optional_index(vars, roles.month, 0);
        values.appearance_flag_provided = roles.appearance_flag.is_some();
        values.appearance_flag = read_optional_index(vars, roles.appearance_flag, 0);
        for page in 0..4 {
            values.branch_main_event_provided[page] =
                roles.branch_cards[page].main_event_type.is_some();
            values.branch_char_event_provided[page] =
                roles.branch_cards[page].char_event_type.is_some();
            values.branch_main_event[page] =
                read_optional_index(vars, roles.branch_cards[page].main_event_type, -1);
            values.branch_char_event[page] =
                read_optional_index(vars, roles.branch_cards[page].char_event_type, -1);
        }
        values.extra_card_provided = roles.extra_card_event_type.is_some();
        values.extra_card = read_optional_index(vars, roles.extra_card_event_type, -1);
        values.bottom_left_provided = roles.direct_bottom_left.is_some();
        values.bottom_left = read_optional_index(vars, roles.direct_bottom_left, -1);
        values.bottom_middle_provided = roles.direct_bottom_middle_pair.is_some();
        values.bottom_middle = read_optional_index(vars, roles.direct_bottom_middle_pair, -1);
        values.bottom_right_provided = roles.direct_bottom_right.is_some();
        values.bottom_right = read_optional_index(vars, roles.direct_bottom_right, -1);
        values.explore_provided = roles.explore_event_type.is_some();
        values.explore = read_optional_index(vars, roles.explore_event_type, -1);
        values
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CardVisibility {
    pub enabled: bool,
    pub visible: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BranchButtonVisibility {
    pub info_gather_enabled: bool,
    pub meeting_enabled: bool,
    pub close_enabled: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MainIconsVisibility {
    pub event_occurrence: [bool; 4],
    pub bottom_left_normal: bool,
    pub bottom_left_h: bool,
    pub bottom_middle_normal: bool,
    pub bottom_middle_h: bool,
    pub bottom_right_normal: bool,
    pub bottom_right_h: bool,
    pub explore_normal: bool,
    pub explore_h: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct BranchIconsVisibility {
    pub info_normal: bool,
    pub info_h: bool,
    pub meeting_normal: bool,
    pub meeting_h: bool,
    pub meeting_individual_route: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DateDigitPlacement {
    pub digit: usize,
    pub rect: Rect,
    /// 0 = ones digit (drawn first), 1 = tens digit (drawn second/on top).
    pub draw_order: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionVisibility {
    pub branch_card_enabled: [bool; 4],
    pub top_cards: [CardVisibility; 5],
    pub bottom_left: CardVisibility,
    pub bottom_middle_pre_unlock: CardVisibility,
    pub bottom_middle_unlocked: CardVisibility,
    pub bottom_right: CardVisibility,
    pub explore: CardVisibility,
    pub skip: CardVisibility,
    pub branch_buttons: BranchButtonVisibility,
    pub main_icons: MainIconsVisibility,
    pub branch_icons: BranchIconsVisibility,
    pub time_overlay: Option<usize>,
    pub time_out_of_range: bool,
    pub date_digits: Vec<DateDigitPlacement>,
    pub date_out_of_range: bool,
}

impl Default for SelectionVisibility {
    fn default() -> Self {
        Self {
            branch_card_enabled: [false; 4],
            top_cards: [CardVisibility::default(); 5],
            bottom_left: CardVisibility::default(),
            bottom_middle_pre_unlock: CardVisibility::default(),
            bottom_middle_unlocked: CardVisibility::default(),
            bottom_right: CardVisibility::default(),
            explore: CardVisibility::default(),
            skip: CardVisibility::default(),
            branch_buttons: BranchButtonVisibility::default(),
            main_icons: MainIconsVisibility::default(),
            branch_icons: BranchIconsVisibility::default(),
            time_overlay: None,
            time_out_of_range: false,
            date_digits: Vec::new(),
            date_out_of_range: false,
        }
    }
}

/// Deterministic date digit decomposition: signed `tens = date / 10`,
/// `ones = date - tens*10`; out-of-range inputs are handled defensively.
pub fn decompose_selection_date(date: i32) -> (i32, i32) {
    let tens = date / 10;
    let ones = date - tens * 10;
    (tens, ones)
}

pub fn selection_date_digit_placements(date: i32) -> (Vec<DateDigitPlacement>, bool) {
    if !(0..=99).contains(&date) {
        return (Vec::new(), true);
    }
    let (tens, ones) = decompose_selection_date(date);
    let mut out = Vec::new();
    if (0..=9).contains(&ones) {
        out.push(DateDigitPlacement {
            digit: ones as usize,
            rect: SELECTION_DATE_ONES_RECT,
            draw_order: 0,
        });
    }
    if (0..=9).contains(&tens) {
        out.push(DateDigitPlacement {
            digit: tens as usize,
            rect: SELECTION_DATE_TENS_RECT,
            draw_order: 1,
        });
    }
    (out, false)
}

impl SelectionVisibility {
    pub fn compute(values: &SelectionValues, branch_page: Option<usize>) -> Self {
        let mut vis = Self::default();
        // Per-role generic fallback for omitted variable indices:
        // - both branch-card event roles missing => card enabled (permissive);
        //   one role supplied => exact predicate on the supplied role only
        //   (missing side ignored); both supplied => exact OR >= 0.
        // - extra/direct/paired/explore roles missing => enabled.
        // - equality icons hide when their variable role is missing.
        let mut branch_enabled = [false; 4];
        let mut branch_occurrence_icons = [false; 4];
        for page in 0..4 {
            let main_provided = values.branch_main_event_provided[page];
            let char_provided = values.branch_char_event_provided[page];
            let main_ok = main_provided && values.branch_main_event[page] >= 0;
            let char_ok = char_provided && values.branch_char_event[page] >= 0;
            let exact = main_ok || char_ok;
            branch_occurrence_icons[page] = exact;
            branch_enabled[page] = if !main_provided && !char_provided {
                true
            } else {
                exact
            };
        }
        vis.branch_card_enabled = branch_enabled;
        vis.top_cards = [
            CardVisibility {
                enabled: branch_enabled[0],
                visible: true,
            },
            CardVisibility {
                enabled: branch_enabled[1],
                visible: true,
            },
            CardVisibility {
                enabled: if values.extra_card_provided {
                    values.extra_card >= 0
                } else {
                    true
                },
                visible: true,
            },
            CardVisibility {
                enabled: branch_enabled[2],
                visible: true,
            },
            CardVisibility {
                enabled: branch_enabled[3],
                visible: true,
            },
        ];
        let direct = |value: i32, provided: bool| CardVisibility {
            enabled: if provided { value >= 0 } else { true },
            visible: true,
        };
        vis.bottom_left = direct(values.bottom_left, values.bottom_left_provided);
        let paired_enabled = if values.bottom_middle_provided {
            values.bottom_middle >= 0
        } else {
            true
        };
        let appearance_flag = values.effective_appearance_flag();
        vis.bottom_middle_pre_unlock = CardVisibility {
            enabled: paired_enabled,
            visible: appearance_flag == 0,
        };
        vis.bottom_middle_unlocked = CardVisibility {
            enabled: paired_enabled,
            visible: appearance_flag != 0,
        };
        vis.bottom_right = direct(values.bottom_right, values.bottom_right_provided);
        vis.explore = direct(values.explore, values.explore_provided);
        vis.skip = CardVisibility {
            enabled: true,
            visible: true,
        };

        let page = branch_page.filter(|page| *page < 4);
        let (info_main, info_char, info_main_provided, info_char_provided) = match page {
            Some(page) => (
                values.branch_main_event[page],
                values.branch_char_event[page],
                values.branch_main_event_provided[page],
                values.branch_char_event_provided[page],
            ),
            None => (-1, -1, false, false),
        };
        vis.branch_buttons = BranchButtonVisibility {
            // Exact comparison against -1 (not >= 0): -2 enables the branch
            // control while the parent card predicate still treats it negative.
            // Missing page variable roles enable the generic branch controls.
            info_gather_enabled: page.is_some()
                && if info_main_provided {
                    info_main != -1
                } else {
                    true
                },
            meeting_enabled: page.is_some()
                && if info_char_provided {
                    info_char != -1
                } else {
                    true
                },
            close_enabled: true,
        };

        vis.main_icons = MainIconsVisibility {
            // Occurrence icons require at least one configured branch event
            // role; equality icons require their configured variable role.
            event_occurrence: branch_occurrence_icons,
            bottom_left_normal: values.bottom_left_provided && values.bottom_left == 0,
            bottom_left_h: values.bottom_left_provided && values.bottom_left == 1,
            bottom_middle_normal: values.bottom_middle_provided && values.bottom_middle == 0,
            bottom_middle_h: values.bottom_middle_provided && values.bottom_middle == 1,
            bottom_right_normal: values.bottom_right_provided && values.bottom_right == 0,
            bottom_right_h: values.bottom_right_provided && values.bottom_right == 1,
            explore_normal: values.explore_provided && values.explore == 0,
            explore_h: values.explore_provided && values.explore == 1,
        };
        vis.branch_icons = BranchIconsVisibility {
            info_normal: page.is_some() && info_main_provided && info_main == 0,
            info_h: page.is_some() && info_main_provided && info_main == 1,
            meeting_normal: page.is_some() && info_char_provided && info_char == 0,
            meeting_h: page.is_some() && info_char_provided && info_char == 1,
            meeting_individual_route: page.is_some() && info_char_provided && info_char == 2,
        };

        match values.time {
            0..=2 => vis.time_overlay = Some(values.time as usize),
            _ => {
                vis.time_overlay = None;
                vis.time_out_of_range = true;
            }
        }
        let (digits, out_of_range) = selection_date_digit_placements(values.date);
        vis.date_digits = digits;
        vis.date_out_of_range = out_of_range;
        vis
    }
}

pub fn main_slot_card_role_key(slot: usize, appearance_flag: i32) -> Option<&'static str> {
    match slot {
        0 => Some(SELECTION_CARD_ROLE_KEYS[0]),
        1 => Some(SELECTION_CARD_ROLE_KEYS[1]),
        2 => Some(SELECTION_CARD_ROLE_KEYS[2]),
        3 => Some(SELECTION_CARD_ROLE_KEYS[3]),
        4 => Some(SELECTION_CARD_ROLE_KEYS[4]),
        5 => Some(SELECTION_CARD_ROLE_KEYS[5]),
        6 => Some(if appearance_flag == 0 {
            SELECTION_CARD_ROLE_KEYS[6]
        } else {
            SELECTION_CARD_ROLE_KEYS[7]
        }),
        7 => Some(SELECTION_CARD_ROLE_KEYS[8]),
        8 => Some(SELECTION_CARD_ROLE_KEYS[9]),
        9 => Some(SELECTION_CARD_ROLE_KEYS[10]),
        _ => None,
    }
}

pub fn main_slot_rect(slot: usize) -> Option<Rect> {
    match slot {
        0 => Some(SELECTION_CARD_RECTS[0]),
        1 => Some(SELECTION_CARD_RECTS[1]),
        2 => Some(SELECTION_CARD_RECTS[2]),
        3 => Some(SELECTION_CARD_RECTS[3]),
        4 => Some(SELECTION_CARD_RECTS[4]),
        5 => Some(SELECTION_CARD_RECTS[5]),
        6 => Some(SELECTION_CARD_RECTS[6]),
        7 => Some(SELECTION_CARD_RECTS[8]),
        8 => Some(SELECTION_CARD_RECTS[9]),
        9 => Some(SELECTION_CARD_RECTS[10]),
        _ => None,
    }
}

/// Direct main-slot result mapping; final result `0` only through branch outcomes.
pub fn direct_result_for_slot(slot: usize) -> Option<u8> {
    match slot {
        2 => Some(4),  // extra top card
        5 => Some(10), // bottom left
        6 => Some(11), // bottom middle paired
        7 => Some(12), // bottom right
        8 => Some(5),  // explore
        9 => Some(13), // skip
        _ => None,
    }
}

/// Branch-subdialog outcome mapping; `branch_result == 0` is the local close
/// no-op and returns `None`. `branch_result == 1` info, `2` meeting.
pub fn branch_result_to_final(page: usize, branch_result: u8) -> Option<u8> {
    if page >= 4 {
        return None;
    }
    match branch_result {
        1 => Some(6 + page as u8),
        2 => Some(page as u8),
        _ => None,
    }
}

pub fn selection_branch_page_for_slot(slot: usize) -> Option<usize> {
    SELECTION_BRANCH_PAGE_FOR_SLOT.get(slot).copied().flatten()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionView {
    Main,
    Branch { page: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionAction {
    None,
    Disabled,
    BranchOpened { page: usize },
    BranchClosed,
    Finish { result: u8 },
    /// The five-card skip control, whose result need not fit a card result.
    Skip { result: i32 },
    Command { slot: u8 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionCommandAction {
    QuickSave,
    QuickLoad,
    Load,
    Save,
    Auto,
    SkipNoop,
    VoiceNoop,
    OpacityNoop,
    Likability,
    TitleStop,
}

impl SelectionCommandAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::QuickSave => "quick_save",
            Self::QuickLoad => "quick_load",
            Self::Load => "load_screen",
            Self::Save => "save_screen",
            Self::Auto => "toggle_auto",
            Self::SkipNoop => "skip_noop",
            Self::VoiceNoop => "voice_noop",
            Self::OpacityNoop => "opacity_noop",
            Self::Likability => "likability",
            Self::TitleStop => "title_stop",
        }
    }

    pub fn is_noop(self) -> bool {
        matches!(self, Self::SkipNoop | Self::VoiceNoop | Self::OpacityNoop)
    }

    pub fn scene_key(self) -> Option<&'static str> {
        match self {
            Self::QuickSave => Some("クイックセーブ"),
            Self::QuickLoad => Some("クイックロード"),
            Self::Load => Some("load screen"),
            Self::Save => Some("save screen"),
            Self::Likability => Some("likability screen"),
            Self::TitleStop => Some("タイトルへ"),
            _ => None,
        }
    }
}

pub fn command_action_for_slot(slot: u8) -> SelectionCommandAction {
    match slot {
        0 => SelectionCommandAction::QuickLoad,
        1 => SelectionCommandAction::QuickSave,
        2 => SelectionCommandAction::Load,
        3 => SelectionCommandAction::Save,
        4 => SelectionCommandAction::Auto,
        5 => SelectionCommandAction::SkipNoop,
        6 => SelectionCommandAction::VoiceNoop,
        7 => SelectionCommandAction::OpacityNoop,
        8 => SelectionCommandAction::Likability,
        9 => SelectionCommandAction::TitleStop,
        _ => SelectionCommandAction::SkipNoop,
    }
}

fn index_selection_images(game: &Game, diagnostics: &mut Vec<Diagnostic>) -> Vec<IndexedImage> {
    index_vrm_images(
        game,
        diagnostics,
        false,
        "selection.compressed_header_extract_failed",
        "selection",
    )
}

fn resolve_selector(
    game: &Game,
    selector: &str,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<SelectionAssetRef> {
    let selector = selector.trim();
    if selector.is_empty() {
        return None;
    }
    let validate_archive_ref = |archive_index: usize, entry_index: usize, name: String| {
        Some(SelectionAssetRef::Archive {
            archive_index,
            entry_index,
            entry_name: name,
        })
    };
    // 1. Exact archive entry name across installed archives (prefer vrm first).
    let mut exact_matches: Vec<(usize, usize, String)> = Vec::new();
    for (index, source) in game.archive_sources.iter().enumerate() {
        for entry in &source.archive.entries {
            if entry.name == selector {
                exact_matches.push((index, entry.index, entry.name.clone()));
            }
        }
    }
    if !exact_matches.is_empty() {
        if exact_matches.len() > 1 {
            push_diag(
                diagnostics,
                "warning",
                "selection.asset_selector_ambiguous",
                format!(
                    "selection selector {selector:?} for {context} matches {} archive entries; using first in archive order",
                    exact_matches.len()
                ),
            );
        }
        let (archive_index, entry_index, name) = exact_matches.remove(0);
        return validate_archive_ref(archive_index, entry_index, name);
    }
    // 2. Logical name resolution (colon syntax, extension tag / no-colon vrm rule).
    let resolved = game.resolve_name(selector, None);
    match resolved.kind.as_str() {
        "archive" => {
            if let (Some(ai), Some(ei)) = (resolved.archive_index, resolved.entry_index) {
                let name = resolved
                    .resolved_name
                    .clone()
                    .unwrap_or_else(|| selector.to_string());
                return validate_archive_ref(ai, ei, name);
            }
        }
        "loose" => {
            if let Some(path) = resolved.path {
                return Some(SelectionAssetRef::Loose {
                    name: selector.to_string(),
                    path,
                });
            }
        }
        _ => {}
    }
    // 3. Extensionless stem match (logical .vrm logical sprite names).
    let mut stem_matches: Vec<(usize, usize, String)> = Vec::new();
    for (index, source) in game.archive_sources.iter().enumerate() {
        for entry in &source.archive.entries {
            if entry_stem(&entry.name) == selector {
                stem_matches.push((index, entry.index, entry.name.clone()));
            }
        }
    }
    if !stem_matches.is_empty() {
        if stem_matches.len() > 1 {
            push_diag(
                diagnostics,
                "warning",
                "selection.asset_selector_ambiguous",
                format!(
                    "selection selector stem {selector:?} for {context} matches {} archive entries; using first in archive order",
                    stem_matches.len()
                ),
            );
        }
        let (archive_index, entry_index, name) = stem_matches.remove(0);
        return validate_archive_ref(archive_index, entry_index, name);
    }
    // 4. Explicit vrm archive exact entry fallback.
    if !selector.contains(':') {
        if let Some(ai) = find_vrm_archive(game) {
            let source = &game.archive_sources[ai];
            if let Some(entry) = source.archive.entries.iter().find(|e| e.name == selector) {
                return validate_archive_ref(ai, entry.index, entry.name.clone());
            }
        }
    }
    push_diag(
        diagnostics,
        "warning",
        "selection.asset_selector_unresolved",
        format!(
            "selection asset selector {selector:?} for {context} did not resolve to any archive entry or loose file"
        ),
    );
    None
}

fn selection_token_map(pack: &SelectionPack) -> BTreeMap<String, String> {
    let mut map = BTreeMap::from([
        ("on".to_string(), "on".to_string()),
        ("lock".to_string(), "lock".to_string()),
        ("target".to_string(), "target".to_string()),
        ("click".to_string(), "click".to_string()),
    ]);
    for (key, value) in &pack.assets.selection.state_tokens {
        if !value.is_empty() {
            map.insert(key.clone(), value.clone());
        }
    }
    map
}

fn command_token_map(pack: &SelectionPack) -> BTreeMap<String, String> {
    let mut map: BTreeMap<String, String> = SELECTION_COMMAND_STATE_KEYS
        .iter()
        .map(|state| ((*state).to_string(), (*state).to_string()))
        .collect();
    for (key, value) in &pack.assets.command_strip.state_tokens {
        if !value.is_empty() {
            map.insert(key.clone(), value.clone());
        }
    }
    map
}

fn strip_suffix_state_token(
    stem: &str,
    tokens: &BTreeMap<String, String>,
    allowed: &[&str],
) -> Option<(String, String)> {
    let mut best: Option<(usize, String, String)> = None;
    for (state, token) in tokens {
        if !allowed.contains(&state.as_str()) || token.is_empty() {
            continue;
        }
        if stem.ends_with(token) && stem.len() > token.len() {
            let prefix = &stem[..stem.len() - token.len()];
            let token_starts_alnum = token
                .chars()
                .next()
                .is_some_and(|c| c.is_alphanumeric());
            let prefix_ends_alnum = prefix
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric());
            if token_starts_alnum && prefix_ends_alnum {
                // Avoid treating localized/alternate tokens such as
                // "normal" as a concatenated "on" suffix unless there is a
                // separator (or non-alphanumeric prefix boundary).
                continue;
            }
            let better = match &best {
                None => true,
                Some((length, _, _)) => token.len() > *length,
            };
            if better {
                let prefix = prefix.to_string();
                best = Some((token.len(), state.clone(), prefix));
            }
        }
    }
    best.map(|(_, state, prefix)| (state, prefix))
}

fn find_embedded_state_token(
    stem: &str,
    tokens: &BTreeMap<String, String>,
) -> Option<(String, String)> {
    let mut best: Option<(usize, String, usize)> = None;
    for (state, token) in tokens {
        if token.is_empty() {
            continue;
        }
        if let Some(pos) = stem.find(token) {
            if stem.len() > token.len() {
                let better = match &best {
                    None => true,
                    Some((length, _, _)) => token.len() > *length,
                };
                if better {
                    best = Some((token.len(), state.clone(), pos));
                }
            }
        }
    }
    best.map(|(len, state, pos)| {
        let mut without = stem.to_string();
        without.replace_range(pos..pos + len, "");
        (state, without)
    })
}

fn stem_tokens(stem: &str) -> BTreeSet<String> {
    stem.split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| part.to_ascii_lowercase())
        .collect()
}

/// Weight route-identifying tokens above generic family words. Tokens shared
/// by every card stem cannot distinguish pages, so they are excluded; rarer
/// tokens get a higher weight. This prevents a long common family token from
/// masking a short distinctive token when matching fullscreen assets.
fn card_stem_token_weights(card_stems: &[String]) -> BTreeMap<String, usize> {
    let count = card_stems.len();
    let token_sets: Vec<BTreeSet<String>> =
        card_stems.iter().map(|stem| stem_tokens(stem)).collect();
    let mut frequencies: BTreeMap<String, usize> = BTreeMap::new();
    for tokens in &token_sets {
        for token in tokens {
            *frequencies.entry(token.clone()).or_insert(0) += 1;
        }
    }
    let mut weights = BTreeMap::new();
    for (token, frequency) in frequencies {
        if count > 1 && frequency == count {
            continue;
        }
        let rarity = count.saturating_sub(frequency) + 1;
        let length = token.chars().count().max(1);
        weights.insert(token, length * rarity);
    }
    weights
}

fn weighted_shared_token_score(
    candidate_tokens: &BTreeSet<String>,
    card_tokens: &BTreeSet<String>,
    weights: &BTreeMap<String, usize>,
) -> usize {
    candidate_tokens
        .iter()
        .filter(|token| card_tokens.contains(*token))
        .filter_map(|token| weights.get(token))
        .sum()
}

fn normalized_affinity_text(stem: &str) -> String {
    normalize_width_text(stem)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .collect()
}

fn char_ngrams(text: &str, n: usize) -> BTreeSet<String> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = BTreeSet::new();
    if chars.len() < n {
        if !chars.is_empty() {
            out.insert(chars.iter().collect());
        }
        return out;
    }
    for window in chars.windows(n) {
        out.insert(window.iter().collect());
    }
    out
}

fn card_stem_ngram_weights(card_stems: &[String]) -> BTreeMap<String, usize> {
    let count = card_stems.len();
    let ngram_sets: Vec<BTreeSet<String>> = card_stems
        .iter()
        .map(|stem| char_ngrams(&normalized_affinity_text(stem), 3))
        .collect();
    let mut frequencies: BTreeMap<String, usize> = BTreeMap::new();
    for set in &ngram_sets {
        for ngram in set {
            *frequencies.entry(ngram.clone()).or_insert(0) += 1;
        }
    }
    let mut weights = BTreeMap::new();
    for (ngram, frequency) in frequencies {
        if count > 1 && frequency == count {
            continue;
        }
        let rarity = count.saturating_sub(frequency) + 1;
        weights.insert(ngram, rarity * 3);
    }
    weights
}

fn normalized_ngram_affinity_score(
    candidate_stem: &str,
    card_stem: &str,
    weights: &BTreeMap<String, usize>,
) -> usize {
    let card_ngrams = char_ngrams(&normalized_affinity_text(card_stem), 3);
    let candidate_ngrams = char_ngrams(&normalized_affinity_text(candidate_stem), 3);
    candidate_ngrams
        .iter()
        .filter(|ngram| card_ngrams.contains(*ngram))
        .filter_map(|ngram| weights.get(ngram))
        .sum()
}

/// Deterministic maximum-weight assignment of pages to candidate backgrounds.
/// Equal total scores prefer the lexicographically smallest candidate identity
/// sequence in ascending page order, matching the historical entry-name
/// tie-break without depending on archive order.
fn best_deterministic_background_assignment(
    page_count: usize,
    candidates: &[&IndexedImage],
    scores: &[Vec<usize>],
) -> Option<Vec<usize>> {
    if page_count == 0 || candidates.len() < page_count {
        return None;
    }
    if candidates.len() > 10 {
        let mut pairs: Vec<(usize, usize, usize)> = Vec::new();
        for (page, page_scores) in scores.iter().enumerate() {
            for (candidate, &score) in page_scores.iter().enumerate() {
                pairs.push((score, candidate, page));
            }
        }
        pairs.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| candidates[a.1].name.cmp(&candidates[b.1].name))
                .then_with(|| a.2.cmp(&b.2))
        });
        let mut used_candidate = vec![false; candidates.len()];
        let mut used_page = vec![false; page_count];
        let mut assigned = vec![usize::MAX; page_count];
        for (_, candidate, page) in pairs {
            if used_candidate[candidate] || used_page[page] {
                continue;
            }
            assigned[page] = candidate;
            used_candidate[candidate] = true;
            used_page[page] = true;
        }
        if assigned.iter().any(|&candidate| candidate == usize::MAX) {
            return None;
        }
        return Some(assigned);
    }

    fn recurse(
        page: usize,
        page_count: usize,
        candidates: &[&IndexedImage],
        scores: &[Vec<usize>],
        used: &mut [bool],
        current_score: usize,
        current: &mut Vec<usize>,
        best: &mut Option<(usize, Vec<(String, usize, usize)>, Vec<usize>)>,
    ) {
        if page == page_count {
            let key: Vec<(String, usize, usize)> = current
                .iter()
                .map(|&candidate| {
                    let entry = candidates[candidate];
                    (entry.name.clone(), entry.archive_index, entry.entry_index)
                })
                .collect();
            let better = match best {
                None => true,
                Some((best_score, best_key, _)) => {
                    current_score > *best_score || (current_score == *best_score && key < *best_key)
                }
            };
            if better {
                *best = Some((current_score, key, current.clone()));
            }
            return;
        }
        for candidate in 0..candidates.len() {
            if used[candidate] {
                continue;
            }
            used[candidate] = true;
            current.push(candidate);
            recurse(
                page + 1,
                page_count,
                candidates,
                scores,
                used,
                current_score + scores[page][candidate],
                current,
                best,
            );
            current.pop();
            used[candidate] = false;
        }
    }

    let mut best = None;
    let mut used = vec![false; candidates.len()];
    let mut current = Vec::with_capacity(page_count);
    recurse(
        0,
        page_count,
        candidates,
        scores,
        &mut used,
        0,
        &mut current,
        &mut best,
    );
    best.map(|(_, _, assignment)| assignment)
}

fn normalize_width_char(c: char) -> char {
    match c {
        '\u{FF01}'..='\u{FF5E}' => {
            char::from_u32(u32::from(c) - 0xFEE0).unwrap_or(c)
        }
        '\u{3000}' => ' ',
        _ => c,
    }
}

fn normalize_width_text(text: &str) -> String {
    text.chars()
        .map(normalize_width_char)
        .flat_map(|c| c.to_lowercase())
        .collect()
}

fn entry_matches_prefix(stem: &str, prefix: &str) -> bool {
    if stem.starts_with(prefix) {
        return true;
    }
    let normalized_prefix = normalize_width_text(prefix);
    !normalized_prefix.is_empty() && normalize_width_text(stem).starts_with(&normalized_prefix)
}

fn split_trailing_digit(stem: &str) -> Option<(&str, usize)> {
    let last = stem.chars().last()?;
    let normalized = normalize_width_char(last);
    let digit = normalized.to_digit(10)? as usize;
    let prefix = &stem[..stem.len() - last.len_utf8()];
    if prefix.is_empty() {
        None
    } else {
        Some((prefix, digit))
    }
}

fn family_entries<'a>(entries: &'a [IndexedImage], prefix: Option<&str>) -> Vec<&'a IndexedImage> {
    match prefix {
        Some(prefix) => entries
            .iter()
            .filter(|entry| entry_matches_prefix(&entry.stem, prefix))
            .collect(),
        None => entries.iter().collect(),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DigitAnchorSet {
    prefix: String,
    format: String,
    width: u32,
    height: u32,
    digits: BTreeMap<usize, usize>,
}

fn digit_anchor_sets(entries: &[IndexedImage]) -> Vec<DigitAnchorSet> {
    let mut sets: BTreeMap<(String, String, u32, u32), BTreeMap<usize, usize>> = BTreeMap::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.positioned || !matches!(entry.format.as_str(), "AP" | "AP-0") {
            continue;
        }
        let Some((prefix, digit)) = split_trailing_digit(&entry.stem) else {
            continue;
        };
        let key = (
            normalize_width_text(prefix),
            entry.format.clone(),
            entry.width,
            entry.height,
        );
        sets.entry(key).or_default().entry(digit).or_insert(index);
    }
    let mut out: Vec<DigitAnchorSet> = sets
        .into_iter()
        .filter(|(_, map)| (0..10).all(|digit| map.contains_key(&digit)))
        .map(|((prefix, format, width, height), map)| {
            // Recover the actual prefix spelling from any member entry so
            // family matching and diagnostics keep archive casing.
            let sample_stem = &entries[*map.values().next().unwrap()].stem;
            let actual_last = sample_stem.chars().last().unwrap();
            let actual_prefix = sample_stem[..sample_stem.len() - actual_last.len_utf8()].to_string();
            let _ = prefix;
            DigitAnchorSet {
                prefix: actual_prefix,
                format,
                width,
                height,
                digits: map,
            }
        })
        .collect();
    out.sort_by(|a, b| {
        a.prefix
            .cmp(&b.prefix)
            .then_with(|| a.width.cmp(&b.width))
            .then_with(|| a.height.cmp(&b.height))
            .then_with(|| a.format.cmp(&b.format))
    });
    out
}

fn family_signature_score(
    prefix: &str,
    digit_set: Option<&DigitAnchorSet>,
    entries: &[IndexedImage],
) -> usize {
    let family: Vec<&IndexedImage> = entries
        .iter()
        .filter(|entry| entry_matches_prefix(&entry.stem, prefix))
        .collect();
    let mut score = 0usize;
    if family
        .iter()
        .any(|e| e.format == "BMP" && e.width == 1280 && e.height == 720)
    {
        score += 1;
    }
    if family
        .iter()
        .any(|e| e.format == "AP-2" && e.rect() == Rect::new(0, 690, 1280, 30))
    {
        score += 1;
    }
    if family
        .iter()
        .filter(|e| e.format == "AP-2" && e.rect() == FULLSCREEN_BASE)
        .count()
        >= 4
    {
        score += 1;
    }
    let slot_checks: [(&str, Rect, usize); 10] = [
        (SELECTION_CARD_ROLE_KEYS[0], SELECTION_CARD_RECTS[0], 4),
        (SELECTION_CARD_ROLE_KEYS[1], SELECTION_CARD_RECTS[1], 4),
        (SELECTION_CARD_ROLE_KEYS[2], SELECTION_CARD_RECTS[2], 4),
        (SELECTION_CARD_ROLE_KEYS[3], SELECTION_CARD_RECTS[3], 4),
        (SELECTION_CARD_ROLE_KEYS[4], SELECTION_CARD_RECTS[4], 4),
        (SELECTION_CARD_ROLE_KEYS[5], SELECTION_CARD_RECTS[5], 4),
        (SELECTION_CARD_ROLE_KEYS[6], SELECTION_CARD_RECTS[6], 8),
        (SELECTION_CARD_ROLE_KEYS[8], SELECTION_CARD_RECTS[8], 4),
        (SELECTION_CARD_ROLE_KEYS[9], SELECTION_CARD_RECTS[9], 4),
        (SELECTION_CARD_ROLE_KEYS[10], SELECTION_CARD_RECTS[10], 4),
    ];
    for (_, rect, expected) in slot_checks {
        if family
            .iter()
            .filter(|e| e.format == "AP-2" && e.rect() == rect)
            .count()
            >= expected
        {
            score += 1;
        }
    }
    for rect in SELECTION_BRANCH_BUTTON_RECTS {
        if family
            .iter()
            .filter(|e| e.format == "AP-2" && e.rect() == rect)
            .count()
            >= 3
        {
            score += 1;
        }
    }
    for rect in SELECTION_TIME_RECTS {
        if family
            .iter()
            .any(|e| e.format == "AP-2" && e.rect() == rect)
        {
            score += 1;
        }
    }
    let digit_match = if let Some(set) = digit_set {
        set.digits.values().all(|index| {
            family
                .iter()
                .any(|entry| entry.archive_index == entries[*index].archive_index
                    && entry.entry_index == entries[*index].entry_index)
        })
    } else {
        false
    };
    if digit_match {
        score += 1;
    }
    if family
        .iter()
        .filter(|e| e.format == "AP" && !e.positioned && e.width == 48 && e.height == 48)
        .count()
        >= 4
    {
        score += 1;
    }
    score
}

fn discover_state_images(
    entries: &[&IndexedImage],
    rect: Rect,
    tokens: &BTreeMap<String, String>,
    allowed: &[&str],
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> BTreeMap<String, SelectionAssetRef> {
    let mut out: BTreeMap<String, SelectionAssetRef> = BTreeMap::new();
    for &entry in entries {
        if entry.format != "AP-2" || entry.rect() != rect {
            continue;
        }
        let Some((state, _)) = strip_suffix_state_token(&entry.stem, tokens, allowed) else {
            push_diag(
                diagnostics,
                "warning",
                "selection.state_token_unmapped",
                format!(
                    "selection asset {:?} for {context} at {}x{}+{}+{} has no recognized state token suffix",
                    entry.name, rect.width, rect.height, rect.x, rect.y
                ),
            );
            continue;
        };
        if out.contains_key(&state) {
            push_diag(
                diagnostics,
                "warning",
                "selection.state_ambiguous",
                format!(
                    "multiple selection assets for {context} state {state:?} match rect {:?}; leaving that state unresolved",
                    rect
                ),
            );
            out.remove(&state);
        } else {
            out.insert(state, entry.asset_ref());
        }
    }
    out
}

fn resolve_card_role(
    game: &Game,
    role: &str,
    spec: Option<&PackCardSpec>,
    discovery: &BTreeMap<String, SelectionAssetRef>,
    tokens: &BTreeMap<String, String>,
    state_position: StatePosition,
    diagnostics: &mut Vec<Diagnostic>,
) -> SelectionStateImages {
    let mut out = SelectionStateImages::default();
    let mut attempted: BTreeSet<String> = BTreeSet::new();
    if let Some(spec) = spec {
        for state in ["on", "lock", "target", "click"] {
            if let Some(selector) = spec.states.get(state) {
                attempted.insert(state.to_string());
                if let Some(asset) = resolve_selector(
                    game,
                    selector,
                    diagnostics,
                    &format!("cards.{role}.states.{state}"),
                ) {
                    match state {
                        "on" => out.on = Some(asset),
                        "lock" => out.lock = Some(asset),
                        "target" => out.target = Some(asset),
                        "click" => out.click = Some(asset),
                        _ => {}
                    }
                }
            }
        }
        if let Some(stem) = &spec.stem {
            for state in ["on", "lock", "target", "click"] {
                if out.get(state).is_some() || attempted.contains(state) {
                    continue;
                }
                let Some(token) = tokens.get(state).filter(|token| !token.is_empty()) else {
                    continue;
                };
                attempted.insert(state.to_string());
                let selector = match state_position {
                    StatePosition::Suffix => format!("{stem}{token}"),
                    StatePosition::Prefix => format!("{token}{stem}"),
                };
                if let Some(asset) = resolve_selector(
                    game,
                    &selector,
                    diagnostics,
                    &format!("cards.{role}.stem+{state}"),
                ) {
                    match state {
                        "on" => out.on = Some(asset),
                        "lock" => out.lock = Some(asset),
                        "target" => out.target = Some(asset),
                        "click" => out.click = Some(asset),
                        _ => {}
                    }
                }
            }
        }
    }
    for state in ["on", "lock", "target", "click"] {
        if out.get(state).is_some() || attempted.contains(state) {
            continue;
        }
        if let Some(asset) = discovery.get(state) {
            match state {
                "on" => out.on = Some(asset.clone()),
                "lock" => out.lock = Some(asset.clone()),
                "target" => out.target = Some(asset.clone()),
                "click" => out.click = Some(asset.clone()),
                _ => {}
            }
        }
    }
    out
}

fn discover_paired_slot(
    entries: &[&IndexedImage],
    tokens: &BTreeMap<String, String>,
    diagnostics: &mut Vec<Diagnostic>,
) -> (
    Option<BTreeMap<String, SelectionAssetRef>>,
    Option<BTreeMap<String, SelectionAssetRef>>,
    Option<String>,
    Option<String>,
) {
    let rect = SELECTION_CARD_RECTS[6];
    let mut stems: BTreeMap<String, BTreeMap<String, SelectionAssetRef>> = BTreeMap::new();
    for &entry in entries {
        if entry.format != "AP-2" || entry.rect() != rect {
            continue;
        }
        let Some((state, stem)) =
            strip_suffix_state_token(&entry.stem, tokens, &["on", "lock", "target", "click"])
        else {
            push_diag(
                diagnostics,
                "warning",
                "selection.state_token_unmapped",
                format!(
                    "paired middle-slot asset {:?} has no recognized state token suffix",
                    entry.name
                ),
            );
            continue;
        };
        let state_map = stems.entry(stem).or_default();
        if state_map.contains_key(&state) {
            push_diag(
                diagnostics,
                "warning",
                "selection.state_ambiguous",
                format!(
                    "duplicate paired middle-slot state {state:?} for {entry:?}; ignoring duplicate",
                    entry = entry.name
                ),
            );
        } else {
            state_map.insert(state, entry.asset_ref());
        }
    }
    if stems.len() != 2 {
        if !stems.is_empty() {
            push_diag(
                diagnostics,
                "warning",
                "selection.paired_slot_ambiguous",
                format!(
                    "paired middle slot discovery expected two stems x 4 states, found {} stem(s); explicit title-pack selectors are required",
                    stems.len()
                ),
            );
        }
        return (None, None, None, None);
    }
    let mut list: Vec<(String, BTreeMap<String, SelectionAssetRef>)> = stems.into_iter().collect();
    list.sort_by(|a, b| a.0.cmp(&b.0));
    let (first, second) = (list.remove(0), list.remove(0));
    if second.0.starts_with(&first.0) && second.0.len() > first.0.len() {
        // Strict prefix extension: the longer stem is treated as pre-unlock.
        let (pre, unlocked) = (second, first);
        push_diag(
            diagnostics,
            "warning",
            "selection.paired_slot_order_unknown",
            format!(
                "paired middle-slot pre-unlock/unlocked order resolved by strict shared-prefix extension without explicit title-pack selector (pre={:?}, unlocked={:?})",
                pre.0, unlocked.0
            ),
        );
        (Some(pre.1), Some(unlocked.1), Some(pre.0), Some(unlocked.0))
    } else if first.0.starts_with(&second.0) && first.0.len() > second.0.len() {
        let (pre, unlocked) = (first, second);
        push_diag(
            diagnostics,
            "warning",
            "selection.paired_slot_order_unknown",
            format!(
                "paired middle-slot pre-unlock/unlocked order resolved by strict shared-prefix extension without explicit title-pack selector (pre={:?}, unlocked={:?})",
                pre.0, unlocked.0
            ),
        );
        (Some(pre.1), Some(unlocked.1), Some(pre.0), Some(unlocked.0))
    } else {
        push_diag(
            diagnostics,
            "warning",
            "selection.paired_slot_order_unresolved",
            format!(
                "paired middle-slot stems {:?} and {:?} are unrelated (no strict shared-prefix extension); leaving pre-unlock/unlocked roles unresolved for neutral presentation instead of guessing lexicographic order (explicit title-pack selectors required)",
                first.0, second.0
            ),
        );
        (None, None, None, None)
    }
}

fn icon_discovery<'a>(entries: &'a [IndexedImage], prefix: Option<&str>) -> Vec<&'a IndexedImage> {
    let mut out: Vec<&IndexedImage> = family_entries(entries, prefix)
        .into_iter()
        .filter(|e| e.format == "AP" && !e.positioned && e.width == 48 && e.height == 48)
        .collect();
    out.sort_by_key(|entry| entry.entry_index);
    out
}

fn decoded_i64_sel(inst: &Instruction, key: &str) -> Option<i64> {
    inst.decoded.get(key).and_then(Value::as_i64)
}

fn script_read_indices(inst: &Instruction) -> Vec<i32> {
    let mut out = Vec::new();
    let mut push = |value: Option<i64>| {
        if let Some(value) = value {
            if let Ok(index) = i32::try_from(value) {
                out.push(index);
            }
        }
    };
    match inst.opcode {
        0x01 | 0x0D => {
            if let Some(flags) = decoded_i64_sel(inst, "flags") {
                if flags & 0x02 != 0 {
                    push(decoded_i64_sel(inst, "a"));
                }
                if flags & 0x20 != 0 {
                    push(decoded_i64_sel(inst, "b"));
                }
            }
        }
        0x05 => {
            if decoded_i64_sel(inst, "mode").is_some_and(|mode| mode & 0x02 != 0) {
                push(decoded_i64_sel(inst, "frames"));
            }
        }
        0x0C => {
            if let Some(flags) = decoded_i64_sel(inst, "flags") {
                if flags & 0x02 != 0 {
                    push(decoded_i64_sel(inst, "script_files_index"));
                }
                if flags & 0x10 != 0 && flags & 0x40 != 0 {
                    push(decoded_i64_sel(inst, "extra"));
                }
            }
        }
        0x0E | 0x0F => push(decoded_i64_sel(inst, "var_index")),
        0x10 | 0x1A => {
            if decoded_i64_sel(inst, "flags").is_some_and(|flags| flags & 0x02 != 0) {
                push(decoded_i64_sel(inst, "target"));
            }
        }
        0x14 => {
            if decoded_i64_sel(inst, "flags").is_some_and(|flags| flags & 0x02 != 0) {
                push(decoded_i64_sel(inst, "program_id"));
            }
        }
        _ => {}
    }
    out
}

fn script_write_dest(inst: &Instruction) -> Option<i32> {
    if inst.opcode != 0x01 {
        return None;
    }
    decoded_i64_sel(inst, "dest_var").and_then(|value| i32::try_from(value).ok())
}

fn script_program14_driver(instructions: &[Instruction]) -> bool {
    instructions.iter().any(|inst| {
        inst.opcode == 0x14
            && decoded_i64_sel(inst, "flags").is_some_and(|flags| flags & 0x01 != 0)
            && decoded_i64_sel(inst, "program_id") == Some(14)
    })
}

fn script_result_branch_constants(
    instructions: &[Instruction],
    result_index: i32,
) -> Vec<i32> {
    let Some(call_pos) = instructions.iter().position(|inst| {
        inst.opcode == 0x14
            && decoded_i64_sel(inst, "flags").is_some_and(|flags| flags & 0x01 != 0)
            && decoded_i64_sel(inst, "program_id") == Some(14)
    }) else {
        return Vec::new();
    };
    let mut constants = BTreeSet::new();
    for inst in &instructions[call_pos + 1..] {
        if inst.opcode != 0x0D {
            continue;
        }
        let Some(flags) = decoded_i64_sel(inst, "flags") else {
            continue;
        };
        let Some(a) = decoded_i64_sel(inst, "a") else {
            continue;
        };
        let Some(b) = decoded_i64_sel(inst, "b") else {
            continue;
        };
        let a_is_var = flags & 0x02 != 0;
        let b_is_var = flags & 0x20 != 0;
        let constant = if a_is_var && !b_is_var && a == i64::from(result_index) {
            Some(b)
        } else if !a_is_var && b_is_var && b == i64::from(result_index) {
            Some(a)
        } else {
            None
        };
        if let Some(value) = constant {
            if (0..=31).contains(&value) {
                constants.insert(value as i32);
            }
        }
    }
    constants.into_iter().collect()
}

fn collect_script_instructions(game: &Game) -> Vec<(String, Vec<Instruction>)> {
    let mut scripts = Vec::new();
    for source in &game.archive_sources {
        for entry in &source.archive.entries {
            if !entry.name.to_lowercase().ends_with(".scr") {
                continue;
            }
            let extracted;
            let stored;
            let data: &[u8] = if entry.compressed() {
                let mut local_diags = Vec::new();
                match source.archive.extract_entry(
                    entry.index,
                    game.params.picture_key(),
                    &mut local_diags,
                    64 * 1024 * 1024,
                ) {
                    Ok(bytes) => {
                        extracted = bytes;
                        &extracted
                    }
                    Err(_) => continue,
                }
            } else {
                let Ok(raw) = entry.read() else {
                    continue;
                };
                stored = raw;
                &stored
            };
            if let Ok(script) = parse_script_with_text_config(data, &game.text_config) {
                scripts.push((entry.name.clone(), script.instructions));
            }
        }
    }
    scripts.sort_by(|a, b| a.0.cmp(&b.0));
    scripts
}

fn resolve_advisory(game: &Game, diagnostics: &mut Vec<Diagnostic>) -> SelectionAdvisory {
    let scripts = collect_script_instructions(game);
    let mut reads_global: BTreeSet<i32> = BTreeSet::new();
    for (_, instructions) in &scripts {
        for inst in instructions {
            reads_global.extend(script_read_indices(inst));
        }
    }
    let title_specific_start = game.variable_layout.generic_end.saturating_add(1) as i32;
    let result_index = ScriptVariable::CallResult.index(&game.variable_layout) as i32;
    let mut driver_scripts: BTreeSet<String> = BTreeSet::new();
    let mut candidates: BTreeSet<i32> = BTreeSet::new();
    let mut result_constants: BTreeSet<i32> = BTreeSet::new();
    for (name, instructions) in &scripts {
        if !script_program14_driver(instructions) {
            continue;
        }
        driver_scripts.insert(name.clone());
        result_constants.extend(script_result_branch_constants(instructions, result_index));
        let mut writes: BTreeMap<i32, usize> = BTreeMap::new();
        for inst in instructions {
            if let Some(dest) = script_write_dest(inst) {
                *writes.entry(dest).or_insert(0) += 1;
            }
        }
        for (index, count) in writes {
            if index >= title_specific_start && count >= 2 && !reads_global.contains(&index) {
                candidates.insert(index);
            }
        }
    }
    let advisory = SelectionAdvisory {
        program_driver_scripts: driver_scripts.iter().cloned().collect(),
        candidate_variable_indices: candidates.iter().copied().collect(),
        result_branch_constants: result_constants.iter().copied().collect(),
        role_binding_applied: false,
        last_n_suffix_heuristic_applied: false,
        notes: if candidates.is_empty() {
            Vec::new()
        } else {
            vec![
                "Candidate variables are write-only, repeatedly-written title-specific script indices near program call 14; role labels, card order, char/main pairing and appearance-flag identity are NOT inferred and these candidates are NOT bound to locks or visibility.".into(),
                "No fixed suffix/last-N variable table offset heuristic is applied; supply a title pack for exact role mappings.".into(),
            ]
        },
    };
    if !advisory.program_driver_scripts.is_empty() {
        let candidate_list = if advisory.candidate_variable_indices.is_empty() {
            "none".to_string()
        } else {
            advisory
                .candidate_variable_indices
                .iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        let constants = if advisory.result_branch_constants.is_empty() {
            "none".to_string()
        } else {
            advisory
                .result_branch_constants
                .iter()
                .map(i32::to_string)
                .collect::<Vec<_>>()
                .join(", ")
        };
        push_diag(
            diagnostics,
            "info",
            "selection.script_candidates_advisory",
            format!(
                "advisory only: program call 14 driver script(s) [{}] expose write-only repeatedly-written title-variable candidate indices [{}] and result-branch constants [{}]; no appearance/event/card role, pairing, card order or lock/visibility binding was inferred or applied, and no last-N/suffix variable table heuristic was used (title pack required for exact locks)",
                advisory.program_driver_scripts.join(", "),
                candidate_list,
                constants
            ),
        );
    }
    advisory
}

fn resolve_roles(
    game: &Game,
    pack: &SelectionPack,
    diagnostics: &mut Vec<Diagnostic>,
) -> SelectionRoles {
    let standard_index = |variable: ScriptVariable| variable.index(&game.variable_layout) as i32;
    let mut roles = SelectionRoles::default();
    let mut missing = Vec::new();
    roles.result = if let Some(index) = pack.variables.result {
        index
    } else {
        let index = standard_index(ScriptVariable::CallResult);
        push_diag(
            diagnostics,
            "info",
            "selection.result_variable_defaulted",
            format!(
                "selection pack omitted variables.result; using engine default result variable index {index} (call result)"
            ),
        );
        index
    };
    roles.time = if let Some(index) = pack.variables.time {
        index
    } else {
        let index = standard_index(ScriptVariable::Time);
        missing.push("variables.time".to_string());
        index
    };
    roles.date = if let Some(index) = pack.variables.date {
        index
    } else {
        let index = standard_index(ScriptVariable::Date);
        missing.push("variables.date".to_string());
        index
    };
    roles.month = pack
        .variables
        .month
        .or_else(|| Some(standard_index(ScriptVariable::Month)));
    roles.appearance_flag = pack.variables.appearance_flag;
    if roles.appearance_flag.is_none() {
        missing.push("variables.appearance_flag".to_string());
    }
    for page in 0..4 {
        roles.branch_cards[page] = pack.variables.branch_cards[page].clone();
        if roles.branch_cards[page].char_event_type.is_none() {
            missing.push(format!("variables.branch_cards[{page}].char_event_type"));
        }
        if roles.branch_cards[page].main_event_type.is_none() {
            missing.push(format!("variables.branch_cards[{page}].main_event_type"));
        }
    }
    roles.extra_card_event_type = pack.variables.extra_card_event_type;
    if roles.extra_card_event_type.is_none() {
        missing.push("variables.extra_card_event_type".to_string());
    }
    roles.direct_bottom_left = pack.variables.direct_bottom_left;
    if roles.direct_bottom_left.is_none() {
        missing.push("variables.direct_card_event_types.bottom_left".to_string());
    }
    roles.direct_bottom_middle_pair = pack.variables.direct_bottom_middle_pair;
    if roles.direct_bottom_middle_pair.is_none() {
        missing.push("variables.direct_card_event_types.bottom_middle_pair".to_string());
    }
    roles.direct_bottom_right = pack.variables.direct_bottom_right;
    if roles.direct_bottom_right.is_none() {
        missing.push("variables.direct_card_event_types.bottom_right".to_string());
    }
    roles.explore_event_type = pack.variables.explore_event_type;
    if roles.explore_event_type.is_none() {
        missing.push("variables.explore_event_type".to_string());
    }
    roles.missing_roles = missing.clone();
    if !missing.is_empty() {
        push_diag(
            diagnostics,
            "warning",
            "selection.variables_partial_defaults",
            format!(
                "selection pack omitted title-specific variable role(s) [{}]; omitted visibility roles use permissive generic fallback (extra/direct/paired/explore cards and branch buttons enabled when missing, branch cards enabled when both event roles are missing and the supplied side exact when one is provided, equality/value-dependent icons hidden, every undetermined control enabled and the title's locks removed by the neutral fallback), omitted appearance_flag defaults to 0 (pre-unlock/locked-era visible), and time/date use engine layout defaults",
                missing.join(", ")
            ),
        );
    }
    roles
}

fn resolve_assets(
    game: &Game,
    pack: &SelectionPack,
    diagnostics: &mut Vec<Diagnostic>,
) -> (Option<String>, SelectionAssets) {
    let vrm_archive_index = find_vrm_archive(game);
    let entries = index_selection_images(game, diagnostics);
    if vrm_archive_index.is_none() {
        push_diag(
            diagnostics,
            "warning",
            "selection.vrm_archive_missing",
            "no vrm arc archive is installed; deterministic status-13 selection asset discovery is unavailable",
        );
    }
    let mut assets = SelectionAssets::default();
    let selection_assets = &pack.assets.selection;

    let digit_sets = digit_anchor_sets(&entries);
    let mut selected_digit_set: Option<DigitAnchorSet> = None;
    let family_prefix: Option<String> = if let Some(prefix) = selection_assets
        .family_prefix
        .as_ref()
        .filter(|p| !p.is_empty())
    {
        let normalized_prefix = normalize_width_text(prefix);
        let matching: Vec<&DigitAnchorSet> = digit_sets
            .iter()
            .filter(|set| normalize_width_text(&set.prefix) == normalized_prefix)
            .collect();
        if matching.len() == 1 {
            selected_digit_set = Some(matching[0].clone());
        } else if matching.len() > 1 {
            let mut scored: Vec<(usize, &DigitAnchorSet)> = matching
                .iter()
                .map(|set| {
                    (
                        family_signature_score(&set.prefix, Some(set), &entries),
                        *set,
                    )
                })
                .collect();
            scored.sort_by(|a, b| {
                b.0.cmp(&a.0)
                    .then_with(|| a.1.prefix.cmp(&b.1.prefix))
                    .then_with(|| a.1.width.cmp(&b.1.width))
                    .then_with(|| a.1.height.cmp(&b.1.height))
            });
            if scored.len() == 1 || scored[0].0 > scored[1].0 {
                selected_digit_set = Some(scored.remove(0).1.clone());
            }
        }
        Some(prefix.clone())
    } else if digit_sets.len() == 1 {
        selected_digit_set = Some(digit_sets[0].clone());
        Some(digit_sets[0].prefix.clone())
    } else if digit_sets.len() > 1 {
        let mut scored: Vec<(usize, &DigitAnchorSet)> = digit_sets
            .iter()
            .map(|set| {
                (
                    family_signature_score(&set.prefix, Some(set), &entries),
                    set,
                )
            })
            .collect();
        scored.sort_by(|a, b| {
            b.0.cmp(&a.0)
                .then_with(|| a.1.prefix.cmp(&b.1.prefix))
                .then_with(|| a.1.width.cmp(&b.1.width))
                .then_with(|| a.1.height.cmp(&b.1.height))
        });
        let top = scored[0].0;
        let top_count = scored.iter().filter(|(score, _)| *score == top).count();
        if top_count == 1 && top > 0 {
            let set = scored.remove(0).1.clone();
            let prefix = set.prefix.clone();
            selected_digit_set = Some(set);
            Some(prefix)
        } else {
            push_diag(
                diagnostics,
                "warning",
                "selection.family_ambiguous",
                format!(
                    "multiple selection family digit anchors exist ({}); no unique highest family signature score; explicit assets.selection.family_prefix or selectors are required",
                    digit_sets.len()
                ),
            );
            None
        }
    } else {
        push_diag(
            diagnostics,
            "warning",
            "selection.family_digit_anchor_missing",
            "no unique consistent-format digit anchor set (prefix + trailing digit suffix 0..9 of any AP/image size) was found in vrm arc; using geometry-only matching plus explicit title-pack selectors where supplied",
        );
        None
    };
    let prefix_ref = family_prefix.as_deref();
    let family = family_entries(&entries, prefix_ref);

    let selection_tokens = selection_token_map(pack);
    let mut base_ap2_entry_index: Option<usize> = None;
    // Base: explicit pack > family BMP 1280x720 > family AP-2 1280x720 not
    // part of the four-background branch set > unresolved.
    if let Some(selector) = selection_assets.base.as_ref() {
        assets.base = resolve_selector(game, selector, diagnostics, "selection.base");
    } else {
        let bmp_candidates: Vec<&IndexedImage> = family
            .iter()
            .copied()
            .filter(|e| e.format == "BMP" && e.width == 1280 && e.height == 720)
            .collect();
        if bmp_candidates.len() == 1 {
            assets.base = Some(bmp_candidates[0].asset_ref());
        } else if bmp_candidates.len() > 1 {
            push_diag(
                diagnostics,
                "warning",
                "selection.base_ambiguous",
                format!(
                    "multiple family BMP 1280x720 entries match selection base ({}); explicit title-pack selector required",
                    bmp_candidates.len()
                ),
            );
        } else {
            let fullscreen_ap2: Vec<&IndexedImage> = family
                .iter()
                .copied()
                .filter(|e| e.format == "AP-2" && e.rect() == FULLSCREEN_BASE)
                .collect();
            if fullscreen_ap2.len() == 1 {
                assets.base = Some(fullscreen_ap2[0].asset_ref());
                base_ap2_entry_index = Some(fullscreen_ap2[0].entry_index);
            } else if fullscreen_ap2.len() == 5 {
                // Four branch backgrounds + one selection base: choose the
                // candidate least related (longest shared stem token) to the
                // branch card stems; ties remain ambiguous.
                let top_slots = [
                    SELECTION_CARD_RECTS[0],
                    SELECTION_CARD_RECTS[1],
                    SELECTION_CARD_RECTS[3],
                    SELECTION_CARD_RECTS[4],
                ];
                let mut card_stems: Vec<String> = Vec::new();
                for rect in top_slots {
                    for &entry in &family {
                        if entry.format == "AP-2" && entry.rect() == rect {
                            if let Some((_, stem)) = strip_suffix_state_token(
                                entry.stem.as_str(),
                                &selection_tokens,
                                &["on", "lock", "target", "click"],
                            ) {
                                if !card_stems.contains(&stem) {
                                    card_stems.push(stem);
                                }
                            }
                        }
                    }
                }
                let token_weights = card_stem_token_weights(&card_stems);
                let card_token_sets: Vec<BTreeSet<String>> =
                    card_stems.iter().map(|stem| stem_tokens(stem)).collect();
                let mut ranked: Vec<(usize, String, usize)> = fullscreen_ap2
                    .iter()
                    .map(|entry| {
                        let candidate_tokens = stem_tokens(&entry.stem);
                        let best = card_token_sets
                            .iter()
                            .map(|card_tokens| {
                                weighted_shared_token_score(
                                    &candidate_tokens,
                                    card_tokens,
                                    &token_weights,
                                )
                            })
                            .max()
                            .unwrap_or(0);
                        (best, entry.name.clone(), entry.entry_index)
                    })
                    .collect();
                ranked.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));
                let min_score = ranked[0].0;
                let min_count = ranked
                    .iter()
                    .filter(|(score, _, _)| *score == min_score)
                    .count();
                if min_count == 1 {
                    let entry_index = ranked[0].2;
                    if let Some(entry) = fullscreen_ap2
                        .iter()
                        .find(|entry| entry.entry_index == entry_index)
                    {
                        assets.base = Some(entry.asset_ref());
                        base_ap2_entry_index = Some(entry_index);
                    }
                } else {
                    push_diag(
                        diagnostics,
                        "warning",
                        "selection.base_ambiguous",
                        format!(
                            "five family AP-2 1280x720 entries (4 backgrounds + base) have tied background-token scores ({min_score}); explicit title-pack base selector required"
                        ),
                    );
                }
            } else if fullscreen_ap2.len() > 1 {
                push_diag(
                    diagnostics,
                    "warning",
                    "selection.base_ambiguous",
                    format!(
                        "multiple family AP-2 1280x720 entries match selection base fallback ({}) with no BMP base; explicit title-pack selector required",
                        fullscreen_ap2.len()
                    ),
                );
            }
        }
    }

    // Underlay (shared 1280x30 @ (0,690) geometry).
    let underlay_selector = selection_assets.underlay.as_ref().or(pack
        .assets
        .command_strip
        .underlay
        .as_ref());
    if let Some(selector) = underlay_selector {
        assets.underlay = resolve_selector(game, selector, diagnostics, "selection.underlay");
    } else {
        let family_matches: Vec<&IndexedImage> = family
            .iter()
            .copied()
            .filter(|e| e.format == "AP-2" && e.rect() == SELECTION_COMMAND_UNDERLAY_RECT)
            .collect();
        let candidates = if family_matches.is_empty() {
            entries
                .iter()
                .filter(|e| e.format == "AP-2" && e.rect() == SELECTION_COMMAND_UNDERLAY_RECT)
                .collect::<Vec<_>>()
        } else {
            family_matches
        };
        if candidates.len() == 1 {
            assets.underlay = Some(candidates[0].asset_ref());
        } else if candidates.len() > 1 {
            push_diag(
                diagnostics,
                "warning",
                "selection.underlay_ambiguous",
                format!(
                    "multiple AP-2 1280x30 @(0,690) underlay candidates ({}) require an explicit selector",
                    candidates.len()
                ),
            );
        }
    }

    let mut card_stems: BTreeMap<String, String> = BTreeMap::new();

    // Paired middle slot discovery is shared by its two role variants. Skip
    // the heuristic when the pack explicitly supplies both variants.
    let pre_explicit = selection_assets
        .cards
        .get("bottom_middle_pre_unlock")
        .is_some_and(|spec| spec.stem.is_some() || !spec.states.is_empty());
    let unlocked_explicit = selection_assets
        .cards
        .get("bottom_middle_unlocked")
        .is_some_and(|spec| spec.stem.is_some() || !spec.states.is_empty());
    let paired_discovery = if pre_explicit && unlocked_explicit {
        (None, None, None, None)
    } else {
        discover_paired_slot(&family, &selection_tokens, diagnostics)
    };

    for (index, role) in SELECTION_CARD_ROLE_KEYS.iter().enumerate() {
        let rect = SELECTION_CARD_RECTS[index];
        let spec = selection_assets.cards.get(*role);
        let (discovery_map, discovered_stem): (
            BTreeMap<String, SelectionAssetRef>,
            Option<String>,
        ) = if *role == "bottom_middle_pre_unlock" {
            let map = paired_discovery.0.clone().unwrap_or_default();
            (map, paired_discovery.2.clone())
        } else if *role == "bottom_middle_unlocked" {
            let map = paired_discovery.1.clone().unwrap_or_default();
            (map, paired_discovery.3.clone())
        } else {
            let mut stem_for_role = None;
            let map = discover_state_images(
                &family,
                rect,
                &selection_tokens,
                &["on", "lock", "target", "click"],
                diagnostics,
                role,
            );
            if let Some(asset) = map.get("on").or_else(|| map.values().next()) {
                if let SelectionAssetRef::Archive { entry_name, .. } = asset {
                    let entry_stem_name = entry_stem(entry_name);
                    for state in ["on", "lock", "target", "click"] {
                        if let Some(token) = selection_tokens.get(state) {
                            if entry_stem_name.ends_with(token)
                                && entry_stem_name.len() > token.len()
                            {
                                stem_for_role = Some(
                                    entry_stem_name[..entry_stem_name.len() - token.len()]
                                        .to_string(),
                                );
                                break;
                            }
                        }
                    }
                }
            }
            (map, stem_for_role)
        };
        let states = resolve_card_role(
            game,
            role,
            spec,
            &discovery_map,
            &selection_tokens,
            selection_assets.state_position,
            diagnostics,
        );
        if states.on.is_none()
            && states.lock.is_none()
            && states.target.is_none()
            && states.click.is_none()
        {
            push_diag(
                diagnostics,
                "warning",
                "selection.role_unresolved",
                format!(
                    "selection card/action role {role:?} could not be resolved from title pack or archive discovery"
                ),
            );
        }
        let stem = spec.and_then(|s| s.stem.clone()).or(discovered_stem);
        if let Some(stem) = stem {
            card_stems.insert((*role).to_string(), stem);
        }
        assets.cards.insert((*role).to_string(), states);
    }

    // Branch buttons.
    for (index, role) in SELECTION_BRANCH_BUTTON_KEYS.iter().enumerate() {
        let rect = SELECTION_BRANCH_BUTTON_RECTS[index];
        let spec = selection_assets.branch_buttons.get(*role);
        let discovery = discover_state_images(
            &family,
            rect,
            &selection_tokens,
            &["on", "target", "click"],
            diagnostics,
            role,
        );
        let button_spec = spec.map(|button| PackCardSpec {
            stem: None,
            states: button.states.clone(),
        });
        let states = resolve_card_role(
            game,
            role,
            button_spec.as_ref(),
            &discovery,
            &selection_tokens,
            selection_assets.state_position,
            diagnostics,
        );
        if states.on.is_none() && states.target.is_none() && states.click.is_none() {
            push_diag(
                diagnostics,
                "warning",
                "selection.role_unresolved",
                format!("selection branch button role {role:?} could not be resolved"),
            );
        }
        assets.branch_buttons.insert((*role).to_string(), states);
    }

    // Branch backgrounds (4 full-screen family AP-2 entries; pack supplies
    // page order, fallback uses longest shared token with the page's card stem
    // and lexicographic entry-name tie-break).
    let explicit_backgrounds = selection_assets.branch_backgrounds.clone();
    let explicit_base_entry = assets.base.as_ref().and_then(|asset| match asset {
        SelectionAssetRef::Archive { entry_index, .. } => Some(*entry_index),
        _ => None,
    });
    let exclude_base_entry = base_ap2_entry_index
        .or(explicit_base_entry)
        .filter(|entry_index| {
            family.iter().any(|e| {
                e.entry_index == *entry_index && e.format == "AP-2" && e.rect() == FULLSCREEN_BASE
            })
        });
    let bg_candidates: Vec<&IndexedImage> = family
        .iter()
        .copied()
        .filter(|e| {
            e.format == "AP-2"
                && e.rect() == FULLSCREEN_BASE
                && Some(e.entry_index) != exclude_base_entry
        })
        .collect();
    let mut resolved_backgrounds: [Option<SelectionAssetRef>; 4] = [None, None, None, None];
    for page in 0..4 {
        if let Some(selector) = explicit_backgrounds[page].as_ref() {
            resolved_backgrounds[page] = resolve_selector(
                game,
                selector,
                diagnostics,
                &format!("branch_backgrounds[{page}]"),
            );
        }
    }
    let explicit_bg_used: BTreeSet<(usize, usize)> = resolved_backgrounds
        .iter()
        .filter_map(|asset| asset.as_ref().and_then(asset_archive_identity))
        .collect();
    let mut heuristic_bgs: [Option<SelectionAssetRef>; 4] = [None, None, None, None];
    let missing_bg_pages: Vec<usize> = (0..4)
        .filter(|page| explicit_backgrounds[*page].is_none())
        .collect();
    if !missing_bg_pages.is_empty() {
        let heuristic_candidates: Vec<&IndexedImage> = bg_candidates
            .iter()
            .copied()
            .filter(|e| !explicit_bg_used.contains(&(e.archive_index, e.entry_index)))
            .collect();
        if heuristic_candidates.len() >= missing_bg_pages.len() {
            let page_card_roles = ["top_0", "top_1", "top_3", "top_4"];
            let card_stems_by_page: Vec<String> = page_card_roles
                .iter()
                .map(|role| card_stems.get(*role).cloned().unwrap_or_default())
                .collect();
            let token_weights = card_stem_token_weights(&card_stems_by_page);
            let ngram_weights = card_stem_ngram_weights(&card_stems_by_page);
            let card_token_sets: Vec<BTreeSet<String>> = card_stems_by_page
                .iter()
                .map(|stem| stem_tokens(stem))
                .collect();
            let scores: Vec<Vec<usize>> = missing_bg_pages
                .iter()
                .map(|&page| {
                    heuristic_candidates
                        .iter()
                        .map(|bg| {
                            let bg_tokens = stem_tokens(&bg.stem);
                            let token_score = weighted_shared_token_score(
                                &bg_tokens,
                                &card_token_sets[page],
                                &token_weights,
                            );
                            let affinity_score = normalized_ngram_affinity_score(
                                &bg.stem,
                                &card_stems_by_page[page],
                                &ngram_weights,
                            );
                            token_score * 4 + affinity_score
                        })
                        .collect()
                })
                .collect();
            if let Some(assignment) = best_deterministic_background_assignment(
                missing_bg_pages.len(),
                &heuristic_candidates,
                &scores,
            ) {
                let require_distinctive = explicit_bg_used.is_empty();
                let mut assigned_any = false;
                for (position, &page) in missing_bg_pages.iter().enumerate() {
                    let score = scores[position][assignment[position]];
                    if require_distinctive && score == 0 {
                        continue;
                    }
                    heuristic_bgs[page] =
                        Some(heuristic_candidates[assignment[position]].asset_ref());
                    assigned_any = true;
                }
                if assigned_any {
                    push_diag(
                        diagnostics,
                        "warning",
                        "selection.branch_background_order_unknown",
                        "branch background page order was inferred by normalized distinctive shared stem-token/substring affinity with card stems and lexicographic entry-name tie-break (archive order is not guaranteed to equal page order); explicit assets.selection.branch_backgrounds selectors are recommended",
                    );
                }
                let unresolved_pages: Vec<usize> = missing_bg_pages
                    .iter()
                    .copied()
                    .filter(|page| heuristic_bgs[*page].is_none())
                    .collect();
                if !unresolved_pages.is_empty() {
                    push_diag(
                        diagnostics,
                        "warning",
                        "selection.branch_backgrounds_unresolved",
                        format!(
                            "branch background page(s) {:?} have no distinctive shared stem token/substring with their card stems; left unresolved instead of assigning arbitrary art (explicit assets.selection.branch_backgrounds selectors required)",
                            unresolved_pages
                        ),
                    );
                }
            } else {
                push_diag(
                    diagnostics,
                    "warning",
                    "selection.branch_backgrounds_unresolved",
                    format!(
                        "could not deterministically assign {} usable branch background candidate(s) to {} missing page selector(s); explicit title-pack selectors are required for unresolved pages",
                        heuristic_candidates.len(),
                        missing_bg_pages.len()
                    ),
                );
            }
        } else {
            push_diag(
                diagnostics,
                "warning",
                "selection.branch_backgrounds_unresolved",
                format!(
                    "expected 4 family AP-2 1280x720 branch backgrounds, found {} usable candidate(s) for {} missing page selector(s); explicit title-pack selectors are required for unresolved pages",
                    heuristic_candidates.len(),
                    missing_bg_pages.len()
                ),
            );
        }
    }
    for page in 0..4 {
        if let Some(asset) = resolved_backgrounds[page].clone() {
            assets.branch_backgrounds[page] = Some(asset);
        } else if explicit_backgrounds[page].is_none() {
            assets.branch_backgrounds[page] = heuristic_bgs[page].clone();
        } else {
            assets.branch_backgrounds[page] = None;
        }
    }

    // Time overlays: pack time_overlays[0..2], else geometry-sorted fallback.
    let explicit_time = selection_assets.time_overlays.clone();
    let mut time_candidates: Vec<&IndexedImage> = family
        .iter()
        .copied()
        .filter(|e| e.format == "AP-2" && SELECTION_TIME_RECTS.contains(&e.rect()))
        .collect();
    time_candidates.sort_by(|a, b| {
        (a.width, a.height, a.origin_x, a.origin_y)
            .cmp(&(b.width, b.height, b.origin_x, b.origin_y))
    });
    let any_explicit_time = explicit_time.iter().any(|v| v.is_some());
    let any_missing_time = explicit_time.iter().any(|v| v.is_none());
    let mut resolved_time: [Option<SelectionAssetRef>; 3] = [None, None, None];
    let mut time_used: BTreeSet<(usize, usize)> = BTreeSet::new();
    for index in 0..3 {
        if let Some(selector) = explicit_time[index].as_ref() {
            resolved_time[index] = resolve_selector(
                game,
                selector,
                diagnostics,
                &format!("time_overlays[{index}]"),
            );
            if let Some(identity) = resolved_time[index]
                .as_ref()
                .and_then(asset_archive_identity)
            {
                time_used.insert(identity);
            }
        }
    }
    let time_rects_unique: BTreeSet<(i32, i32, i32, i32)> = time_candidates
        .iter()
        .map(|entry| {
            let rect = entry.rect();
            (rect.x, rect.y, rect.width, rect.height)
        })
        .collect();
    let expected_time_rects: BTreeSet<(i32, i32, i32, i32)> = SELECTION_TIME_RECTS
        .iter()
        .map(|r| (r.x, r.y, r.width, r.height))
        .collect();
    let known_time_shape =
        time_candidates.len() == 3 && time_rects_unique == expected_time_rects;
    if !any_explicit_time {
        if known_time_shape {
            for (index, rect) in SELECTION_TIME_RECTS.iter().enumerate() {
                if let Some(entry) = time_candidates.iter().find(|e| e.rect() == *rect) {
                    resolved_time[index] = Some(entry.asset_ref());
                }
            }
            push_diag(
                diagnostics,
                "warning",
                "selection.time_overlay_order_unknown",
                "time overlay semantic order 0/1/2 was resolved by deterministic (width,height,x,y) ascending fallback; explicit assets.selection.time_overlays selectors are recommended when time role order matters",
            );
        } else {
            push_diag(
                diagnostics,
                "warning",
                "selection.time_overlay_geometry_unknown",
                format!(
                    "found {} time-overlay candidate(s) with {} distinct known geometry rect(s), not the expected 3-rect shape; no overlays were assigned by geometry guess (explicit assets.selection.time_overlays selectors required)",
                    time_candidates.len(),
                    time_rects_unique.len()
                ),
            );
        }
    } else if any_missing_time {
        if known_time_shape {
            let remaining_time: Vec<&IndexedImage> = time_candidates
                .iter()
                .copied()
                .filter(|entry| !time_used.contains(&(entry.archive_index, entry.entry_index)))
                .collect();
            let mut next_candidate = 0usize;
            let mut heuristic_used = false;
            for index in 0..3 {
                if explicit_time[index].is_some() {
                    continue;
                }
                if let Some(candidate) = remaining_time.get(next_candidate) {
                    next_candidate += 1;
                    resolved_time[index] = Some(candidate.asset_ref());
                    heuristic_used = true;
                }
            }
            if heuristic_used {
                push_diag(
                    diagnostics,
                    "warning",
                    "selection.time_overlay_order_unknown",
                    "time overlay semantic order 0/1/2 was resolved by deterministic (width,height,x,y) ascending fallback; explicit assets.selection.time_overlays selectors are recommended when time role order matters",
                );
            }
        } else {
            push_diag(
                diagnostics,
                "warning",
                "selection.time_overlay_geometry_unknown",
                format!(
                    "found {} time-overlay candidate(s) with {} distinct known geometry rect(s), not the expected 3-rect shape; missing time roles were left unresolved (explicit assets.selection.time_overlays selectors required)",
                    time_candidates.len(),
                    time_rects_unique.len()
                ),
            );
        }
    }
    for index in 0..3 {
        assets.time_overlays[index] = resolved_time[index].clone();
        if assets.time_overlays[index].is_none() {
            push_diag(
                diagnostics,
                "warning",
                "selection.time_overlay_unresolved",
                format!("time overlay role {index} could not be resolved"),
            );
        }
    }

    // Date digits: explicit array, else trailing-digit anchor set of any
    // consistent format/size chosen above (fullwidth digits normalize to ASCII).
    for digit in 0..10 {
        if let Some(selector) = selection_assets.date_digits[digit].as_ref() {
            assets.date_digits[digit] = resolve_selector(
                game,
                selector,
                diagnostics,
                &format!("date_digits[{digit}]"),
            );
        } else if let Some(entry) = selected_digit_set
            .as_ref()
            .and_then(|set| set.digits.get(&digit))
            .and_then(|index| entries.get(*index))
        {
            assets.date_digits[digit] = Some(entry.asset_ref());
        } else {
            push_diag(
                diagnostics,
                "warning",
                "selection.date_digit_unresolved",
                format!(
                    "date digit {digit} could not be resolved from anchor digit suffix or title-pack date_digits selector"
                ),
            );
        }
    }

    // Icons: explicit role selectors > deterministic archive-index order for
    // still-missing roles, skipping entries already claimed by explicit roles.
    assets.icon_roles_explicit = !selection_assets.main_icons.is_empty()
        || !selection_assets.branch_icons.is_empty();
    let discovered_icons = icon_discovery(&entries, prefix_ref);
    let mut other_size_icons: BTreeMap<(u32, u32), usize> = BTreeMap::new();
    for entry in &family {
        if entry.format != "AP" || entry.positioned || (entry.width == 48 && entry.height == 48) {
            continue;
        }
        if let Some(set) = selected_digit_set.as_ref() {
            if entry.format == set.format && entry.width == set.width && entry.height == set.height {
                continue;
            }
        }
        *other_size_icons
            .entry((entry.width, entry.height))
            .or_insert(0) += 1;
    }
    for ((width, height), count) in other_size_icons {
        if count >= 4 {
            push_diag(
                diagnostics,
                "warning",
                "selection.icons_size_unknown",
                format!(
                    "found {count} family legacy AP icon candidates at {width}x{height}; semantic event-icon roles are not inferred from arbitrary sizes/archive order (left unresolved; explicit main_icons/branch_icons selector pack required)"
                ),
            );
        }
    }
    for (role, item) in selection_assets.main_icons.iter() {
        if let Some(asset) =
            resolve_selector(game, item, diagnostics, &format!("main_icons.{role}"))
        {
            assets.main_icons.insert(role.clone(), asset);
        }
    }
    let used_icon_identities: BTreeSet<(usize, usize)> = assets
        .main_icons
        .values()
        .filter_map(asset_archive_identity)
        .collect();
    let available_icons: Vec<&IndexedImage> = discovered_icons
        .iter()
        .copied()
        .filter(|entry| !used_icon_identities.contains(&(entry.archive_index, entry.entry_index)))
        .collect();
    let missing_icon_roles: Vec<&str> = SELECTION_MAIN_ICON_KEYS
        .iter()
        .copied()
        .filter(|role| !assets.main_icons.contains_key(*role))
        .collect();
    let resolved_by_order: Vec<(String, SelectionAssetRef)> = missing_icon_roles
        .into_iter()
        .zip(available_icons)
        .map(|(role, entry)| (role.to_string(), entry.asset_ref()))
        .collect();
    let main_icon_role_resolved_by_order = !resolved_by_order.is_empty();
    for (role, asset) in resolved_by_order {
        assets.main_icons.insert(role, asset);
    }
    if discovered_icons.len() > 4 {
        push_diag(
            diagnostics,
            "warning",
            "selection.icons_ambiguous",
            format!(
                "found {} family legacy AP 48x48 icon candidates; deterministic archive-index order was used for missing roles, explicit main_icons selectors are recommended",
                discovered_icons.len()
            ),
        );
    }
    if main_icon_role_resolved_by_order {
        push_diag(
            diagnostics,
            "warning",
            "selection.icons_order_unknown",
            "advisory archive-index-order icon fallback metadata only: semantic main icon roles are NOT claimed without explicit title-pack main_icons selectors; pack-less rendering keeps these icon roles hidden/neutral (title-pack mapping required for exact artwork)",
        );
    }
    for role in SELECTION_MAIN_ICON_KEYS {
        if !assets.main_icons.contains_key(role) {
            push_diag(
                diagnostics,
                "warning",
                "selection.main_icon_unresolved",
                format!("main icon role {role:?} could not be resolved"),
            );
        }
    }
    let branch_icon_defaults = [
        ("info_normal", "normal_event"),
        ("info_h", "h_event"),
        ("meeting_normal", "normal_event"),
        ("meeting_h", "h_event"),
        ("meeting_individual_route", "individual_route"),
    ];
    for (branch_role, main_role) in branch_icon_defaults {
        if let Some(selector) = selection_assets.branch_icons.get(branch_role) {
            if let Some(asset) = resolve_selector(
                game,
                selector,
                diagnostics,
                &format!("branch_icons.{branch_role}"),
            ) {
                assets.branch_icons.insert(branch_role.to_string(), asset);
            }
        } else if let Some(asset) = assets.main_icons.get(main_role) {
            assets
                .branch_icons
                .insert(branch_role.to_string(), asset.clone());
        } else {
            push_diag(
                diagnostics,
                "warning",
                "selection.branch_icon_unresolved",
                format!(
                    "branch icon role {branch_role:?} could not be resolved (no explicit selector and main icon role {main_role:?} unresolved)"
                ),
            );
        }
    }

    // Command strip buttons: explicit per-state selectors > discovery around
    // y=690 using token vocabulary and slot geometry; hide assets ignored.
    let buttons = resolve_command_strip_button_assets(game, pack, &entries, diagnostics);
    assets.command_strip = SelectionCommandStripAssets {
        underlay: assets.underlay.clone(),
        buttons,
    };

    (family_prefix, assets)
}

const CANONICAL_COMMAND_STATES_BY_LENGTH: [&str; 9] = [
    "play_off", "click2", "target", "range", "click", "play", "on2", "off", "on",
];

fn stem_contains_bounded_key(stem: &str, key: &str) -> bool {
    if key.is_empty() {
        return false;
    }
    let lower = stem.to_ascii_lowercase();
    let key = key.to_ascii_lowercase();
    let mut from = 0usize;
    while let Some(rel) = lower[from..].find(&key) {
        let start = from + rel;
        let end = start + key.len();
        let before_ok = start == 0
            || !lower[..start]
                .chars()
                .next_back()
                .map(|c| c.is_alphanumeric())
                .unwrap_or(false);
        let after_ok = end >= lower.len()
            || !lower[end..]
                .chars()
                .next()
                .map(|c| c.is_alphanumeric())
                .unwrap_or(false);
        if before_ok && after_ok {
            return true;
        }
        from = end.min(lower.len());
        if from >= lower.len() {
            break;
        }
    }
    false
}

fn canonical_command_state_from_stem(stem: &str) -> Option<&'static str> {
    CANONICAL_COMMAND_STATES_BY_LENGTH
        .iter()
        .copied()
        .find(|state| stem_contains_bounded_key(stem, state))
}

fn canonical_command_role_from_stem(stem: &str) -> Option<&'static str> {
    [
        "quick_load",
        "quick_save",
        "likability",
        "opacity",
        "voice",
        "title",
        "stop",
        "hide",
        "auto",
        "skip",
        "load",
        "save",
    ]
    .iter()
    .copied()
    .find(|role| stem_contains_bounded_key(stem, role))
}

fn command_state_from_tokens(
    stem: &str,
    pack: &SelectionPack,
    tokens: &BTreeMap<String, String>,
) -> Option<String> {
    if let Some(state) = canonical_command_state_from_stem(stem) {
        return Some(state.to_string());
    }
    if pack.assets.command_strip.state_tokens.is_empty() {
        // Fall back to the bounded canonical check only; never require stem tokens.
        return None;
    }
    let mut custom = BTreeMap::new();
    for (key, value) in tokens {
        if pack
            .assets
            .command_strip
            .state_tokens
            .get(key)
            .is_some_and(|v| !v.is_empty())
        {
            custom.insert(key.clone(), value.clone());
        }
    }
    find_embedded_state_token(stem, &custom).map(|(state, _)| state)
}

#[derive(Debug, Clone, Default)]
struct CommandVisualStats {
    brightness: f64,
    opaque_ratio: f64,
    white_ratio: f64,
    cyan_ratio: f64,
    gray_ratio: f64,
    range_mask: bool,
}

fn command_visual_stats(image: &Image) -> CommandVisualStats {
    let mut opaque = 0usize;
    let mut luma_alpha_sum = 0f64;
    let mut alpha_sum = 0f64;
    let mut white = 0usize;
    let mut cyan = 0usize;
    let mut gray = 0usize;
    let mut range_like = true;
    let mut saw_opaque = false;
    for px in image.rgba.chunks_exact(4) {
        if px[3] == 0 {
            continue;
        }
        saw_opaque = true;
        opaque += 1;
        let r = i32::from(px[0]);
        let g = i32::from(px[1]);
        let b = i32::from(px[2]);
        let a = f64::from(px[3]);
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        if min_c < 254 {
            range_like = false;
        }
        let luma = (r + g + b) as f64 / 3.0;
        alpha_sum += a;
        luma_alpha_sum += luma * a;
        if min_c >= 225 {
            white += 1;
        }
        if g >= 150 && b >= 190 && (b - r >= 24 || g - r >= 18) {
            cyan += 1;
        }
        if max_c - min_c <= 32 {
            gray += 1;
        }
    }
    if !saw_opaque || opaque == 0 {
        return CommandVisualStats::default();
    }
    let n = opaque as f64;
    CommandVisualStats {
        brightness: if alpha_sum > 0.0 {
            luma_alpha_sum / alpha_sum
        } else {
            0.0
        },
        opaque_ratio: if image.width > 0 && image.height > 0 {
            opaque as f64 / (image.width * image.height) as f64
        } else {
            0.0
        },
        white_ratio: white as f64 / n,
        cyan_ratio: cyan as f64 / n,
        gray_ratio: gray as f64 / n,
        range_mask: range_like,
    }
}

/// Deterministic visual/palette discriminator between command-strip state
/// families. Exact AP-2 geometry narrows the candidates; these scores break
/// ties between states sharing the same rectangle (on/off small toggles,
/// target/click, click/play/on2/click2 and target/play_off).
fn command_candidate_state_score(state: &str, stats: &CommandVisualStats) -> f64 {
    match state {
        "on" => stats.brightness,
        "off" => 255.0 - stats.brightness,
        "target" => stats.cyan_ratio * 1000.0 + stats.brightness * 0.1,
        "play_off" => stats.gray_ratio * 1000.0 + (255.0 - stats.brightness) * 0.1,
        "click" => {
            if stats.white_ratio > 0.0 {
                stats.white_ratio * 1000.0 - stats.cyan_ratio * 400.0
                    + stats.gray_ratio * 50.0
            } else {
                255.0 - stats.brightness * 0.1
            }
        }
        "play" | "on2" | "click2" => {
            stats.cyan_ratio * 1000.0 + stats.brightness * 0.05 - stats.white_ratio * 100.0
        }
        "range" => {
            if stats.range_mask {
                100_000.0
            } else {
                0.0
            }
        }
        _ => 0.0,
    }
}

fn command_strip_geometry_candidates() -> Vec<(Rect, Vec<(&'static str, &'static str)>)> {
    let mut geometry_map: Vec<(Rect, Vec<(&'static str, &'static str)>)> = Vec::new();
    for role in SELECTION_COMMAND_BUTTON_ROLES {
        let Some(states) = crate::ui_labels::command_strip_role_states(role) else {
            continue;
        };
        for state in states {
            let Some(g) = crate::ui_labels::command_strip_expected_geometry(role, state) else {
                continue;
            };
            let rect = Rect::new(g.origin_x, g.origin_y, g.width, g.height);
            if let Some((_, cands)) = geometry_map.iter_mut().find(|(r, _)| *r == rect) {
                if !cands.iter().any(|(r, s)| *r == role && *s == *state) {
                    cands.push((role, *state));
                }
            } else {
                geometry_map.push((rect, vec![(role, *state)]));
            }
        }
    }
    geometry_map
}

#[derive(Debug, Clone, Default)]
struct DiscoveredCommandTokens {
    token_to_state: BTreeMap<String, String>,
    substring_fallback: bool,
}

impl DiscoveredCommandTokens {
    fn state_for_stem(&self, stem: &str) -> Option<String> {
        if self.token_to_state.is_empty() {
            return None;
        }
        let normalized = normalize_width_text(stem);
        let segments: Vec<String> = normalized
            .split(|c: char| !c.is_alphanumeric())
            .filter(|part| !part.is_empty())
            .map(str::to_string)
            .collect();
        let mut best: Option<(usize, Option<String>, bool)> = None;
        for (token, state) in &self.token_to_state {
            let matched = if self.substring_fallback {
                normalized.contains(token)
            } else {
                segments.iter().any(|segment| segment == token) || normalized.contains(token)
            };
            if !matched {
                continue;
            }
            let len = token.chars().count();
            match &best {
                None => best = Some((len, Some(state.clone()), false)),
                Some((best_len, best_state, _conflict)) => {
                    if len > *best_len {
                        best = Some((len, Some(state.clone()), false));
                    } else if len == *best_len && best_state.as_deref() != Some(state.as_str()) {
                        best = Some((*best_len, best_state.clone(), true));
                    }
                }
            }
        }
        match best {
            Some((_, Some(state), false)) => Some(state),
            _ => None,
        }
    }
}

fn command_strip_slot_index(rect: Rect) -> usize {
    let cx = rect.x + rect.width / 2;
    let mut best_index = 0usize;
    let mut best_key = (i32::MAX, i32::MAX);
    for (index, button) in COMMAND_BUTTONS.iter().enumerate() {
        let r = button.rect;
        let bx = r.x + r.width / 2;
        let dx = if cx >= r.x && cx <= r.right() {
            0
        } else {
            (cx - r.x).abs().min((cx - r.right()).abs())
        };
        let key = (dx, (cx - bx).abs());
        if key < best_key {
            best_key = key;
            best_index = index;
        }
    }
    best_index
}

fn discover_command_strip_tokens(
    game: &Game,
    entries: &[IndexedImage],
    diagnostics: &mut Vec<Diagnostic>,
) -> DiscoveredCommandTokens {
    let geometry_map = command_strip_geometry_candidates();
    let candidates: Vec<&IndexedImage> = entries
        .iter()
        .filter(|entry| {
            entry.format == "AP-2"
                && entry.positioned
                && entry.origin_y >= 675
                && entry.origin_y <= 712
                && entry.height <= 48
                && entry.width <= 400
        })
        .collect();
    if candidates.len() < 2 {
        return DiscoveredCommandTokens::default();
    }
    let slots: Vec<usize> = candidates
        .iter()
        .map(|entry| command_strip_slot_index(entry.rect()))
        .collect();
    let normalized_texts: Vec<String> = candidates
        .iter()
        .map(|entry| normalized_affinity_text(&entry.stem))
        .collect();
    let segments: Vec<BTreeSet<String>> = candidates
        .iter()
        .map(|entry| {
            normalize_width_text(&entry.stem)
                .split(|c: char| !c.is_alphanumeric())
                .filter(|part| !part.is_empty())
                .map(str::to_string)
                .collect()
        })
        .collect();

    let mut segment_slots: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut segment_entries: BTreeMap<String, usize> = BTreeMap::new();
    for (index, set) in segments.iter().enumerate() {
        for segment in set {
            segment_slots
                .entry(segment.clone())
                .or_default()
                .insert(slots[index]);
            *segment_entries.entry(segment.clone()).or_insert(0) += 1;
        }
    }
    let total_entries = candidates.len();
    let mut candidate_tokens: BTreeSet<String> = segment_slots
        .iter()
        .filter(|(segment, slot_set)| {
            slot_set.len() >= 2
                && segment_entries.get(*segment).copied().unwrap_or(0) < total_entries
        })
        .map(|(segment, _)| segment.clone())
        .collect();
    let mut substring_fallback = false;
    if candidate_tokens.is_empty() {
        substring_fallback = true;
        let mut counts: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for (index, text) in normalized_texts.iter().enumerate() {
            let chars: Vec<char> = text.chars().collect();
            let max_len = chars.len().min(14);
            for len in 2..=max_len {
                for start in 0..=chars.len().saturating_sub(len) {
                    let sub: String = chars[start..start + len].iter().collect();
                    counts.entry(sub).or_default().insert(slots[index]);
                }
            }
        }
        let mut raw: Vec<(String, BTreeSet<usize>, usize)> = counts
            .into_iter()
            .map(|(sub, slot_set)| {
                let entry_count = normalized_texts
                    .iter()
                    .filter(|text| text.contains(sub.as_str()))
                    .count();
                (sub, slot_set, entry_count)
            })
            .filter(|(_, slot_set, entry_count)| {
                slot_set.len() >= 2 && *entry_count < total_entries
            })
            .collect();
        raw.sort_by(|a, b| {
            b.0.chars()
                .count()
                .cmp(&a.0.chars().count())
                .then_with(|| a.0.cmp(&b.0))
        });
        let mut chosen: Vec<String> = Vec::new();
        for (sub, _, _) in raw {
            if chosen.iter().any(|existing| existing.contains(&sub)) {
                continue;
            }
            chosen.push(sub);
            if chosen.len() >= 256 {
                break;
            }
        }
        candidate_tokens = chosen.into_iter().collect();
    }
    if candidate_tokens.is_empty() {
        return DiscoveredCommandTokens::default();
    }

    let mut slot_entries: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (index, slot) in slots.iter().enumerate() {
        slot_entries.entry(*slot).or_default().push(index);
    }
    let possible_states: Vec<BTreeSet<&'static str>> = (0..candidates.len())
        .map(|index| {
            let entry = candidates[index];
            if let Some((_, cands)) = geometry_map.iter().find(|(rect, _)| *rect == entry.rect()) {
                return cands.iter().map(|(_, state)| *state).collect();
            }
            let slot_peers = slot_entries.get(&slots[index]).unwrap();
            let max_h = slot_peers
                .iter()
                .map(|peer| candidates[*peer].height as i32)
                .max()
                .unwrap_or(entry.height as i32);
            let max_w = slot_peers
                .iter()
                .map(|peer| candidates[*peer].width as i32)
                .max()
                .unwrap_or(entry.width as i32);
            let h = entry.height as i32;
            let w = entry.width as i32;
            if h >= max_h && w >= max_w - 2 {
                BTreeSet::from(["click"])
            } else if h >= max_h && w < max_w - 2 {
                BTreeSet::from(["play"])
            } else if h >= max_h - 1 && w < max_w {
                BTreeSet::from(["range"])
            } else if h <= max_h - 7 {
                BTreeSet::from(["on", "off"])
            } else {
                BTreeSet::from(["target"])
            }
        })
        .collect();

    let token_matches = |token: &str, index: usize| -> bool {
        if substring_fallback {
            normalized_texts[index].contains(token)
        } else {
            segments[index].contains(token)
        }
    };

    let mut token_entries: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for token in &candidate_tokens {
        let matched: Vec<usize> = (0..candidates.len())
            .filter(|index| token_matches(token, *index))
            .collect();
        if matched.len() >= 2 {
            token_entries.insert(token.clone(), matched);
        }
    }
    let mut token_possible_states: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut mapped: BTreeMap<String, String> = BTreeMap::new();
    for (token, indices) in &token_entries {
        let mut intersection: Option<BTreeSet<String>> = None;
        for index in indices {
            let states: BTreeSet<String> = possible_states[*index]
                .iter()
                .map(|state| (*state).to_string())
                .collect();
            intersection = Some(match intersection {
                None => states,
                Some(existing) => existing.intersection(&states).cloned().collect(),
            });
        }
        let intersection = intersection.unwrap_or_default();
        if intersection.len() == 1 {
            let state = intersection.into_iter().next().unwrap();
            mapped.insert(token.clone(), state);
        } else if intersection.len() > 1 {
            token_possible_states.insert(token.clone(), intersection);
        }
    }

    // Small normal/alternate toggle pairs share the same geometry; only a
    // clear brightness/opaque-coverage difference may break the tie.
    let mut groups: BTreeMap<BTreeSet<String>, Vec<String>> = BTreeMap::new();
    for (token, states) in &token_possible_states {
        groups
            .entry(states.clone())
            .or_default()
            .push(token.clone());
    }
    let mut ambiguous_tokens = BTreeSet::new();
    for (states, tokens) in &groups {
        if states.len() == 2 && states.contains("on") && states.contains("off") && tokens.len() == 2 {
            let average_visual = |token: &String| -> (f64, f64) {
                let indices = &token_entries[token];
                let mut brightness_sum = 0.0;
                let mut coverage_sum = 0.0;
                let mut count = 0usize;
                for index in indices {
                    if let Ok(image) =
                        load_selection_asset_image(game, &candidates[*index].asset_ref())
                    {
                        let stats = command_visual_stats(&image);
                        brightness_sum += stats.brightness;
                        coverage_sum += stats.opaque_ratio;
                        count += 1;
                    }
                }
                if count == 0 {
                    (0.0, 0.0)
                } else {
                    (brightness_sum / count as f64, coverage_sum / count as f64)
                }
            };
            let a = average_visual(&tokens[0]);
            let b = average_visual(&tokens[1]);
            let brightness_diff = (a.0 - b.0).abs();
            let coverage_diff = (a.1 - b.1).abs();
            if brightness_diff >= 1.0 || coverage_diff >= 0.02 {
                let a_key = (a.0, a.1);
                let b_key = (b.0, b.1);
                let (on_token, off_token) = if a_key > b_key {
                    (&tokens[0], &tokens[1])
                } else {
                    (&tokens[1], &tokens[0])
                };
                mapped.insert(on_token.clone(), "on".to_string());
                mapped.insert(off_token.clone(), "off".to_string());
            } else {
                ambiguous_tokens.extend(tokens.iter().cloned());
            }
        } else {
            ambiguous_tokens.extend(tokens.iter().cloned());
        }
    }

    if !mapped.is_empty() {
        let state_summary: Vec<String> = mapped
            .iter()
            .map(|(token, state)| format!("{token}->{state}"))
            .collect();
        push_diag(
            diagnostics,
            "info",
            "selection.command_strip_tokens_discovered",
            format!(
                "cross-slot command-strip token grouping mapped {} shared token(s) to geometry states without a built-in vocabulary: {}",
                mapped.len(),
                state_summary.join(", ")
            ),
        );
    }
    if !ambiguous_tokens.is_empty() {
        push_diag(
            diagnostics,
            "info",
            "selection.command_strip_token_ambiguous",
            format!(
                "advisory: {} shared command-strip token group(s) have identical/ambiguous geometry; leaving those tokens out of token grouping and relying on exact geometry, palette and slot classification where confident",
                ambiguous_tokens.len()
            ),
        );
    }
    let _ = ambiguous_tokens;
    DiscoveredCommandTokens {
        token_to_state: mapped,
        substring_fallback,
    }
}

struct PreparedCommandEntry<'a> {
    entry: &'a IndexedImage,
    stats: CommandVisualStats,
    token_state: Option<String>,
    role_hint: Option<&'static str>,
}

fn command_entry_token_state(
    stem: &str,
    pack: &SelectionPack,
    command_tokens: &BTreeMap<String, String>,
    derived_tokens: &DiscoveredCommandTokens,
) -> Option<String> {
    command_state_from_tokens(stem, pack, command_tokens)
        .or_else(|| derived_tokens.state_for_stem(stem))
}

fn command_role_states_for_shape(
    role: &str,
    stats: &CommandVisualStats,
    width: i32,
    height: i32,
    max_width: i32,
    max_height: i32,
) -> Vec<&'static str> {
    let available = crate::ui_labels::command_strip_role_states(role).unwrap_or(&[]);
    let has = |state: &str| available.iter().any(|candidate| *candidate == state);
    let pick = |wanted: &[&'static str]| -> Vec<&'static str> {
        wanted
            .iter()
            .copied()
            .filter(|state| has(state))
            .collect()
    };
    if stats.range_mask && height < max_height && has("range") {
        return vec!["range"];
    }
    if role == "hide" {
        if height <= max_height - 5 {
            return pick(&["on", "off"]);
        }
        return pick(&["target", "click"]);
    }
    if height <= max_height - 7 {
        pick(&["on", "off"])
    } else if height >= max_height && width >= max_width - 2 {
        match role {
            "auto" => pick(&["click", "on2", "click2"]),
            "skip" => pick(&["click", "play"]),
            _ => pick(&["click"]),
        }
    } else if height >= max_height && width < max_width - 2 {
        match role {
            "auto" | "skip" => pick(&["play"]),
            _ => pick(&["click"]),
        }
    } else if height >= max_height - 1 && width < max_width {
        pick(&["range"])
    } else {
        match role {
            "skip" => pick(&["target", "play_off"]),
            _ => pick(&["target"]),
        }
    }
}

fn resolve_command_strip_button_assets(
    game: &Game,
    pack: &SelectionPack,
    entries: &[IndexedImage],
    diagnostics: &mut Vec<Diagnostic>,
) -> BTreeMap<String, SelectionCommandButtonAssets> {
    let command_tokens = command_token_map(pack);
    let derived_tokens = discover_command_strip_tokens(game, entries, diagnostics);
    let explicit_buttons = &pack.assets.command_strip.buttons;
    let mut buttons: BTreeMap<String, SelectionCommandButtonAssets> = BTreeMap::new();
    for role in SELECTION_COMMAND_BUTTON_ROLES {
        let mut button = SelectionCommandButtonAssets::default();
        if let Some(states) = explicit_buttons.get(role) {
            for (state, selector) in states {
                if let Some(asset) = resolve_selector(
                    game,
                    selector,
                    diagnostics,
                    &format!("command_strip.buttons.{role}.{state}"),
                ) {
                    set_command_state(&mut button, state, asset);
                }
            }
        }
        buttons.insert(role.to_string(), button);
    }

    // Reverse geometry table: exact positioned AP-2 origin+size -> candidate
    // role/state pairs. This is independent of localized stem vocabulary.
    let geometry_map = command_strip_geometry_candidates();

    let mut assignments: BTreeMap<String, BTreeMap<String, SelectionAssetRef>> =
        BTreeMap::new();
    let by_name = |a: &&IndexedImage, b: &&IndexedImage| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.entry_index.cmp(&b.entry_index))
    };
    let role_pref = |role: &str| -> usize {
        match role {
            "title" => 0,
            "stop" => 1,
            "hide" => 2,
            _ => 3,
        }
    };
    let mut ambiguous_rects: BTreeSet<(i32, i32, i32, i32)> = BTreeSet::new();

    // Title/stop are distinct families sharing most slot-9 geometry. Their
    // on/off rectangles are distinct, so characters unique to one family's
    // stems can disambiguate shared target/click/range entries even when
    // localized names carry no ASCII role token.
    let family_stem_chars = |want_title: bool| -> BTreeSet<char> {
        let mut chars = BTreeSet::new();
        for entry in entries.iter().filter(|entry| {
            if entry.format != "AP-2" || !entry.positioned {
                return false;
            }
            let Some((_, cands)) = geometry_map
                .iter()
                .find(|(rect, _)| *rect == entry.rect())
            else {
                return false;
            };
            let has_title = cands.iter().any(|(role, _)| *role == "title");
            let has_stop = cands.iter().any(|(role, _)| *role == "stop");
            if want_title {
                has_title && !has_stop
            } else {
                has_stop && !has_title
            }
        }) {
            chars.extend(
                normalize_width_text(&entry.stem)
                    .chars()
                    .filter(|c| c.is_alphanumeric()),
            );
        }
        chars
    };
    let title_family_chars = family_stem_chars(true);
    let stop_family_chars = family_stem_chars(false);
    let title_only_chars: BTreeSet<char> = title_family_chars
        .difference(&stop_family_chars)
        .copied()
        .collect();
    let stop_only_chars: BTreeSet<char> = stop_family_chars
        .difference(&title_family_chars)
        .copied()
        .collect();

    // Exact-build resolution: geometry narrows the role/state candidate set;
    // deterministic palette/visual scoring (with confident token/role hints
    // and packed selectors) resolves all states, including duplicate rects
    // such as on/off, auto click/on2/click2 and title/stop alternates.
    for (rect, candidates) in &geometry_map {
        let mut matched: Vec<&IndexedImage> = entries
            .iter()
            .filter(|e| e.format == "AP-2" && e.positioned && e.rect() == *rect)
            .collect();
        if matched.is_empty() {
            continue;
        }
        matched.sort_by(by_name);
        let mut prepared: Vec<PreparedCommandEntry> = Vec::with_capacity(matched.len());
        for entry in matched {
            let stats = load_selection_asset_image(game, &entry.asset_ref())
                .map(|img| command_visual_stats(&img))
                .unwrap_or_default();
            let token_state = command_entry_token_state(
                &entry.stem,
                pack,
                &command_tokens,
                &derived_tokens,
            );
            let mut role_hint = canonical_command_role_from_stem(&entry.stem);
            if role_hint.is_none()
                && (!title_only_chars.is_empty() || !stop_only_chars.is_empty())
                && candidates.iter().any(|(role, _)| *role == "title")
                && candidates.iter().any(|(role, _)| *role == "stop")
            {
                let stem_chars: BTreeSet<char> = normalize_width_text(&entry.stem)
                    .chars()
                    .filter(|c| c.is_alphanumeric())
                    .collect();
                let title_score = stem_chars
                    .iter()
                    .filter(|c| title_only_chars.contains(*c))
                    .count();
                let stop_score = stem_chars
                    .iter()
                    .filter(|c| stop_only_chars.contains(*c))
                    .count();
                if title_score > stop_score {
                    role_hint = Some("title");
                } else if stop_score > title_score {
                    role_hint = Some("stop");
                }
            }
            prepared.push(PreparedCommandEntry {
                entry,
                stats,
                token_state,
                role_hint,
            });
        }
        for item in prepared {
            let candidate_states: Vec<&'static str> =
                candidates.iter().map(|(_, state)| *state).collect();
            let range_override = item.stats.range_mask && candidate_states.contains(&"range");
            let restrict_state = if range_override {
                Some("range")
            } else {
                item.token_state
                    .as_deref()
                    .filter(|token| candidate_states.contains(token))
            };
            let candidate_state_conflict = item
                .token_state
                .as_deref()
                .is_some_and(|token| !candidate_states.contains(&token));
            let mut scored: Vec<((&'static str, &'static str), f64)> = candidates
                .iter()
                .filter(|(_, state)| restrict_state.is_none_or(|token| *state == token))
                .map(|(role, state)| {
                    let mut score = command_candidate_state_score(state, &item.stats);
                    if range_override && *state == "range" {
                        score += 100_000.0;
                    }
                    if let Some(token) = item.token_state.as_deref() {
                        if token == *state {
                            score += 10_000.0;
                        } else if !candidate_state_conflict && restrict_state.is_none() {
                            score -= 2_000.0;
                        }
                    }
                    if let Some(hint) = item.role_hint {
                        if hint == *role {
                            score += 500.0;
                        }
                    }
                    score -= role_pref(role) as f64;
                    ((*role, *state), score)
                })
                .collect();
            scored.sort_by(|a, b| {
                b.1.partial_cmp(&a.1)
                    .unwrap_or(std::cmp::Ordering::Equal)
                    .then_with(|| a.0 .0.cmp(b.0 .0))
                    .then_with(|| a.0 .1.cmp(b.0 .1))
            });
            let mut chosen: Option<(&'static str, &'static str)> = None;
            for ((role, state), _) in &scored {
                let already = assignments
                    .get(*role)
                    .is_some_and(|states| states.contains_key(*state));
                if !already {
                    chosen = Some((*role, *state));
                    break;
                }
            }
            if let Some((role, state)) = chosen {
                assignments
                    .entry(role.to_string())
                    .or_default()
                    .insert(state.to_string(), item.entry.asset_ref());
            } else if ambiguous_rects.insert((rect.x, rect.y, rect.width, rect.height)) {
                push_diag(
                    diagnostics,
                    "warning",
                    "selection.command_strip_state_ambiguous",
                    format!(
                        "multiple command strip assets for rect {:?} fill every candidate role/state; keeping deterministic first matches and ignoring extra asset {:?}",
                        rect, item.entry.name
                    ),
                );
            }
        }
    }

    // Generic y=690 geometry-class fallback for localized command strips whose
    // rects differ from the exact build-D table. Confident cross-slot token
    // grouping is used first; otherwise each slot's entries must classify into
    // non-conflicting geometry classes using the same palette/visual scoring.
    // If a slot cannot be classified safely, entries are left unresolved for
    // clean-room fallback instead of guessing.
    let mut generic_by_slot: BTreeMap<usize, Vec<&IndexedImage>> = BTreeMap::new();
    for entry in entries.iter().filter(|entry| {
        entry.format == "AP-2"
            && entry.positioned
            && entry.origin_y >= 675
            && entry.origin_y <= 712
            && entry.height <= 48
            && entry.width <= 400
            && !geometry_map
                .iter()
                .any(|(rect, _)| *rect == entry.rect())
    }) {
        generic_by_slot
            .entry(command_strip_slot_index(entry.rect()))
            .or_default()
            .push(entry);
    }
    let mut generic_unresolved_slots: BTreeSet<usize> = BTreeSet::new();
    for (slot, mut slot_entries) in generic_by_slot {
        slot_entries.sort_by(by_name);
        let role: Option<&'static str> = match slot {
            0..=8 => Some(SELECTION_COMMAND_SLOT_ROLES[slot]),
            9 => {
                let hints: BTreeSet<&'static str> = slot_entries
                    .iter()
                    .filter_map(|entry| canonical_command_role_from_stem(&entry.stem))
                    .filter(|hint| *hint == "title" || *hint == "stop")
                    .collect();
                if hints.len() == 1 {
                    hints.into_iter().next()
                } else {
                    if generic_unresolved_slots.insert(slot) {
                        push_diag(
                            diagnostics,
                            "warning",
                            "selection.command_strip_state_ambiguous",
                            format!(
                                "title/stop slot command strip assets near y=690 have no unambiguous role token; leaving slot {slot} unresolved for clean-room fallback"
                            ),
                        );
                    }
                    None
                }
            }
            10 => Some("hide"),
            _ => None,
        };
        let Some(role) = role else { continue };
        let available_states = crate::ui_labels::command_strip_role_states(role).unwrap_or(&[]);
        let mut slot_prepared: Vec<PreparedCommandEntry> = Vec::with_capacity(slot_entries.len());
        for entry in &slot_entries {
            let stats = load_selection_asset_image(game, &entry.asset_ref())
                .map(|img| command_visual_stats(&img))
                .unwrap_or_default();
            let token_state = command_entry_token_state(
                &entry.stem,
                pack,
                &command_tokens,
                &derived_tokens,
            )
            .filter(|state| available_states.iter().any(|candidate| *candidate == state));
            let role_hint = canonical_command_role_from_stem(&entry.stem);
            slot_prepared.push(PreparedCommandEntry {
                entry,
                stats,
                token_state,
                role_hint,
            });
        }
        let max_height = slot_prepared
            .iter()
            .map(|item| item.entry.height as i32)
            .max()
            .unwrap_or(0);
        let max_width = slot_prepared
            .iter()
            .map(|item| item.entry.width as i32)
            .max()
            .unwrap_or(0);
        let mut slot_token_assignments: BTreeMap<String, SelectionAssetRef> = BTreeMap::new();
        let mut pending_visual: Vec<&PreparedCommandEntry> = Vec::new();
        for item in &slot_prepared {
            if let Some(state) = item.token_state.clone() {
                if let Some(existing) = assignments
                    .get(role)
                    .and_then(|states| states.get(&state))
                    .or_else(|| slot_token_assignments.get(&state))
                {
                    if existing.label() != item.entry.name {
                        if generic_unresolved_slots.insert(slot) {
                            push_diag(
                                diagnostics,
                                "warning",
                                "selection.command_strip_state_ambiguous",
                                format!(
                                    "multiple command-strip assets near y=690 map to {role:?}/{state:?}; keeping deterministic first match and ignoring {:?}",
                                    item.entry.name
                                ),
                            );
                        }
                    }
                } else {
                    slot_token_assignments.insert(state, item.entry.asset_ref());
                }
            } else {
                pending_visual.push(item);
            }
        }
        let mut visual_assignments: Option<BTreeMap<String, SelectionAssetRef>> = None;
        if !pending_visual.is_empty() {
            let mut tentative: BTreeMap<String, SelectionAssetRef> = BTreeMap::new();
            let mut candidates_by_name: Vec<&PreparedCommandEntry> = pending_visual.clone();
            candidates_by_name.sort_by(|a, b| by_name(&a.entry, &b.entry));
            let mut all_classified = true;
            for item in candidates_by_name {
                let mut state_candidates = command_role_states_for_shape(
                    role,
                    &item.stats,
                    item.entry.width as i32,
                    item.entry.height as i32,
                    max_width,
                    max_height,
                );
                state_candidates.retain(|state| {
                    !slot_token_assignments.contains_key(*state)
                        && !tentative.contains_key(*state)
                        && !assignments
                            .get(role)
                            .is_some_and(|states| states.contains_key(*state))
                });
                if state_candidates.is_empty() {
                    all_classified = false;
                    break;
                }
                let mut scored: Vec<(&'static str, f64)> = state_candidates
                    .into_iter()
                    .map(|state| {
                        let mut score = command_candidate_state_score(state, &item.stats);
                        if let Some(hint) = item.role_hint {
                            if hint == role {
                                score += 0.1;
                            }
                        }
                        (state, score)
                    })
                    .collect();
                scored.sort_by(|a, b| {
                    b.1.partial_cmp(&a.1)
                        .unwrap_or(std::cmp::Ordering::Equal)
                        .then_with(|| a.0.cmp(b.0))
                });
                let Some((state, _)) = scored.first().copied() else {
                    all_classified = false;
                    break;
                };
                tentative.insert(state.to_string(), item.entry.asset_ref());
            }
            if all_classified {
                visual_assignments = Some(tentative);
            }
        }
        if let Some(tentative) = visual_assignments {
            for (state, asset) in tentative {
                slot_token_assignments.entry(state).or_insert(asset);
            }
            for (state, asset) in slot_token_assignments {
                assignments
                    .entry(role.to_string())
                    .or_default()
                    .entry(state)
                    .or_insert(asset);
            }
        } else {
            // Keep only entries classified by confident shared tokens; leave
            // the rest unresolved instead of applying an unsafe slot guess.
            for (state, asset) in slot_token_assignments {
                assignments
                    .entry(role.to_string())
                    .or_default()
                    .entry(state)
                    .or_insert(asset);
            }
            let unresolved_count = pending_visual.len();
            if unresolved_count > 0 && generic_unresolved_slots.insert(slot) {
                if let Some(first) = pending_visual.first() {
                    push_diag(
                        diagnostics,
                        "warning",
                        "selection.command_strip_state_token_unmapped",
                        format!(
                            "{} command strip asset(s) near y=690 for slot {slot} could not be classified safely by geometry/palette or grouped tokens (first: {:?}); leaving them unresolved for clean-room fallback",
                            unresolved_count, first.entry.name
                        ),
                    );
                }
            }
        }
    }

    let stop_explicit_only = explicit_buttons
        .get("stop")
        .is_some_and(|states| !states.is_empty())
        && !explicit_buttons
            .get("title")
            .is_some_and(|states| !states.is_empty());
    for (role, states) in assignments {
        let target_role = if (role == "title" || role == "stop") && stop_explicit_only {
            "stop".to_string()
        } else {
            role
        };
        let button = buttons.entry(target_role).or_default();
        for (state, asset) in states {
            if button.get(&state).is_none() {
                set_command_state(button, &state, asset);
            }
        }
    }
    let button_has_any = |button: &SelectionCommandButtonAssets| {
        button.on.is_some()
            || button.off.is_some()
            || button.target.is_some()
            || button.click.is_some()
            || button.range.is_some()
            || button.play.is_some()
            || button.play_off.is_some()
            || button.on2.is_some()
            || button.click2.is_some()
    };
    let title_stop_has_any = buttons.get("title").is_some_and(button_has_any)
        || buttons.get("stop").is_some_and(button_has_any);
    for (role, button) in &buttons {
        if !SELECTION_COMMAND_BUTTON_ROLES.contains(&role.as_str()) {
            continue;
        }
        if (role == "title" || role == "stop") && title_stop_has_any {
            continue;
        }
        if !button_has_any(button) {
            push_diag(
                diagnostics,
                "warning",
                "selection.command_strip_button_unresolved",
                format!(
                    "command strip button role {role:?} has no resolved state assets; clean-room fallback drawing will be used"
                ),
            );
        }
    }
    buttons
}

/// Resolve only the shared command-strip button asset set for a game/pack.
/// Used by both the in-game command strip and status-13 selection strip so
/// both paths draw the same asset families and cleaning cache entries.
pub fn resolve_command_strip_assets_for_game(
    game: &Game,
    pack: &SelectionPack,
) -> (SelectionCommandStripAssets, Vec<Diagnostic>) {
    let mut diagnostics = Vec::new();
    let entries = index_selection_images(game, &mut diagnostics);
    let buttons = resolve_command_strip_button_assets(game, pack, &entries, &mut diagnostics);
    let underlay = pack
        .assets
        .command_strip
        .underlay
        .as_deref()
        .and_then(|selector| {
            resolve_selector(game, selector, &mut diagnostics, "command_strip.underlay")
        });
    (
        SelectionCommandStripAssets { underlay, buttons },
        diagnostics,
    )
}

/// Look up a command-strip state asset from a resolved button family using
/// the same state fallback chain as the status-13 renderer.
pub fn command_strip_asset_for_state(
    button: &SelectionCommandButtonAssets,
    state: &str,
) -> Option<SelectionAssetRef> {
    match state {
        "on" => button
            .on
            .clone()
            .or_else(|| button.range.clone())
            .or_else(|| button.off.clone()),
        "off" => button.off.clone().or_else(|| button.on.clone()),
        "target" => button.target.clone().or_else(|| button.on.clone()),
        "click" => button
            .click
            .clone()
            .or_else(|| button.target.clone())
            .or_else(|| button.on.clone()),
        "on2" => button
            .on2
            .clone()
            .or_else(|| button.on.clone())
            .or_else(|| button.play.clone()),
        "click2" => button
            .click2
            .clone()
            .or_else(|| button.click.clone())
            .or_else(|| button.on2.clone()),
        "play" => button.play.clone().or_else(|| button.on.clone()),
        "play_off" => button.play_off.clone().or_else(|| button.off.clone()),
        "range" => button.range.clone().or_else(|| button.on.clone()),
        _ => button.on.clone(),
    }
}

/// The shared title/stop command slot: whichever of the two has art for
/// `state`, else the one that has any art.
pub(crate) fn title_stop_role_and_asset(
    buttons: &BTreeMap<String, SelectionCommandButtonAssets>,
    state: &str,
) -> (String, Option<SelectionAssetRef>) {
    let title = buttons.get("title");
    let stop = buttons.get("stop");
    let has_any = |button: &SelectionCommandButtonAssets| {
        button.on.is_some()
            || button.off.is_some()
            || button.target.is_some()
            || button.click.is_some()
            || button.range.is_some()
            || button.play.is_some()
            || button.play_off.is_some()
            || button.on2.is_some()
            || button.click2.is_some()
    };
    if let Some(asset) = title.and_then(|button| command_strip_asset_for_state(button, state)) {
        return ("title".into(), Some(asset));
    }
    if let Some(asset) = stop.and_then(|button| command_strip_asset_for_state(button, state)) {
        return ("stop".into(), Some(asset));
    }
    let role = if title.is_some_and(has_any) {
        "title"
    } else if stop.is_some_and(has_any) {
        "stop"
    } else {
        "title"
    };
    (role.into(), None)
}

pub fn load_selection_asset_image(
    game: &Game,
    asset: &SelectionAssetRef,
) -> std::result::Result<Image, String> {
    let resolved = asset.to_resolved_file("selection");
    let mut diagnostics = Vec::new();
    game.get_image(&resolved, &mut diagnostics).map(Rc::unwrap_or_clone).map_err(|exc| {
        format!(
            "could not decode selection asset {:?} ({}): {exc}",
            asset.label(),
            asset.cache_key()
        )
    })
}

#[derive(Debug, Clone, Default)]
pub struct ConfirmOverlayAssets {
    pub prompts: BTreeMap<String, SelectionAssetRef>,
    pub yes: BTreeMap<String, SelectionAssetRef>,
    pub no: BTreeMap<String, SelectionAssetRef>,
    pub small_frame: Option<SelectionAssetRef>,
    pub large_frame: Option<SelectionAssetRef>,
}

#[derive(Debug, Clone, Default)]
pub struct OpacityPopupOverlayAssets {
    pub popup: Option<SelectionAssetRef>,
    pub cursors: Vec<SelectionAssetRef>,
    pub cursor_on: Option<SelectionAssetRef>,
    pub cursor_off: Option<SelectionAssetRef>,
}

/// Classify an opacity-popup slider cursor sprite by its palette
/// (bright green/white `on` vs muted grey/olive `off`) rather than archive
/// order. Arbitrary stem tokens are only a deterministic tie-breaker.
pub fn classify_opacity_cursor_image(image: &Image, stem: &str) -> &'static str {
    let mut on_score = 0i64;
    let mut off_score = 0i64;
    let mut opaque = 0usize;
    for px in image.rgba.chunks_exact(4) {
        let a = px[3];
        if a == 0 {
            continue;
        }
        opaque += 1;
        let r = i32::from(px[0]);
        let g = i32::from(px[1]);
        let b = i32::from(px[2]);
        let weight = i64::from(a);
        // Bright white core or vivid green interior -> on state.
        if r >= 200 && g >= 200 && b >= 200 {
            on_score += 4 * weight;
        }
        if g > r + 30 && g > 90 {
            on_score += 3 * weight;
        }
        // Muted grey/olive core -> off state.
        let max_c = r.max(g).max(b);
        let min_c = r.min(g).min(b);
        if max_c - min_c <= 28 && max_c <= 190 {
            off_score += 3 * weight;
        }
        if g > b + 24 && (r - g).abs() <= 28 && r < 175 {
            off_score += 3 * weight;
        }
    }
    if opaque == 0 {
        return "on";
    }
    if on_score > off_score {
        return "on";
    }
    if off_score > on_score {
        return "off";
    }
    classify_opacity_cursor_stem(stem)
}

fn classify_opacity_cursor_stem(stem: &str) -> &'static str {
    let tokens: Vec<String> = stem
        .split(|c: char| !c.is_alphanumeric())
        .filter(|part| !part.is_empty())
        .map(|part| part.to_ascii_lowercase())
        .collect();
    if tokens.iter().any(|t| t == "off" || t == "disabled") {
        "off"
    } else if tokens.iter().any(|t| t == "on" || t == "enabled") {
        "on"
    } else {
        "on"
    }
}

fn confirm_state_from_stem(stem: &str) -> Option<&'static str> {
    let stem = stem.to_ascii_lowercase();
    if ["click", "pressed", "press", "down"]
        .iter()
        .any(|token| stem_contains_bounded_key(&stem, token))
    {
        Some("click")
    } else if ["cursor", "hover", "target", "over", "select", "selected"]
        .iter()
        .any(|token| stem_contains_bounded_key(&stem, token))
    {
        Some("cursor")
    } else if ["normal", "on", "off", "idle", "default"]
        .iter()
        .any(|token| stem_contains_bounded_key(&stem, token))
    {
        Some("normal")
    } else {
        None
    }
}

fn confirm_sample_rgb(image: &Image, rect: Rect) -> Option<[f64; 3]> {
    let x0 = rect.x.max(0);
    let y0 = rect.y.max(0);
    let x1 = (rect.x + rect.width).min(image.width as i32);
    let y1 = (rect.y + rect.height).min(image.height as i32);
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let mut sum = [0f64; 3];
    let mut count = 0usize;
    for y in y0..y1 {
        for x in x0..x1 {
            let o = ((y as usize) * image.width + x as usize) * 4;
            if image.rgba[o + 3] < 24 {
                continue;
            }
            sum[0] += f64::from(image.rgba[o]);
            sum[1] += f64::from(image.rgba[o + 1]);
            sum[2] += f64::from(image.rgba[o + 2]);
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some([
            sum[0] / count as f64,
            sum[1] / count as f64,
            sum[2] / count as f64,
        ])
    }
}

fn rgb_is_whiteish(c: [f64; 3]) -> bool {
    let min = c[0].min(c[1]).min(c[2]);
    let max = c[0].max(c[1]).max(c[2]);
    min >= 215.0 && max - min <= 40.0
}

fn rgb_luma(c: [f64; 3]) -> f64 {
    (c[0] + c[1] + c[2]) / 3.0
}

/// Deterministic confirm yes/no button state classification: bounded
/// canonical token hint first, then palette structure (white fill =
/// cursor; white border = normal; darker/rimmed coloured border = click).
fn normalize_confirm_token_key(key: &str) -> Option<&'static str> {
    match key.trim().to_ascii_lowercase().as_str() {
        "normal" | "on" | "off" | "idle" | "default" => Some("normal"),
        "cursor" | "hover" | "target" | "select" | "selected" => Some("cursor"),
        "click" | "pressed" | "press" | "down" => Some("click"),
        _ => None,
    }
}

fn confirm_state_from_explicit_tokens(
    stem: &str,
    tokens: &BTreeMap<String, String>,
) -> Option<&'static str> {
    let mut best: Option<(usize, &'static str)> = None;
    for (key, token) in tokens {
        let Some(state) = normalize_confirm_token_key(key) else {
            continue;
        };
        if token.is_empty() {
            continue;
        }
        let lower_stem = stem.to_ascii_lowercase();
        let lower_token = token.to_ascii_lowercase();
        let matched = if lower_token.chars().all(|c| c.is_ascii_alphanumeric()) {
            stem_contains_bounded_key(&lower_stem, &lower_token)
        } else {
            lower_stem.contains(&lower_token)
        };
        if matched {
            let better = best.is_none_or(|(len, _)| token.len() > len);
            if better {
                best = Some((token.len(), state));
            }
        }
    }
    best.map(|(_, state)| state)
}

pub fn classify_confirm_button_state_with_tokens(
    image: &Image,
    stem: &str,
    tokens: &BTreeMap<String, String>,
) -> &'static str {
    if let Some(state) = confirm_state_from_explicit_tokens(stem, tokens) {
        return state;
    }
    classify_confirm_button_state(image, stem)
}

pub fn classify_confirm_button_state(image: &Image, stem: &str) -> &'static str {
    if let Some(state) = confirm_state_from_stem(stem) {
        return state;
    }
    let w = image.width as i32;
    let h = image.height as i32;
    if w <= 0 || h <= 0 {
        return "normal";
    }
    let band = (w / 10).max(3).min(20);
    let interior = if w >= 150 {
        let y = (h / 5).max(3);
        let sample_h = (h - y * 2).max(4);
        let left = confirm_sample_rgb(
            image,
            Rect::new(15, y, 11, sample_h),
        );
        let right = confirm_sample_rgb(
            image,
            Rect::new(w - 23, y, 11, sample_h),
        );
        match (left, right) {
            (Some(a), Some(b)) => Some([(a[0] + b[0]) / 2.0, (a[1] + b[1]) / 2.0, (a[2] + b[2]) / 2.0]),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        }
    } else {
        confirm_sample_rgb(
            image,
            Rect::new(band, h / 4, w - band * 2, (h / 2).max(1)),
        )
    };
    let border = confirm_sample_rgb(image, Rect::new(0, 0, w, 4))
        .into_iter()
        .chain(confirm_sample_rgb(
            image,
            Rect::new(0, h - 4, w, 4),
        ))
        .chain(confirm_sample_rgb(image, Rect::new(0, 0, 4, h)))
        .chain(confirm_sample_rgb(image, Rect::new(w - 4, 0, 4, h)));
    let mut border_sum = [0f64; 3];
    let mut border_n = 0usize;
    for sample in border {
        for i in 0..3 {
            border_sum[i] += sample[i];
        }
        border_n += 1;
    }
    if let Some(interior) = interior {
        if rgb_is_whiteish(interior) {
            return "cursor";
        }
        if border_n > 0 {
            let border_avg = [
                border_sum[0] / border_n as f64,
                border_sum[1] / border_n as f64,
                border_sum[2] / border_n as f64,
            ];
            if rgb_is_whiteish(border_avg) {
                return "normal";
            }
            if rgb_luma(border_avg) + 8.0 < rgb_luma(interior) {
                return "click";
            }
        }
    }
    "normal"
}

/// Deterministic geometry discovery for the shared opacity popup and confirm
/// prompt/button assets in installed archives.
pub fn discover_opacity_popup_assets(game: &Game) -> OpacityPopupOverlayAssets {
    let mut diagnostics = Vec::new();
    let entries = index_selection_images(game, &mut diagnostics);
    let mut out = OpacityPopupOverlayAssets::default();
    let mut popup_entries: Vec<&IndexedImage> = Vec::new();
    let mut cursor_entries: Vec<&IndexedImage> = Vec::new();
    for entry in &entries {
        if entry.format != "AP-2" || !entry.positioned {
            continue;
        }
        let rect = entry.rect();
        if rect == Rect::new(778, 652, 282, 68) {
            popup_entries.push(entry);
        } else if rect.width == 12 && rect.height == 19 && rect.x == 275 && rect.y == 117 {
            cursor_entries.push(entry);
        }
    }
    let by_name = |a: &&IndexedImage, b: &&IndexedImage| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.entry_index.cmp(&b.entry_index))
    };
    popup_entries.sort_by(by_name);
    if let Some(entry) = popup_entries.first() {
        out.popup = Some(entry.asset_ref());
    }
    cursor_entries.sort_by(by_name);
    for entry in cursor_entries {
        let asset = entry.asset_ref();
        out.cursors.push(asset.clone());
        let class = match load_selection_asset_image(game, &asset) {
            Ok(image) => classify_opacity_cursor_image(&image, &entry.stem),
            Err(_) => classify_opacity_cursor_stem(&entry.stem),
        };
        if class == "off" {
            if out.cursor_off.is_none() {
                out.cursor_off = Some(asset);
            }
        } else if out.cursor_on.is_none() {
            out.cursor_on = Some(asset);
        }
    }
    if out.cursor_on.is_none() && out.cursors.len() == 1 {
        out.cursor_on = out.cursors.first().cloned();
    }
    out
}

pub fn discover_confirm_overlay_assets(game: &Game) -> ConfirmOverlayAssets {
    discover_confirm_overlay_assets_with_tokens(game, &BTreeMap::new())
}

pub fn discover_confirm_overlay_assets_with_tokens(
    game: &Game,
    state_tokens: &BTreeMap<String, String>,
) -> ConfirmOverlayAssets {
    let mut diagnostics = Vec::new();
    let entries = index_selection_images(game, &mut diagnostics);
    let mut out = ConfirmOverlayAssets::default();
    let prompt_geometries: [(&str, Rect); 5] = [
        ("quick_save", Rect::new(480, 315, 318, 31)),
        ("quick_load", Rect::new(480, 316, 318, 30)),
        ("title", Rect::new(492, 316, 293, 30)),
        ("reset", Rect::new(489, 316, 295, 30)),
        ("exit", Rect::new(491, 315, 294, 31)),
    ];
    let mut sorted: Vec<&IndexedImage> = entries
        .iter()
        .filter(|entry| entry.format == "AP-2" && entry.positioned)
        .collect();
    sorted.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.entry_index.cmp(&b.entry_index))
    });
    let mut yes_candidates: Vec<(&IndexedImage, &'static str)> = Vec::new();
    let mut no_candidates: Vec<(&IndexedImage, &'static str)> = Vec::new();
    for entry in sorted {
        let rect = entry.rect();
        for (role, geometry) in prompt_geometries {
            if rect == geometry && !out.prompts.contains_key(role) {
                out.prompts.insert(role.to_string(), entry.asset_ref());
            }
        }
        if rect == Rect::new(399, 298, 491, 122) && out.small_frame.is_none() {
            out.small_frame = Some(entry.asset_ref());
        }
        if rect == Rect::new(289, 253, 701, 173) && out.large_frame.is_none() {
            out.large_frame = Some(entry.asset_ref());
        }
        if rect.width == 153 && rect.height == 48 {
            let state = match load_selection_asset_image(game, &entry.asset_ref()) {
                Ok(image) => {
                    classify_confirm_button_state_with_tokens(&image, &entry.stem, state_tokens)
                }
                Err(_) => confirm_state_from_tokens_or_default(&entry.stem, state_tokens),
            };
            if rect.x == 473 && rect.y == 360 {
                yes_candidates.push((entry, state));
            } else if rect.x == 654 && rect.y == 360 {
                no_candidates.push((entry, state));
            }
        }
    }
    for (target, candidates) in [(&mut out.yes, yes_candidates), (&mut out.no, no_candidates)] {
        for (entry, state) in &candidates {
            target
                .entry((*state).to_string())
                .or_insert_with(|| entry.asset_ref());
        }
        // Deterministic fallback for a same-geometry multi-state family whose
        // palette/tokens were not distinguishable: assign remaining entries by
        // sorted name to any missing canonical states rather than discarding them.
        if candidates.len() > 1 {
            for state in ["normal", "cursor", "click"] {
                if target.contains_key(state) {
                    continue;
                }
                if let Some((entry, _)) = candidates
                    .iter()
                    .find(|(entry, _)| !target.values().any(|a| a.label() == entry.asset_ref().label()))
                {
                    target.insert(state.to_string(), entry.asset_ref());
                }
            }
        }
    }
    out
}

fn confirm_state_from_tokens_or_default(
    stem: &str,
    tokens: &BTreeMap<String, String>,
) -> &'static str {
    confirm_state_from_explicit_tokens(stem, tokens)
        .or_else(|| confirm_state_from_stem(stem))
        .unwrap_or("normal")
}

fn set_command_state(
    button: &mut SelectionCommandButtonAssets,
    state: &str,
    asset: SelectionAssetRef,
) {
    match state {
        "on" => button.on = Some(asset),
        "off" => button.off = Some(asset),
        "target" => button.target = Some(asset),
        "click" => button.click = Some(asset),
        "range" => button.range = Some(asset),
        "play" => button.play = Some(asset),
        "play_off" => button.play_off = Some(asset),
        "on2" => button.on2 = Some(asset),
        "click2" => button.click2 = Some(asset),
        _ => {}
    }
}

/// Informational script/role hypotheses that are deliberately kept separate
/// from resolved roles. Nothing in this structure is ever applied to card
/// locks, visibility, icon equality rules or the appearance flag.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SelectionAdvisory {
    pub program_driver_scripts: Vec<String>,
    pub candidate_variable_indices: Vec<i32>,
    pub result_branch_constants: Vec<i32>,
    pub role_binding_applied: bool,
    pub last_n_suffix_heuristic_applied: bool,
    pub notes: Vec<String>,
}

impl SelectionAdvisory {
    pub fn is_empty(&self) -> bool {
        self.program_driver_scripts.is_empty()
            && self.candidate_variable_indices.is_empty()
            && self.result_branch_constants.is_empty()
    }

    pub fn to_json(&self) -> Value {
        serde_json::json!({
            "program_driver_scripts": self.program_driver_scripts,
            "candidate_variable_indices": self.candidate_variable_indices,
            "result_branch_constants": self.result_branch_constants,
            "role_binding_applied": self.role_binding_applied,
            "last_n_suffix_heuristic_applied": self.last_n_suffix_heuristic_applied,
            "notes": self.notes,
        })
    }
}

#[derive(Debug, Clone)]
pub struct SelectionBuild {
    pub screen: Option<SelectionScreen>,
    pub pack: SelectionPack,
    pub roles: SelectionRoles,
    pub assets: SelectionAssets,
    pub advisory: SelectionAdvisory,
    pub diagnostics: Vec<Diagnostic>,
    pub family_prefix: Option<String>,
    pub unavailability_reason: Option<String>,
    pub layout: SelectionLayoutKind,
    /// The data or the pictures show which layout this is; without that the
    /// layout is unrecognised and the valid result set is unknown.
    pub layout_recognised: bool,
}

pub const SELECTION_HIT_FIVE_CARD_BASE: i32 = 200;
pub const SELECTION_HIT_FIVE_CARD_SKIP: i32 = 205;
const FIVE_CARD_DEFAULT_SKIP_RESULT: i32 = 5;
const FIVE_CARD_PLAIN_PASS_RECT: Rect = Rect::new(540, 540, 200, 80);
pub const SELECTION_FIVE_CARD_FALLBACK_RECTS: [Rect; 5] = [
    Rect::new(90, 180, 190, 300),
    Rect::new(310, 180, 190, 300),
    Rect::new(530, 180, 190, 300),
    Rect::new(750, 180, 190, 300),
    Rect::new(970, 180, 190, 300),
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiveCardRuntimeCard {
    pub variable: Option<i32>,
    pub result: Option<u8>,
    pub rect: Rect,
    pub states: SelectionStateImages,
    pub icon_variable: Option<i32>,
    pub icons: [Option<SelectionAssetRef>; 4],
    pub icon_rect: Option<Rect>,
    /// `rect` came from title data; otherwise pictures keep their own place.
    pub rect_from_pack: bool,
    pub hit_mask: Option<FiveCardHitMask>,
}

/// Where a card reacts: the pixels of its hit picture with alpha above 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiveCardHitMask {
    pub rect: Rect,
    opaque: Rc<Vec<bool>>,
}

impl FiveCardHitMask {
    /// Sampled the way the picture would be drawn on a frame of this size.
    fn contains(&self, x: f32, y: f32, frame_width: i32, frame_height: i32) -> bool {
        let target = scaled_rect(self.rect, frame_width, frame_height);
        if !target.contains_point(x, y) || target.width <= 0 || target.height <= 0 {
            return false;
        }
        let dx = (x.floor() as i64 - i64::from(target.x)).max(0);
        let dy = (y.floor() as i64 - i64::from(target.y)).max(0);
        let sx = (dx * i64::from(self.rect.width) / i64::from(target.width))
            .min(i64::from(self.rect.width) - 1);
        let sy = (dy * i64::from(self.rect.height) / i64::from(target.height))
            .min(i64::from(self.rect.height) - 1);
        self.opaque
            .get((sy * i64::from(self.rect.width) + sx) as usize)
            .copied()
            .unwrap_or(false)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FiveCardRuntimeSkip {
    pub result: i32,
    /// `None` when no state picture says where the control is.
    pub rect: Option<Rect>,
    pub states: SelectionStateImages,
}

impl Default for FiveCardRuntimeCard {
    fn default() -> Self {
        Self {
            variable: None,
            result: None,
            rect: Rect::default(),
            states: SelectionStateImages::default(),
            icon_variable: None,
            icons: [None, None, None, None],
            icon_rect: None,
            rect_from_pack: false,
            hit_mask: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FiveCardRuntime {
    /// No `cards` list: the program's own controls with a plain five-choice
    /// and Pass fallback.
    pub plain: bool,
    pub cards: Vec<FiveCardRuntimeCard>,
    pub date_ones: Option<(i32, i32)>,
    pub date_tens: Option<(i32, i32)>,
    pub time_rects: [Option<Rect>; 2],
    pub time_positions: [Option<(i32, i32)>; 2],
    pub month_overlays: BTreeMap<u8, SelectionAssetRef>,
    pub skip: Option<FiveCardRuntimeSkip>,
}

fn load_five_card_hit_mask(
    game: &Game,
    selector: &str,
    index: usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<FiveCardHitMask> {
    // Every failure is reported by the one message below.
    let mut unreported = Vec::new();
    let problem = match resolve_selector(game, selector, &mut unreported, "hit_mask") {
        None => "it was not found".to_string(),
        Some(asset) => match game.get_image(&asset.to_resolved_file("selection"), &mut unreported) {
            Err(exc) => format!("it could not be decoded: {exc}"),
            Ok(image) if !image.positioned || image.width == 0 || image.height == 0 => {
                "its header gives no position".to_string()
            }
            Ok(image) => {
                return Some(FiveCardHitMask {
                    rect: Rect::new(
                        image.offset_x,
                        image.offset_y,
                        image.width as i32,
                        image.height as i32,
                    ),
                    opaque: Rc::new(image.rgba.chunks_exact(4).map(|p| p[3] > 0).collect()),
                });
            }
        },
    };
    push_diag(
        diagnostics,
        "warning",
        "selection.hit_mask_unavailable",
        format!(
            "hit picture {selector:?} of five_card.cards[{index}] cannot be used ({problem}); the card's rectangle is used"
        ),
    );
    None
}

fn resolve_five_card_skip(
    game: &Game,
    spec: &FiveCardSkipSpec,
    diagnostics: &mut Vec<Diagnostic>,
) -> FiveCardRuntimeSkip {
    let mut resolve = |state: &str| {
        spec.states.get(state).and_then(|selector| {
            resolve_selector(
                game,
                selector,
                diagnostics,
                &format!("five_card.skip.states.{state}"),
            )
        })
    };
    let states = SelectionStateImages {
        on: resolve("on"),
        lock: None,
        target: resolve("target"),
        click: resolve("click"),
    };
    let rect = [&states.on, &states.target, &states.click]
        .into_iter()
        .flatten()
        .find_map(|asset| selection_asset_design_rect(game, asset));
    if rect.is_none() {
        push_diag(
            diagnostics,
            "warning",
            "selection.skip_unplaced",
            "no picture of five_card.skip gives its position; the skip control is not shown",
        );
    }
    FiveCardRuntimeSkip {
        result: spec.result.unwrap_or(FIVE_CARD_DEFAULT_SKIP_RESULT),
        rect,
        states,
    }
}

fn selection_asset_design_rect(game: &Game, asset: &SelectionAssetRef) -> Option<Rect> {
    let resolved = asset.to_resolved_file("selection");
    let mut diags = Vec::new();
    let image = game.get_image(&resolved, &mut diags).ok()?;
    if image.positioned && image.width > 0 && image.height > 0 {
        Some(Rect::new(
            image.offset_x,
            image.offset_y,
            image.width as i32,
            image.height as i32,
        ))
    } else {
        None
    }
}

fn detect_selection_layout_from_assets(
    game: &Game,
    assets: &SelectionAssets,
    pack: &SelectionPack,
) -> Option<SelectionLayoutKind> {
    use SelectionLayoutKind::{FiveCard, GroupedRoute};
    if let Some(layout) = pack.layout {
        return Some(layout);
    }
    if pack.five_card.is_some() {
        return Some(FiveCard);
    }
    let size_of = |asset: &SelectionAssetRef| {
        let resolved = asset.to_resolved_file("selection");
        let image = game.get_image(&resolved, &mut Vec::new()).ok()?;
        Some((image.width, image.height))
    };
    let named = &pack.assets.selection;
    if named.date_digits.iter().any(Option::is_some) {
        match assets.date_digits[1].as_ref().and_then(size_of) {
            Some((26, 30)) => return Some(FiveCard),
            Some((49, 55)) => return Some(GroupedRoute),
            _ => {}
        }
    }
    let icon = assets.main_icons.get("event_occurrence");
    if !named.main_icons.is_empty() && icon.and_then(size_of) == Some((70, 73)) {
        return Some(FiveCard);
    }
    let variables = &pack.variables;
    let grouped_data = variables.appearance_flag.is_some()
        || variables.branch_cards != <[BranchCardVarSpec; 4]>::default()
        || variables.extra_card_event_type.is_some()
        || variables.direct_bottom_left.is_some()
        || variables.direct_bottom_middle_pair.is_some()
        || variables.direct_bottom_right.is_some()
        || variables.explore_event_type.is_some()
        || !named.cards.is_empty()
        || !named.branch_buttons.is_empty()
        || !named.branch_icons.is_empty()
        || named.branch_backgrounds.iter().any(Option::is_some);
    if grouped_data {
        return Some(GroupedRoute);
    }
    // 49x55 digits belong to the grouped-route layout, whatever other digit
    // sets a game also carries.
    let sets = digit_anchor_sets(&index_selection_images(game, &mut Vec::new()));
    let has = |size: (u32, u32)| sets.iter().any(|set| (set.width, set.height) == size);
    if has((49, 55)) {
        Some(GroupedRoute)
    } else if has((26, 30)) {
        Some(FiveCard)
    } else if assets.branch_backgrounds.iter().any(Option::is_some)
        || assets.time_overlays.iter().all(Option::is_some)
    {
        Some(GroupedRoute)
    } else {
        None
    }
}

fn resolve_five_card_runtime(
    game: &Game,
    pack: &SelectionPack,
    assets: &SelectionAssets,
    diagnostics: &mut Vec<Diagnostic>,
) -> FiveCardRuntime {
    let mut runtime = FiveCardRuntime::default();
    let spec = pack.five_card.as_deref().cloned().unwrap_or_default();
    runtime.date_ones = spec.date_ones;
    runtime.date_tens = spec.date_tens;
    runtime.time_rects = spec.time_rects;
    runtime.time_positions = spec.time_positions;
    for (month, selector) in &spec.month_overlays {
        if let Some(asset) = resolve_selector(
            game,
            selector,
            diagnostics,
            &format!("five_card.month_overlays.{month}"),
        ) {
            runtime.month_overlays.insert(*month, asset);
        }
    }
    runtime.plain = spec.cards.is_empty();
    if runtime.plain {
        runtime.skip = Some(FiveCardRuntimeSkip {
            result: FIVE_CARD_DEFAULT_SKIP_RESULT,
            rect: Some(FIVE_CARD_PLAIN_PASS_RECT),
            states: SelectionStateImages::default(),
        });
    } else {
        runtime.skip = spec
            .skip
            .as_ref()
            .map(|skip| resolve_five_card_skip(game, skip, diagnostics));
    }
    if runtime.plain {
        push_diag(
            diagnostics,
            "warning",
            "selection.five_card_mapping_missing",
            "five-card layout without a cards list in the title data; plain controls are used and the title's locks are not applied",
        );
        for index in 0..5usize {
            runtime.cards.push(FiveCardRuntimeCard {
                variable: None,
                result: Some(index as u8),
                rect: SELECTION_FIVE_CARD_FALLBACK_RECTS[index],
                states: SelectionStateImages::default(),
                icon_variable: None,
                icons: [None, None, None, None],
                icon_rect: None,
                rect_from_pack: true,
                hit_mask: None,
            });
        }
        return runtime;
    }
    let mut tokens: BTreeMap<String, String> = BTreeMap::new();
    for state in ["on", "lock", "target", "click"] {
        tokens.insert(state.to_string(), state.to_string());
    }
    for (key, token) in &pack.assets.selection.state_tokens {
        if !token.is_empty() {
            tokens.insert(key.clone(), token.clone());
        }
    }
    let state_position = pack.assets.selection.state_position;
    for (index, card_spec) in spec.cards.iter().enumerate().take(5) {
        let mut states = SelectionStateImages::default();
        if let Some(asset) = card_spec.card.states.get("on") {
            if let Some(resolved) =
                resolve_selector(game, asset, diagnostics, &format!("five_card.cards[{index}].states.on"))
            {
                states.on = Some(resolved);
            }
        }
        for state in ["lock", "target", "click"] {
            if let Some(asset) = card_spec.card.states.get(state) {
                let resolved = resolve_selector(
                    game,
                    asset,
                    diagnostics,
                    &format!("five_card.cards[{index}].states.{state}"),
                );
                match state {
                    "lock" => states.lock = resolved,
                    "target" => states.target = resolved,
                    "click" => states.click = resolved,
                    _ => {}
                }
            }
        }
        if let Some(asset) = card_spec.asset.as_ref() {
            if let Some(resolved) =
                resolve_selector(game, asset, diagnostics, &format!("five_card.cards[{index}].asset"))
            {
                if states.on.is_none() {
                    states.on = Some(resolved);
                }
            }
        }
        if let Some(stem) = card_spec.card.stem.as_ref() {
            for state in ["on", "lock", "target", "click"] {
                if states.get(state).is_some() {
                    continue;
                }
                let Some(token) = tokens.get(state) else {
                    continue;
                };
                let selector = match state_position {
                    StatePosition::Suffix => format!("{stem}{token}"),
                    StatePosition::Prefix => format!("{token}{stem}"),
                };
                if let Some(resolved) = resolve_selector(
                    game,
                    &selector,
                    diagnostics,
                    &format!("five_card.cards[{index}].{state}"),
                ) {
                    match state {
                        "on" => states.on = Some(resolved),
                        "lock" => states.lock = Some(resolved),
                        "target" => states.target = Some(resolved),
                        "click" => states.click = Some(resolved),
                        _ => {}
                    }
                }
            }
        }
        let rect = card_spec
            .rect
            .or_else(|| {
                states
                    .on
                    .as_ref()
                    .or(states.lock.as_ref())
                    .and_then(|asset| selection_asset_design_rect(game, asset))
            })
            .unwrap_or(SELECTION_FIVE_CARD_FALLBACK_RECTS[index.min(4)]);
        let mut icons: [Option<SelectionAssetRef>; 4] = [None, None, None, None];
        for (icon_index, selector) in card_spec.icons.iter().enumerate() {
            if let Some(selector) = selector {
                icons[icon_index] = resolve_selector(
                    game,
                    selector,
                    diagnostics,
                    &format!("five_card.cards[{index}].icons[{icon_index}]"),
                );
            }
        }
        let hit_mask = card_spec
            .hit_mask
            .as_ref()
            .and_then(|selector| load_five_card_hit_mask(game, selector, index, diagnostics));
        runtime.cards.push(FiveCardRuntimeCard {
            variable: card_spec.variable,
            // `cards` is in card order, and card k gives result k.
            result: card_spec.result.or(Some(index as u8)),
            rect,
            states,
            icon_variable: card_spec.icon_variable,
            icons,
            icon_rect: card_spec.icon_rect,
            rect_from_pack: card_spec.rect.is_some(),
            hit_mask,
        });
    }
    let _ = assets;
    runtime
}

/// Resolve the engine-side UI label overlay for a selection pack (including
/// optional legacy `display_labels` command-strip/confirm entries).
pub fn resolve_selection_pack_overlay(
    pack: &SelectionPack,
    sources: &UiLabelRuntimeSources,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedUiLabelOverlay {
    for warning in &pack.warnings {
        diagnostics.push(Diagnostic::new(
            "warning",
            "ui_label_overlay.pack_warning",
            warning.clone(),
            None,
        ));
    }
    let legacy = LegacyLabels {
        command_strip: pack.display_labels.command_strip.clone(),
        opacity_popup: pack.display_labels.opacity_popup.clone(),
        confirm: pack.display_labels.confirm.clone(),
        selection_cards: pack.display_labels.card_roles.clone(),
        selection_actions: pack.display_labels.action_roles.clone(),
        selection_branches: pack.display_labels.branch_buttons.clone(),
        ..LegacyLabels::default()
    };
    let mut effective_sources = sources.clone();
    if effective_sources.pack_source_path.is_none() {
        effective_sources.pack_source_path = pack.source_path.clone();
    }
    resolve_ui_overlay(
        pack.ui_label_overlay.as_ref(),
        &legacy,
        &effective_sources,
        diagnostics,
    )
}

#[derive(Debug, Clone)]
pub struct SelectionScreen {
    pub pack: SelectionPack,
    pub roles: SelectionRoles,
    pub assets: SelectionAssets,
    pub advisory: SelectionAdvisory,
    pub family_prefix: Option<String>,
    pub layout: SelectionLayoutKind,
    pub five_card: Option<Box<FiveCardRuntime>>,
    pub view: SelectionView,
    pub hovered: Option<i32>,
    pub pressed: Option<i32>,
    pub auto_button_state: u8,
    pub last_result: Option<u8>,
    pub preview: bool,
    pub diagnostics: Vec<Diagnostic>,
    pub overlay: Box<ResolvedUiLabelOverlay>,
    cleaned_cache: Rc<RefCell<CommandStripOverlayCache>>,
    overlay_diag_keys: BTreeSet<String>,
    failed_images: BTreeSet<String>,
    diagnostics_emitted: bool,
}

impl SelectionScreen {
    pub fn build(game: &Game, pack: SelectionPack) -> SelectionBuild {
        let mut diagnostics = Vec::new();
        if pack.is_empty() {
            push_diag(
                &mut diagnostics,
                "info",
                "selection.generic_discovery_no_pack",
                "no selection title pack supplied (or pack contains only empty sections); using deterministic vrm.arc asset discovery and permissive generic fallback for omitted title-specific variables (locks/equality icons are unknown without pack mappings)",
            );
        }
        let roles = resolve_roles(game, &pack, &mut diagnostics);
        let advisory = resolve_advisory(game, &mut diagnostics);
        let (family_prefix, mut assets) = resolve_assets(game, &pack, &mut diagnostics);
        // Keep the command strip underlay in both schema locations in sync for
        // introspection by callers.
        if assets.command_strip.underlay.is_none() {
            assets.command_strip.underlay = assets.underlay.clone();
        }
        if assets.underlay.is_none() {
            assets.underlay = assets.command_strip.underlay.clone();
        }
        let recognised = detect_selection_layout_from_assets(game, &assets, &pack);
        let layout = recognised.unwrap_or_default();
        let plain = layout == SelectionLayoutKind::FiveCard
            && pack.five_card.as_ref().is_none_or(|five| five.cards.is_empty());
        if plain {
            // Only what the data names goes behind the plain controls.
            if pack.assets.selection.base.is_none() {
                assets.base = None;
            }
        }
        if layout == SelectionLayoutKind::FiveCard {
            // The geometry guess only knows the grouped-route clock pictures,
            // and an empty or absent entry means no picture.
            for (index, selector) in pack.assets.selection.time_overlays.iter().enumerate() {
                if selector.is_none() {
                    assets.time_overlays[index] = None;
                }
            }
            // A pack that lists overlays has said which times have none.
            if pack.assets.selection.time_overlays.iter().any(Option::is_some) {
                diagnostics.retain(|d| !d.code.starts_with("selection.time_overlay_"));
            }
        }
        let five_card = if layout == SelectionLayoutKind::FiveCard {
            push_diag(
                &mut diagnostics,
                "info",
                "selection.layout_five_card",
                "five-card layout detected/selected (date digit images 26x30, event icons 70x73, two time overlays, no branch pages); card-to-result mapping and rectangles come from title data or image headers",
            );
            Some(Box::new(resolve_five_card_runtime(game, &pack, &assets, &mut diagnostics)))
        } else {
            None
        };
        // The five-card screen can always be shown, on a plain backdrop.
        let usable_reason = if assets.base.is_none() && layout != SelectionLayoutKind::FiveCard {
            Some(
                "selection base asset unresolved (no explicit pack base selector and no deterministic vrm.arc family match)"
                    .to_string(),
            )
        } else {
            None
        };
        if let Some(reason) = &usable_reason {
            push_diag(
                &mut diagnostics,
                "warning",
                "selection.screen_unavailable",
                format!("status-13 selection screen unavailable: {reason}"),
            );
        }
        let mut overlay_diagnostics = Vec::new();
        let overlay = Box::new(resolve_selection_pack_overlay(
            &pack,
            &UiLabelRuntimeSources::default(),
            &mut overlay_diagnostics,
        ));
        diagnostics.extend(overlay_diagnostics);
        let screen = if usable_reason.is_none() {
            Some(SelectionScreen {
                pack: pack.clone(),
                roles: roles.clone(),
                assets: assets.clone(),
                advisory: advisory.clone(),
                family_prefix: family_prefix.clone(),
                layout,
                five_card: five_card.clone(),
                view: SelectionView::Main,
                hovered: None,
                pressed: None,
                auto_button_state: 0,
                last_result: None,
                preview: false,
                diagnostics: diagnostics.clone(),
                overlay,
                cleaned_cache: Rc::new(RefCell::new(CommandStripOverlayCache::default())),
                overlay_diag_keys: BTreeSet::new(),
                failed_images: BTreeSet::new(),
                diagnostics_emitted: false,
            })
        } else {
            None
        };
        SelectionBuild {
            screen,
            pack,
            roles,
            assets,
            advisory,
            diagnostics,
            family_prefix,
            unavailability_reason: usable_reason,
            layout,
            layout_recognised: recognised.is_some(),
        }
    }

    /// Build a screen even when no base/card images are available: draws plain
    /// neutral fallback controls instead of returning no screen. Used when
    /// restoring a pending modal from a save.
    pub fn build_with_plain_fallback(game: &Game, pack: SelectionPack) -> SelectionBuild {
        let mut build = Self::build(game, pack);
        if build.screen.is_some() {
            return build;
        }
        push_diag(
            &mut build.diagnostics,
            "warning",
            "selection.plain_fallback",
            "selection modal images/layout are unavailable; drawing plain neutral fallback controls with all variable-derived locks/icons hidden as available",
        );
        let mut overlay_diagnostics = Vec::new();
        let overlay = Box::new(resolve_selection_pack_overlay(
            &build.pack,
            &UiLabelRuntimeSources::default(),
            &mut overlay_diagnostics,
        ));
        build.diagnostics.extend(overlay_diagnostics);
        let five_card = if build.layout == SelectionLayoutKind::FiveCard {
            // `build` has reported most of these once already.
            let mut again = Vec::new();
            let runtime = resolve_five_card_runtime(game, &build.pack, &build.assets, &mut again);
            for diagnostic in again {
                if !build.diagnostics.contains(&diagnostic) {
                    build.diagnostics.push(diagnostic);
                }
            }
            Some(Box::new(runtime))
        } else {
            None
        };
        let screen = SelectionScreen {
            pack: build.pack.clone(),
            roles: build.roles.clone(),
            assets: build.assets.clone(),
            advisory: build.advisory.clone(),
            family_prefix: build.family_prefix.clone(),
            layout: build.layout,
            five_card,
            view: SelectionView::Main,
            hovered: None,
            pressed: None,
            auto_button_state: 0,
            last_result: None,
            preview: false,
            diagnostics: build.diagnostics.clone(),
            overlay,
            cleaned_cache: Rc::new(RefCell::new(CommandStripOverlayCache::default())),
            overlay_diag_keys: BTreeSet::new(),
            failed_images: BTreeSet::new(),
            diagnostics_emitted: false,
        };
        build.screen = Some(screen);
        build
    }

    pub fn build_with_overlay(
        game: &Game,
        pack: SelectionPack,
        overlay: ResolvedUiLabelOverlay,
    ) -> SelectionBuild {
        let mut build = Self::build(game, pack);
        if let Some(screen) = build.screen.as_mut() {
            screen.set_ui_label_overlay(overlay);
        }
        build
    }

    pub fn drain_diagnostics(&mut self) -> Vec<Diagnostic> {
        std::mem::take(&mut self.diagnostics)
    }

    pub fn set_ui_label_overlay(&mut self, overlay: ResolvedUiLabelOverlay) {
        if *self.overlay != overlay {
            self.overlay = Box::new(overlay);
            self.cleaned_cache.borrow_mut().clear();
            self.overlay_diag_keys.clear();
        }
    }

    pub fn set_overlay(&mut self, overlay: ResolvedUiLabelOverlay) {
        self.set_ui_label_overlay(overlay);
    }

    /// Share an immutable-cleaned-image cache with another command-strip
    /// renderer (in-game strip / selection strip) so each physical asset is
    /// cleaned at most once across both paths.
    pub fn share_overlay_cache(&mut self, cache: Rc<RefCell<CommandStripOverlayCache>>) {
        if !Rc::ptr_eq(&self.cleaned_cache, &cache) {
            self.cleaned_cache = cache;
            self.overlay_diag_keys.clear();
        }
    }

    pub fn overlay_cache_handle(&self) -> Rc<RefCell<CommandStripOverlayCache>> {
        self.cleaned_cache.clone()
    }

    pub fn cleaned_cache_len(&self) -> usize {
        self.cleaned_cache.borrow().len()
    }

    pub fn clean_build_count(&self) -> u64 {
        self.cleaned_cache.borrow().build_count()
    }

    pub fn overlay_clean_builds(&self) -> u64 {
        self.cleaned_cache.borrow().build_count()
    }

    fn note_overlay_diag_once(&mut self, key: String, code: &str, message: String) {
        if self.overlay_diag_keys.insert(key) {
            self.diagnostics
                .push(Diagnostic::new("warning", code, message, None));
        }
    }

    pub fn values_at(&self, vars: &VariableStore) -> SelectionValues {
        let mut values = SelectionValues::read(vars, &self.roles);
        if let Some(five) = self.five_card.as_ref() {
            values.five_card_values = five
                .cards
                .iter()
                .map(|card| match card.variable {
                    Some(index) => read_index(vars, index),
                    None => 0,
                })
                .collect();
            values.five_card_icon_values = five
                .cards
                .iter()
                .map(|card| match card.icon_variable {
                    Some(index) => read_index(vars, index),
                    None => -1,
                })
                .collect();
        }
        values
    }

    pub fn values_from_store(&self, vars: &VariableStore) -> SelectionValues {
        self.values_at(vars)
    }

    pub fn branch_page(&self) -> Option<usize> {
        match self.view {
            SelectionView::Main => None,
            SelectionView::Branch { page } => Some(page),
        }
    }

    pub fn is_branch_open(&self) -> bool {
        matches!(self.view, SelectionView::Branch { .. })
    }

    pub fn visibility(&self, values: &SelectionValues) -> SelectionVisibility {
        SelectionVisibility::compute(values, self.branch_page())
    }

    pub fn sync_auto_state(&mut self, auto_flags: i32) {
        self.auto_button_state = if auto_flags & 0x02 != 0 { 1 } else { 0 };
    }

    pub fn set_hover(&mut self, hit: Option<i32>) {
        self.hovered = hit;
    }

    pub fn set_pressed(&mut self, hit: Option<i32>) {
        self.pressed = hit;
    }

    pub fn clear_pressed(&mut self) {
        self.pressed = None;
    }

    pub fn close_branch(&mut self) {
        if self.is_branch_open() {
            self.view = SelectionView::Main;
            self.hovered = None;
            self.pressed = None;
        }
    }

    /// Restore a saved view (own-format slot round trip). Anything other
    /// than a valid main/branch view resets to the main screen; hover,
    /// pressed and staged results are deliberately not restored.
    pub fn restore_view(&mut self, branch_page: Option<usize>) {
        self.hovered = None;
        self.pressed = None;
        self.last_result = None;
        self.view = match branch_page {
            Some(page) if page < 4 => SelectionView::Branch { page },
            _ => SelectionView::Main,
        };
    }

    pub fn set_view(&mut self, view: SelectionView) {
        self.restore_view(match view {
            SelectionView::Main => None,
            SelectionView::Branch { page } => Some(page),
        });
    }

    pub fn activate_command(
        &mut self,
        slot: u8,
        auto_flags: &mut i32,
    ) -> SelectionCommandAction {
        let action = command_action_for_slot(slot);
        match action {
            SelectionCommandAction::Auto => {
                *auto_flags ^= 0x02;
                self.auto_button_state = if self.auto_button_state == 0 { 1 } else { 0 };
            }
            _ => {}
        }
        action
    }

    pub fn five_card_enabled(&self, index: usize, values: &SelectionValues) -> bool {
        let Some(five) = self.five_card.as_ref() else {
            return false;
        };
        let Some(card) = five.cards.get(index) else {
            return false;
        };
        match card.variable {
            Some(_) => values
                .five_card_values
                .get(index)
                .copied()
                .unwrap_or(0)
                >= 0,
            None => true,
        }
    }

    pub fn five_card_state_name(&self, index: usize, values: &SelectionValues) -> &'static str {
        if !self.five_card_enabled(index, values) {
            return "lock";
        }
        let hit = SELECTION_HIT_FIVE_CARD_BASE + index as i32;
        if self.pressed == Some(hit) {
            "click"
        } else if self.hovered == Some(hit) {
            "target"
        } else {
            "on"
        }
    }

    pub fn five_card_skip_state_name(&self) -> &'static str {
        if self.pressed == Some(SELECTION_HIT_FIVE_CARD_SKIP) {
            "click"
        } else if self.hovered == Some(SELECTION_HIT_FIVE_CARD_SKIP) {
            "target"
        } else {
            "on"
        }
    }

    pub fn activate_hit(&mut self, hit: i32, values: &SelectionValues) -> SelectionAction {
        if hit >= SELECTION_HIT_COMMAND_BASE && hit < SELECTION_HIT_COMMAND_BASE + 10 {
            if self.is_branch_open() {
                return SelectionAction::None;
            }
            return SelectionAction::Command {
                slot: (hit - SELECTION_HIT_COMMAND_BASE) as u8,
            };
        }
        if self.layout == SelectionLayoutKind::FiveCard {
            if hit >= SELECTION_HIT_FIVE_CARD_BASE
                && hit < SELECTION_HIT_FIVE_CARD_BASE + 5
            {
                let index = (hit - SELECTION_HIT_FIVE_CARD_BASE) as usize;
                if !self.five_card_enabled(index, values) {
                    return SelectionAction::Disabled;
                }
                let result = self
                    .five_card
                    .as_ref()
                    .and_then(|five| five.cards.get(index))
                    .and_then(|card| card.result);
                if let Some(result) = result {
                    self.last_result = Some(result);
                    self.hovered = None;
                    self.pressed = None;
                    return SelectionAction::Finish { result };
                }
                return SelectionAction::None;
            }
            if hit == SELECTION_HIT_FIVE_CARD_SKIP
                && let Some(skip) = self.five_card.as_ref().and_then(|five| five.skip.as_ref())
            {
                let result = skip.result;
                self.hovered = None;
                self.pressed = None;
                return SelectionAction::Skip { result };
            }
            return SelectionAction::None;
        }
        if self.is_branch_open() {
            let page = match self.view {
                SelectionView::Branch { page } => page,
                SelectionView::Main => return SelectionAction::None,
            };
            let vis = SelectionVisibility::compute(values, Some(page));
            match hit {
                SELECTION_HIT_BRANCH_INFO => {
                    if !vis.branch_buttons.info_gather_enabled {
                        return SelectionAction::Disabled;
                    }
                    let Some(result) = branch_result_to_final(page, 1) else {
                        return SelectionAction::None;
                    };
                    self.last_result = Some(result);
                    self.view = SelectionView::Main;
                    self.hovered = None;
                    self.pressed = None;
                    SelectionAction::Finish { result }
                }
                SELECTION_HIT_BRANCH_MEETING => {
                    if !vis.branch_buttons.meeting_enabled {
                        return SelectionAction::Disabled;
                    }
                    let Some(result) = branch_result_to_final(page, 2) else {
                        return SelectionAction::None;
                    };
                    self.last_result = Some(result);
                    self.view = SelectionView::Main;
                    self.hovered = None;
                    self.pressed = None;
                    SelectionAction::Finish { result }
                }
                SELECTION_HIT_BRANCH_CLOSE => {
                    self.close_branch();
                    SelectionAction::BranchClosed
                }
                _ => SelectionAction::None,
            }
        } else {
            if !(SELECTION_HIT_MAIN_BASE..SELECTION_HIT_MAIN_BASE + 10).contains(&hit) {
                return SelectionAction::None;
            }
            let slot = (hit - SELECTION_HIT_MAIN_BASE) as usize;
            let vis = SelectionVisibility::compute(values, None);
            let enabled = match slot {
                0 => vis.top_cards[0].enabled,
                1 => vis.top_cards[1].enabled,
                2 => vis.top_cards[2].enabled,
                3 => vis.top_cards[3].enabled,
                4 => vis.top_cards[4].enabled,
                5 => vis.bottom_left.enabled,
                6 => {
                    if values.effective_appearance_flag() == 0 {
                        vis.bottom_middle_pre_unlock.enabled && vis.bottom_middle_pre_unlock.visible
                    } else {
                        vis.bottom_middle_unlocked.enabled && vis.bottom_middle_unlocked.visible
                    }
                }
                7 => vis.bottom_right.enabled,
                8 => vis.explore.enabled,
                9 => vis.skip.enabled,
                _ => false,
            };
            if !enabled {
                return SelectionAction::Disabled;
            }
            if let Some(page) = selection_branch_page_for_slot(slot) {
                self.view = SelectionView::Branch { page };
                self.hovered = None;
                self.pressed = None;
                return SelectionAction::BranchOpened { page };
            }
            if let Some(result) = direct_result_for_slot(slot) {
                self.last_result = Some(result);
                self.hovered = None;
                self.pressed = None;
                return SelectionAction::Finish { result };
            }
            SelectionAction::None
        }
    }

    pub fn main_state_name(&self, slot: usize, values: &SelectionValues) -> &'static str {
        let vis = SelectionVisibility::compute(values, None);
        let enabled = match slot {
            0 => vis.top_cards[0].enabled,
            1 => vis.top_cards[1].enabled,
            2 => vis.top_cards[2].enabled,
            3 => vis.top_cards[3].enabled,
            4 => vis.top_cards[4].enabled,
            5 => vis.bottom_left.enabled,
            6 => {
                if values.effective_appearance_flag() == 0 {
                    vis.bottom_middle_pre_unlock.enabled
                } else {
                    vis.bottom_middle_unlocked.enabled
                }
            }
            7 => vis.bottom_right.enabled,
            8 => vis.explore.enabled,
            9 => vis.skip.enabled,
            _ => false,
        };
        if !enabled {
            return "lock";
        }
        let hit = SELECTION_HIT_MAIN_BASE + slot as i32;
        if self.pressed == Some(hit) {
            "click"
        } else if self.hovered == Some(hit) {
            "target"
        } else {
            "on"
        }
    }

    pub fn branch_state_name(&self, role: &str, values: &SelectionValues) -> &'static str {
        let vis = self.visibility(values);
        let (enabled, hit) = match role {
            "info_gather" => (
                vis.branch_buttons.info_gather_enabled,
                SELECTION_HIT_BRANCH_INFO,
            ),
            "meeting" => (
                vis.branch_buttons.meeting_enabled,
                SELECTION_HIT_BRANCH_MEETING,
            ),
            "close" => (vis.branch_buttons.close_enabled, SELECTION_HIT_BRANCH_CLOSE),
            _ => (false, -1),
        };
        if !enabled {
            return "hidden";
        }
        if self.pressed == Some(hit) {
            "click"
        } else if self.hovered == Some(hit) {
            "target"
        } else {
            "on"
        }
    }

    pub fn command_state_name(&self, slot: u8, auto_flags: i32) -> &'static str {
        let auto_active = (auto_flags & 0x02) != 0;
        match slot {
            4 => {
                if self.pressed == Some(SELECTION_HIT_COMMAND_BASE + slot as i32) {
                    if auto_active { "click2" } else { "click" }
                } else if self.hovered == Some(SELECTION_HIT_COMMAND_BASE + slot as i32) {
                    "target"
                } else if auto_active {
                    "on2"
                } else {
                    "on"
                }
            }
            5 => "off", // skip is an explicit no-op with disabled/off art
            6 => "off", // voice is drawn disabled/off on status 13
            7 => "off", // opacity is drawn disabled/off on status 13
            _ => {
                if self.pressed == Some(SELECTION_HIT_COMMAND_BASE + slot as i32) {
                    "click"
                } else if self.hovered == Some(SELECTION_HIT_COMMAND_BASE + slot as i32) {
                    "target"
                } else {
                    "on"
                }
            }
        }
    }

    pub fn hit_regions(
        &self,
        frame_width: i32,
        frame_height: i32,
        values: &SelectionValues,
    ) -> Vec<MenuHitRegion> {
        let vis = self.visibility(values);
        let mut out = Vec::new();
        if self.layout == SelectionLayoutKind::FiveCard {
            if let Some(five) = self.five_card.as_ref() {
                for (index, card) in five.cards.iter().enumerate() {
                    out.push(MenuHitRegion {
                        index: SELECTION_HIT_FIVE_CARD_BASE + index as i32,
                        label: format!("Card {}", index + 1),
                        rect: scaled_rect(
                            card.hit_mask.as_ref().map_or(card.rect, |mask| mask.rect),
                            frame_width,
                            frame_height,
                        ),
                    });
                }
                if let Some(rect) = five.skip.as_ref().and_then(|skip| skip.rect) {
                    out.push(MenuHitRegion {
                        index: SELECTION_HIT_FIVE_CARD_SKIP,
                        label: "Skip".to_string(),
                        rect: scaled_rect(rect, frame_width, frame_height),
                    });
                }
            }
            for slot in 0..10usize {
                out.push(MenuHitRegion {
                    index: SELECTION_HIT_COMMAND_BASE + slot as i32,
                    label: SELECTION_COMMAND_FALLBACK_LABELS[slot].to_string(),
                    rect: scaled_rect(
                        SELECTION_COMMAND_BUTTON_RECTS[slot],
                        frame_width,
                        frame_height,
                    ),
                });
            }
            return out;
        }
        match self.view {
            SelectionView::Main => {
                for slot in 0..10usize {
                    let Some(rect) = main_slot_rect(slot) else {
                        continue;
                    };
                    out.push(MenuHitRegion {
                        index: SELECTION_HIT_MAIN_BASE + slot as i32,
                        label: self.main_slot_label(slot),
                        rect: scaled_rect(rect, frame_width, frame_height),
                    });
                }
                for slot in 0..10usize {
                    out.push(MenuHitRegion {
                        index: SELECTION_HIT_COMMAND_BASE + slot as i32,
                        label: SELECTION_COMMAND_FALLBACK_LABELS[slot].to_string(),
                        rect: scaled_rect(
                            SELECTION_COMMAND_BUTTON_RECTS[slot],
                            frame_width,
                            frame_height,
                        ),
                    });
                }
            }
            SelectionView::Branch { .. } => {
                if vis.branch_buttons.info_gather_enabled {
                    out.push(MenuHitRegion {
                        index: SELECTION_HIT_BRANCH_INFO,
                        label: self.branch_button_label("info_gather"),
                        rect: scaled_rect(
                            SELECTION_BRANCH_BUTTON_RECTS[0],
                            frame_width,
                            frame_height,
                        ),
                    });
                }
                if vis.branch_buttons.meeting_enabled {
                    out.push(MenuHitRegion {
                        index: SELECTION_HIT_BRANCH_MEETING,
                        label: self.branch_button_label("meeting"),
                        rect: scaled_rect(
                            SELECTION_BRANCH_BUTTON_RECTS[1],
                            frame_width,
                            frame_height,
                        ),
                    });
                }
                out.push(MenuHitRegion {
                    index: SELECTION_HIT_BRANCH_CLOSE,
                    label: self.branch_button_label("close"),
                    rect: scaled_rect(SELECTION_BRANCH_BUTTON_RECTS[2], frame_width, frame_height),
                });
            }
        }
        out
    }

    pub fn hit_at(
        &self,
        x: f32,
        y: f32,
        frame_width: i32,
        frame_height: i32,
        values: &SelectionValues,
    ) -> Option<i32> {
        let regions = self.hit_regions(frame_width, frame_height, values);
        if self.layout == SelectionLayoutKind::FiveCard {
            return self.five_card_hit_at(x, y, frame_width, frame_height, values, &regions);
        }
        for region in regions {
            let rect = region.rect;
            if rect.contains_point(x, y) {
                return Some(region.index);
            }
        }
        None
    }

    /// Topmost first, which is the reverse of the drawing order. A disabled
    /// card covers what is under it and does not react.
    fn five_card_hit_at(
        &self,
        x: f32,
        y: f32,
        frame_width: i32,
        frame_height: i32,
        values: &SelectionValues,
        regions: &[MenuHitRegion],
    ) -> Option<i32> {
        let five = self.five_card.as_ref()?;
        for region in regions.iter().rev() {
            let card_index = usize::try_from(region.index - SELECTION_HIT_FIVE_CARD_BASE)
                .ok()
                .filter(|_| region.index < SELECTION_HIT_FIVE_CARD_SKIP);
            let card = card_index.and_then(|index| five.cards.get(index));
            let inside = match card.and_then(|card| card.hit_mask.as_ref()) {
                Some(mask) => mask.contains(x, y, frame_width, frame_height),
                None => region.rect.contains_point(x, y),
            };
            if !inside {
                continue;
            }
            match (card_index, card) {
                (Some(index), Some(_)) if !self.five_card_enabled(index, values) => {
                    return None;
                }
                _ => return Some(region.index),
            }
        }
        None
    }

    fn main_slot_label(&self, slot: usize) -> String {
        let role_key = match slot {
            0 => "top_0",
            1 => "top_1",
            2 => "top_2",
            3 => "top_3",
            4 => "top_4",
            5 => "bottom_left",
            6 => "bottom_middle",
            7 => "bottom_right",
            _ => "",
        };
        if self.overlay.is_enabled() {
            if let Some(label) = match slot {
                8 => self.overlay.selection_action_label("explore"),
                9 => self.overlay.selection_action_label("skip"),
                6 => self
                    .overlay
                    .selection_card_label("bottom_middle_pre_unlock")
                    .or_else(|| self.overlay.selection_card_label("bottom_middle_unlocked")),
                _ => self.overlay.selection_card_label(role_key),
            } {
                return label.to_string();
            }
        }
        match slot {
            8 => self
                .pack
                .display_labels
                .action_roles
                .get("explore")
                .filter(|label| !label.is_empty())
                .cloned()
                .unwrap_or_else(|| "Explore".into()),
            9 => self
                .pack
                .display_labels
                .action_roles
                .get("skip")
                .filter(|label| !label.is_empty())
                .cloned()
                .unwrap_or_else(|| "Skip".into()),
            _ => self
                .pack
                .display_labels
                .card_roles
                .get(role_key)
                .filter(|label| !label.is_empty())
                .cloned()
                .or_else(|| {
                    if slot == 6 {
                        self.pack
                            .display_labels
                            .card_roles
                            .get("bottom_middle_pre_unlock")
                            .filter(|label| !label.is_empty())
                            .cloned()
                            .or_else(|| {
                                self.pack
                                    .display_labels
                                    .card_roles
                                    .get("bottom_middle_unlocked")
                                    .filter(|label| !label.is_empty())
                                    .cloned()
                            })
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| role_key.replace('_', " ")),
        }
    }

    fn branch_button_label(&self, role: &str) -> String {
        if self.overlay.is_enabled() {
            if let Some(label) = self.overlay.selection_branch_label(role) {
                return label.to_string();
            }
        }
        self.pack
            .display_labels
            .branch_buttons
            .get(role)
            .filter(|label| !label.is_empty())
            .cloned()
            .unwrap_or_else(|| role.replace('_', " "))
    }

    fn selection_main_asset_overlay_label(&self, asset_role: &str) -> Option<String> {
        if !self.overlay.is_enabled() {
            return None;
        }
        let label = match asset_role {
            "action_explore" => self.overlay.selection_action_label("explore"),
            "action_skip" => self.overlay.selection_action_label("skip"),
            other => self.overlay.selection_card_label(other),
        };
        label.map(str::to_string)
    }

    fn selection_branch_overlay_label(&self, role: &str) -> Option<String> {
        if !self.overlay.is_enabled() {
            return None;
        }
        self.overlay.selection_branch_label(role).map(str::to_string)
    }

    fn selection_family_for_asset_role(asset_role: &str) -> SelectionLabelFamily {
        match asset_role {
            "action_explore" | "action_skip" => SelectionLabelFamily::Action,
            _ => SelectionLabelFamily::Card,
        }
    }

    fn selection_geometry_ok(
        &self,
        asset_role: &str,
        state: &str,
        family: SelectionLabelFamily,
        raw: &Image,
    ) -> bool {
        let expected = match family {
            SelectionLabelFamily::Card => {
                selection_expected_geometry(SelectionLabelFamily::Card, asset_role, state)
            }
            SelectionLabelFamily::Action => {
                selection_expected_geometry(SelectionLabelFamily::Action, asset_role, state)
            }
            SelectionLabelFamily::Branch => {
                selection_expected_geometry(SelectionLabelFamily::Branch, asset_role, state)
            }
        };
        expected
            .map(|g| {
                raw.width as i32 == g.width
                    && raw.height as i32 == g.height
                    && (!raw.positioned
                        || (raw.offset_x == g.origin_x && raw.offset_y == g.origin_y))
            })
            .unwrap_or(false)
    }

    fn selection_box_override_present(
        &self,
        asset_role: &str,
        family: SelectionLabelFamily,
    ) -> bool {
        match family {
            SelectionLabelFamily::Card => {
                selection_box_override(SelectionLabelFamily::Card, asset_role, &self.overlay.boxes).is_some()
            }
            SelectionLabelFamily::Action => {
                selection_box_override(SelectionLabelFamily::Action, asset_role, &self.overlay.boxes).is_some()
            }
            SelectionLabelFamily::Branch => {
                selection_box_override(SelectionLabelFamily::Branch, asset_role, &self.overlay.boxes).is_some()
            }
        }
    }

    fn selection_clean_cached(
        &mut self,
        asset: &SelectionAssetRef,
        raw: &Image,
        asset_role: &str,
        state: &str,
        label: &str,
        family: SelectionLabelFamily,
    ) -> std::result::Result<Rc<Image>, String> {
        let key = asset.cache_key();
        let overlay = (*self.overlay).clone();
        let boxes = overlay.boxes.clone();
        let mut cache = self.cleaned_cache.borrow_mut();
        match family {
            SelectionLabelFamily::Card => cache.clean_selection(
                SelectionLabelFamily::Card,
                &key, raw, asset_role, state, label, &overlay, &boxes,
            ),
            SelectionLabelFamily::Action => cache.clean_selection(
                SelectionLabelFamily::Action,
                &key, raw, asset_role, state, label, &overlay, &boxes,
            ),
            SelectionLabelFamily::Branch => cache.clean_selection(
                SelectionLabelFamily::Branch,
                &key, raw, asset_role, state, label, &overlay, &boxes,
            ),
        }
    }

    fn draw_loaded_role_image(
        &self,
        frame: &mut FrameBuffer,
        image: &Image,
        role_rect: Rect,
    ) -> bool {
        let design_rect = if image.positioned {
            Rect::new(
                image.offset_x,
                image.offset_y,
                image.width as i32,
                image.height as i32,
            )
        } else {
            role_rect
        };
        let target = scaled_rect(design_rect, frame.width, frame.height);
        if target.width <= 0 || target.height <= 0 {
            return false;
        }
        frame.draw_image_scaled(image, target.x, target.y, target.width, target.height);
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_selection_overlay_label(
        &self,
        frame: &mut FrameBuffer,
        family: SelectionLabelFamily,
        asset_role: &str,
        state: &str,
        label: &str,
        origin_x: i32,
        origin_y: i32,
        raw: Option<&Image>,
        renderer: &mut Option<&mut TextRenderer>,
    ) {
        let _ = draw_selection_label(
            frame,
            &self.overlay,
            family,
            asset_role,
            state,
            label,
            origin_x,
            origin_y,
            raw,
            renderer.as_deref_mut(),
        );
    }

    /// Draw one of the explore, skip, info or meeting buttons with the overlay
    /// on. `states` are all the role's images; they decide, together, whether
    /// the built-in geometry applies.
    #[allow(clippy::too_many_arguments)]
    fn draw_overlay_button(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        family: SelectionLabelFamily,
        role: &str,
        state: &str,
        asset: Option<&SelectionAssetRef>,
        states: &[(&str, Option<SelectionAssetRef>)],
        rect: Rect,
        fallback_color: [u8; 4],
        fallback_label: &str,
        label: Option<&str>,
        renderer: &mut Option<&mut TextRenderer>,
    ) {
        let code = if family == SelectionLabelFamily::Action {
            "selection.action_overlay_fallback_label"
        } else {
            "selection.branch_overlay_fallback_label"
        };
        let Some((asset, raw)) =
            asset.and_then(|a| self.load_asset_image(game, a).map(|raw| (a, raw)))
        else {
            self.note_overlay_diag_once(
                format!("selection.button.missing|{role}"),
                code,
                format!("button art missing or undecodable for role {role:?} state {state:?}; keeping clean-room fallback control"),
            );
            self.draw_selection_placeholder(
                frame, rect, fallback_color, family, role, state, label, fallback_label, renderer,
            );
            return;
        };
        let Some(label) = label else {
            self.draw_loaded_role_image(frame, &raw, rect);
            return;
        };
        let origin = if raw.positioned {
            (raw.offset_x, raw.offset_y)
        } else {
            (rect.x, rect.y)
        };
        let key = asset.cache_key();
        if self.button_art_matches(game, family, role, states) {
            let overlay = (*self.overlay).clone();
            let cleaned = self.cleaned_cache.borrow_mut().clean_selection(
                family, &key, &raw, role, state, label, &overlay, &overlay.boxes,
            );
            if let Ok(cleaned) = cleaned {
                self.draw_loaded_role_image(frame, &cleaned, rect);
                let (width, height) = (raw.width as i32, raw.height as i32);
                if selection_box_override(family, role, &overlay.boxes).is_some()
                    && selection_button_box(family, role, width, height, &overlay.boxes).is_none()
                {
                    self.note_overlay_diag_once(
                        format!("selection.button.box|{role}"),
                        code,
                        format!("label box for role {role:?} lies outside its image; using the default placement"),
                    );
                }
                self.draw_selection_overlay_label(
                    frame, family, role, state, label, origin.0, origin.1, Some(&raw), renderer,
                );
                return;
            }
        }
        // Other artwork: a plate over the baked label named by title data.
        let baked = selection_button_box(
            family, role, raw.width as i32, raw.height as i32, &self.overlay.boxes,
        );
        if let Some(baked) = baked {
            let plated = self.cleaned_cache.borrow_mut().plate_selection(
                family, &key, &raw, role, state, baked, &self.overlay,
            );
            if let Ok(plated) = plated {
                self.draw_loaded_role_image(frame, &plated, rect);
                let _ = draw_selection_plate_label(
                    frame, &self.overlay, family, role, label, origin, baked, &raw,
                    renderer.as_deref_mut(),
                );
                return;
            }
        }
        self.note_overlay_diag_once(
            format!("selection.button.art|{role}"),
            code,
            format!("art of role {role:?} does not match the built-in geometry and has no usable label box; keeping the baked label"),
        );
        self.draw_loaded_role_image(frame, &raw, rect);
    }

    /// Every state image has the stated size and the `on` image the check
    /// pixels.
    fn button_art_matches(
        &mut self,
        game: &Game,
        family: SelectionLabelFamily,
        role: &str,
        states: &[(&str, Option<SelectionAssetRef>)],
    ) -> bool {
        let mut matched = false;
        for (state, asset) in states {
            let Some(image) = asset.as_ref().and_then(|a| self.load_asset_image(game, a)) else {
                continue;
            };
            let size = selection_expected_geometry(family, role, state);
            if !size.is_some_and(|g| {
                (image.width as i32, image.height as i32) == (g.width, g.height)
            }) {
                return false;
            }
            if *state == "on" {
                matched = selection_button_art_matches(role, &image);
            }
        }
        matched
    }

    fn selection_placeholder_safe_box(
        &self,
        role_rect: Rect,
        family: SelectionLabelFamily,
        asset_role: &str,
        state: &str,
    ) -> Rect {
        let local = selection_safe_box(family, asset_role, state, &self.overlay.boxes);
        match local {
            Some(local) => Rect::new(
                role_rect.x + local.x,
                role_rect.y + local.y,
                local.width.min(role_rect.width).max(1),
                local.height.min(role_rect.height).max(1),
            ),
            None => Rect::new(
                role_rect.x + 4,
                role_rect.y + 4,
                (role_rect.width - 8).max(8),
                (role_rect.height - 8).max(8),
            ),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_selection_placeholder(
        &mut self,
        frame: &mut FrameBuffer,
        role_rect: Rect,
        fallback_color: [u8; 4],
        family: SelectionLabelFamily,
        asset_role: &str,
        state: &str,
        overlay_label: Option<&str>,
        fallback_label: &str,
        renderer: &mut Option<&mut TextRenderer>,
    ) {
        let rect = scaled_rect(role_rect, frame.width, frame.height);
        frame.fill_rect(rect.x, rect.y, rect.width, rect.height, fallback_color);
        frame.draw_rect_outline(rect, [230, 234, 240, 255], 1);
        if self.overlay.is_enabled() {
            if let Some(label) = overlay_label.filter(|text| !text.trim().is_empty()) {
                let safe = self.selection_placeholder_safe_box(
                    role_rect, family, asset_role, state,
                );
                let _ = draw_selection_label_in_rect(
                    frame,
                    &self.overlay,
                    family,
                    asset_role,
                    state,
                    label,
                    safe,
                    None,
                    renderer.as_deref_mut(),
                );
            }
            return;
        }
        if rect.width >= 28 && rect.height >= 12 && !fallback_label.is_empty() {
            let scale = if rect.width >= 120 && rect.height >= 48 {
                2
            } else {
                1
            };
            let max_chars = (rect.width / (6 * scale).max(1)).max(1) as usize;
            let clipped: String = fallback_label.chars().take(max_chars).collect();
            draw_text(
                frame,
                &clipped,
                rect.x + 2,
                rect.y + (rect.height - 7 * scale).max(0) / 2,
                [255, 255, 255, 255],
                scale,
                0,
            );
        }
    }

    fn load_asset_image(&mut self, game: &Game, asset: &SelectionAssetRef) -> Option<Rc<Image>> {
        load_cached_image(&mut self.failed_images, game, asset, "selection", |exc, key| {
            push_diag(
                &mut self.diagnostics,
                "warning",
                "selection.asset_decode_failed",
                format!(
                    "could not decode selection asset {:?} ({key}): {exc}",
                    asset.label()
                ),
            );
        })
    }

    fn draw_asset(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        asset: &SelectionAssetRef,
        role_rect: Rect,
    ) -> bool {
        let Some(image) = self.load_asset_image(game, asset) else {
            return false;
        };
        let design_rect = if image.positioned {
            Rect::new(
                image.offset_x,
                image.offset_y,
                image.width as i32,
                image.height as i32,
            )
        } else {
            role_rect
        };
        let target = scaled_rect(design_rect, frame.width, frame.height);
        if target.width <= 0 || target.height <= 0 {
            return true;
        }
        frame.draw_image_scaled(&image, target.x, target.y, target.width, target.height);
        true
    }

    fn draw_role_asset_with_fallback(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        asset: Option<&SelectionAssetRef>,
        role_rect: Rect,
        fallback_color: [u8; 4],
        label: &str,
    ) {
        let drawn = match asset {
            Some(asset) => self.draw_asset(game, frame, asset, role_rect),
            None => false,
        };
        if !drawn {
            let rect = scaled_rect(role_rect, frame.width, frame.height);
            frame.fill_rect(rect.x, rect.y, rect.width, rect.height, fallback_color);
            frame.draw_rect_outline(rect, [230, 234, 240, 255], 1);
            if rect.width >= 28 && rect.height >= 12 && !label.is_empty() {
                let scale = if rect.width >= 120 && rect.height >= 48 {
                    2
                } else {
                    1
                };
                let max_chars = (rect.width / (6 * scale).max(1)).max(1) as usize;
                let clipped: String = label.chars().take(max_chars).collect();
                draw_text(
                    frame,
                    &clipped,
                    rect.x + 2,
                    rect.y + (rect.height - 7 * scale).max(0) / 2,
                    [255, 255, 255, 255],
                    scale,
                    0,
                );
            }
        }
    }

    fn card_state_image(
        &self,
        role: &str,
        state: &str,
        requested_state: &str,
    ) -> Option<&SelectionAssetRef> {
        let states = self.assets.cards.get(role)?;
        states.get(requested_state).or_else(|| {
            if state == "lock" {
                // Disabled cards disappear if no lock alternate exists.
                None
            } else {
                states.get("on").or_else(|| states.get("target"))
            }
        })
    }

    fn render_main(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        values: &SelectionValues,
        visibility: &SelectionVisibility,
        mut renderer: Option<&mut TextRenderer>,
    ) {
        // Cards/actions over base composite.
        for slot in 0..10usize {
            let Some(rect) = main_slot_rect(slot) else {
                continue;
            };
            let enabled = match slot {
                0 => visibility.top_cards[0].enabled,
                1 => visibility.top_cards[1].enabled,
                2 => visibility.top_cards[2].enabled,
                3 => visibility.top_cards[3].enabled,
                4 => visibility.top_cards[4].enabled,
                5 => visibility.bottom_left.enabled,
                6 => {
                    if values.effective_appearance_flag() == 0 {
                        visibility.bottom_middle_pre_unlock.enabled
                    } else {
                        visibility.bottom_middle_unlocked.enabled
                    }
                }
                7 => visibility.bottom_right.enabled,
                8 => visibility.explore.enabled,
                9 => visibility.skip.enabled,
                _ => false,
            };
            let Some(role) = main_slot_card_role_key(slot, values.effective_appearance_flag())
            else {
                continue;
            };
            let requested_state = self.main_state_name(slot, values);
            let fallback_label = self.main_slot_label(slot);
            let overlay_enabled = self.overlay.is_enabled();
            let overlay_label = self.selection_main_asset_overlay_label(role);
            let family = Self::selection_family_for_asset_role(role);
            // For paired slot, skip drawing hidden variant entirely.
            if slot == 6 {
                let visible_variant = if values.effective_appearance_flag() == 0 {
                    visibility.bottom_middle_pre_unlock.visible
                } else {
                    visibility.bottom_middle_unlocked.visible
                };
                if !visible_variant {
                    continue;
                }
            }
            if overlay_enabled && family == SelectionLabelFamily::Action {
                let states = self.assets.cards.get(role);
                let states = ["on", "lock", "target", "click"].map(|name| {
                    (name, states.and_then(|s| s.get(name)).cloned())
                });
                let (state, asset) = if enabled {
                    let asset = self.card_state_image(role, requested_state, requested_state);
                    (requested_state, asset.cloned())
                } else {
                    // Disabled with no lock asset disappears.
                    let Some(lock) = states[1].1.clone() else {
                        continue;
                    };
                    ("lock", Some(lock))
                };
                let label_role = role.trim_start_matches("action_");
                self.draw_overlay_button(
                    game,
                    frame,
                    family,
                    label_role,
                    state,
                    asset.as_ref(),
                    &states,
                    rect,
                    fallback_card_color(slot, state),
                    &fallback_label,
                    overlay_label.as_deref(),
                    &mut renderer,
                );
                continue;
            }
            if !enabled {
                let lock_asset = self.assets.cards.get(role).and_then(|s| s.lock.clone());
                if let Some(lock_asset) = lock_asset {
                    if !overlay_enabled {
                        self.draw_asset(game, frame, &lock_asset, rect);
                    } else {
                        let raw = self.load_asset_image(game, &lock_asset);
                        match raw {
                            Some(raw) => {
                                let geometry_ok = self.selection_geometry_ok(
                                    role, "lock", family, &raw,
                                ) || self.selection_box_override_present(role, family);
                                if !geometry_ok {
                                    let code = "selection.card_overlay_fallback_label";
self.note_overlay_diag_once(
                                        format!(
                                            "selection.lock.geom|{}|{}",
                                            lock_asset.cache_key(),
                                            role
                                        ),
                                        code,
                                        format!(
                                            "selection art for role {role:?} state \"lock\" has unexpected geometry {}x{}@({},{}); using clean-room fallback with overlay label",
                                            raw.width,
                                            raw.height,
                                            raw.offset_x,
                                            raw.offset_y
                                        ),
                                    );
                                    self.draw_selection_placeholder(
                                        frame,
                                        rect,
                                        fallback_card_color(slot, "lock"),
                                        family,
                                        role,
                                        "lock",
                                        overlay_label.as_deref(),
                                        &fallback_label,
                                        &mut renderer,
                                    );
                                } else if let Some(label) = overlay_label.as_deref() {
                                    if role == "top_2" {
                                        self.draw_loaded_role_image(frame, &raw, rect);
                                        if selection_box_override(SelectionLabelFamily::Card, role,
                                            &self.overlay.boxes)
                                        .is_some()
                                        {
                                            let (ox, oy) = if raw.positioned {
                                                (raw.offset_x, raw.offset_y)
                                            } else {
                                                (rect.x, rect.y)
                                            };
                                            self.draw_selection_overlay_label(
                                                frame,
                                                family,
                                                role,
                                                "lock",
                                                label,
                                                ox,
                                                oy,
                                                Some(&raw),
                                                &mut renderer,
                                            );
                                        }
                                    } else if self.selection_geometry_ok(
                                        role, "lock", family, &raw,
                                    ) || self.selection_box_override_present(role, family)
                                    {
                                        match self.selection_clean_cached(
                                            &lock_asset,
                                            &raw,
                                            role,
                                            "lock",
                                            label,
                                            family,
                                        ) {
                                            Ok(cleaned) => {
                                                self.draw_loaded_role_image(
                                                    frame, &cleaned, rect,
                                                );
                                                let (ox, oy) = if raw.positioned {
                                                    (raw.offset_x, raw.offset_y)
                                                } else {
                                                    (rect.x, rect.y)
                                                };
                                                self.draw_selection_overlay_label(
                                                    frame,
                                                    family,
                                                    role,
                                                    "lock",
                                                    label,
                                                    ox,
                                                    oy,
                                                    Some(&raw),
                                                    &mut renderer,
                                                );
                                            }
                                            Err(message) => {
                                                let code = "selection.card_overlay_fallback_label";
self.note_overlay_diag_once(
                                                    format!(
                                                        "selection.lock.clean|{}|{}|{}",
                                                        lock_asset.cache_key(),
                                                        role,
                                                        message
                                                    ),
                                                    code,
                                                    format!(
                                                        "selection label overlay cleaning skipped for role {role:?} state \"lock\": {message}; using clean-room fallback with label"
                                                    ),
                                                );
                                                self.draw_selection_placeholder(
                                                    frame,
                                                    rect,
                                                    fallback_card_color(slot, "lock"),
                                                    family,
                                                    role,
                                                    "lock",
                                                    Some(label),
                                                    &fallback_label,
                                                    &mut renderer,
                                                );
                                            }
                                        }
                                    } else {
                                        let code = "selection.card_overlay_fallback_label";
self.note_overlay_diag_once(
                                            format!(
                                                "selection.lock.geom|{}|{}",
                                                lock_asset.cache_key(),
                                                role
                                            ),
                                            code,
                                            format!(
                                                "selection art for role {role:?} state \"lock\" has unexpected geometry {}x{}@({},{}); using clean-room fallback with overlay label",
                                                raw.width,
                                                raw.height,
                                                raw.offset_x,
                                                raw.offset_y
                                            ),
                                        );
                                        self.draw_selection_placeholder(
                                            frame,
                                            rect,
                                            fallback_card_color(slot, "lock"),
                                            family,
                                            role,
                                            "lock",
                                            Some(label),
                                            &fallback_label,
                                            &mut renderer,
                                        );
                                    }
                                } else {
                                    self.draw_loaded_role_image(frame, &raw, rect);
                                }
                            }
                            None => {
                                let code = "selection.card_overlay_fallback_label";
                                self.note_overlay_diag_once(
                                    format!(
                                        "selection.lock.missing|{}|{}",
                                        lock_asset.cache_key(),
                                        role
                                    ),
                                    code,
                                    format!(
                                        "selection art could not be decoded for role {role:?} state \"lock\"; keeping clean-room fallback control"
                                    ),
                                );
                                self.draw_selection_placeholder(
                                    frame,
                                    rect,
                                    fallback_card_color(slot, "lock"),
                                    family,
                                    role,
                                    "lock",
                                    overlay_label.as_deref(),
                                    &fallback_label,
                                    &mut renderer,
                                );
                            }
                        }
                    }
                }
                // Disabled with no lock asset disappears.
                continue;
            }
            let asset = self
                .card_state_image(role, requested_state, requested_state)
                .cloned();
            let fallback_color = fallback_card_color(slot, requested_state);
            if !overlay_enabled {
                self.draw_role_asset_with_fallback(
                    game,
                    frame,
                    asset.as_ref(),
                    rect,
                    fallback_color,
                    &fallback_label,
                );
                continue;
            }
            let Some(asset) = asset else {
                let code = "selection.card_overlay_fallback_label";
                self.note_overlay_diag_once(
                    format!("selection.main.missing|{role}|{requested_state}"),
                    code,
                    format!(
                        "selection art missing for role {role:?} state {requested_state:?}; keeping clean-room fallback control"
                    ),
                );
                self.draw_selection_placeholder(
                    frame,
                    rect,
                    fallback_color,
                    family,
                    role,
                    requested_state,
                    overlay_label.as_deref(),
                    &fallback_label,
                    &mut renderer,
                );
                continue;
            };
            let Some(raw) = self.load_asset_image(game, &asset) else {
                let code = "selection.card_overlay_fallback_label";
                self.note_overlay_diag_once(
                    format!(
                        "selection.main.decode|{}|{}",
                        asset.cache_key(),
                        role
                    ),
                    code,
                    format!(
                        "selection art for role {role:?} state {requested_state:?} could not be decoded; using clean-room fallback with overlay label"
                    ),
                );
                self.draw_selection_placeholder(
                    frame,
                    rect,
                    fallback_color,
                    family,
                    role,
                    requested_state,
                    overlay_label.as_deref(),
                    &fallback_label,
                    &mut renderer,
                );
                continue;
            };
            if !(self.selection_geometry_ok(role, requested_state, family, &raw)
                || self.selection_box_override_present(role, family))
            {
                let code = "selection.card_overlay_fallback_label";
                self.note_overlay_diag_once(
                    format!(
                        "selection.main.geom|{}|{}|{}",
                        asset.cache_key(),
                        role,
                        requested_state
                    ),
                    code,
                    format!(
                        "selection art for role {role:?} state {requested_state:?} has unexpected geometry {}x{}@({},{}); using clean-room fallback with overlay label",
                        raw.width,
                        raw.height,
                        raw.offset_x,
                        raw.offset_y
                    ),
                );
                self.draw_selection_placeholder(
                    frame,
                    rect,
                    fallback_color,
                    family,
                    role,
                    requested_state,
                    overlay_label.as_deref(),
                    &fallback_label,
                    &mut renderer,
                );
                continue;
            }
            if role == "top_2" {
                // Extra card has no baked name; keep art untouched. Drawing a
                // label requires an explicit pack box opt-in.
                self.draw_loaded_role_image(frame, &raw, rect);
                if let Some(label) = overlay_label.as_deref() {
                    if selection_box_override(SelectionLabelFamily::Card, role, &self.overlay.boxes).is_some() {
                        let (ox, oy) = if raw.positioned {
                            (raw.offset_x, raw.offset_y)
                        } else {
                            (rect.x, rect.y)
                        };
                        self.draw_selection_overlay_label(
                            frame,
                            family,
                            role,
                            requested_state,
                            label,
                            ox,
                            oy,
                            Some(&raw),
                            &mut renderer,
                        );
                    }
                }
                continue;
            }
            let Some(label) = overlay_label.as_deref() else {
                self.draw_loaded_role_image(frame, &raw, rect);
                continue;
            };
            if self.selection_geometry_ok(role, requested_state, family, &raw)
                || self.selection_box_override_present(role, family)
            {
                match self.selection_clean_cached(
                    &asset,
                    &raw,
                    role,
                    requested_state,
                    label,
                    family,
                ) {
                    Ok(cleaned) => {
                        self.draw_loaded_role_image(frame, &cleaned, rect);
                        let (ox, oy) = if raw.positioned {
                            (raw.offset_x, raw.offset_y)
                        } else {
                            (rect.x, rect.y)
                        };
                        self.draw_selection_overlay_label(
                            frame,
                            family,
                            role,
                            requested_state,
                            label,
                            ox,
                            oy,
                            Some(&raw),
                            &mut renderer,
                        );
                    }
                    Err(message) => {
                        let code = "selection.card_overlay_fallback_label";
                        self.note_overlay_diag_once(
                            format!(
                                "selection.main.clean|{}|{}|{}",
                                asset.cache_key(),
                                role,
                                message
                            ),
                            code,
                            format!(
                                "selection label overlay cleaning skipped for role {role:?} state {requested_state:?}: {message}; using clean-room fallback with label"
                            ),
                        );
                        self.draw_selection_placeholder(
                            frame,
                            rect,
                            fallback_color,
                            family,
                            role,
                            requested_state,
                            Some(label),
                            &fallback_label,
                            &mut renderer,
                        );
                    }
                }
            } else {
                let code = "selection.card_overlay_fallback_label";
                self.note_overlay_diag_once(
                    format!(
                        "selection.main.geom|{}|{}|{}",
                        asset.cache_key(),
                        role,
                        requested_state
                    ),
                    code,
                    format!(
                        "selection art for role {role:?} state {requested_state:?} has unexpected geometry {}x{}@({},{}); using clean-room fallback with overlay label",
                        raw.width,
                        raw.height,
                        raw.offset_x,
                        raw.offset_y
                    ),
                );
                self.draw_selection_placeholder(
                    frame,
                    rect,
                    fallback_color,
                    family,
                    role,
                    requested_state,
                    Some(label),
                    &fallback_label,
                    &mut renderer,
                );
            }
        }

        // Main icons over cards.
        let icon_entries: Vec<(&str, bool, (i32, i32))> = vec![
            (
                "event_occurrence",
                visibility.main_icons.event_occurrence[0],
                SELECTION_TOP_OCCURRENCE_ICON_POSITIONS[0],
            ),
            (
                "event_occurrence",
                visibility.main_icons.event_occurrence[1],
                SELECTION_TOP_OCCURRENCE_ICON_POSITIONS[1],
            ),
            (
                "event_occurrence",
                visibility.main_icons.event_occurrence[2],
                SELECTION_TOP_OCCURRENCE_ICON_POSITIONS[2],
            ),
            (
                "event_occurrence",
                visibility.main_icons.event_occurrence[3],
                SELECTION_TOP_OCCURRENCE_ICON_POSITIONS[3],
            ),
            (
                "normal_event",
                visibility.main_icons.bottom_left_normal,
                SELECTION_BOTTOM_LEFT_ICON_POSITION,
            ),
            (
                "h_event",
                visibility.main_icons.bottom_left_h,
                SELECTION_BOTTOM_LEFT_ICON_POSITION,
            ),
            (
                "normal_event",
                visibility.main_icons.bottom_middle_normal,
                SELECTION_BOTTOM_MIDDLE_ICON_POSITION,
            ),
            (
                "h_event",
                visibility.main_icons.bottom_middle_h,
                SELECTION_BOTTOM_MIDDLE_ICON_POSITION,
            ),
            (
                "normal_event",
                visibility.main_icons.bottom_right_normal,
                SELECTION_BOTTOM_RIGHT_ICON_POSITION,
            ),
            (
                "h_event",
                visibility.main_icons.bottom_right_h,
                SELECTION_BOTTOM_RIGHT_ICON_POSITION,
            ),
            (
                "normal_event",
                visibility.main_icons.explore_normal,
                SELECTION_EXPLORE_ICON_POSITION,
            ),
            (
                "h_event",
                visibility.main_icons.explore_h,
                SELECTION_EXPLORE_ICON_POSITION,
            ),
        ];
        let allow_legacy_icons = self.assets.icon_roles_explicit;
        for (role, visible, (x, y)) in icon_entries {
            if !visible || !allow_legacy_icons {
                continue;
            }
            let rect = Rect::new(x, y, SELECTION_ICON_SIZE, SELECTION_ICON_SIZE);
            let asset = self.assets.main_icons.get(role).cloned();
            self.draw_role_asset_with_fallback(
                game,
                frame,
                asset.as_ref(),
                rect,
                fallback_icon_color(role),
                "",
            );
        }
    }

    fn render_command_strip(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        auto_flags: i32,
        mut renderer: Option<&mut TextRenderer>,
    ) {
        // Underlay first.
        let underlay = self
            .assets
            .command_strip
            .underlay
            .clone()
            .or_else(|| self.assets.underlay.clone());
        let drawn = match underlay.as_ref() {
            Some(asset) => self.draw_asset(game, frame, asset, SELECTION_COMMAND_UNDERLAY_RECT),
            None => false,
        };
        if !drawn {
            let rect = scaled_rect(SELECTION_COMMAND_UNDERLAY_RECT, frame.width, frame.height);
            frame.fill_rect(rect.x, rect.y, rect.width, rect.height, [16, 20, 28, 166]);
        }
        // Ten buttons; no hide button.
        for slot in 0..10usize {
            let rect = SELECTION_COMMAND_BUTTON_RECTS[slot];
            let fallback_label = SELECTION_COMMAND_FALLBACK_LABELS[slot];
            let state = self
                .command_state_name(slot as u8, auto_flags)
                .to_string();
            let (role, asset) = self.command_slot_role_and_asset(slot as u8, &state);
            let overlay_label = if self.overlay.is_enabled() && role != "hide" {
                self.overlay.command_strip_label(&role).map(str::to_string)
            } else {
                None
            };
            let fallback_color = fallback_command_color(slot, &state);
            if let Some(asset) = asset {
                let loaded = self.load_asset_image(game, &asset);
                if let Some(raw) = loaded {
                    let effective_state =
                        command_strip_effective_state_for_image(&role, &state, &raw);
                    let family = command_strip_state_family(&role, &effective_state);
                    let geometry_expected =
                        command_strip_expected_geometry(&role, &effective_state);
                    let has_override =
                        command_strip_box_override(&role, &effective_state, &self.overlay.boxes)
                            .is_some();
                    let geometry_ok = geometry_expected
                        .map(|g| {
                            raw.width as i32 == g.width
                                && raw.height as i32 == g.height
                                && (!raw.positioned
                                    || (raw.offset_x == g.origin_x && raw.offset_y == g.origin_y))
                        })
                        .unwrap_or(false);
                    let overlay_candidate = overlay_label.is_some()
                        && !matches!(
                            family,
                            Some(CommandStripStateFamily::Range)
                                | Some(CommandStripStateFamily::Hide)
                        )
                        && command_strip_default_text_box(&role, &effective_state).is_some();
                    if !geometry_ok && !has_override {
                        self.note_overlay_diag_once(
                            format!(
                                "selection.command_strip.corrupt|{}|{}|{}",
                                asset.cache_key(),
                                role,
                                effective_state
                            ),
                            "selection.command_strip_overlay_fallback_label",
                            format!(
                                "command-strip art for role {role:?} state {effective_state:?} has unexpected geometry {}x{}@({},{}); using clean-room fallback with overlay label",
                                raw.width, raw.height, raw.offset_x, raw.offset_y
                            ),
                        );
                        self.draw_command_strip_fallback(
                            frame,
                            slot,
                            &role,
                            &state,
                            &effective_state,
                            fallback_color,
                            fallback_label,
                            overlay_label.as_deref(),
                            &mut renderer,
                        );
                        continue;
                    }
                    if overlay_candidate {
                        let label_text = overlay_label.as_deref().unwrap_or("");
                        match self.command_cleaned_image(
                            &asset,
                            &raw,
                            &role,
                            &effective_state,
                            label_text,
                        ) {
                            Ok(cleaned) => {
                                let draw_rect = if raw.positioned {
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
                                if target.width > 0 && target.height > 0 {
                                    frame.draw_image_scaled(
                                        &cleaned,
                                        target.x,
                                        target.y,
                                        target.width,
                                        target.height,
                                    );
                                    let _ = draw_command_strip_label(
                                        frame,
                                        &self.overlay,
                                        &role,
                                        &effective_state,
                                        label_text,
                                        draw_rect.x,
                                        draw_rect.y,
                                        Some(&raw),
                                        renderer.as_deref_mut(),
                                    );
                                }
                            }
                            Err(message) => {
                                self.note_overlay_diag_once(
                                    format!(
                                        "selection.command_strip.clean|{}|{}|{}",
                                        asset.cache_key(),
                                        role,
                                        effective_state
                                    ),
                                    "selection.command_strip_overlay_clean_skipped",
                                    format!(
                                        "command-strip overlay cleaning skipped for role {role:?} state {effective_state:?}: {message}; drawing original art"
                                    ),
                                );
                                let _ = self.draw_asset(game, frame, &asset, rect);
                            }
                        }
                    } else {
                        let _ = self.draw_asset(game, frame, &asset, rect);
                    }
                } else {
                    self.draw_command_strip_fallback(
                        frame,
                        slot,
                        &role,
                        &state,
                        &state,
                        fallback_color,
                        fallback_label,
                        overlay_label.as_deref(),
                        &mut renderer,
                    );
                }
            } else {
                self.note_overlay_diag_once(
                    format!("selection.command_strip.missing|{}|{role}", slot),
                    "selection.command_strip_overlay_fallback_label",
                    format!(
                        "command-strip art missing for role {role:?}; keeping readable clean-room fallback control"
                    ),
                );
                self.draw_command_strip_fallback(
                    frame,
                    slot,
                    &role,
                    &state,
                    &state,
                    fallback_color,
                    fallback_label,
                    overlay_label.as_deref(),
                    &mut renderer,
                );
            }
        }
    }

    fn command_slot_role_and_asset(
        &self,
        slot: u8,
        state: &str,
    ) -> (String, Option<SelectionAssetRef>) {
        if slot as usize >= SELECTION_COMMAND_SLOT_ROLES.len() {
            return ("hide".into(), None);
        }
        let slot_role = SELECTION_COMMAND_SLOT_ROLES[slot as usize];
        if slot_role != "title_stop" {
            return (
                slot_role.to_string(),
                self.command_asset_for_slot(slot, state),
            );
        }
        title_stop_role_and_asset(&self.assets.command_strip.buttons, state)
    }

    fn command_cleaned_image(
        &mut self,
        asset: &SelectionAssetRef,
        raw: &Image,
        role: &str,
        state: &str,
        label: &str,
    ) -> std::result::Result<Rc<Image>, String> {
        let key = asset.cache_key();
        let overlay = (*self.overlay).clone();
        self.cleaned_cache.borrow_mut().clean_command_strip(
            &key,
            raw,
            role,
            state,
            label,
            &overlay,
            &overlay.boxes,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_command_strip_fallback(
        &mut self,
        frame: &mut FrameBuffer,
        slot: usize,
        role: &str,
        state: &str,
        style_state: &str,
        fallback_color: [u8; 4],
        fallback_label: &str,
        overlay_label: Option<&str>,
        renderer: &mut Option<&mut TextRenderer>,
    ) {
        let rect = scaled_rect(
            SELECTION_COMMAND_BUTTON_RECTS[slot],
            frame.width,
            frame.height,
        );
        frame.fill_rect(rect.x, rect.y, rect.width, rect.height, fallback_color);
        frame.draw_rect_outline(rect, [230, 234, 240, 255], 1);
        if let Some(label) = overlay_label {
            let origin = SELECTION_COMMAND_BUTTON_RECTS[slot];
            let _ = draw_command_strip_label(
                frame,
                &self.overlay,
                role,
                style_state,
                label,
                origin.x,
                origin.y,
                None,
                renderer.as_deref_mut(),
            );
            return;
        }
        if rect.width >= 28 && rect.height >= 12 && !fallback_label.is_empty() {
            let scale = if rect.width >= 120 && rect.height >= 48 {
                2
            } else {
                1
            };
            let max_chars = (rect.width / (6 * scale).max(1)).max(1) as usize;
            let clipped: String = fallback_label.chars().take(max_chars).collect();
            draw_text(
                frame,
                &clipped,
                rect.x + 2,
                rect.y + (rect.height - 7 * scale).max(0) / 2,
                [255, 255, 255, 255],
                scale,
                0,
            );
        }
        let _ = state;
    }

    fn command_asset_for_slot(&self, slot: u8, state: &str) -> Option<SelectionAssetRef> {
        let role = SELECTION_COMMAND_SLOT_ROLES.get(slot as usize)?;
        if *role == "title_stop" {
            let title = self.assets.command_strip.buttons.get("title");
            let stop = self.assets.command_strip.buttons.get("stop");
            return command_state_from_chain(title, stop, state);
        }
        let button = self.assets.command_strip.buttons.get(*role)?;
        match state {
            "on" => button
                .on
                .clone()
                .or_else(|| button.range.clone())
                .or_else(|| button.off.clone()),
            "off" => button.off.clone().or_else(|| button.on.clone()),
            "target" => button.target.clone().or_else(|| button.on.clone()),
            "click" => button
                .click
                .clone()
                .or_else(|| button.target.clone())
                .or_else(|| button.on.clone()),
            "on2" => button
                .on2
                .clone()
                .or_else(|| button.on.clone())
                .or_else(|| button.play.clone()),
            "click2" => button
                .click2
                .clone()
                .or_else(|| button.click.clone())
                .or_else(|| button.on2.clone()),
            "play" => button.play.clone().or_else(|| button.on.clone()),
            "play_off" => button.play_off.clone().or_else(|| button.off.clone()),
            "range" => button.range.clone().or_else(|| button.on.clone()),
            _ => button.on.clone(),
        }
    }

    fn render_branch(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        values: &SelectionValues,
        visibility: &SelectionVisibility,
        mut renderer: Option<&mut TextRenderer>,
    ) {
        let page = match self.view {
            SelectionView::Branch { page } => page,
            SelectionView::Main => return,
        };
        // Full-screen branch background above main content + command strip.
        let bg = self.assets.branch_backgrounds.get(page).cloned().flatten();
        let drawn = match bg.as_ref() {
            Some(asset) => self.draw_asset(game, frame, asset, FULLSCREEN_BASE),
            None => false,
        };
        if !drawn {
            frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 102]);
        }
        // Branch buttons.
        let roles = ["info_gather", "meeting", "close"];
        for (index, role) in roles.iter().enumerate() {
            let enabled = match *role {
                "info_gather" => visibility.branch_buttons.info_gather_enabled,
                "meeting" => visibility.branch_buttons.meeting_enabled,
                _ => visibility.branch_buttons.close_enabled,
            };
            if !enabled {
                continue;
            }
            let rect = SELECTION_BRANCH_BUTTON_RECTS[index];
            let state = self.branch_state_name(role, values);
            let asset = self
                .assets
                .branch_buttons
                .get(*role)
                .and_then(|states| states.get(state).or_else(|| states.get("on")))
                .cloned();
            let fallback_label = self.branch_button_label(role);
            if !self.overlay.is_enabled() {
                self.draw_role_asset_with_fallback(
                    game,
                    frame,
                    asset.as_ref(),
                    rect,
                    fallback_branch_color(index, state),
                    &fallback_label,
                );
                continue;
            }
            let overlay_label = self.selection_branch_overlay_label(role);
            if *role != "close" {
                let states = self.assets.branch_buttons.get(*role);
                let states = ["on", "target", "click"]
                    .map(|name| (name, states.and_then(|s| s.get(name)).cloned()));
                self.draw_overlay_button(
                    game,
                    frame,
                    SelectionLabelFamily::Branch,
                    role,
                    state,
                    asset.as_ref(),
                    &states,
                    rect,
                    fallback_branch_color(index, state),
                    &fallback_label,
                    overlay_label.as_deref(),
                    &mut renderer,
                );
                continue;
            }
            // Close has only the X icon; never clean or draw by default.
            let loaded = asset
                .as_ref()
                .and_then(|asset| self.load_asset_image(game, asset))
                .filter(|raw| {
                    self.selection_geometry_ok(role, state, SelectionLabelFamily::Branch, raw)
                        || self.selection_box_override_present(role, SelectionLabelFamily::Branch)
                });
            let Some(raw) = loaded else {
                self.note_overlay_diag_once(
                    format!("selection.branch.missing|{role}|{state}"),
                    "selection.branch_overlay_fallback_label",
                    format!("branch button art unusable for role {role:?} state {state:?}; keeping clean-room fallback control"),
                );
                self.draw_selection_placeholder(
                    frame,
                    rect,
                    fallback_branch_color(index, state),
                    SelectionLabelFamily::Branch,
                    role,
                    state,
                    overlay_label.as_deref(),
                    &fallback_label,
                    &mut renderer,
                );
                continue;
            };
            self.draw_loaded_role_image(frame, &raw, rect);
            if let Some(label) = overlay_label.as_deref()
                && selection_box_override(SelectionLabelFamily::Branch, role, &self.overlay.boxes)
                    .is_some()
            {
                let (ox, oy) = if raw.positioned {
                    (raw.offset_x, raw.offset_y)
                } else {
                    (rect.x, rect.y)
                };
                self.draw_selection_overlay_label(
                    frame,
                    SelectionLabelFamily::Branch,
                    role,
                    state,
                    label,
                    ox,
                    oy,
                    Some(&raw),
                    &mut renderer,
                );
            }
        }
        // Branch icons.
        let icons: [(&str, bool, (i32, i32)); 5] = [
            (
                "info_normal",
                visibility.branch_icons.info_normal,
                SELECTION_BRANCH_INFO_ICON_POSITION,
            ),
            (
                "info_h",
                visibility.branch_icons.info_h,
                SELECTION_BRANCH_INFO_ICON_POSITION,
            ),
            (
                "meeting_normal",
                visibility.branch_icons.meeting_normal,
                SELECTION_BRANCH_MEETING_ICON_POSITION,
            ),
            (
                "meeting_h",
                visibility.branch_icons.meeting_h,
                SELECTION_BRANCH_MEETING_ICON_POSITION,
            ),
            (
                "meeting_individual_route",
                visibility.branch_icons.meeting_individual_route,
                SELECTION_BRANCH_MEETING_ICON_POSITION,
            ),
        ];
        let allow_legacy_icons = self.assets.icon_roles_explicit;
        for (role, visible, (x, y)) in icons {
            if !visible || !allow_legacy_icons {
                continue;
            }
            let rect = Rect::new(x, y, SELECTION_ICON_SIZE, SELECTION_ICON_SIZE);
            let asset = self.assets.branch_icons.get(role).cloned();
            self.draw_role_asset_with_fallback(
                game,
                frame,
                asset.as_ref(),
                rect,
                fallback_icon_color(role),
                "",
            );
        }
    }

    fn draw_date_digit_at(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        digit: usize,
        asset: Option<SelectionAssetRef>,
        x: i32,
        y: i32,
        fallback_width: i32,
        fallback_height: i32,
    ) {
        if let Some(asset) = asset {
            if let Some(image) = self.load_asset_image(game, &asset) {
                let width = image.width as i32;
                let height = image.height as i32;
                if width > 0 && height > 0 {
                    let target = scaled_rect(
                        Rect::new(x, y, width, height),
                        frame.width,
                        frame.height,
                    );
                    frame.draw_image_scaled(&image, target.x, target.y, target.width, target.height);
                    return;
                }
            }
        }
        let rect = scaled_rect(
            Rect::new(x, y, fallback_width.max(1), fallback_height.max(1)),
            frame.width,
            frame.height,
        );
        frame.fill_rect(rect.x, rect.y, rect.width, rect.height, [200, 200, 200, 255]);
        draw_text(
            frame,
            &digit.to_string(),
            rect.x + rect.width / 3,
            rect.y + rect.height / 3,
            [20, 20, 20, 255],
            1,
            0,
        );
    }

    /// A card or skip picture: in the title data's rectangle when it gives
    /// one, else where the picture's header puts it.
    fn draw_five_card_picture(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        asset: &SelectionAssetRef,
        rect: Rect,
        rect_from_pack: bool,
    ) {
        if !rect_from_pack {
            self.draw_asset(game, frame, asset, rect);
        } else if let Some(image) = self.load_asset_image(game, asset) {
            draw_in_design_rect(frame, &image, rect);
        }
    }

    fn render_five_card_main(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        values: &SelectionValues,
    ) {
        let Some(five) = self.five_card.as_deref().cloned() else {
            return;
        };
        for (index, card) in five.cards.iter().enumerate() {
            let enabled = self.five_card_enabled(index, values);
            let state = self.five_card_state_name(index, values);
            let asset = match state {
                "lock" => card.states.lock.clone(),
                "click" => card
                    .states
                    .click
                    .clone()
                    .or_else(|| card.states.on.clone()),
                "target" => card
                    .states
                    .target
                    .clone()
                    .or_else(|| card.states.on.clone()),
                _ => card.states.on.clone(),
            };
            if let Some(asset) = asset {
                self.draw_five_card_picture(game, frame, &asset, card.rect, card.rect_from_pack);
            } else if enabled {
                let rect = scaled_rect(card.rect, frame.width, frame.height);
                let color = fallback_card_color(index, state);
                frame.fill_rect(rect.x, rect.y, rect.width, rect.height, color);
                frame.draw_rect_outline(rect, [230, 234, 240, 255], 1);
                if rect.width >= 40 && rect.height >= 18 {
                    let (name, scale) = if five.plain {
                        ("Choice", 2)
                    } else {
                        ("Card", 1)
                    };
                    draw_text(
                        frame,
                        &format!("{name} {}", index + 1),
                        rect.x + 4,
                        rect.y + 4,
                        [255, 255, 255, 255],
                        scale,
                        0,
                    );
                }
            }
        }
        // Icons lie above every card.
        for (index, card) in five.cards.iter().enumerate().take(4) {
            if !self.five_card_enabled(index, values) {
                continue;
            }
            let icon = values
                .five_card_icon_values
                .get(index)
                .and_then(|value| usize::try_from(*value).ok())
                .and_then(|value| card.icons.get(value))
                .and_then(Option::clone);
            let Some(icon) = icon else {
                continue;
            };
            let Some(image) = self.load_asset_image(game, &icon) else {
                continue;
            };
            // Without a position from either source there is no place for it.
            let rect = card.icon_rect.or_else(|| {
                image.positioned.then(|| {
                    Rect::new(
                        image.offset_x,
                        image.offset_y,
                        image.width as i32,
                        image.height as i32,
                    )
                })
            });
            if let Some(rect) = rect {
                draw_in_design_rect(frame, &image, rect);
            }
        }
        if let Some(skip) = five.skip
            && let Some(rect) = skip.rect
        {
            let state = self.five_card_skip_state_name();
            let asset = skip.states.get(state).or(skip.states.on.as_ref());
            if five.plain {
                let rect = scaled_rect(rect, frame.width, frame.height);
                let color = fallback_card_color(0, state);
                frame.fill_rect(rect.x, rect.y, rect.width, rect.height, color);
                frame.draw_rect_outline(rect, [230, 234, 240, 255], 1);
                draw_text(frame, "Pass", rect.x + 4, rect.y + 4, [255, 255, 255, 255], 2, 0);
            } else if let Some(asset) = asset {
                self.draw_five_card_picture(game, frame, asset, rect, false);
            }
        }
    }

    /// Draw the complete status-13 composition in z-order:
    /// base composite (base + time overlay + date digits) -> main cards/
    /// actions/icons -> command strip underlay/buttons -> branch overlay ->
    /// branch buttons/icons. Returns scaled hit regions.
    pub fn render(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        values: &SelectionValues,
    ) -> Vec<MenuHitRegion> {
        self.render_with_renderer(game, frame, values, None)
    }

    pub fn render_with_overlay(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        values: &SelectionValues,
        overlay: Option<&ResolvedUiLabelOverlay>,
    ) -> Vec<MenuHitRegion> {
        if let Some(overlay) = overlay {
            self.set_ui_label_overlay(overlay.clone());
        }
        self.render_with_renderer(game, frame, values, None)
    }

    pub fn render_with_ui_label_overlay(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        values: &SelectionValues,
        overlay: Option<&ResolvedUiLabelOverlay>,
    ) -> Vec<MenuHitRegion> {
        self.render_with_overlay(game, frame, values, overlay)
    }

    pub fn render_with_renderer(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        values: &SelectionValues,
        mut renderer: Option<&mut TextRenderer>,
    ) -> Vec<MenuHitRegion> {
        let visibility = self.visibility(values);
        // Black backdrop + opaque base composite.
        frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 255]);
        let base_drawn = match self.assets.base.clone() {
            Some(asset) => self.draw_asset(game, frame, &asset, FULLSCREEN_BASE),
            None => false,
        };
        if !base_drawn {
            frame.fill_rect(0, 0, frame.width, frame.height, [18, 24, 34, 255]);
        }
        let five_card = self.five_card.as_deref().cloned().unwrap_or_default();
        let month_overlay = u8::try_from(values.month)
            .ok()
            .and_then(|month| five_card.month_overlays.get(&month));
        if self.layout == SelectionLayoutKind::FiveCard
            && let Some(asset) = month_overlay
            && let Some(image) = self.load_asset_image(game, asset)
        {
            if image.positioned {
                self.draw_asset(game, frame, asset, Rect::default());
            } else {
                self.note_overlay_diag_once(
                    format!("month_unplaced:{}", asset.label()),
                    "selection.month_overlay_unplaced",
                    format!(
                        "month overlay {:?} has no position in its header; not drawn",
                        asset.label()
                    ),
                );
            }
        }
        // Time overlay.
        if self.layout == SelectionLayoutKind::FiveCard {
            if let Some(time_index) = visibility.time_overlay.filter(|index| *index < 2) {
                if let Some(asset) = self
                    .assets
                    .time_overlays
                    .get(time_index)
                    .cloned()
                    .flatten()
                {
                    // A place from the title data wins over the header.
                    let rect = five_card.time_rects[time_index];
                    let position = five_card.time_positions[time_index];
                    if let Some(image) = self.load_asset_image(game, &asset) {
                        let size = (image.width as i32, image.height as i32);
                        let rect = rect
                            .or_else(|| position.map(|(x, y)| Rect::new(x, y, size.0, size.1)))
                            .or_else(|| {
                                image.positioned.then(|| {
                                    Rect::new(image.offset_x, image.offset_y, size.0, size.1)
                                })
                            });
                        if let Some(rect) = rect {
                            draw_in_design_rect(frame, &image, rect);
                        }
                    }
                }
            }
        } else if let Some(time_index) = visibility.time_overlay {
            if let Some(asset) = self.assets.time_overlays[time_index].clone() {
                self.draw_asset(game, frame, &asset, SELECTION_TIME_RECTS[time_index]);
            } else {
                let rect = scaled_rect(SELECTION_TIME_RECTS[time_index], frame.width, frame.height);
                frame.fill_rect(rect.x, rect.y, rect.width, rect.height, [90, 120, 170, 220]);
            }
        }
        // Date digits: ones first, tens second (tens on top).
        if self.layout == SelectionLayoutKind::FiveCard {
            if (0..=99).contains(&values.date) {
                let tens = values.date / 10;
                let ones = values.date - 10 * tens;
                if let Some((x, y)) = five_card.date_ones {
                    self.draw_date_digit_at(
                        game,
                        frame,
                        ones as usize,
                        self.assets.date_digits[ones as usize].clone(),
                        x,
                        y,
                        26,
                        30,
                    );
                }
                if let Some((x, y)) = five_card.date_tens {
                    self.draw_date_digit_at(
                        game,
                        frame,
                        tens as usize,
                        self.assets.date_digits[tens as usize].clone(),
                        x,
                        y,
                        26,
                        30,
                    );
                }
            }
        } else {
            for placement in &visibility.date_digits {
                self.draw_date_digit_at(
                    game,
                    frame,
                    placement.digit,
                    self.assets.date_digits[placement.digit].clone(),
                    placement.rect.x,
                    placement.rect.y,
                    placement.rect.width,
                    placement.rect.height,
                );
            }
        }
        if !self.diagnostics_emitted {
            if visibility.time_out_of_range {
                self.diagnostics.push(Diagnostic::new(
                    "warning",
                    "selection.time_out_of_range",
                    format!(
                        "selection time variable value {} is outside 0..2; no time overlay drawn",
                        values.time
                    ),
                    None,
                ));
            }
            if visibility.date_out_of_range {
                self.diagnostics.push(Diagnostic::new(
                    "warning",
                    "selection.date_out_of_range",
                    format!(
                        "selection date variable value {} is outside 0..99; no date digits drawn",
                        values.date
                    ),
                    None,
                ));
            }
            self.diagnostics_emitted = true;
        }
        if self.layout == SelectionLayoutKind::FiveCard {
            self.render_five_card_main(game, frame, values);
        } else {
            match self.view {
                SelectionView::Main => self.render_main(
                    game,
                    frame,
                    values,
                    &visibility,
                    renderer.as_deref_mut(),
                ),
                SelectionView::Branch { page } => {
                    // Branch background replaces main interactive content; the
                    // scene composition draws branch overlay above main content
                    // and command strip, so render main+strip first then overlay.
                    self.render_main(
                        game,
                        frame,
                        values,
                        &visibility,
                        renderer.as_deref_mut(),
                    );
                    let _ = page;
                }
            }
        }
        self.render_command_strip(
            game,
            frame,
            if self.auto_button_state == 1 { 2 } else { 0 },
            renderer.as_deref_mut(),
        );
        if self.layout == SelectionLayoutKind::GroupedRoute {
            if let SelectionView::Branch { .. } = self.view {
                self.render_branch(
                    game,
                    frame,
                    values,
                    &visibility,
                    renderer.as_deref_mut(),
                );
            }
        }
        self.hit_regions(frame.width, frame.height, values)
    }
}

fn command_state_from_chain(
    title: Option<&SelectionCommandButtonAssets>,
    stop: Option<&SelectionCommandButtonAssets>,
    state: &str,
) -> Option<SelectionAssetRef> {
    let lookup = |button: &SelectionCommandButtonAssets| -> Option<SelectionAssetRef> {
        match state {
            "on" => button.on.clone().or_else(|| button.range.clone()),
            "off" => button.off.clone().or_else(|| button.on.clone()),
            "target" => button.target.clone().or_else(|| button.on.clone()),
            "click" => button
                .click
                .clone()
                .or_else(|| button.target.clone())
                .or_else(|| button.on.clone()),
            "on2" => button.on2.clone().or_else(|| button.on.clone()),
            "click2" => button
                .click2
                .clone()
                .or_else(|| button.click.clone())
                .or_else(|| button.on2.clone()),
            "range" => button.range.clone().or_else(|| button.on.clone()),
            "play" => button.play.clone().or_else(|| button.on.clone()),
            "play_off" => button.play_off.clone().or_else(|| button.off.clone()),
            _ => button.on.clone(),
        }
    };
    title.and_then(lookup).or_else(|| stop.and_then(lookup))
}

fn fallback_card_color(slot: usize, state: &str) -> [u8; 4] {
    let base = match slot {
        0 => [60, 82, 110, 255],
        1 => [70, 92, 120, 255],
        2 => [80, 102, 130, 255],
        3 => [90, 112, 140, 255],
        4 => [100, 122, 150, 255],
        5 => [110, 132, 160, 255],
        6 => [120, 142, 170, 255],
        7 => [130, 152, 180, 255],
        8 => [95, 125, 160, 255],
        _ => [85, 115, 150, 255],
    };
    match state {
        "lock" => [45, 48, 55, 255],
        "target" => [130, 160, 200, 255],
        "click" => [170, 120, 190, 255],
        _ => base,
    }
}

fn fallback_command_color(slot: usize, state: &str) -> [u8; 4] {
    let base = [
        20 + slot as u8 * 8,
        24 + slot as u8 * 6,
        32 + slot as u8 * 5,
        205,
    ];
    match state {
        "off" => [50, 52, 58, 205],
        "target" => [120, 140, 170, 230],
        "click" | "click2" => [180, 110, 180, 235],
        "on2" => [60, 130, 160, 235],
        _ => base,
    }
}

fn fallback_branch_color(index: usize, state: &str) -> [u8; 4] {
    let base = match index {
        0 => [90, 120, 170, 230],
        1 => [110, 150, 120, 230],
        _ => [170, 120, 110, 230],
    };
    match state {
        "target" => [160, 170, 220, 240],
        "click" => [220, 170, 230, 245],
        _ => base,
    }
}

fn fallback_icon_color(role: &str) -> [u8; 4] {
    match role {
        "event_occurrence" => [240, 180, 60, 255],
        "normal_event" => [90, 200, 120, 255],
        "h_event" => [220, 100, 120, 255],
        "individual_route" => [170, 120, 220, 255],
        "info_normal" => [90, 200, 120, 255],
        "info_h" => [220, 100, 120, 255],
        "meeting_normal" => [90, 200, 200, 255],
        "meeting_h" => [200, 120, 220, 255],
        "meeting_individual_route" => [240, 200, 90, 255],
        _ => [200, 200, 200, 255],
    }
}

/// Convenience helper returning a clear error when a CLI-owned file cannot be
/// parsed as a selection pack.
pub fn load_selection_pack_file(path: impl AsRef<Path>) -> Result<SelectionPack> {
    SelectionPack::load_file(path).map_err(KaguyaError::Value)
}
