//! Stylized build-D title/main menu and character-name registration dialog.
//!
//! Implements the title/name contract:
//! generic title-pack parsing/validation, deterministic `vrm.arc` header and
//! geometry discovery, title state machine/action dispatch, modal name dialog
//! edit/lock/radio/commit semantics, persistence helpers and display text
//! name-token expansion. No title-specific asset stems, artwork, labels or
//! character names live in this module.

use std::rc::Rc;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use encoding_rs::SHIFT_JIS;
use serde_json::{Map, Value};

use crate::alp::Image;
use crate::binary::{Diagnostic, KaguyaError, Result as KaguyaResult};
use crate::fonts::TextRenderer;
use crate::game::Game;
use crate::params::{ParamsFile, SequenceCommand};
use crate::render::{FrameBuffer, MenuHitRegion, draw_text};
use crate::screen_assets::{
    IndexedImage, draw_in_design_rect, entry_stem, find_vrm_archive, index_vrm_images, load_cached_image,
};
use crate::screen_util::{as_object, optional_string_field, push_diag, warn_unknown_keys};
use crate::ui::{FULLSCREEN_BASE, Rect, scaled_rect};
use crate::ui_labels::{
    ResolvedUiLabelOverlay, UiLabelAlignX, UiLabelAlignY, UiLabelDrawSpec, UiLabelKind,
    UiLabelOverlayPackSpec, UiLabelRuntimeSources,
    clean_name_base_image, clean_name_button_image, clean_name_radio_image,
    clean_name_strip_image, clean_title_button_image, detect_title_stripe_top, draw_label,
    LegacyLabels, legacy_save_load_label_map,
    parse_ui_label_overlay, resolve_label_style, resolve_ui_overlay,
    sample_name_base_role_colors, sample_name_button_role_colors,
    sample_name_strip_role_colors, sample_title_role_colors, title_role_default_stripe_top,
};
use crate::ui_pack::UiPack;

pub const TITLE_SCHEMA_VERSION: u64 = 1;

pub const TITLE_BUTTON_ROLES: [&str; 6] =
    ["start", "continue", "cg", "scene", "music", "exit"];
pub const TITLE_BUTTON_IDS: [u32; 6] = [3, 4, 5, 6, 7, 8];
pub const TITLE_BUTTON_STATES: [&str; 4] = ["off", "lock", "target", "click"];
pub const TITLE_BUTTON_RECTS: [Rect; 6] = [
    Rect::new(0, 223, 317, 52),
    Rect::new(0, 300, 317, 52),
    Rect::new(0, 379, 317, 55),
    Rect::new(0, 458, 317, 54),
    Rect::new(0, 539, 317, 55),
    Rect::new(0, 617, 317, 54),
];
pub const TITLE_DEFAULT_LABELS: [&str; 6] = [
    "Start",
    "Continue",
    "CG Gallery",
    "Scene Replay",
    "Music",
    "Exit",
];

pub const NAME_DIALOG_RADIO_ROLES: [&str; 2] = ["show_next_yes", "show_next_no"];
pub const NAME_DIALOG_RADIO_IDS: [u32; 2] = [9, 10];
pub const NAME_DIALOG_RADIO_RECTS: [Rect; 2] = [
    Rect::new(718, 392, 93, 32),
    Rect::new(836, 392, 93, 32),
];
pub const NAME_DIALOG_RADIO_STATES: [&str; 3] = ["on", "target", "click"];

pub const NAME_DIALOG_BUTTON_ROLES: [&str; 3] = ["reset", "confirm", "close"];
pub const NAME_DIALOG_BUTTON_IDS: [u32; 3] = [6, 7, 8];
pub const NAME_DIALOG_BUTTON_RECTS: [Rect; 3] = [
    Rect::new(363, 440, 153, 47),
    Rect::new(543, 440, 194, 47),
    Rect::new(763, 440, 153, 47),
];
pub const NAME_DIALOG_BUTTON_STATES: [&str; 3] = ["target", "click", "hitcheck"];

pub const NAME_DIALOG_BASE_RECT: Rect = Rect::new(0, 0, 1280, 720);
pub const NAME_DIALOG_LOCK_RECT: Rect = Rect::new(416, 317, 170, 45);
pub const NAME_DIALOG_STRIP_RECT: Rect = Rect::new(349, 392, 579, 32);
pub const NAME_DIALOG_FAMILY_RECT: Rect = Rect::new(421, 321, 160, 36);
pub const NAME_DIALOG_GIVEN_RECT: Rect = Rect::new(654, 321, 218, 36);
pub const NAME_DIALOG_FAMILY_LIMIT: usize = 4;
pub const NAME_DIALOG_GIVEN_LIMIT: usize = 8;
pub const NAME_DIALOG_DISABLED_BG: [u8; 4] = [185, 180, 194, 255];
pub const NAME_DIALOG_DISABLED_FG: [u8; 4] = [128, 128, 128, 255];
pub const NAME_DIALOG_ENABLED_BG: [u8; 4] = [255, 255, 255, 255];
pub const NAME_DIALOG_ENABLED_FG: [u8; 4] = [0, 0, 0, 255];

pub const TITLE_DEFAULT_CONFIG_KEYS: [&str; 3] =
    ["given_name", "family_name", "name_registration_skip"];

pub use crate::ui_pack::StatePosition;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleOverlaySpec {
    pub image: Option<String>,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Default for TitleOverlaySpec {
    fn default() -> Self {
        Self {
            image: None,
            x: 0,
            y: 0,
            z: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TitleButtonSpec {
    pub id: Option<u32>,
    pub rect: Option<Rect>,
    pub stem: Option<String>,
    pub states: BTreeMap<String, String>,
    /// Optional per-state draw rectangles (`state_rects` extension).
    pub state_rects: BTreeMap<String, Rect>,
    /// True when the JSON object carried an explicit `states` object.
    pub states_present: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TitlePackTitleAssets {
    pub background: Option<String>,
    pub overlays: Vec<TitleOverlaySpec>,
    pub state_position: StatePosition,
    pub state_separator: Option<String>,
    pub state_tokens: BTreeMap<String, String>,
    pub buttons: BTreeMap<String, TitleButtonSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TitlePackTitle {
    pub start_script: Option<String>,
    /// The title screen's music, looped.
    pub bgm_ref: Option<String>,
    pub assets: TitlePackTitleAssets,
    pub display_labels: BTreeMap<String, String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogStripSpec {
    pub normal: Option<String>,
    pub on: Option<String>,
}

impl Default for DialogStripSpec {
    fn default() -> Self {
        Self {
            normal: None,
            on: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NameDialogPackAssets {
    pub base: Option<String>,
    pub lock_overlay: Option<String>,
    pub dialog_strip: DialogStripSpec,
    pub state_position: StatePosition,
    pub state_separator: Option<String>,
    pub state_tokens: BTreeMap<String, String>,
    pub radios: BTreeMap<String, TitleButtonSpec>,
    pub buttons: BTreeMap<String, TitleButtonSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameMaskSpec {
    pub family_bit: u8,
    pub given_bit: u8,
    pub default: u8,
}

impl Default for NameMaskSpec {
    fn default() -> Self {
        Self {
            family_bit: 2,
            given_bit: 1,
            default: 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameFieldSpec {
    pub index: u32,
    pub rect: Rect,
    pub limit: usize,
    pub profile_field: String,
    pub token: String,
    pub label: Option<String>,
    /// Whether `limit` was explicitly present in the pack object.
    pub limit_present: bool,
    /// Whether an explicit limit passed integer/range validation.
    pub limit_valid: bool,
}

impl NameFieldSpec {
    pub fn family_default() -> Self {
        Self {
            index: 0,
            rect: NAME_DIALOG_FAMILY_RECT,
            limit: NAME_DIALOG_FAMILY_LIMIT,
            profile_field: "family_name".into(),
            token: "F0 41".into(),
            label: None,
            limit_present: false,
            limit_valid: true,
        }
    }

    pub fn given_default() -> Self {
        Self {
            index: 1,
            rect: NAME_DIALOG_GIVEN_RECT,
            limit: NAME_DIALOG_GIVEN_LIMIT,
            profile_field: "given_name".into(),
            token: "F0 40".into(),
            label: None,
            limit_present: false,
            limit_valid: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameFieldsSpec {
    pub family: NameFieldSpec,
    pub given: NameFieldSpec,
}

impl Default for NameFieldsSpec {
    fn default() -> Self {
        Self {
            family: NameFieldSpec::family_default(),
            given: NameFieldSpec::given_default(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RadioSemanticsSpec {
    pub yes_skip_value: i32,
    pub no_skip_value: i32,
    pub unselected: String,
}

impl Default for RadioSemanticsSpec {
    fn default() -> Self {
        Self {
            yes_skip_value: 0,
            no_skip_value: 1,
            unselected: "unchanged".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameConfigKeys {
    pub given: String,
    pub family: String,
    pub skip: String,
}

impl Default for NameConfigKeys {
    fn default() -> Self {
        Self {
            given: "given_name".into(),
            family: "family_name".into(),
            skip: "name_registration_skip".into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct NameDialogDisplayLabels {
    pub heading: Option<String>,
    pub family: Option<String>,
    pub given: Option<String>,
    pub reset: Option<String>,
    pub confirm: Option<String>,
    pub close: Option<String>,
    pub show_next: Option<String>,
    pub yes: Option<String>,
    pub no: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameTemplateControl {
    pub role: String,
    pub class: String,
    pub id: u32,
    /// Dialog-unit rectangle as stored in the pack.
    pub rect: Rect,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameDialogTemplate {
    pub kind: String,
    pub dialog_units: [i32; 2],
    pub point_size: i32,
    pub weight: i32,
    pub centered: bool,
    pub controls: BTreeMap<String, NameTemplateControl>,
}

/// Placement of the texts a template does not place itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameTemplateLayout {
    pub font_px: i32,
    /// Band the heading is centred in; `None` leaves the heading out.
    pub heading: Option<Rect>,
    /// Family and given label boxes above their fields; `None` draws the
    /// label inside the field.
    pub labels: [Option<Rect>; 2],
}

impl NameDialogTemplate {
    /// Logical 1280x720 panel rectangle (4 pixels per dialog unit, centered).
    pub fn dialog_rect(&self) -> Rect {
        let width = self.dialog_units[0] * 4;
        let height = self.dialog_units[1] * 4;
        Rect::new(
            (1280 - width) / 2,
            (720 - height) / 2,
            width,
            height,
        )
    }

    pub fn control_rect(&self, role: &str) -> Option<Rect> {
        let control = self.controls.get(role)?;
        let dialog = self.dialog_rect();
        Some(Rect::new(
            dialog.x + control.rect.x * 4,
            dialog.y + control.rect.y * 4,
            control.rect.width * 4,
            control.rect.height * 4,
        ))
    }

    pub fn font_height(&self) -> i32 {
        (self.point_size * 3).clamp(12, 48)
    }

    pub fn bold(&self) -> bool {
        self.weight >= 600
    }

    /// Where the field labels and the heading go, in design coordinates.
    pub fn layout(&self) -> NameTemplateLayout {
        let dialog = self.dialog_rect();
        let font_px = self.font_height();
        let bottom = |r: &Rect| r.y + r.height;
        let overlap = |a: &Rect, b: &Rect| {
            a.x < b.x + b.width && b.x < a.x + a.width && a.y < bottom(b) && b.y < bottom(a)
        };
        let controls: Vec<Rect> = self
            .controls
            .keys()
            .filter_map(|role| self.control_rect(role))
            .collect();
        let mut taken = controls.clone();
        let labels = ["family", "given"].map(|role| {
            let edit = self.control_rect(role)?;
            let label = Rect::new(edit.x, edit.y - font_px, edit.width, font_px);
            let inside = label.x >= dialog.x
                && label.y >= dialog.y
                && label.x + label.width <= dialog.x + dialog.width;
            let free = inside && !taken.iter().any(|other| overlap(&label, other));
            free.then(|| {
                taken.push(label);
                label
            })
        });
        // The tallest full-width band above the higher edit that nothing
        // crosses; of equal ones the lowest.
        let limit = ["family", "given"]
            .iter()
            .filter_map(|role| self.control_rect(role))
            .map(|r| r.y)
            .min()
            .unwrap_or(dialog.y + dialog.height);
        taken.sort_by_key(|r| r.y);
        let mut top = dialog.y;
        let mut best: Option<(i32, i32)> = None;
        for (start, end) in taken
            .iter()
            .map(|r| (r.y, bottom(r)))
            .chain(std::iter::once((limit, limit)))
        {
            let height = start.min(limit) - top;
            if height > 0 && best.is_none_or(|(_, h)| height >= h) {
                best = Some((top, height));
            }
            top = top.max(end);
        }
        let heading = best
            .filter(|(_, height)| *height >= font_px)
            .map(|(y, height)| Rect::new(dialog.x, y, dialog.width, height));
        NameTemplateLayout {
            font_px,
            heading,
            labels,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameDialogPack {
    pub assets: NameDialogPackAssets,
    pub mask: NameMaskSpec,
    pub fields: NameFieldsSpec,
    pub radio_semantics: RadioSemanticsSpec,
    pub config_keys: NameConfigKeys,
    pub display_labels: NameDialogDisplayLabels,
    /// Validated native `win32_dialog` template, if present and valid.
    pub template: Option<Box<NameDialogTemplate>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitlePack {
    pub schema_version: u64,
    pub engine_family: Option<String>,
    pub replay_variable: Option<i32>,
    /// Root keys no reader knows.
    pub unknown_root_keys: Vec<String>,
    pub title: TitlePackTitle,
    pub name_dialog: NameDialogPack,
    pub ui_label_overlay: UiLabelOverlayPackSpec,
    pub source_path: Option<PathBuf>,
    pub warnings: Vec<String>,
}

impl Default for TitlePack {
    fn default() -> Self {
        Self {
            schema_version: TITLE_SCHEMA_VERSION,
            engine_family: None,
            replay_variable: None,
            unknown_root_keys: Vec::new(),
            title: TitlePackTitle::default(),
            name_dialog: NameDialogPack::default(),
            ui_label_overlay: UiLabelOverlayPackSpec::default(),
            source_path: None,
            warnings: Vec::new(),
        }
    }
}

impl Default for NameDialogPack {
    fn default() -> Self {
        Self {
            assets: NameDialogPackAssets::default(),
            mask: NameMaskSpec::default(),
            fields: NameFieldsSpec::default(),
            radio_semantics: RadioSemanticsSpec::default(),
            config_keys: NameConfigKeys::default(),
            display_labels: NameDialogDisplayLabels::default(),
            template: None,
        }
    }
}

fn push_code_warning(warnings: &mut Vec<String>, code: &str, message: impl Into<String>) {
    warnings.push(format!("{code}: {}", message.into()));
}

fn parse_int(value: &Value, path: &str) -> std::result::Result<i64, String> {
    value
        .as_i64()
        .ok_or_else(|| format!("{path} must be an integer"))
}

fn parse_bounded_i32(value: &Value, path: &str) -> std::result::Result<i32, String> {
    let v = parse_int(value, path)?;
    i32::try_from(v).map_err(|_| format!("{path} is outside 32-bit integer range"))
}

fn parse_positive_u32(value: &Value, path: &str) -> std::result::Result<u32, String> {
    let v = parse_int(value, path)?;
    if v <= 0 || v > i64::from(u32::MAX) {
        return Err(format!("{path} must be a positive 32-bit integer"));
    }
    Ok(v as u32)
}

fn parse_rect_value(value: &Value, path: &str) -> std::result::Result<Rect, String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{path} must be an array [x, y, width, height]"));
    };
    if items.len() != 4 {
        return Err(format!("{path} must contain exactly 4 integers"));
    }
    let x = parse_bounded_i32(&items[0], &format!("{path}[0]"))?;
    let y = parse_bounded_i32(&items[1], &format!("{path}[1]"))?;
    let w = parse_bounded_i32(&items[2], &format!("{path}[2]"))?;
    let h = parse_bounded_i32(&items[3], &format!("{path}[3]"))?;
    if w <= 0 || h <= 0 {
        return Err(format!("{path} width and height must be positive"));
    }
    Ok(Rect::new(x, y, w, h))
}

fn parse_state_position(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
) -> std::result::Result<Option<StatePosition>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) if s == "suffix" => Ok(Some(StatePosition::Suffix)),
        Some(Value::String(s)) if s == "prefix" => Ok(Some(StatePosition::Prefix)),
        Some(_) => Err(format!(
            "{path}.{key} must be \"suffix\" or \"prefix\""
        )),
    }
}

fn parse_state_tokens(
    value: &Value,
    allowed: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<BTreeMap<String, String>, String> {
    if value.is_null() {
        return Ok(BTreeMap::new());
    }
    let obj = as_object(value, path)?;
    let mut out = BTreeMap::new();
    for (key, item) in obj {
        if !allowed.iter().any(|allowed_key| allowed_key == key) {
            warnings.push(format!("{path}.{key}: unknown state token ignored"));
            continue;
        }
        let Some(text) = item.as_str() else {
            return Err(format!("{path}.{key} must be a string"));
        };
        if text.is_empty() {
            return Err(format!("{path}.{key} must not be empty"));
        }
        out.insert(key.clone(), text.to_string());
    }
    Ok(out)
}

fn parse_state_map(
    value: &Value,
    allowed_states: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<BTreeMap<String, String>, String> {
    let obj = as_object(value, path)?;
    let mut out = BTreeMap::new();
    for (key, item) in obj {
        if !allowed_states.iter().any(|allowed| allowed == key) {
            warnings.push(format!("{path}.{key}: unknown state ignored"));
            continue;
        }
        match item {
            Value::String(text) => {
                if !text.is_empty() {
                    out.insert(key.clone(), text.to_string());
                }
            }
            Value::Null => {}
            _ => warnings.push(format!("{path}.{key}: must be a string; ignored")),
        }
    }
    Ok(out)
}

fn parse_state_rects(
    obj: &Map<String, Value>,
    allowed_states: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) -> BTreeMap<String, Rect> {
    let mut out = BTreeMap::new();
    let Some(value) = obj.get("state_rects").filter(|v| !v.is_null()) else {
        return out;
    };
    let Some(map) = value.as_object() else {
        push_code_warning(
            warnings,
            "title.state_rect_invalid",
            format!("{path}.state_rects: must be an object; ignored"),
        );
        return out;
    };
    for (state, item) in map {
        if !allowed_states.iter().any(|allowed| allowed == state) {
            push_code_warning(
                warnings,
                "title.state_rect_invalid",
                format!("{path}.state_rects.{state}: unknown state ignored"),
            );
            continue;
        }
        if item.is_null() {
            continue;
        }
        match parse_rect_value(item, &format!("{path}.state_rects.{state}")) {
            Ok(rect) => {
                out.insert(state.clone(), rect);
            }
            Err(message) => push_code_warning(
                warnings,
                "title.state_rect_invalid",
                format!("{message}; ignored"),
            ),
        }
    }
    out
}

fn parse_button_spec(
    value: &Value,
    allowed_states: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<TitleButtonSpec, String> {
    let obj = as_object(value, path)?;
    warn_unknown_keys(
        obj,
        &["id", "rect", "stem", "states", "state_rects"],
        path,
        warnings,
    );
    let id = match obj.get("id") {
        None | Some(Value::Null) => None,
        Some(v) => Some(parse_positive_u32(v, &format!("{path}.id"))?),
    };
    let rect = match obj.get("rect") {
        None | Some(Value::Null) => None,
        Some(v) => match parse_rect_value(v, &format!("{path}.rect")) {
            Ok(rect) => Some(rect),
            Err(message) => {
                warnings.push(format!("{message}; ignored"));
                None
            }
        },
    };
    let stem = optional_string_field(obj, "stem", path)?;
    let states_present = obj
        .get("states")
        .is_some_and(|v| !v.is_null());
    let states = match obj.get("states") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(v) => parse_state_map(v, allowed_states, &format!("{path}.states"), warnings)?,
    };
    let state_rects = parse_state_rects(obj, allowed_states, path, warnings);
    Ok(TitleButtonSpec {
        id,
        rect,
        stem,
        states,
        state_rects,
        states_present,
    })
}

fn parse_button_role_map(
    value: &Value,
    roles: &[&str],
    allowed_states: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<BTreeMap<String, TitleButtonSpec>, String> {
    let obj = as_object(value, path)?;
    let mut out = BTreeMap::new();
    for (key, item) in obj {
        if !roles.iter().any(|role| *role == key) {
            warnings.push(format!("{path}.{key}: unknown role ignored"));
            continue;
        }
        out.insert(
            key.clone(),
            parse_button_spec(item, allowed_states, &format!("{path}.{key}"), warnings)?,
        );
    }
    Ok(out)
}

fn parse_overlays(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<Vec<TitleOverlaySpec>, String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{path} must be an array"));
    };
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        let item_path = format!("{path}[{index}]");
        let obj = as_object(item, &item_path)?;
        warn_unknown_keys(obj, &["image", "x", "y", "z"], &item_path, warnings);
        let image = optional_string_field(obj, "image", &item_path)?;
        let x = match obj.get("x") {
            None | Some(Value::Null) => 0,
            Some(v) => parse_bounded_i32(v, &format!("{item_path}.x"))?,
        };
        let y = match obj.get("y") {
            None | Some(Value::Null) => 0,
            Some(v) => parse_bounded_i32(v, &format!("{item_path}.y"))?,
        };
        let z = match obj.get("z") {
            None | Some(Value::Null) => 0,
            Some(v) => parse_bounded_i32(v, &format!("{item_path}.z"))?,
        };
        out.push(TitleOverlaySpec { image, x, y, z });
    }
    Ok(out)
}

fn parse_string_map(
    value: &Value,
    allowed: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
    allow_unknown_keys: bool,
) -> std::result::Result<BTreeMap<String, String>, String> {
    let obj = as_object(value, path)?;
    let mut out = BTreeMap::new();
    for (key, item) in obj {
        if allow_unknown_keys && !allowed.iter().any(|allowed_key| *allowed_key == key) {
            warnings.push(format!("{path}.{key}: unknown key ignored"));
            continue;
        }
        let Some(text) = item.as_str() else {
            return Err(format!("{path}.{key} must be a string"));
        };
        out.insert(key.clone(), text.to_string());
    }
    Ok(out)
}

fn parse_title_assets(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<TitlePackTitleAssets, String> {
    let obj = as_object(value, path)?;
    warn_unknown_keys(
        obj,
        &[
            "background",
            "overlays",
            "state_position",
            "state_separator",
            "state_tokens",
            "buttons",
        ],
        path,
        warnings,
    );
    let background = optional_string_field(obj, "background", path)?;
    let overlays = match obj.get("overlays") {
        None | Some(Value::Null) => Vec::new(),
        Some(v) => parse_overlays(v, &format!("{path}.overlays"), warnings)?,
    };
    let state_position = parse_state_position(obj, "state_position", path)?.unwrap_or_default();
    let state_separator = optional_string_field(obj, "state_separator", path)?;
    let state_tokens = match obj.get("state_tokens") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(v) => parse_state_tokens(
            v,
            &TITLE_BUTTON_STATES,
            &format!("{path}.state_tokens"),
            warnings,
        )?,
    };
    let buttons = match obj.get("buttons") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(v) => parse_button_role_map(
            v,
            &TITLE_BUTTON_ROLES,
            &TITLE_BUTTON_STATES,
            &format!("{path}.buttons"),
            warnings,
        )?,
    };
    Ok(TitlePackTitleAssets {
        background,
        overlays,
        state_position,
        state_separator,
        state_tokens,
        buttons,
    })
}

fn parse_title_pack_section(
    value: &Value,
    warnings: &mut Vec<String>,
) -> std::result::Result<TitlePackTitle, String> {
    if value.is_null() {
        return Ok(TitlePackTitle::default());
    }
    let path = "title";
    let obj = as_object(value, path)?;
    warn_unknown_keys(
        obj,
        &["start_script", "bgm_ref", "assets", "display_labels"],
        path,
        warnings,
    );
    let start_script = optional_string_field(obj, "start_script", path)?;
    let bgm_ref = match obj.get("bgm_ref") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        Some(_) => {
            warnings.push(format!("{path}.bgm_ref: must be a non-empty string; ignored"));
            None
        }
    };
    let assets = match obj.get("assets") {
        None | Some(Value::Null) => TitlePackTitleAssets::default(),
        Some(v) => parse_title_assets(v, &format!("{path}.assets"), warnings)?,
    };
    let display_labels = match obj.get("display_labels") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(v) => parse_string_map(
            v,
            &TITLE_BUTTON_ROLES,
            &format!("{path}.display_labels"),
            warnings,
            true,
        )?,
    };
    Ok(TitlePackTitle {
        start_script,
        bgm_ref,
        assets,
        display_labels,
    })
}

fn parse_name_dialog_assets(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<NameDialogPackAssets, String> {
    let obj = as_object(value, path)?;
    warn_unknown_keys(
        obj,
        &[
            "base",
            "lock_overlay",
            "dialog_strip",
            "state_position",
            "state_separator",
            "state_tokens",
            "radios",
            "buttons",
        ],
        path,
        warnings,
    );
    let base = optional_string_field(obj, "base", path)?;
    let lock_overlay = optional_string_field(obj, "lock_overlay", path)?;
    let dialog_strip = match obj.get("dialog_strip") {
        None | Some(Value::Null) => DialogStripSpec::default(),
        Some(v) => {
            let strip_path = format!("{path}.dialog_strip");
            let strip_obj = as_object(v, &strip_path)?;
            warn_unknown_keys(strip_obj, &["normal", "on"], &strip_path, warnings);
            DialogStripSpec {
                normal: optional_string_field(strip_obj, "normal", &strip_path)?,
                on: optional_string_field(strip_obj, "on", &strip_path)?,
            }
        }
    };
    let state_position = parse_state_position(obj, "state_position", path)?.unwrap_or_default();
    let state_separator = optional_string_field(obj, "state_separator", path)?;
    let state_tokens = match obj.get("state_tokens") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(v) => parse_state_tokens(
            v,
            &["on", "target", "click", "hitcheck", "lock"],
            &format!("{path}.state_tokens"),
            warnings,
        )?,
    };
    let radios = match obj.get("radios") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(v) => parse_button_role_map(
            v,
            &NAME_DIALOG_RADIO_ROLES,
            &NAME_DIALOG_RADIO_STATES,
            &format!("{path}.radios"),
            warnings,
        )?,
    };
    let buttons = match obj.get("buttons") {
        None | Some(Value::Null) => BTreeMap::new(),
        Some(v) => parse_button_role_map(
            v,
            &NAME_DIALOG_BUTTON_ROLES,
            &NAME_DIALOG_BUTTON_STATES,
            &format!("{path}.buttons"),
            warnings,
        )?,
    };
    Ok(NameDialogPackAssets {
        base,
        lock_overlay,
        dialog_strip,
        state_position,
        state_separator,
        state_tokens,
        radios,
        buttons,
    })
}

fn parse_mask_spec(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<NameMaskSpec, String> {
    let obj = as_object(value, path)?;
    warn_unknown_keys(
        obj,
        // "params_field" is in older packs and ignored.
        &["params_field", "family_bit", "given_bit", "default"],
        path,
        warnings,
    );
    let mut mask = NameMaskSpec::default();
    let parse_byte = |key: &str, default: u8| -> std::result::Result<u8, String> {
        match obj.get(key) {
            None | Some(Value::Null) => Ok(default),
            Some(v) => {
                let n = parse_int(v, &format!("{path}.{key}"))?;
                if !(0..=255).contains(&n) {
                    return Err(format!("{path}.{key} must be in 0..=255"));
                }
                Ok(n as u8)
            }
        }
    };
    mask.family_bit = parse_byte("family_bit", mask.family_bit)?;
    mask.given_bit = parse_byte("given_bit", mask.given_bit)?;
    mask.default = parse_byte("default", mask.default)?;
    if mask.family_bit == 0 || mask.given_bit == 0 {
        return Err(format!("{path} family_bit and given_bit must be non-zero"));
    }
    if mask.family_bit == mask.given_bit {
        return Err(format!("{path} family_bit and given_bit must differ"));
    }
    Ok(mask)
}

fn parse_field_spec(
    value: &Value,
    default_spec: NameFieldSpec,
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<NameFieldSpec, String> {
    let obj = as_object(value, path)?;
    warn_unknown_keys(
        obj,
        &[
            "index",
            "rect",
            "limit",
            // In older packs, and ignored.
            "default_source",
            "profile_field",
            "token",
            "label",
        ],
        path,
        warnings,
    );
    let mut spec = default_spec;
    if let Some(v) = obj.get("index") {
        let index = parse_int(v, &format!("{path}.index"))?;
        if index != i64::from(spec.index) {
            return Err(format!(
                "{path}.index must be {} ({:?} field order is fixed)",
                spec.index,
                if spec.index == 0 { "family" } else { "given" }
            ));
        }
    }
    if let Some(v) = obj.get("rect").filter(|v| !v.is_null()) {
        match parse_rect_value(v, &format!("{path}.rect")) {
            Ok(rect) => spec.rect = rect,
            Err(message) => warnings.push(format!("{message}; ignored")),
        }
    }
    match obj.get("limit") {
        None | Some(Value::Null) => {
            spec.limit_present = false;
            spec.limit_valid = true;
        }
        Some(v) => {
            spec.limit_present = true;
            match parse_int(v, &format!("{path}.limit")) {
                Ok(limit) if limit > 0 && limit <= 1024 => {
                    spec.limit = limit as usize;
                    spec.limit_valid = true;
                }
                Ok(_) | Err(_) => {
                    spec.limit_valid = false;
                    push_code_warning(
                        warnings,
                        "title.name_limit_invalid",
                        format!(
                            "{path}.limit must be a positive integer <= 1024; using fallback limit"
                        ),
                    );
                }
            }
        }
    }
    if let Some(v) = obj.get("profile_field") {
        let Some(text) = v.as_str() else {
            return Err(format!("{path}.profile_field must be a string"));
        };
        spec.profile_field = text.to_string();
    }
    if let Some(v) = obj.get("token") {
        let Some(text) = v.as_str() else {
            return Err(format!("{path}.token must be a string"));
        };
        spec.token = text.to_string();
    }
    spec.label = optional_string_field(obj, "label", path)?;
    Ok(spec)
}

fn parse_fields_spec(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<NameFieldsSpec, String> {
    let obj = as_object(value, path)?;
    warn_unknown_keys(obj, &["family", "given"], path, warnings);
    let defaults = NameFieldsSpec::default();
    let family = match obj.get("family") {
        None | Some(Value::Null) => defaults.family,
        Some(v) => parse_field_spec(v, defaults.family, &format!("{path}.family"), warnings)?,
    };
    let given = match obj.get("given") {
        None | Some(Value::Null) => defaults.given,
        Some(v) => parse_field_spec(v, defaults.given, &format!("{path}.given"), warnings)?,
    };
    Ok(NameFieldsSpec { family, given })
}

fn parse_radio_semantics(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<RadioSemanticsSpec, String> {
    let obj = as_object(value, path)?;
    warn_unknown_keys(
        obj,
        &["yes_skip_value", "no_skip_value", "unselected"],
        path,
        warnings,
    );
    let mut spec = RadioSemanticsSpec::default();
    if let Some(v) = obj.get("yes_skip_value") {
        spec.yes_skip_value = parse_bounded_i32(v, &format!("{path}.yes_skip_value"))?;
    }
    if let Some(v) = obj.get("no_skip_value") {
        spec.no_skip_value = parse_bounded_i32(v, &format!("{path}.no_skip_value"))?;
    }
    if spec.yes_skip_value == spec.no_skip_value {
        return Err(format!(
            "{path} yes_skip_value and no_skip_value must differ"
        ));
    }
    if let Some(v) = obj.get("unselected") {
        let Some(text) = v.as_str() else {
            return Err(format!("{path}.unselected must be a string"));
        };
        if text != "unchanged" {
            return Err(format!(
                "{path}.unselected must be \"unchanged\" (got {text:?})"
            ));
        }
        spec.unselected = text.to_string();
    }
    Ok(spec)
}

fn parse_config_keys(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<NameConfigKeys, String> {
    let obj = as_object(value, path)?;
    warn_unknown_keys(obj, &["given", "family", "skip"], path, warnings);
    let mut keys = NameConfigKeys::default();
    for (field, slot) in [
        ("given", &mut keys.given),
        ("family", &mut keys.family),
        ("skip", &mut keys.skip),
    ] {
        if let Some(v) = obj.get(field) {
            let Some(text) = v.as_str() else {
                return Err(format!("{path}.{field} must be a string"));
            };
            if text.is_empty() {
                return Err(format!("{path}.{field} must not be empty"));
            }
            *slot = text.to_string();
        }
    }
    if keys.given == keys.family || keys.given == keys.skip || keys.family == keys.skip {
        return Err(format!("{path} keys must be unique non-empty strings"));
    }
    Ok(keys)
}

fn parse_name_dialog_display_labels(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> std::result::Result<NameDialogDisplayLabels, String> {
    let obj = as_object(value, path)?;
    warn_unknown_keys(
        obj,
        &[
            "heading",
            "family",
            "given",
            "reset",
            "confirm",
            "close",
            "show_next",
            "yes",
            "no",
        ],
        path,
        warnings,
    );
    Ok(NameDialogDisplayLabels {
        heading: optional_string_field(obj, "heading", path)?,
        family: optional_string_field(obj, "family", path)?,
        given: optional_string_field(obj, "given", path)?,
        reset: optional_string_field(obj, "reset", path)?,
        confirm: optional_string_field(obj, "confirm", path)?,
        close: optional_string_field(obj, "close", path)?,
        show_next: optional_string_field(obj, "show_next", path)?,
        yes: optional_string_field(obj, "yes", path)?,
        no: optional_string_field(obj, "no", path)?,
    })
}

fn parse_name_template(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<NameDialogTemplate> {
    let invalid = |warnings: &mut Vec<String>, reason: &str| {
        push_code_warning(
            warnings,
            "title.name_template_invalid",
            format!("{path}: {reason}; template ignored"),
        );
        None
    };
    let Some(obj) = value.as_object() else {
        return invalid(warnings, "must be a JSON object");
    };
    warn_unknown_keys(
        obj,
        &["kind", "dialog_units", "font", "centered", "controls"],
        path,
        warnings,
    );
    let kind = match obj.get("kind").and_then(Value::as_str) {
        Some("win32_dialog") => "win32_dialog".to_string(),
        _ => return invalid(warnings, "kind must be \"win32_dialog\""),
    };
    let dialog_units = match obj.get("dialog_units").and_then(Value::as_array) {
        Some(items) if items.len() == 2 => {
            let read = |idx: usize| {
                items[idx]
                    .as_i64()
                    .filter(|v| *v > 0 && *v <= 4096)
                    .map(|v| v as i32)
            };
            match (read(0), read(1)) {
                (Some(w), Some(h)) => [w, h],
                _ => {
                    return invalid(
                        warnings,
                        "dialog_units must be two positive integers <= 4096",
                    )
                }
            }
        }
        _ => {
            return invalid(
                warnings,
                "dialog_units must be two positive integers <= 4096",
            )
        }
    };
    let mut point_size = 9i32;
    let mut weight = 400i32;
    if let Some(font) = obj.get("font").filter(|v| !v.is_null()) {
        if let Some(font_obj) = font.as_object() {
            warn_unknown_keys(
                font_obj,
                &["point_size", "weight"],
                &format!("{path}.font"),
                warnings,
            );
            if let Some(v) = font_obj.get("point_size").filter(|v| !v.is_null()) {
                match v.as_i64() {
                    Some(n) if n > 0 && n <= 1000 => point_size = n as i32,
                    _ => warnings.push(format!(
                        "{path}.font.point_size: must be a positive integer; using default 9"
                    )),
                }
            }
            if let Some(v) = font_obj.get("weight").filter(|v| !v.is_null()) {
                match v.as_i64() {
                    Some(n) if (1..=1000).contains(&n) => weight = n as i32,
                    _ => warnings.push(format!(
                        "{path}.font.weight: must be a positive integer; using default 400"
                    )),
                }
            }
        } else {
            warnings.push(format!("{path}.font: must be an object; ignored"));
        }
    }
    let centered = match obj.get("centered") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(v)) => *v,
        Some(_) => {
            warnings.push(format!("{path}.centered: must be a boolean; ignored"));
            false
        }
    };
    let Some(items) = obj.get("controls").and_then(Value::as_array) else {
        return invalid(warnings, "controls must be a non-empty array");
    };
    if items.is_empty() {
        return invalid(warnings, "controls must be a non-empty array");
    }
    const REQUIRED: [&str; 4] = ["family", "given", "confirm", "close"];
    const OPTIONAL: [&str; 2] = ["reset", "show_next_skip"];
    let class_valid = |role: &str, class: &str| -> bool {
        match role {
            "family" | "given" => class == "edit",
            "reset" | "confirm" | "close" => class == "button",
            // The documented template example uses "checkbox"; the
            // validation prose says button. Accept both for the checkbox.
            "show_next_skip" => class == "button" || class == "checkbox",
            _ => false,
        }
    };
    let mut controls: BTreeMap<String, NameTemplateControl> = BTreeMap::new();
    let mut invalid_reason: Option<String> = None;
    for (index, item) in items.iter().enumerate() {
        let ctrl_path = format!("{path}.controls[{index}]");
        let Some(ctrl_obj) = item.as_object() else {
            push_code_warning(
                warnings,
                "title.name_template_control_ignored",
                format!("{ctrl_path}: control must be an object; ignored"),
            );
            continue;
        };
        warn_unknown_keys(
            ctrl_obj,
            &["role", "class", "id", "rect"],
            &ctrl_path,
            warnings,
        );
        // A rectangle that is not four integers only drops its control; one
        // outside the dialog or without a size spoils the whole template.
        let four = ctrl_obj
            .get("rect")
            .and_then(Value::as_array)
            .filter(|items| items.len() == 4)
            .and_then(|items| {
                let values: Vec<i64> = items.iter().filter_map(Value::as_i64).collect();
                <[i64; 4]>::try_from(values).ok()
            });
        let rect = match four {
            Some([x, y, w, h]) => {
                let fits = |start: i64, size: i64, limit: i32| {
                    start >= 0
                        && size > 0
                        && start.checked_add(size).is_some_and(|end| end <= i64::from(limit))
                };
                if !fits(x, w, dialog_units[0]) || !fits(y, h, dialog_units[1]) {
                    invalid_reason = Some(format!(
                        "{ctrl_path}.rect must be a positive rectangle inside dialog_units [0,{}]x[0,{}]",
                        dialog_units[0], dialog_units[1]
                    ));
                    break;
                }
                Some(Rect::new(x as i32, y as i32, w as i32, h as i32))
            }
            None => None,
        };
        let role = ctrl_obj.get("role").and_then(Value::as_str).unwrap_or("");
        let class = ctrl_obj.get("class").and_then(Value::as_str).unwrap_or("");
        let is_known_role = REQUIRED.contains(&role) || OPTIONAL.contains(&role);
        if !is_known_role {
            push_code_warning(
                warnings,
                "title.name_template_control_ignored",
                format!("{ctrl_path}: unknown role {role:?}; ignored"),
            );
            continue;
        }
        if !class_valid(role, class) {
            push_code_warning(
                warnings,
                "title.name_template_control_ignored",
                format!(
                    "{ctrl_path}: role {role:?} has invalid class {class:?}; ignored"
                ),
            );
            continue;
        }
        let id = match ctrl_obj.get("id").and_then(Value::as_i64) {
            Some(n) if (0..=i64::from(u32::MAX)).contains(&n) => n as u32,
            _ => {
                push_code_warning(
                    warnings,
                    "title.name_template_control_ignored",
                    format!("{ctrl_path}.id: must be a non-negative 32-bit integer; ignored"),
                );
                continue;
            }
        };
        let Some(rect) = rect else {
            push_code_warning(
                warnings,
                "title.name_template_control_ignored",
                format!("{ctrl_path}.rect must be four integers; ignored"),
            );
            continue;
        };
        if controls.contains_key(role) {
            if REQUIRED.contains(&role) {
                invalid_reason = Some(format!("duplicate required control role {role:?}"));
                break;
            }
            push_code_warning(
                warnings,
                "title.name_template_control_ignored",
                format!("{ctrl_path}: duplicate optional role {role:?}; ignored"),
            );
            continue;
        }
        controls.insert(
            role.to_string(),
            NameTemplateControl {
                role: role.to_string(),
                class: class.to_string(),
                id,
                rect,
            },
        );
    }
    if let Some(reason) = invalid_reason {
        return invalid(warnings, &reason);
    }
    for role in REQUIRED {
        if !controls.contains_key(role) {
            return invalid(warnings, &format!("missing required control role {role:?}"));
        }
    }
    Some(NameDialogTemplate {
        kind,
        dialog_units,
        point_size,
        weight,
        centered,
        controls,
    })
}

fn parse_name_dialog_section(
    value: &Value,
    warnings: &mut Vec<String>,
) -> std::result::Result<NameDialogPack, String> {
    if value.is_null() {
        return Ok(NameDialogPack::default());
    }
    let path = "name_dialog";
    let obj = as_object(value, path)?;
    warn_unknown_keys(
        obj,
        &[
            "assets",
            "mask",
            "fields",
            "radio_semantics",
            "config_keys",
            "display_labels",
            "template",
        ],
        path,
        warnings,
    );
    let mut pack = NameDialogPack::default();
    if let Some(v) = obj.get("template").filter(|v| !v.is_null()) {
        pack.template = parse_name_template(v, &format!("{path}.template"), warnings)
            .map(Box::new);
    }
    if let Some(v) = obj.get("assets").filter(|v| !v.is_null()) {
        pack.assets = parse_name_dialog_assets(v, &format!("{path}.assets"), warnings)?;
    }
    if let Some(v) = obj.get("mask").filter(|v| !v.is_null()) {
        pack.mask = parse_mask_spec(v, &format!("{path}.mask"), warnings)?;
    }
    if let Some(v) = obj.get("fields").filter(|v| !v.is_null()) {
        pack.fields = parse_fields_spec(v, &format!("{path}.fields"), warnings)?;
    }
    if let Some(v) = obj.get("radio_semantics").filter(|v| !v.is_null()) {
        pack.radio_semantics =
            parse_radio_semantics(v, &format!("{path}.radio_semantics"), warnings)?;
    }
    if let Some(v) = obj.get("config_keys").filter(|v| !v.is_null()) {
        pack.config_keys = parse_config_keys(v, &format!("{path}.config_keys"), warnings)?;
    }
    if let Some(v) = obj.get("display_labels").filter(|v| !v.is_null()) {
        pack.display_labels =
            parse_name_dialog_display_labels(v, &format!("{path}.display_labels"), warnings)?;
    }
    Ok(pack)
}

impl TitlePack {
    pub fn from_json_str(text: &str) -> std::result::Result<Self, String> {
        let value: Value =
            serde_json::from_str(text).map_err(|e| format!("invalid title pack JSON: {e}"))?;
        Self::from_value(&value)
    }

    pub fn load_file(path: impl AsRef<Path>) -> std::result::Result<Self, String> {
        let path = path.as_ref();
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("could not read title pack {}: {e}", path.display()))?;
        let mut pack = Self::from_json_str(&text)
            .map_err(|e| format!("invalid title pack {}: {e}", path.display()))?;
        pack.source_path = Some(path.to_path_buf());
        Ok(pack)
    }

    pub fn from_value(value: &Value) -> std::result::Result<Self, String> {
        let root = as_object(value, "title pack")?;
        let mut warnings = Vec::new();
        let unknown_root_keys = crate::pack_file::note_unknown_root_keys(root, &mut warnings);
        let schema_version = match root.get("schema_version") {
            None | Some(Value::Null) => TITLE_SCHEMA_VERSION,
            Some(Value::Number(n)) => {
                let Some(v) = n.as_u64() else {
                    return Err("schema_version must be the integer 1".into());
                };
                if v != TITLE_SCHEMA_VERSION {
                    return Err(format!(
                        "unsupported schema_version {v}; expected {TITLE_SCHEMA_VERSION}"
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
        let replay_variable = match root.get("variables") {
            None | Some(Value::Null) => None,
            Some(v) => {
                let obj = as_object(v, "variables")?;
                // Entries meant for another reader are silent; others are not.
                let known = crate::pack_file::KNOWN_VARIABLE_KEYS;
                warn_unknown_keys(obj, known, "variables", &mut warnings);
                match obj.get("replay") {
                    None | Some(Value::Null) => None,
                    Some(v) => crate::pack_file::parse_variable_entry_value(
                        v,
                        "variables.replay",
                        true,
                    )?,
                }
            }
        };
        let title = match root.get("title") {
            None | Some(Value::Null) => TitlePackTitle::default(),
            Some(v) => parse_title_pack_section(v, &mut warnings)?,
        };
        let name_dialog = match root.get("name_dialog") {
            None | Some(Value::Null) => NameDialogPack::default(),
            Some(v) => parse_name_dialog_section(v, &mut warnings)?,
        };
        let ui_label_overlay = match root.get("ui_label_overlay") {
            None | Some(Value::Null) => UiLabelOverlayPackSpec::default(),
            Some(v) => parse_ui_label_overlay(v, "ui_label_overlay", &mut warnings),
        };
        Ok(Self {
            schema_version,
            engine_family,
            replay_variable,
            unknown_root_keys,
            title,
            name_dialog,
            ui_label_overlay,
            source_path: None,
            warnings,
        })
    }
}

pub fn load_title_pack_file(path: impl AsRef<Path>) -> KaguyaResult<TitlePack> {
    TitlePack::load_file(path).map_err(KaguyaError::Value)
}

fn legacy_title_label_map(pack: &TitlePack) -> BTreeMap<String, String> {
    pack.title
        .display_labels
        .iter()
        .filter(|(_, value)| !value.is_empty())
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

fn legacy_name_dialog_label_map(pack: &TitlePack) -> BTreeMap<String, String> {
    let labels = &pack.name_dialog.display_labels;
    let mut out = BTreeMap::new();
    for (key, value) in [
        ("heading", labels.heading.as_deref()),
        ("family", labels.family.as_deref()),
        ("given", labels.given.as_deref()),
        ("reset", labels.reset.as_deref()),
        ("confirm", labels.confirm.as_deref()),
        ("close", labels.close.as_deref()),
        ("show_next", labels.show_next.as_deref()),
        ("yes", labels.yes.as_deref()),
        ("no", labels.no.as_deref()),
    ] {
        if let Some(text) = value.filter(|s| !s.is_empty()) {
            out.insert(key.to_string(), text.to_string());
        }
    }
    out
}

pub fn resolve_pack_ui_overlay(
    pack: &TitlePack,
    sources: &UiLabelRuntimeSources,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedUiLabelOverlay {
    resolve_pack_ui_overlay_with_save_load(pack, &BTreeMap::new(), sources, diagnostics)
}

pub fn resolve_pack_ui_overlay_with_save_load(
    pack: &TitlePack,
    legacy_save_load: &BTreeMap<String, String>,
    sources: &UiLabelRuntimeSources,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedUiLabelOverlay {
    let legacy = LegacyLabels {
        title: legacy_title_label_map(pack),
        name_dialog: legacy_name_dialog_label_map(pack),
        save_load: legacy_save_load.clone(),
        ..LegacyLabels::default()
    };
    let mut effective_sources = sources.clone();
    if effective_sources.pack_source_path.is_none() {
        effective_sources.pack_source_path = pack.source_path.clone();
    }
    resolve_ui_overlay(&pack.ui_label_overlay, &legacy, &effective_sources, diagnostics)
}

fn legacy_likability_label_map(pack: &UiPack) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    if let Some(likability) = pack.likability.as_ref() {
        out.extend(likability.display_labels.overlay_legacy_map());
    }
    if let Some(value) = pack
        .legacy_display_labels
        .as_ref()
        .and_then(|value| value.get("likability"))
        .filter(|value| !value.is_null())
    {
        let mut warnings = Vec::new();
        let parsed = crate::likability::parse_likability_display_labels(
            value,
            "display_labels.likability",
            &mut warnings,
        );
        for (role, label) in parsed.overlay_legacy_map() {
            out.entry(role).or_insert(label);
        }
    }
    out
}

/// Every legacy label a UI pack carries.
fn ui_pack_legacy_labels(pack: &UiPack) -> LegacyLabels {
    let mut legacy = LegacyLabels {
        save_load: legacy_save_load_label_map(&pack.save_load.display_labels.explicit),
        likability: legacy_likability_label_map(pack),
        ..LegacyLabels::default()
    };
    for value in [&pack.legacy_display_labels, &pack.selection].into_iter().flatten() {
        legacy.add_display_labels(value);
    }
    legacy
}

pub fn resolve_ui_pack_overlay(
    pack: &UiPack,
    sources: &UiLabelRuntimeSources,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedUiLabelOverlay {
    let legacy = ui_pack_legacy_labels(pack);
    let mut effective_sources = sources.clone();
    if effective_sources.pack_source_path.is_none() {
        effective_sources.pack_source_path = pack.source_path.clone();
    }
    resolve_ui_overlay(&pack.ui_label_overlay, &legacy, &effective_sources, diagnostics)
}

pub fn resolve_combined_ui_overlay(
    title_pack: Option<&TitlePack>,
    ui_pack: Option<&UiPack>,
    sources: &UiLabelRuntimeSources,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedUiLabelOverlay {
    resolve_combined_ui_overlay_with_selection(
        title_pack,
        ui_pack,
        None,
        sources,
        diagnostics,
    )
}

pub fn resolve_combined_ui_overlay_with_selection(
    title_pack: Option<&TitlePack>,
    ui_pack: Option<&UiPack>,
    selection_pack: Option<&crate::selection::SelectionPack>,
    sources: &UiLabelRuntimeSources,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedUiLabelOverlay {
    resolve_ui_overlay_for(
        OverlayOwner::Title,
        title_pack,
        ui_pack,
        selection_pack,
        sources,
        diagnostics,
    )
}

/// Whose data a screen shows: that pack's `ui_label_overlay` comes first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayOwner {
    Title,
    Selection,
    Ui,
}

pub fn resolve_ui_overlay_for(
    owner: OverlayOwner,
    title_pack: Option<&TitlePack>,
    ui_pack: Option<&UiPack>,
    selection_pack: Option<&crate::selection::SelectionPack>,
    sources: &UiLabelRuntimeSources,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedUiLabelOverlay {
    let title_spec = title_pack.map(|pack| &pack.ui_label_overlay);
    let ui_spec = ui_pack.map(|pack| &pack.ui_label_overlay);
    let selection_spec = selection_pack.map(|pack| &*pack.ui_label_overlay);
    let order = match owner {
        OverlayOwner::Title => [title_spec, ui_spec, selection_spec],
        OverlayOwner::Selection => [selection_spec, ui_spec, title_spec],
        OverlayOwner::Ui => [ui_spec, title_spec, selection_spec],
    };
    let mut specs = order.into_iter().flatten();
    let mut spec = specs.next().cloned().unwrap_or_default();
    for fallback in specs {
        spec.merge_fallback(fallback);
    }
    let mut legacy = ui_pack.map(ui_pack_legacy_labels).unwrap_or_default();
    if let Some(selection) = selection_pack {
        let labels = &selection.display_labels;
        // Command controls keep a UI pack's legacy label; selection entries
        // take the selection pack's.
        for (target, source) in [
            (&mut legacy.command_strip, &labels.command_strip),
            (&mut legacy.opacity_popup, &labels.opacity_popup),
            (&mut legacy.confirm, &labels.confirm),
        ] {
            for (role, label) in source {
                target.entry(role.clone()).or_insert_with(|| label.clone());
            }
        }
        legacy.selection_cards.extend(labels.card_roles.clone());
        legacy.selection_actions.extend(labels.action_roles.clone());
        legacy.selection_branches.extend(labels.branch_buttons.clone());
    }
    if let Some(title) = title_pack {
        legacy.title = legacy_title_label_map(title);
        legacy.name_dialog = legacy_name_dialog_label_map(title);
    }
    let mut effective_sources = sources.clone();
    if effective_sources.pack_source_path.is_none() {
        let labels_from_title = title_pack
            .and_then(|pack| pack.ui_label_overlay.labels_file.as_ref())
            .is_some();
        let labels_from_ui = ui_pack
            .and_then(|pack| pack.ui_label_overlay.labels_file.as_ref())
            .is_some();
        let labels_from_selection = selection_pack
            .and_then(|pack| pack.ui_label_overlay.labels_file.as_ref())
            .is_some();
        let title_source = title_pack.and_then(|pack| pack.source_path.clone());
        let ui_source = ui_pack.and_then(|pack| pack.source_path.clone());
        let selection_source = selection_pack.and_then(|pack| pack.source_path.clone());
        effective_sources.pack_source_path = if labels_from_title {
            title_source.or(ui_source).or(selection_source)
        } else if labels_from_ui {
            ui_source.or(selection_source).or(title_source)
        } else if labels_from_selection {
            selection_source.or(ui_source).or(title_source)
        } else {
            selection_source.or(ui_source).or(title_source)
        };
    }
    resolve_ui_overlay(&spec, &legacy, &effective_sources, diagnostics)
}

pub fn resolve_pack_only_ui_overlay(
    pack: &TitlePack,
    diagnostics: &mut Vec<Diagnostic>,
) -> ResolvedUiLabelOverlay {
    resolve_pack_ui_overlay(pack, &UiLabelRuntimeSources::default(), diagnostics)
}

// ---------------------------------------------------------------------------
// Resolved assets

pub use crate::screen_assets::AssetRef as TitleAssetRef;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct TitleStateImages {
    pub off: Option<TitleAssetRef>,
    pub on: Option<TitleAssetRef>,
    pub lock: Option<TitleAssetRef>,
    pub target: Option<TitleAssetRef>,
    pub click: Option<TitleAssetRef>,
    pub hitcheck: Option<TitleAssetRef>,
}

impl TitleStateImages {
    pub fn get(&self, state: &str) -> Option<&TitleAssetRef> {
        match state {
            "off" => self.off.as_ref(),
            "on" => self.on.as_ref(),
            "lock" => self.lock.as_ref(),
            "target" => self.target.as_ref(),
            "click" => self.click.as_ref(),
            "hitcheck" => self.hitcheck.as_ref(),
            _ => None,
        }
    }

    pub fn set(&mut self, state: &str, asset: Option<TitleAssetRef>) {
        match state {
            "off" => self.off = asset,
            "on" => self.on = asset,
            "lock" => self.lock = asset,
            "target" => self.target = asset,
            "click" => self.click = asset,
            "hitcheck" => self.hitcheck = asset,
            _ => {}
        }
    }

    pub fn is_empty(&self) -> bool {
        self.off.is_none()
            && self.on.is_none()
            && self.lock.is_none()
            && self.target.is_none()
            && self.click.is_none()
            && self.hitcheck.is_none()
    }

    fn any_for(&self, states: &[&str]) -> bool {
        states.iter().any(|state| self.get(state).is_some())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleButton {
    pub role: String,
    pub id: u32,
    /// Hit/click rectangle (pack rect, positioned click AP-2, or default).
    pub rect: Rect,
    pub states: TitleStateImages,
    /// Resolved per-state draw rectangles.
    pub state_draw_rects: BTreeMap<String, Rect>,
    /// True for a pack button with a valid rect/states and no `off` selector.
    pub background_preserving: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleOverlay {
    pub label: String,
    pub asset: TitleAssetRef,
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResolvedTitleAssets {
    pub background: Option<TitleAssetRef>,
    pub overlays: Vec<TitleOverlay>,
    pub buttons: BTreeMap<String, TitleButton>,
    pub family_prefix: Option<String>,
    pub start_script: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameAssetGeometry {
    pub base_rect: Rect,
    pub lock_overlay_rect: Rect,
    pub strip_normal_rect: Rect,
    pub strip_on_rect: Rect,
    pub radio_draw_rects: BTreeMap<String, BTreeMap<String, Rect>>,
    pub radio_hit_rects: BTreeMap<String, Rect>,
    pub button_draw_rects: BTreeMap<String, BTreeMap<String, Rect>>,
    pub button_hit_rects: BTreeMap<String, Rect>,
}

impl Default for NameAssetGeometry {
    fn default() -> Self {
        Self {
            base_rect: NAME_DIALOG_BASE_RECT,
            lock_overlay_rect: NAME_DIALOG_LOCK_RECT,
            strip_normal_rect: NAME_DIALOG_STRIP_RECT,
            strip_on_rect: NAME_DIALOG_STRIP_RECT,
            radio_draw_rects: BTreeMap::new(),
            radio_hit_rects: BTreeMap::new(),
            button_draw_rects: BTreeMap::new(),
            button_hit_rects: BTreeMap::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ResolvedNameDialogAssets {
    pub base: Option<TitleAssetRef>,
    pub lock_overlay: Option<TitleAssetRef>,
    pub strip_normal: Option<TitleAssetRef>,
    pub strip_on: Option<TitleAssetRef>,
    pub radios: BTreeMap<String, TitleStateImages>,
    pub buttons: BTreeMap<String, TitleStateImages>,
    pub family_prefix: Option<String>,
    pub geometry: Box<NameAssetGeometry>,
}


impl Default for ResolvedNameDialogAssets {
    fn default() -> Self {
        Self {
            base: None,
            lock_overlay: None,
            strip_normal: None,
            strip_on: None,
            radios: BTreeMap::new(),
            buttons: BTreeMap::new(),
            family_prefix: None,
            geometry: Box::new(NameAssetGeometry::default()),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NameFieldGeometry {
    pub family_rect: Rect,
    pub given_rect: Rect,
}

// ---------------------------------------------------------------------------
// Image header indexing / selector resolution

fn title_warning_diagnostic(warning: &str) -> Diagnostic {
    crate::screen_util::pack_warning_diagnostic(warning, "title.pack_warning", "title pack warning")
}
fn index_title_images(game: &Game, diagnostics: &mut Vec<Diagnostic>) -> Vec<IndexedImage> {
    index_vrm_images(
        game,
        diagnostics,
        false,
        "title.compressed_header_extract_failed",
        "title",
    )
}

fn resolve_selector(
    game: &Game,
    selector: &str,
    diagnostics: &mut Vec<Diagnostic>,
    context: &str,
) -> Option<TitleAssetRef> {
    let selector = selector.trim();
    if selector.is_empty() {
        return None;
    }
    let make_ref = |archive_index: usize, entry_index: usize, name: String| {
        TitleAssetRef::Archive {
            archive_index,
            entry_index,
            entry_name: name,
        }
    };
    let mut exact_matches: Vec<(usize, usize, String)> = Vec::new();
    for (index, source) in game.archive_sources.iter().enumerate() {
        for entry in &source.archive.entries {
            if entry.name == selector || entry_stem(&entry.name) == selector {
                exact_matches.push((index, entry.index, entry.name.clone()));
            }
        }
    }
    exact_matches.sort_by_key(|(ai, ei, _)| {
        (if Some(*ai) == find_vrm_archive(game) { 0 } else { 1 }, *ai, *ei)
    });
    exact_matches.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);
    if !exact_matches.is_empty() {
        if exact_matches.len() > 1 {
            push_diag(
                diagnostics,
                "warning",
                "title.asset_selector_ambiguous",
                format!(
                    "title selector {selector:?} for {context} matches {} archive entries; using first deterministic match",
                    exact_matches.len()
                ),
            );
        }
        let (archive_index, entry_index, name) = exact_matches.remove(0);
        return Some(make_ref(archive_index, entry_index, name));
    }
    let resolved = game.resolve_name(selector, None);
    match resolved.kind.as_str() {
        "archive" => {
            if let (Some(ai), Some(ei)) = (resolved.archive_index, resolved.entry_index) {
                let name = resolved
                    .resolved_name
                    .clone()
                    .unwrap_or_else(|| selector.to_string());
                return Some(make_ref(ai, ei, name));
            }
        }
        "loose" => {
            if let Some(path) = resolved.path {
                return Some(TitleAssetRef::Loose {
                    name: selector.to_string(),
                    path,
                });
            }
        }
        _ => {}
    }
    if !selector.contains(':') {
        if let Some(ai) = find_vrm_archive(game) {
            let source = &game.archive_sources[ai];
            if let Some(entry) = source.archive.entries.iter().find(|e| e.name == selector) {
                return Some(make_ref(ai, entry.index, entry.name.clone()));
            }
        }
    }
    push_diag(
        diagnostics,
        "warning",
        "title.asset_selector_unresolved",
        format!("title pack selector {selector:?} for {context} did not resolve to an archive or loose file"),
    );
    None
}

// ---------------------------------------------------------------------------
// Generic token synthesis and discovery

#[derive(Debug, Clone)]
struct TokenScheme {
    position: StatePosition,
    separator: String,
    tokens: BTreeMap<String, String>,
    defaults: Vec<(String, String)>,
}

impl TokenScheme {
    fn new(
        position: StatePosition,
        separator: Option<&str>,
        default_separator: &str,
        tokens: &BTreeMap<String, String>,
        defaults: &[(&str, &str)],
    ) -> Self {
        Self {
            position,
            separator: separator.unwrap_or(default_separator).to_string(),
            tokens: tokens.clone(),
            defaults: defaults
                .iter()
                .map(|(role, token)| ((*role).to_string(), (*token).to_string()))
                .collect(),
        }
    }

    fn token(&self, state: &str) -> String {
        if let Some(token) = self.tokens.get(state) {
            return token.clone();
        }
        self.defaults
            .iter()
            .find(|(key, _)| key == state)
            .map(|(_, token)| token.clone())
            .unwrap_or_else(|| state.to_string())
    }

    fn synthesize(&self, stem: &str, state: &str) -> String {
        let token = self.token(state);
        match self.position {
            StatePosition::Suffix => format!("{stem}{}{token}", self.separator),
            StatePosition::Prefix => format!("{token}{}{stem}", self.separator),
        }
    }

    fn strip(&self, stem: &str, token: &str) -> Option<String> {
        if token.is_empty() {
            return None;
        }
        match self.position {
            StatePosition::Suffix => {
                if self.separator.is_empty() {
                    stem.strip_suffix(token)
                        .filter(|rest| !rest.is_empty())
                        .map(|rest| rest.to_string())
                } else {
                    let suffix = format!("{}{token}", self.separator);
                    stem.strip_suffix(&suffix)
                        .filter(|rest| !rest.is_empty())
                        .map(|rest| rest.to_string())
                }
            }
            StatePosition::Prefix => {
                if self.separator.is_empty() {
                    stem.strip_prefix(token)
                        .filter(|rest| !rest.is_empty())
                        .map(|rest| rest.to_string())
                } else {
                    let prefix = format!("{token}{}", self.separator);
                    stem.strip_prefix(&prefix)
                        .filter(|rest| !rest.is_empty())
                        .map(|rest| rest.to_string())
                }
            }
        }
    }
}

fn title_token_scheme(pack: &TitlePack) -> TokenScheme {
    TokenScheme::new(
        pack.title.assets.state_position,
        pack.title.assets.state_separator.as_deref(),
        "_",
        &pack.title.assets.state_tokens,
        &[
            ("off", "off"),
            ("lock", "lock"),
            ("target", "target"),
            ("click", "click"),
        ],
    )
}

fn name_assets_need_discovery(pack: &TitlePack) -> bool {
    let assets = &pack.name_dialog.assets;
    if assets.base.is_none()
        || assets.lock_overlay.is_none()
        || assets.dialog_strip.normal.is_none()
        || assets.dialog_strip.on.is_none()
    {
        return true;
    }
    for role in NAME_DIALOG_RADIO_ROLES {
        let Some(spec) = assets.radios.get(role) else {
            return true;
        };
        let has_all = NAME_DIALOG_RADIO_STATES
            .iter()
            .all(|state| spec.states.get(*state).is_some_and(|s| !s.trim().is_empty()))
            || spec.stem.as_deref().is_some_and(|s| !s.trim().is_empty());
        if !has_all {
            return true;
        }
    }
    for role in NAME_DIALOG_BUTTON_ROLES {
        let Some(spec) = assets.buttons.get(role) else {
            return true;
        };
        let has_all = ["target", "click"]
            .iter()
            .all(|state| spec.states.get(*state).is_some_and(|s| !s.trim().is_empty()))
            || spec.stem.as_deref().is_some_and(|s| !s.trim().is_empty());
        if !has_all {
            return true;
        }
    }
    false
}

fn name_token_scheme(pack: &TitlePack) -> TokenScheme {
    TokenScheme::new(
        pack.name_dialog.assets.state_position,
        pack.name_dialog.assets.state_separator.as_deref(),
        "",
        &pack.name_dialog.assets.state_tokens,
        &[
            ("on", "on"),
            ("lock", "lock"),
            ("target", "target"),
            ("click", "click"),
            ("hitcheck", "hitcheck"),
        ],
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DiscoveredTitleRow {
    rect: Rect,
    row_stem: String,
    states: BTreeMap<String, IndexedImage>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct DiscoveredTitleFamily {
    prefix: String,
    rows: Vec<DiscoveredTitleRow>,
    score: i64,
}

fn common_prefix_len(a: &str, b: &str) -> usize {
    a.chars()
        .zip(b.chars())
        .take_while(|(x, y)| x == y)
        .count()
}

fn discover_title_family(
    entries: &[IndexedImage],
    scheme: &TokenScheme,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<DiscoveredTitleFamily> {
    let mut by_rect: BTreeMap<(i32, i32, i32, i32), Vec<&IndexedImage>> = BTreeMap::new();
    for entry in entries {
        if entry.format != "AP-2" || !entry.positioned {
            continue;
        }
        if entry.origin_x != 0 {
            continue;
        }
        if entry.width < 100 || entry.width > 600 || entry.height < 12 || entry.height > 160 {
            continue;
        }
        by_rect
            .entry((
                entry.origin_x,
                entry.origin_y,
                entry.width as i32,
                entry.height as i32,
            ))
            .or_default()
            .push(entry);
    }
    let mut rows: Vec<DiscoveredTitleRow> = Vec::new();
    for ((x, y, w, h), group) in by_rect {
        let rect = Rect::new(x, y, w, h);
        let mut per_stem: BTreeMap<String, BTreeMap<String, IndexedImage>> = BTreeMap::new();
        let mut duplicate_stems: BTreeSet<String> = BTreeSet::new();
        for entry in group {
            let mut matched: Option<(String, String)> = None;
            for state in TITLE_BUTTON_STATES {
                let token = scheme.token(state);
                if let Some(rest) = scheme.strip(&entry.stem, &token) {
                    matched = Some((state.to_string(), rest));
                    break;
                }
            }
            let Some((state, row_stem)) = matched else {
                continue;
            };
            let states = per_stem.entry(row_stem.clone()).or_default();
            if states.contains_key(&state) {
                duplicate_stems.insert(row_stem);
            } else {
                states.insert(state, entry.clone());
            }
        }
        for (row_stem, states) in per_stem {
            if duplicate_stems.contains(&row_stem) {
                continue;
            }
            let has_core = states.contains_key("off")
                && states.contains_key("target")
                && states.contains_key("click");
            if !has_core {
                continue;
            }
            rows.push(DiscoveredTitleRow {
                rect,
                row_stem,
                states,
            });
        }
    }
    if rows.is_empty() {
        push_diag(
            diagnostics,
            "warning",
            "title.buttons_unresolved",
            format!(
                "no AP-2 title button state-set rows discovered in vrm.arc with state_position={:?} separator={:?}",
                scheme.position, scheme.separator
            ),
        );
        return None;
    }
    let mut grouped: BTreeMap<(String, i32, i32), Vec<DiscoveredTitleRow>> = BTreeMap::new();
    for row in rows {
        let mut prefixes: Vec<String> = Vec::new();
        for (idx, ch) in row.row_stem.char_indices() {
            if (ch == '_' || ch == '-' || ch == '.') && idx > 0 {
                let prefix = row.row_stem[..idx].to_string();
                if !prefixes.contains(&prefix) {
                    prefixes.push(prefix);
                }
            }
        }
        if prefixes.is_empty() {
            prefixes.push(row.row_stem.clone());
        }
        for prefix in prefixes {
            grouped
                .entry((prefix, row.rect.x, row.rect.width))
                .or_default()
                .push(row.clone());
        }
    }
    let mut candidates: Vec<DiscoveredTitleFamily> = Vec::new();
    let mut seen_windows: BTreeSet<Vec<String>> = BTreeSet::new();
    for ((_prefix, _x, _w), mut group_rows) in grouped {
        group_rows.sort_by_key(|row| (row.rect.y, row.row_stem.clone()));
        if group_rows.len() < 6 {
            continue;
        }
        for window in group_rows.windows(6) {
            let mut sorted = window.to_vec();
            sorted.sort_by_key(|row| row.rect.y);
            let row_key: Vec<String> = sorted
                .iter()
                .map(|row| {
                    format!(
                        "{}:{}:{}:{}",
                        row.row_stem, row.rect.x, row.rect.y, row.rect.width
                    )
                })
                .collect();
            if !seen_windows.insert(row_key) {
                continue;
            }
            let mut ok = true;
            for idx in 0..5 {
                if sorted[idx].rect.y == sorted[idx + 1].rect.y
                    || sorted[idx].rect.bottom() > sorted[idx + 1].rect.y
                {
                    ok = false;
                    break;
                }
            }
            if !ok {
                continue;
            }
            let width = sorted[0].rect.width;
            if sorted.iter().any(|row| row.rect.width != width) {
                continue;
            }
            let mut common = sorted[0].row_stem.clone();
            for row in &sorted[1..] {
                let len = common_prefix_len(&common, &row.row_stem);
                common = common.chars().take(len).collect();
            }
            if common.is_empty() {
                continue;
            }
            let states_all_four = sorted
                .iter()
                .all(|row| TITLE_BUTTON_STATES.iter().all(|state| row.states.contains_key(*state)));
            let mut score = 100;
            if states_all_four {
                score += 100;
            }
            score += sorted
                .iter()
                .map(|row| {
                    TITLE_BUTTON_STATES
                        .iter()
                        .filter(|state| row.states.contains_key(**state))
                        .count() as i64
                        * 5
                })
                .sum::<i64>();
            if !common.is_empty() {
                score += 10;
            }
            candidates.push(DiscoveredTitleFamily {
                prefix: common,
                rows: sorted,
                score,
            });
        }
    }
    if candidates.is_empty() {
        push_diag(
            diagnostics,
            "warning",
            "title.buttons_unresolved",
            "no vertical six-row title button family with four shared state tokens was found in vrm.arc; explicit title-pack selectors are required",
        );
        return None;
    }
    let best_score = candidates.iter().map(|c| c.score).max().unwrap_or(0);
    let best: Vec<&DiscoveredTitleFamily> =
        candidates.iter().filter(|c| c.score == best_score).collect();
    if best.len() > 1 {
        let labels: Vec<String> = best
            .iter()
            .map(|c| format!("prefix={:?} y0={}", c.prefix, c.rows[0].rect.y))
            .collect();
        push_diag(
            diagnostics,
            "warning",
            "title.buttons_ambiguous",
            format!(
                "multiple six-row title button families remain ambiguous ({}); provide explicit title-pack selectors",
                labels.join(", ")
            ),
        );
        return None;
    }
    Some(best[0].clone())
}

fn sequence_image_stems(params: &ParamsFile) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for command in params.sequences.iter().flat_map(|s| &s.commands) {
        let names: [Option<&String>; 2] = match command {
            SequenceCommand::Sound { name, .. } | SequenceCommand::LoadPicture { name, .. } => {
                [Some(name), None]
            }
            SequenceCommand::Transition { method, mask, .. } => [Some(method), Some(mask)],
            _ => [None, None],
        };
        for text in names.into_iter().flatten() {
            let normalized = text
                .rsplit([':', '\\', '/'])
                .next()
                .unwrap_or(text.as_str());
            let stem = entry_stem(normalized);
            if !stem.is_empty() {
                out.insert(stem.to_ascii_lowercase());
            }
            out.insert(text.to_ascii_lowercase());
        }
    }
    out
}

fn discover_title_background(
    entries: &[IndexedImage],
    family: &DiscoveredTitleFamily,
    params: &ParamsFile,
    excluded_entry_indices: &BTreeSet<(usize, usize)>,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<TitleAssetRef> {
    let sequences = sequence_image_stems(params);
    let screen_w = params.screen_width.max(1) as u32;
    let screen_h = params.screen_height.max(1) as u32;
    let button_indices: BTreeSet<(usize, usize)> = family
        .rows
        .iter()
        .flat_map(|row| {
            row.states
                .values()
                .map(|img| (img.archive_index, img.entry_index))
        })
        .collect();
    let mut candidates: Vec<(usize, i32, usize)> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.width != screen_w || entry.height != screen_h {
            continue;
        }
        if entry.format != "BMP" && !(entry.format == "AP-2" && entry.positioned) {
            continue;
        }
        if entry.positioned && (entry.origin_x != 0 || entry.origin_y != 0) {
            continue;
        }
        if button_indices.contains(&(entry.archive_index, entry.entry_index))
            || excluded_entry_indices.contains(&(entry.archive_index, entry.entry_index))
        {
            continue;
        }
        if sequences.contains(&entry.stem.to_ascii_lowercase()) {
            continue;
        }
        let format_rank = if entry.format == "BMP" { 2 } else { 1 };
        let shared = family
            .rows
            .iter()
            .map(|row| common_prefix_len(&entry.stem, &row.row_stem))
            .max()
            .unwrap_or(0) as i32;
        candidates.push((format_rank, shared, index));
    }
    if candidates.is_empty() {
        push_diag(
            diagnostics,
            "warning",
            "title.background_unresolved",
            "no eligible full-screen title background image was discovered (sequence and name-dialog images excluded); provide a title-pack background selector",
        );
        return None;
    }
    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| b.1.cmp(&a.1))
            .then_with(|| entries[a.2].name.cmp(&entries[b.2].name))
    });
    let top = &candidates[0];
    let tied: Vec<&(usize, i32, usize)> = candidates
        .iter()
        .filter(|c| c.0 == top.0 && c.1 == top.1)
        .collect();
    if tied.len() > 1 {
        let names: Vec<&str> = tied
            .iter()
            .map(|c| entries[c.2].name.as_str())
            .collect();
        push_diag(
            diagnostics,
            "warning",
            "title.background_ambiguous",
            format!(
                "multiple full-screen title background candidates remain tied ({}); provide a title-pack background selector",
                names.join(", ")
            ),
        );
        return None;
    }
    let chosen = &entries[top.2];
    if top.1 == 0 {
        push_diag(
            diagnostics,
            "info",
            "title.background_prefix_unmatched",
            format!(
                "discovered title background {:?} does not share a stem prefix with the title button rows",
                chosen.name
            ),
        );
    }
    Some(chosen.asset_ref())
}

#[derive(Debug, Clone, Default)]
struct DiscoveredNameFamily {
    base: Option<IndexedImage>,
    lock_overlay: Option<IndexedImage>,
    strip_normal: Option<IndexedImage>,
    strip_on: Option<IndexedImage>,
    radios: BTreeMap<String, TitleStateImages>,
    buttons: BTreeMap<String, TitleStateImages>,
    prefix: String,
    score: i64,
}

fn state_groups_for_rect(
    family: &[&IndexedImage],
    rect: Rect,
    scheme: &TokenScheme,
    states: &[&str],
) -> BTreeMap<String, BTreeMap<String, IndexedImage>> {
    let mut groups: BTreeMap<String, BTreeMap<String, IndexedImage>> = BTreeMap::new();
    for entry in family {
        if entry.format != "AP-2" || !entry.positioned || entry.rect() != rect {
            continue;
        }
        for state in states {
            let token = scheme.token(state);
            if let Some(stem) = scheme.strip(&entry.stem, &token) {
                let states_map = groups.entry(stem).or_default();
                states_map.entry((*state).to_string()).or_insert((*entry).clone());
                break;
            }
        }
    }
    groups
}

fn pick_unique_state_group(
    groups: BTreeMap<String, BTreeMap<String, IndexedImage>>,
) -> Option<(String, BTreeMap<String, IndexedImage>)> {
    if groups.len() != 1 {
        return None;
    }
    groups.into_iter().next()
}

fn name_family_candidate(
    base: &IndexedImage,
    entries: &[IndexedImage],
    scheme: &TokenScheme,
) -> Option<DiscoveredNameFamily> {
    let mut prefixes: Vec<String> = vec![base.stem.clone()];
    for (idx, ch) in base.stem.char_indices() {
        if (ch == '_' || ch == '-') && idx > 0 {
            let prefix = base.stem[..idx].to_string();
            if !prefixes.contains(&prefix) {
                prefixes.push(prefix);
            }
        }
    }
    let mut best: Option<DiscoveredNameFamily> = None;
    for prefix in prefixes {
        let family: Vec<&IndexedImage> = entries
            .iter()
            .filter(|entry| entry.stem == prefix || entry.stem.starts_with(&prefix))
            .filter(|entry| entry.stem != base.stem || entry.entry_index == base.entry_index)
            .collect();
        let mut candidate = DiscoveredNameFamily {
            base: Some(base.clone()),
            prefix: prefix.clone(),
            ..Default::default()
        };
        // Lock overlay geometry.
        if let Some(entry) = family
            .iter()
            .find(|entry| entry.format == "AP-2" && entry.positioned && entry.rect() == NAME_DIALOG_LOCK_RECT)
        {
            candidate.lock_overlay = Some((*entry).clone());
            candidate.score += 20;
        }
        // Prompt/radio strip normal + on.
        let strip_entries: Vec<&IndexedImage> = family
            .iter()
            .copied()
            .filter(|entry| {
                entry.format == "AP-2"
                    && entry.positioned
                    && entry.rect() == NAME_DIALOG_STRIP_RECT
            })
            .collect();
        let on_token = scheme.token("on");
        let mut strip_pairs: BTreeMap<String, BTreeMap<String, IndexedImage>> = BTreeMap::new();
        for entry in &strip_entries {
            if let Some(stem) = scheme.strip(&entry.stem, &on_token) {
                strip_pairs
                    .entry(stem)
                    .or_default()
                    .insert("on".into(), (*entry).clone());
            } else {
                strip_pairs
                    .entry(entry.stem.clone())
                    .or_default()
                    .insert("normal".into(), (*entry).clone());
            }
        }
        let strip_pair = strip_pairs
            .values()
            .find(|states| states.contains_key("normal") && states.contains_key("on"))
            .cloned();
        if let Some(pair) = strip_pair {
            candidate.strip_normal = pair.get("normal").cloned();
            candidate.strip_on = pair.get("on").cloned();
            candidate.score += 25;
        } else if strip_entries.len() == 1 {
            candidate.strip_normal = Some(strip_entries[0].clone());
            candidate.score += 5;
        }
        // Radios at exact rectangles.
        for (role_index, (role, rect)) in NAME_DIALOG_RADIO_ROLES
            .iter()
            .zip(NAME_DIALOG_RADIO_RECTS.iter())
            .enumerate()
        {
            let groups = state_groups_for_rect(
                &family,
                *rect,
                scheme,
                &NAME_DIALOG_RADIO_STATES,
            );
            if let Some((_stem, states)) = pick_unique_state_group(groups.clone()) {
                let mut imgs = TitleStateImages::default();
                for (state, img) in states {
                    imgs.set(&state, Some(img.asset_ref()));
                }
                if imgs.any_for(&NAME_DIALOG_RADIO_STATES) {
                    candidate.radios.insert((*role).to_string(), imgs);
                    candidate.score += 15;
                }
            } else if groups.len() > 1 {
                let _ = role_index;
            }
        }
        // Buttons at exact rectangles.
        for (role, rect) in NAME_DIALOG_BUTTON_ROLES
            .iter()
            .zip(NAME_DIALOG_BUTTON_RECTS.iter())
        {
            let groups = state_groups_for_rect(
                &family,
                *rect,
                scheme,
                &NAME_DIALOG_BUTTON_STATES,
            );
            if let Some((_stem, states)) = pick_unique_state_group(groups) {
                let mut imgs = TitleStateImages::default();
                for (state, img) in states {
                    imgs.set(&state, Some(img.asset_ref()));
                }
                if imgs.any_for(&NAME_DIALOG_BUTTON_STATES) {
                    candidate.buttons.insert((*role).to_string(), imgs);
                    candidate.score += 10;
                }
            }
        }
        if best
            .as_ref()
            .map(|current| {
                candidate.score > current.score
                    || (candidate.score == current.score
                        && candidate.prefix.len() > current.prefix.len())
            })
            .unwrap_or(true)
        {
            best = Some(candidate);
        }
    }
    best.filter(|candidate| candidate.score > 0)
}

fn discover_name_dialog_family(
    entries: &[IndexedImage],
    pack: &TitlePack,
    scheme: &TokenScheme,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<DiscoveredNameFamily> {
    let screen_w = 1280u32;
    let screen_h = 720u32;
    let explicit_base = pack
        .name_dialog
        .assets
        .base
        .as_deref()
        .and_then(|selector| {
            let stem = entry_stem(selector.rsplit([':', '\\', '/']).next().unwrap_or(selector));
            entries.iter().find(|entry| entry.stem == stem).map(|e| {
                (e.archive_index, e.entry_index)
            })
        });
    let bases: Vec<&IndexedImage> = entries
        .iter()
        .filter(|entry| {
            entry.format == "AP-2"
                && entry.positioned
                && entry.origin_x == 0
                && entry.origin_y == 0
                && entry.width == screen_w
                && entry.height == screen_h
        })
        .filter(|entry| {
            explicit_base
                .map(|key| (entry.archive_index, entry.entry_index) == key)
                .unwrap_or(true)
        })
        .collect();
    let mut candidates: Vec<DiscoveredNameFamily> = Vec::new();
    for base in bases {
        if let Some(candidate) = name_family_candidate(base, entries, scheme) {
            candidates.push(candidate);
        }
    }
    if candidates.is_empty() {
        push_diag(
            diagnostics,
            "warning",
            "title.name_dialog_unresolved",
            "no AP-2 1280x720 full-screen name-dialog asset family with the expected control geometry was discovered in vrm.arc; explicit title-pack selectors or fallback will be used",
        );
        return None;
    }
    let best_score = candidates.iter().map(|c| c.score).max().unwrap_or(0);
    let best: Vec<&DiscoveredNameFamily> =
        candidates.iter().filter(|c| c.score == best_score).collect();
    if best.len() > 1 {
        let names: Vec<String> = best
            .iter()
            .map(|c| {
                c.base
                    .as_ref()
                    .map(|b| b.name.clone())
                    .unwrap_or_else(|| "?".into())
            })
            .collect();
        push_diag(
            diagnostics,
            "warning",
            "title.name_dialog_ambiguous",
            format!(
                "multiple name-dialog asset families remain equally possible ({}); explicit title-pack selectors are required",
                names.join(", ")
            ),
        );
        return None;
    }
    Some(best[0].clone())
}

// ---------------------------------------------------------------------------
// Asset resolution (pack override > stem synthesis > discovery > fallback)

fn asset_positioned_rect(
    asset: Option<&TitleAssetRef>,
    entries: &[IndexedImage],
) -> Option<Rect> {
    match asset? {
        TitleAssetRef::Archive {
            archive_index,
            entry_index,
            ..
        } => entries
            .iter()
            .find(|entry| {
                entry.archive_index == *archive_index && entry.entry_index == *entry_index
            })
            .filter(|entry| {
                entry.positioned
                    && entry.format == "AP-2"
                    && entry.width > 0
                    && entry.height > 0
            })
            .map(|entry| entry.rect()),
        TitleAssetRef::Loose { .. } => None,
    }
}

fn choose_state_rect(
    explicit: Option<Rect>,
    asset: Option<&TitleAssetRef>,
    entries: &[IndexedImage],
    object_rect: Option<Rect>,
    default_rect: Rect,
) -> Rect {
    explicit
        .or_else(|| asset_positioned_rect(asset, entries))
        .or(object_rect)
        .unwrap_or(default_rect)
}

fn title_buttons_are_complete(pack: &TitlePack) -> bool {
    TITLE_BUTTON_ROLES.iter().all(|role| {
        pack.title
            .assets
            .buttons
            .get(*role)
            .is_some_and(|spec| spec.rect.is_some() && spec.states_present)
    })
}

fn finalize_title_button_geometry(
    button: &mut TitleButton,
    spec: Option<&TitleButtonSpec>,
    entries: &[IndexedImage],
    role_index: usize,
    discovery_rect: Option<Rect>,
) {
    let default_rect = TITLE_BUTTON_RECTS[role_index];
    let pack_rect = spec.and_then(|s| s.rect);
    button.rect = pack_rect
        .or_else(|| asset_positioned_rect(button.states.click.as_ref(), entries))
        .or(discovery_rect)
        .unwrap_or(default_rect);
    let object_rect = pack_rect.or(discovery_rect).unwrap_or(default_rect);
    let mut draw_rects = BTreeMap::new();
    for state in [
        "off", "lock", "target", "click", "hitcheck", "on",
    ] {
        if let Some(asset) = button.states.get(state) {
            let explicit = spec.and_then(|s| s.state_rects.get(state).copied());
            let rect = choose_state_rect(
                explicit,
                Some(asset),
                entries,
                Some(object_rect),
                default_rect,
            );
            draw_rects.insert(state.to_string(), rect);
        }
    }
    button.state_draw_rects = draw_rects;
}

fn finalize_name_geometry(
    pack: &TitlePack,
    assets: &mut ResolvedNameDialogAssets,
    entries: &[IndexedImage],
) {
    assets.geometry.base_rect = asset_positioned_rect(assets.base.as_ref(), entries)
        .unwrap_or(NAME_DIALOG_BASE_RECT);
    assets.geometry.lock_overlay_rect = asset_positioned_rect(assets.lock_overlay.as_ref(), entries)
        .unwrap_or(NAME_DIALOG_LOCK_RECT);
    assets.geometry.strip_normal_rect = asset_positioned_rect(assets.strip_normal.as_ref(), entries)
        .unwrap_or(NAME_DIALOG_STRIP_RECT);
    assets.geometry.strip_on_rect = asset_positioned_rect(assets.strip_on.as_ref(), entries)
        .unwrap_or(NAME_DIALOG_STRIP_RECT);
    assets.geometry.radio_draw_rects.clear();
    assets.geometry.radio_hit_rects.clear();
    for (role_index, role) in NAME_DIALOG_RADIO_ROLES.iter().enumerate() {
        let default_rect = NAME_DIALOG_RADIO_RECTS[role_index];
        let spec = pack.name_dialog.assets.radios.get(*role);
        let images = assets.radios.get(*role);
        if let Some(images) = images {
            let mut rects = BTreeMap::new();
            for state in NAME_DIALOG_RADIO_STATES {
                if let Some(asset) = images.get(state) {
                    let rect = choose_state_rect(
                        spec.and_then(|s| s.state_rects.get(state).copied()),
                        Some(asset),
                        entries,
                        spec.and_then(|s| s.rect),
                        default_rect,
                    );
                    rects.insert(state.to_string(), rect);
                }
            }
            if !rects.is_empty() {
                assets.geometry.radio_draw_rects.insert(role.to_string(), rects);
            }
        }
        let hit_rect = spec
            .and_then(|s| s.rect)
            .or_else(|| {
                asset_positioned_rect(
                    images.and_then(|states| states.get("click")),
                    entries,
                )
            })
            .or_else(|| {
                asset_positioned_rect(
                    images.and_then(|states| states.get("on")),
                    entries,
                )
            })
            .unwrap_or(default_rect);
        assets.geometry.radio_hit_rects.insert(role.to_string(), hit_rect);
    }
    assets.geometry.button_draw_rects.clear();
    assets.geometry.button_hit_rects.clear();
    for (role_index, role) in NAME_DIALOG_BUTTON_ROLES.iter().enumerate() {
        let default_rect = NAME_DIALOG_BUTTON_RECTS[role_index];
        let spec = pack.name_dialog.assets.buttons.get(*role);
        let images = assets.buttons.get(*role);
        if let Some(images) = images {
            let mut rects = BTreeMap::new();
            for state in NAME_DIALOG_BUTTON_STATES {
                if let Some(asset) = images.get(state) {
                    let rect = choose_state_rect(
                        spec.and_then(|s| s.state_rects.get(state).copied()),
                        Some(asset),
                        entries,
                        spec.and_then(|s| s.rect),
                        default_rect,
                    );
                    rects.insert(state.to_string(), rect);
                }
            }
            if !rects.is_empty() {
                assets.geometry.button_draw_rects.insert(role.to_string(), rects);
            }
        }
        let hitcheck_rect = asset_positioned_rect(
            images.and_then(|states| states.get("hitcheck")),
            entries,
        );
        let hit_rect = hitcheck_rect
            .or(spec.and_then(|s| s.rect))
            .or_else(|| {
                asset_positioned_rect(
                    images.and_then(|states| states.get("click")),
                    entries,
                )
            })
            .unwrap_or(default_rect);
        assets.geometry.button_hit_rects.insert(role.to_string(), hit_rect);
    }
}

fn resolve_role_state_images(
    game: &Game,
    spec: Option<&TitleButtonSpec>,
    states_list: &[&str],
    required_for_diagnostic: &[&str],
    scheme: &TokenScheme,
    discovery: Option<&TitleStateImages>,
    context: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> TitleStateImages {
    let mut out = TitleStateImages::default();
    for state in states_list {
        let mut explicit_failed = false;
        if let Some(selector) = spec
            .and_then(|s| s.states.get(*state))
            .filter(|s| !s.trim().is_empty())
        {
            if let Some(asset) =
                resolve_selector(game, selector, diagnostics, &format!("{context}.{state}"))
            {
                out.set(state, Some(asset));
                continue;
            }
            explicit_failed = true;
        }
        if let Some(stem) = spec.and_then(|s| s.stem.as_deref()).filter(|s| !s.is_empty()) {
            let synthesized = scheme.synthesize(stem, state);
            if let Some(asset) = resolve_selector(
                game,
                &synthesized,
                diagnostics,
                &format!("{context}.{state}"),
            ) {
                out.set(state, Some(asset));
                continue;
            }
        }
        if let Some(asset) = discovery.and_then(|images| images.get(state)) {
            out.set(state, Some(asset.clone()));
            continue;
        }
        if explicit_failed || required_for_diagnostic.contains(state) {
            push_diag(
                diagnostics,
                "warning",
                "title.asset_unresolved",
                format!(
                    "title asset {context}.{state} could not be resolved from title pack or runtime discovery"
                ),
            );
        }
    }
    out
}

fn title_button_needs_discovery(pack: &TitlePack) -> bool {
    if title_buttons_are_complete(pack) {
        return false;
    }
    for role in TITLE_BUTTON_ROLES {
        let Some(spec) = pack.title.assets.buttons.get(role) else {
            return true;
        };
        if spec.stem.as_deref().map(|s| s.trim().is_empty()).unwrap_or(true) {
            for state in ["off", "target", "click"] {
                if !spec.states.get(state).is_some_and(|s| !s.trim().is_empty()) {
                    return true;
                }
            }
        }
    }
    false
}

fn title_background_needs_discovery(pack: &TitlePack) -> bool {
    pack.title
        .assets
        .background
        .as_deref()
        .map(|s| s.trim().is_empty())
        .unwrap_or(true)
}

fn resolve_title_assets(
    game: &Game,
    pack: &TitlePack,
    entries: &[IndexedImage],
    diagnostics: &mut Vec<Diagnostic>,
) -> (ResolvedTitleAssets, ResolvedNameDialogAssets, Option<DiscoveredTitleFamily>) {
    resolve_title_assets_internal(game, pack, entries, diagnostics, false)
}

fn resolve_title_assets_internal(
    game: &Game,
    pack: &TitlePack,
    entries: &[IndexedImage],
    diagnostics: &mut Vec<Diagnostic>,
    skip_title: bool,
) -> (ResolvedTitleAssets, ResolvedNameDialogAssets, Option<DiscoveredTitleFamily>) {
    let title_scheme = title_token_scheme(pack);
    let name_scheme = name_token_scheme(pack);
    let template_mode = pack.name_dialog.template.is_some();
    let mut name_discovery_attempted = !template_mode && name_assets_need_discovery(pack);
    let mut name_discovered = if name_discovery_attempted {
        discover_name_dialog_family(entries, pack, &name_scheme, diagnostics)
    } else {
        None
    };
    let mut excluded_name_entries = BTreeSet::new();
    if !template_mode {
        if let Some(family) = &name_discovered {
            if let Some(base) = &family.base {
                excluded_name_entries.insert((base.archive_index, base.entry_index));
            }
        }
        if let Some(selector) = pack.name_dialog.assets.base.as_deref() {
            let stem = entry_stem(
                selector
                    .rsplit([':', '\\', '/'])
                    .next()
                    .unwrap_or(selector),
            );
            for entry in entries {
                if entry.stem == stem {
                    excluded_name_entries.insert((entry.archive_index, entry.entry_index));
                }
            }
        }
    }
    let mut title_family = if !skip_title
        && (title_button_needs_discovery(pack) || title_background_needs_discovery(pack))
    {
        discover_title_family(entries, &title_scheme, diagnostics)
    } else {
        None
    };
    let mut assets = ResolvedTitleAssets::default();
    if let Some(family) = &title_family {
        assets.family_prefix = Some(family.prefix.clone());
    }
    if !skip_title {
    for (role_index, role) in TITLE_BUTTON_ROLES.iter().enumerate() {
        let spec = pack.title.assets.buttons.get(*role);
        let discovery_row = title_family
            .as_ref()
            .and_then(|family| family.rows.get(role_index));
        let mut discovery_images = TitleStateImages::default();
        if let Some(row) = discovery_row {
            for (state, img) in &row.states {
                discovery_images.set(state, Some(img.asset_ref()));
            }
        }
        let background_preserving = spec.is_some_and(|s| {
            s.rect.is_some()
                && s.states_present
                && !s.states.get("off").is_some_and(|v| !v.trim().is_empty())
        });
        let required: &[&str] = if background_preserving {
            &[]
        } else {
            &["off", "target", "click"]
        };
        let state_list: &[&str] = if background_preserving {
            &["lock", "target", "click"]
        } else {
            &TITLE_BUTTON_STATES
        };
        let states = resolve_role_state_images(
            game,
            spec,
            state_list,
            required,
            &title_scheme,
            if discovery_row.is_some() {
                Some(&discovery_images)
            } else {
                None
            },
            &format!("title.buttons.{role}"),
            diagnostics,
        );
        let id = spec
            .and_then(|s| s.id)
            .unwrap_or(TITLE_BUTTON_IDS[role_index]);
        let mut button = TitleButton {
            role: (*role).to_string(),
            id,
            rect: TITLE_BUTTON_RECTS[role_index],
            states,
            state_draw_rects: BTreeMap::new(),
            background_preserving,
        };
        finalize_title_button_geometry(
            &mut button,
            spec,
            entries,
            role_index,
            discovery_row.map(|row| row.rect),
        );
        assets.buttons.insert((*role).to_string(), button);
    }
    }
    if !skip_title {
    let mut background = None;
    if let Some(selector) = pack.title.assets.background.as_deref() {
        background = resolve_selector(game, selector, diagnostics, "title.background");
    }
    let required_missing = assets.buttons.values().any(|button| {
        !button.background_preserving
            && (button.states.off.is_none()
                || button.states.target.is_none()
                || button.states.click.is_none())
    });
    let explicit_background_failed =
        background.is_none() && pack.title.assets.background.is_some();
    if !title_buttons_are_complete(pack)
        && title_family.is_none()
        && (required_missing || explicit_background_failed)
    {
        title_family = discover_title_family(entries, &title_scheme, diagnostics);
        if let Some(family) = &title_family {
            assets.family_prefix = Some(family.prefix.clone());
            for (role_index, role) in TITLE_BUTTON_ROLES.iter().enumerate() {
                let Some(row) = family.rows.get(role_index) else {
                    continue;
                };
                let spec = pack.title.assets.buttons.get(*role);
                if let Some(button) = assets.buttons.get_mut(*role) {
                    for (state, img) in &row.states {
                        if button.states.get(state).is_none()
                            && !spec.is_some_and(|s| {
                                s.states.get(state).is_some_and(|v| !v.trim().is_empty())
                            })
                        {
                            button.states.set(state, Some(img.asset_ref()));
                        }
                    }
                }
            }
            for (role_index, role) in TITLE_BUTTON_ROLES.iter().enumerate() {
                let Some(row) = family.rows.get(role_index) else {
                    continue;
                };
                let spec = pack.title.assets.buttons.get(*role);
                if let Some(button) = assets.buttons.get_mut(*role) {
                    finalize_title_button_geometry(
                        button,
                        spec,
                        entries,
                        role_index,
                        Some(row.rect),
                    );
                }
            }
        }
    }
    if background.is_none() {
        if let Some(family) = &title_family {
            background = discover_title_background(
                entries,
                family,
                &game.params,
                &excluded_name_entries,
                diagnostics,
            );
        } else if pack.title.assets.background.is_none() {
            push_diag(
                diagnostics,
                "warning",
                "title.background_unresolved",
                "title background cannot be discovered without a resolved six-row button family; provide a title-pack background selector",
            );
        }
    }
    assets.background = background;
    let mut overlays: Vec<TitleOverlay> = Vec::new();
    for (idx, overlay) in pack.title.assets.overlays.iter().enumerate() {
        let Some(selector) = overlay.image.as_deref().filter(|s| !s.trim().is_empty()) else {
            diagnostics.push(Diagnostic::new(
                "warning",
                "title.overlay_missing_selector",
                format!("title.assets.overlays[{idx}] has no image selector; overlay skipped"),
                None,
            ));
            continue;
        };
        if let Some(asset) = resolve_selector(
            game,
            selector,
            diagnostics,
            &format!("title.overlays[{idx}]"),
        ) {
            overlays.push(TitleOverlay {
                label: selector.to_string(),
                asset,
                x: overlay.x,
                y: overlay.y,
                z: overlay.z,
            });
        }
    }
    overlays.sort_by(|a, b| a.z.cmp(&b.z));
    assets.overlays = overlays;
    assets.start_script = pack
        .title
        .start_script
        .clone()
        .filter(|s| !s.trim().is_empty());
    }

    let mut name_assets = ResolvedNameDialogAssets::default();
    if !template_mode {
    if let Some(family) = &name_discovered {
        name_assets.family_prefix = Some(family.prefix.clone());
    }
    let mut base = None;
    if let Some(selector) = pack.name_dialog.assets.base.as_deref() {
        base = resolve_selector(game, selector, diagnostics, "name_dialog.assets.base");
    }
    if base.is_none() {
        if let Some(family) = &name_discovered {
            base = family.base.as_ref().map(|img| img.asset_ref());
        }
    }
    name_assets.base = base;

    let mut lock_overlay = None;
    if let Some(selector) = pack.name_dialog.assets.lock_overlay.as_deref() {
        lock_overlay =
            resolve_selector(game, selector, diagnostics, "name_dialog.assets.lock_overlay");
    }
    if lock_overlay.is_none() {
        lock_overlay = name_discovered
            .as_ref()
            .and_then(|family| family.lock_overlay.as_ref())
            .map(|img| img.asset_ref());
    }
    name_assets.lock_overlay = lock_overlay;

    let mut strip_normal = None;
    if let Some(selector) = pack.name_dialog.assets.dialog_strip.normal.as_deref() {
        strip_normal = resolve_selector(
            game,
            selector,
            diagnostics,
            "name_dialog.assets.dialog_strip.normal",
        );
    }
    if strip_normal.is_none() {
        strip_normal = name_discovered
            .as_ref()
            .and_then(|family| family.strip_normal.as_ref())
            .map(|img| img.asset_ref());
    }
    let mut strip_on = None;
    if let Some(selector) = pack.name_dialog.assets.dialog_strip.on.as_deref() {
        strip_on = resolve_selector(
            game,
            selector,
            diagnostics,
            "name_dialog.assets.dialog_strip.on",
        );
    }
    if strip_on.is_none() {
        strip_on = name_discovered
            .as_ref()
            .and_then(|family| family.strip_on.as_ref())
            .map(|img| img.asset_ref());
    }
    name_assets.strip_normal = strip_normal;
    name_assets.strip_on = strip_on;

    for role in NAME_DIALOG_RADIO_ROLES {
        let spec = pack.name_dialog.assets.radios.get(role);
        let discovered = name_discovered
            .as_ref()
            .and_then(|family| family.radios.get(role));
        let images = resolve_role_state_images(
            game,
            spec,
            &NAME_DIALOG_RADIO_STATES,
            &["on"],
            &name_scheme,
            discovered,
            &format!("name_dialog.assets.radios.{role}"),
            diagnostics,
        );
        if images.any_for(&NAME_DIALOG_RADIO_STATES) {
            name_assets.radios.insert(role.to_string(), images);
        }
    }
    for role in NAME_DIALOG_BUTTON_ROLES {
        let spec = pack.name_dialog.assets.buttons.get(role);
        let discovered = name_discovered
            .as_ref()
            .and_then(|family| family.buttons.get(role));
        let images = resolve_role_state_images(
            game,
            spec,
            &NAME_DIALOG_BUTTON_STATES,
            &["target", "click"],
            &name_scheme,
            discovered,
            &format!("name_dialog.assets.buttons.{role}"),
            diagnostics,
        );
        if images.any_for(&NAME_DIALOG_BUTTON_STATES) {
            name_assets.buttons.insert(role.to_string(), images);
        }
    }
    let name_required_missing = name_assets.base.is_none()
        || name_assets.lock_overlay.is_none()
        || name_assets.strip_normal.is_none()
        || name_assets.strip_on.is_none()
        || NAME_DIALOG_RADIO_ROLES.iter().any(|role| {
            name_assets
                .radios
                .get(*role)
                .and_then(|states| states.get("on"))
                .is_none()
        })
        || NAME_DIALOG_BUTTON_ROLES.iter().any(|role| {
            name_assets.buttons.get(*role).map_or(true, |states| {
                states.get("target").is_none() || states.get("click").is_none()
            })
        });
    if !name_discovery_attempted && name_required_missing {
        name_discovery_attempted = true;
        name_discovered = discover_name_dialog_family(entries, pack, &name_scheme, diagnostics);
        if let Some(family) = &name_discovered {
            name_assets.family_prefix = Some(family.prefix.clone());
            if name_assets.base.is_none() {
                name_assets.base = family.base.as_ref().map(|img| img.asset_ref());
            }
            if name_assets.lock_overlay.is_none() {
                name_assets.lock_overlay =
                    family.lock_overlay.as_ref().map(|img| img.asset_ref());
            }
            if name_assets.strip_normal.is_none() {
                name_assets.strip_normal =
                    family.strip_normal.as_ref().map(|img| img.asset_ref());
            }
            if name_assets.strip_on.is_none() {
                name_assets.strip_on = family.strip_on.as_ref().map(|img| img.asset_ref());
            }
            for role in NAME_DIALOG_RADIO_ROLES {
                if name_assets
                    .radios
                    .get(role)
                    .and_then(|states| states.get("on"))
                    .is_none()
                {
                    if let Some(discovered) = family.radios.get(role) {
                        name_assets.insert_radio_missing(role, discovered);
                    }
                }
            }
            for role in NAME_DIALOG_BUTTON_ROLES {
                if name_assets.buttons.get(role).map_or(true, |states| {
                    states.get("target").is_none() || states.get("click").is_none()
                }) {
                    if let Some(discovered) = family.buttons.get(role) {
                        name_assets.insert_button_missing(role, discovered);
                    }
                }
            }
        }
    }
    let _ = name_discovery_attempted;
    if name_assets.base.is_none() {
        push_diag(
            diagnostics,
            "warning",
            "title.name_base_unresolved",
            "name-dialog base image could not be resolved from title pack or discovery; using fallback background",
        );
    }
    if name_assets.strip_normal.is_none() || name_assets.strip_on.is_none() {
        push_diag(
            diagnostics,
            "warning",
            "title.name_strip_unresolved",
            "name-dialog prompt/radio strip normal/on assets could not be resolved from title pack or discovery; using fallback strip",
        );
    }
    if name_assets.lock_overlay.is_none() {
        push_diag(
            diagnostics,
            "warning",
            "title.name_lock_overlay_unresolved",
            "name-dialog lock overlay image could not be resolved from title pack or discovery; using disabled field palette fallback",
        );
    }
    }
    finalize_name_geometry(pack, &mut name_assets, entries);
    (assets, name_assets, title_family)
}

impl ResolvedNameDialogAssets {
    fn insert_radio_missing(&mut self, role: &str, discovered: &TitleStateImages) {
        let entry = self.radios.entry(role.to_string()).or_default();
        for state in NAME_DIALOG_RADIO_STATES {
            if entry.get(state).is_none() {
                if let Some(asset) = discovered.get(state) {
                    entry.set(state, Some(asset.clone()));
                }
            }
        }
    }

    fn insert_button_missing(&mut self, role: &str, discovered: &TitleStateImages) {
        let entry = self.buttons.entry(role.to_string()).or_default();
        for state in NAME_DIALOG_BUTTON_STATES {
            if entry.get(state).is_none() {
                if let Some(asset) = discovered.get(state) {
                    entry.set(state, Some(asset.clone()));
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Title screen state machine and rendering

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleScreenMode {
    Stylized,
    LegacyPlaceholder,
}

impl TitleScreenMode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stylized => "stylized",
            Self::LegacyPlaceholder => "plain_placeholder",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleAction {
    None,
    Disabled,
    OpenNameDialog,
    NewGame,
    Continue,
    CgGallery,
    SceneReplay,
    MusicGallery,
    Exit,
}

impl TitleAction {
    pub fn pending_action_code(self) -> Option<u8> {
        match self {
            Self::NewGame => Some(0),
            Self::Continue => Some(1),
            Self::CgGallery => Some(2),
            Self::SceneReplay => Some(3),
            Self::MusicGallery => Some(4),
            _ => None,
        }
    }
    pub fn role(self) -> &'static str {
        match self {
            Self::NewGame | Self::OpenNameDialog => "start",
            Self::Continue => "continue",
            Self::CgGallery => "cg",
            Self::SceneReplay => "scene",
            Self::MusicGallery => "music",
            Self::Exit => "exit",
            Self::None | Self::Disabled => "none",
        }
    }
}

#[derive(Debug, Clone)]
pub struct TitleBuild {
    pub screen: Option<TitleScreen>,
    pub pack: TitlePack,
    pub assets: ResolvedTitleAssets,
    pub name_assets: ResolvedNameDialogAssets,
    pub mode: TitleScreenMode,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone)]
pub struct TitleScreen {
    pub pack: TitlePack,
    pub assets: ResolvedTitleAssets,
    pub name_assets: ResolvedNameDialogAssets,
    pub mode: TitleScreenMode,
    pub diagnostics: Vec<Diagnostic>,
    pub hovered: Option<u32>,
    pub pressed: Option<u32>,
    pub disabled_buttons: BTreeSet<u32>,
    pub dialog_state: u8,
    pub busy: bool,
    pub pending_action: Option<u8>,
    pub overlay: ResolvedUiLabelOverlay,
    failed_images: BTreeSet<String>,
    cleaned_cache: BTreeMap<String, Rc<Image>>,
    palette_cache: BTreeMap<String, Option<([u8; 4], [u8; 4])>>,
    diagnostics_emitted: bool,
}

impl TitleScreen {
    pub fn build(game: &Game, pack: Option<TitlePack>) -> TitleBuild {
        let pack_present = pack.is_some();
        let pack = pack.unwrap_or_default();
        let mut overlay_diagnostics = Vec::new();
        let overlay = resolve_pack_only_ui_overlay(&pack, &mut overlay_diagnostics);
        Self::build_internal(game, pack, pack_present, overlay, overlay_diagnostics)
    }

    pub fn build_with_overlay(
        game: &Game,
        pack: Option<TitlePack>,
        overlay: ResolvedUiLabelOverlay,
    ) -> TitleBuild {
        let pack_present = pack.is_some();
        let pack = pack.unwrap_or_default();
        Self::build_internal(game, pack, pack_present, overlay, Vec::new())
    }

    fn build_internal(
        game: &Game,
        pack: TitlePack,
        pack_present: bool,
        overlay: ResolvedUiLabelOverlay,
        overlay_diagnostics: Vec<Diagnostic>,
    ) -> TitleBuild {
        let mut diagnostics = Vec::new();
        let entries = index_title_images(game, &mut diagnostics);
        let (assets, name_assets, _family) =
            resolve_title_assets(game, &pack, &entries, &mut diagnostics);
        let has_assets = assets.background.is_some()
            || assets
                .buttons
                .values()
                .any(|button| !button.states.is_empty());
        let has_title_like_rows = entries.iter().any(|entry| {
            entry.format == "AP-2"
                && entry.positioned
                && entry.origin_x == 0
                && entry.origin_y > 0
                && (100..=600).contains(&entry.width)
                && (12..=160).contains(&entry.height)
        });
        let mode = if pack_present || has_assets || has_title_like_rows {
            TitleScreenMode::Stylized
        } else {
            TitleScreenMode::LegacyPlaceholder
        };
        if mode == TitleScreenMode::LegacyPlaceholder {
            diagnostics.clear();
            diagnostics.push(Diagnostic::new(
                "info",
                "title.placeholder_fallback",
                if pack_present {
                    "title pack present but no usable title assets resolved; using placeholder"
                } else {
                    "no title pack and no discoverable vrm.arc title assets; using plain title placeholder"
                },
                None,
            ));
        }
        if mode == TitleScreenMode::Stylized && assets.start_script.is_none() {
            diagnostics.push(Diagnostic::new(
                "info",
                "title.start_script_default",
                "title pack did not configure title.start_script; new game uses the runtime configured build-D start-script default",
                None,
            ));
        }
        let warnings = pack
            .warnings
            .iter()
            .map(|warning| title_warning_diagnostic(warning))
            .collect::<Vec<_>>();
        let mut all_diagnostics = diagnostics.clone();
        all_diagnostics.extend(warnings);
        all_diagnostics.extend(overlay_diagnostics);
        let screen = TitleScreen {
            pack: pack.clone(),
            assets: assets.clone(),
            name_assets: name_assets.clone(),
            mode,
            diagnostics: all_diagnostics.clone(),
            hovered: None,
            pressed: None,
            disabled_buttons: BTreeSet::new(),
            dialog_state: 0,
            busy: false,
            pending_action: None,
            overlay,
            failed_images: BTreeSet::new(),
            cleaned_cache: BTreeMap::new(),
            palette_cache: BTreeMap::new(),
            diagnostics_emitted: false,
        };
        TitleBuild {
            screen: Some(screen),
            pack,
            assets,
            name_assets,
            mode,
            diagnostics: all_diagnostics,
        }
    }

    pub fn button_for_id(&self, id: u32) -> Option<&TitleButton> {
        self.assets.buttons.values().find(|button| button.id == id)
    }

    pub fn button_for_role(&self, role: &str) -> Option<&TitleButton> {
        self.assets.buttons.get(role)
    }

    pub fn display_label(&self, role: &str) -> String {
        self.pack
            .title
            .display_labels
            .get(role)
            .filter(|label| !label.is_empty())
            .cloned()
            .unwrap_or_else(|| {
                TITLE_BUTTON_ROLES
                    .iter()
                    .position(|candidate| *candidate == role)
                    .map(|index| TITLE_DEFAULT_LABELS[index].to_string())
                    .unwrap_or_else(|| role.to_string())
            })
    }

    pub fn set_hover(&mut self, id: Option<u32>) {
        self.hovered = id;
    }

    pub fn set_pressed(&mut self, id: Option<u32>) {
        self.pressed = id;
    }

    pub fn clear_pressed(&mut self) {
        self.pressed = None;
    }

    pub fn set_busy(&mut self, busy: bool) {
        self.busy = busy;
    }

    pub fn set_button_disabled(&mut self, role: &str, disabled: bool) {
        if let Some(button) = self.assets.buttons.get(role) {
            if disabled {
                self.disabled_buttons.insert(button.id);
            } else {
                self.disabled_buttons.remove(&button.id);
            }
        }
    }

    pub fn set_button_disabled_by_id(&mut self, id: u32, disabled: bool) {
        if disabled {
            self.disabled_buttons.insert(id);
        } else {
            self.disabled_buttons.remove(&id);
        }
    }

    pub fn is_button_disabled(&self, id: u32) -> bool {
        self.disabled_buttons.contains(&id)
    }

    pub fn button_state_name(&self, id: u32) -> &'static str {
        if self.is_button_disabled(id) {
            return "lock";
        }
        if self.pressed == Some(id) {
            return "click";
        }
        if self.hovered == Some(id) {
            return "target";
        }
        "off"
    }

    pub fn state_name_for_role(&self, role: &str) -> &'static str {
        self.assets
            .buttons
            .get(role)
            .map(|button| self.button_state_name(button.id))
            .unwrap_or("off")
    }

    pub fn hit_regions(&self, frame_width: i32, frame_height: i32) -> Vec<MenuHitRegion> {
        let mut out = Vec::new();
        for role in TITLE_BUTTON_ROLES {
            if let Some(button) = self.assets.buttons.get(role) {
                out.push(MenuHitRegion {
                    index: button.id as i32,
                    label: self.display_label(role),
                    rect: scaled_rect(button.rect, frame_width, frame_height),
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
    ) -> Option<u32> {
        for region in self.hit_regions(frame_width, frame_height) {
            let rect = region.rect;
            if rect.contains_point(x, y) {
                return Some(region.index as u32);
            }
        }
        None
    }

    /// Click dispatch of the title dialog.
    /// `skip_name_registration` is the profile skip flag.
    pub fn activate_hit(&mut self, id: u32, skip_name_registration: bool) -> TitleAction {
        if self.busy {
            return TitleAction::None;
        }
        let Some(button) = self.button_for_id(id) else {
            return TitleAction::None;
        };
        if self.disabled_buttons.contains(&id) {
            return TitleAction::Disabled;
        }
        let role = button.role.clone();
        match role.as_str() {
            "start" => {
                if skip_name_registration {
                    self.pending_action = Some(0);
                    self.dialog_state = 5;
                    TitleAction::NewGame
                } else {
                    self.pending_action = None;
                    TitleAction::OpenNameDialog
                }
            }
            "continue" => {
                self.pending_action = Some(1);
                self.dialog_state = 5;
                TitleAction::Continue
            }
            "cg" => {
                self.pending_action = Some(2);
                TitleAction::CgGallery
            }
            "scene" => {
                self.pending_action = Some(3);
                TitleAction::SceneReplay
            }
            "music" => {
                self.pending_action = Some(4);
                TitleAction::MusicGallery
            }
            "exit" => {
                self.pending_action = None;
                self.dialog_state = 5;
                TitleAction::Exit
            }
            _ => TitleAction::None,
        }
    }

    /// Called when the modal name dialog completes: accept sets title pending
    /// action 0 once; cancel/close emits nothing.
    pub fn complete_name_dialog(&mut self, accepted: bool) -> Option<u8> {
        if accepted {
            self.pending_action = Some(0);
            self.dialog_state = 5;
            Some(0)
        } else {
            self.pending_action = None;
            None
        }
    }

    /// Poll the one-shot pending title menu action (`0..4`). Values `>4` are
    /// ignored and busy/transitioning states suppress polling.
    pub fn poll_pending_action(&mut self) -> Option<u8> {
        if self.busy {
            return None;
        }
        let code = self.pending_action.take()?;
        if code <= 4 {
            Some(code)
        } else {
            None
        }
    }

    fn load_asset_image(&mut self, game: &Game, asset: &TitleAssetRef) -> Option<Rc<Image>> {
        load_cached_image(&mut self.failed_images, game, asset, "title", |exc, key| {
            push_diag(
                &mut self.diagnostics,
                "warning",
                "title.asset_decode_failed",
                format!("could not decode title asset {:?} ({key}): {exc}", asset.label()),
            );
        })
    }

    fn draw_asset_in_rect(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        asset: &TitleAssetRef,
        rect: Rect,
    ) -> bool {
        let Some(image) = self.load_asset_image(game, asset) else {
            return false;
        };
        // An empty target still counts as handled.
        draw_in_design_rect(frame, &image, rect);
        true
    }

    fn draw_asset_at(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        asset: &TitleAssetRef,
        x: i32,
        y: i32,
    ) -> bool {
        let Some(image) = self.load_asset_image(game, asset) else {
            return false;
        };
        let rect = Rect::new(x, y, image.width as i32, image.height as i32);
        // An empty target still counts as handled.
        draw_in_design_rect(frame, &image, rect);
        true
    }

    fn fallback_button_color(state: &str, disabled: bool) -> [u8; 4] {
        if disabled || state == "lock" {
            return [54, 58, 68, 255];
        }
        match state {
            "target" => [62, 96, 138, 255],
            "click" => [120, 86, 156, 255],
            _ => [34, 48, 70, 255],
        }
    }

    fn choose_button_asset(button: &TitleButton, state: &str) -> Option<(String, TitleAssetRef)> {
        let chain: Vec<&str> = match state {
            "off" => vec!["off"],
            "target" => vec!["target", "off"],
            "click" => vec!["click", "target", "off"],
            "lock" => vec!["lock", "off"],
            _ => vec![state, "off"],
        };
        for candidate in chain {
            if let Some(asset) = button.states.get(candidate) {
                return Some((candidate.to_string(), asset.clone()));
            }
        }
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_title_button_label(
        &self,
        frame: &mut FrameBuffer,
        role: &str,
        button: &TitleButton,
        state: &str,
        label: &str,
        sampled: Option<([u8; 4], [u8; 4])>,
        stripe_top: Option<i32>,
        renderer: Option<&mut TextRenderer>,
    ) {
        let style = resolve_label_style(
            &self.overlay,
            UiLabelKind::TitleButton,
            state == "lock",
            sampled,
        );
        let box_override = self.overlay.title_box(role);
        let (safe_x, safe_y, safe_height, max_width) = if let Some(rect) = box_override {
            let width = if self.overlay.styles.title_button.max_width.is_some() {
                style.max_width.unwrap_or(rect.width)
            } else {
                rect.width
            };
            (rect.x, rect.y.max(0), rect.height.max(1), width)
        } else {
            let stripe_top =
                stripe_top.unwrap_or_else(|| title_role_default_stripe_top(role));
            (
                60,
                0,
                (stripe_top - 1).max(1).min(button.rect.height.max(1)),
                style.max_width.unwrap_or(215),
            )
        };
        let max_width_eff = max_width.min((button.rect.width - safe_x).max(1)).max(1);
        let max_height = (button.rect.height - safe_y).max(1);
        let safe = Rect::new(
            button.rect.x + safe_x,
            button.rect.y + safe_y,
            max_width_eff,
            safe_height.min(max_height),
        );
        let spec = UiLabelDrawSpec {
            text: label,
            safe,
            align_x: UiLabelAlignX::Left,
            align_y: UiLabelAlignY::Bottom,
            font_height: style.font_height,
            min_font_height: style.min_font_height,
            max_width: max_width_eff,
            fill: style.fill,
            outline: style.outline,
            outline_px: style.outline_px,
        };
        let _ = draw_label(frame, &spec, renderer);
    }

    fn render_button(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        role: &str,
        button: &TitleButton,
        mut renderer: Option<&mut TextRenderer>,
    ) {
        let state = self.button_state_name(button.id);
        let asset_choice = if button.background_preserving && state == "off" {
            None
        } else {
            Self::choose_button_asset(button, state)
        };
        let label = self.overlay.title_label(role).map(str::to_string);
        let overlay_enabled = self.overlay.is_enabled();
        let overlay_box = self.overlay.title_box(role);
        let mut drawn = false;
        let mut sampled: Option<([u8; 4], [u8; 4])> = None;
        let mut stripe_top: Option<i32> = None;
        if let Some((actual_state, asset)) = asset_choice {
            let draw_rect = button
                .state_draw_rects
                .get(&actual_state)
                .copied()
                .unwrap_or(button.rect);
            if let Some(raw) = self.load_asset_image(game, &asset) {
                if label.is_some() {
                    let key = format!(
                        "title|{}|{}|{}|{}",
                        role,
                        state,
                        actual_state,
                        asset.cache_key()
                    );
                    if !self.cleaned_cache.contains_key(&key) {
                        let sampled_raw =
                            sample_title_role_colors(&raw, role, overlay_box);
                        let cleaned =
                            clean_title_button_image(&raw, role, overlay_box);
                        self.palette_cache.insert(key.clone(), sampled_raw);
                        self.cleaned_cache.insert(key.clone(), Rc::new(cleaned));
                    }
                    let image = self.cleaned_cache.get(&key).cloned().unwrap_or(raw);
                    sampled = if state == "lock" && actual_state != "lock" {
                        None
                    } else {
                        self.palette_cache.get(&key).copied().flatten()
                    };
                    stripe_top = Some(detect_title_stripe_top(&image, role));
                    let target = scaled_rect(draw_rect, frame.width, frame.height);
                    if target.width > 0 && target.height > 0 {
                        frame.draw_image_scaled(
                            &image,
                            target.x,
                            target.y,
                            target.width,
                            target.height,
                        );
                        drawn = true;
                    }
                } else {
                    let target = scaled_rect(draw_rect, frame.width, frame.height);
                    if target.width > 0 && target.height > 0 {
                        frame.draw_image_scaled(
                            &raw,
                            target.x,
                            target.y,
                            target.width,
                            target.height,
                        );
                        drawn = true;
                    }
                }
            }
        }
        if !drawn && !button.background_preserving {
            let rect = scaled_rect(button.rect, frame.width, frame.height);
            let color = Self::fallback_button_color(state, self.is_button_disabled(button.id));
            frame.fill_rect(rect.x, rect.y, rect.width, rect.height, color);
            frame.draw_rect_outline(rect, [220, 226, 236, 255], 1);
            if !overlay_enabled {
                let fallback_label = self.display_label(role);
                if rect.width >= 24 && rect.height >= 10 && !fallback_label.is_empty() {
                    let scale = if rect.width >= 160 && rect.height >= 36 { 2 } else { 1 };
                    let max_chars = (rect.width / (6 * scale).max(1)).max(1) as usize;
                    let clipped: String = fallback_label.chars().take(max_chars).collect();
                    let tx = rect.x
                        + ((rect.width - clipped.chars().count() as i32 * 6 * scale) / 2).max(2);
                    let ty = rect.y + ((rect.height - 7 * scale) / 2).max(1);
                    draw_text(frame, &clipped, tx, ty, [255, 255, 255, 255], scale, 0);
                }
            }
        }
        if let Some(label) = label {
            self.draw_title_button_label(
                frame,
                role,
                button,
                state,
                &label,
                sampled,
                stripe_top,
                renderer.as_deref_mut(),
            );
        }
    }

    pub fn render(&mut self, game: &Game, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        self.render_with_renderer(game, frame, None)
    }

    pub fn render_with_renderer(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        mut renderer: Option<&mut TextRenderer>,
    ) -> Vec<MenuHitRegion> {
        // Draw in z-order: background -> overlays (z asc) -> buttons.
        frame.fill_rect(0, 0, frame.width, frame.height, [8, 10, 16, 255]);
        let background = self.assets.background.clone();
        let mut bg_drawn = false;
        if let Some(asset) = background.as_ref() {
            bg_drawn = self.draw_asset_in_rect(game, frame, asset, FULLSCREEN_BASE);
        }
        if !bg_drawn {
            frame.fill_rect(0, 0, frame.width, frame.height, [12, 16, 26, 255]);
        }
        let overlays = self.assets.overlays.clone();
        for overlay in overlays {
            let _ = self.draw_asset_at(game, frame, &overlay.asset, overlay.x, overlay.y);
        }
        let buttons: Vec<(String, TitleButton)> = TITLE_BUTTON_ROLES
            .iter()
            .filter_map(|role| {
                self.assets
                    .buttons
                    .get(*role)
                    .map(|button| ((*role).to_string(), button.clone()))
            })
            .collect();
        for (role, button) in buttons {
            self.render_button(
                game,
                frame,
                &role,
                &button,
                renderer.as_deref_mut(),
            );
        }
        if !self.diagnostics_emitted {
            self.diagnostics_emitted = true;
        }
        self.hit_regions(frame.width, frame.height)
    }
}
// ---------------------------------------------------------------------------
// Player profile, CP932 character limits and name substitution helpers

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerProfile {
    pub given_name: String,
    pub family_name: String,
    pub name_registration_skip: bool,
}

impl Default for PlayerProfile {
    fn default() -> Self {
        Self {
            given_name: String::new(),
            family_name: String::new(),
            name_registration_skip: false,
        }
    }
}

impl PlayerProfile {
    pub fn from_params(params: &ParamsFile) -> Self {
        Self {
            given_name: params.given_name.clone(),
            family_name: params.family_name.clone(),
            name_registration_skip: false,
        }
    }

    pub fn given_name(&self) -> &str {
        &self.given_name
    }

    pub fn family_name(&self) -> &str {
        &self.family_name
    }

    pub fn apply_overrides(
        &mut self,
        given_name: Option<&str>,
        family_name: Option<&str>,
        name_registration_skip: Option<bool>,
    ) {
        if let Some(name) = given_name {
            self.given_name = name.to_string();
        }
        if let Some(name) = family_name {
            self.family_name = name.to_string();
        }
        if let Some(skip) = name_registration_skip {
            self.name_registration_skip = skip;
        }
    }
}

fn is_cp932_lead_byte(byte: u8) -> bool {
    (0x81..=0x9F).contains(&byte) || (0xE0..=0xFC).contains(&byte)
}

/// Count CP932 characters in raw encoded bytes (lead/trail pairs count once).
pub fn cp932_character_count_bytes(raw: &[u8]) -> usize {
    let mut count = 0usize;
    let mut i = 0usize;
    while i < raw.len() {
        if is_cp932_lead_byte(raw[i]) && i + 1 < raw.len() {
            i += 2;
        } else {
            i += 1;
        }
        count += 1;
    }
    count
}

/// Count CP932 characters in a Unicode string using the equivalent CP932
/// byte stream when representable (lead-byte pairs count as one character).
pub fn cp932_character_count(text: &str) -> usize {
    let (bytes, _, had_errors) = SHIFT_JIS.encode(text);
    if had_errors {
        return text.chars().count();
    }
    cp932_character_count_bytes(&bytes)
}

/// Truncate a string to at most `limit` CP932 characters without splitting a
/// lead/trail pair.
pub fn truncate_to_cp932_characters(text: &str, limit: usize) -> String {
    if limit == 0 {
        return String::new();
    }
    let (bytes, _, had_errors) = SHIFT_JIS.encode(text);
    if had_errors {
        return text.chars().take(limit).collect();
    }
    if cp932_character_count_bytes(&bytes) <= limit {
        return text.to_string();
    }
    let mut count = 0usize;
    let mut end = 0usize;
    let mut i = 0usize;
    while i < bytes.len() && count < limit {
        if is_cp932_lead_byte(bytes[i]) && i + 1 < bytes.len() {
            i += 2;
        } else {
            i += 1;
        }
        end = i;
        count += 1;
    }
    let (decoded, _) = SHIFT_JIS.decode_without_bom_handling(&bytes[..end]);
    decoded.into_owned()
}

// ---------------------------------------------------------------------------
// Character-name registration dialog

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameDialogAction {
    None,
    Reset,
    RadioChanged,
    CheckboxToggled,
    ConfirmAccepted,
    ConfirmRejected,
    Closed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct NameDialogOutcome {
    pub result: Option<u8>,
    pub names_written: bool,
    pub skip_written: bool,
    pub controls_destroyed: bool,
    pub context_flag_cleared: bool,
}

#[derive(Debug, Clone)]
pub struct NameDialogBuild {
    pub dialog: Option<NameDialog>,
    pub pack: NameDialogPack,
    pub assets: ResolvedNameDialogAssets,
    pub diagnostics: Vec<Diagnostic>,
    pub mask: u8,
}

#[derive(Debug, Clone)]
pub struct NameDialog {
    pub pack: NameDialogPack,
    pub assets: ResolvedNameDialogAssets,
    pub mask: u8,
    pub family_enabled: bool,
    pub given_enabled: bool,
    pub family_text: String,
    pub given_text: String,
    pub active_field: Option<usize>,
    pub defaults_family: String,
    pub defaults_given: String,
    pub limits: [usize; 2],
    pub rects: [Rect; 2],
    pub radio_yes: bool,
    pub radio_no: bool,
    /// Native-template checkbox state (skip dialog next time).
    pub skip_checked: bool,
    /// Validated native template, when the dialog is in template mode.
    pub template: Option<Box<NameDialogTemplate>>,
    pub result: Option<u8>,
    pub latched_key: Option<u8>,
    pub controls_destroyed: bool,
    pub context_flag: bool,
    pub hovered: Option<u32>,
    pub pressed: Option<u32>,
    pub hovered_field: Option<usize>,
    pub diagnostics: Vec<Diagnostic>,
    pub overlay: ResolvedUiLabelOverlay,
    failed_images: BTreeSet<String>,
    cleaned_cache: BTreeMap<String, Rc<Image>>,
    palette_cache: BTreeMap<String, Option<([u8; 4], [u8; 4])>>,
}

impl NameDialog {
    pub fn build(game: &Game, pack: &TitlePack, profile: &PlayerProfile) -> NameDialogBuild {
        let mut overlay_diagnostics = Vec::new();
        let overlay = resolve_pack_only_ui_overlay(pack, &mut overlay_diagnostics);
        Self::build_internal(game, pack, profile, overlay, overlay_diagnostics)
    }

    pub fn build_with_overlay(
        game: &Game,
        pack: &TitlePack,
        profile: &PlayerProfile,
        overlay: ResolvedUiLabelOverlay,
    ) -> NameDialogBuild {
        Self::build_internal(game, pack, profile, overlay, Vec::new())
    }

    fn build_internal(
        game: &Game,
        pack: &TitlePack,
        profile: &PlayerProfile,
        overlay: ResolvedUiLabelOverlay,
        overlay_diagnostics: Vec<Diagnostic>,
    ) -> NameDialogBuild {
        let mut diagnostics = Vec::new();
        for warning in &pack.warnings {
            diagnostics.push(title_warning_diagnostic(warning));
        }
        let resolved = if pack.name_dialog.template.is_some() {
            ResolvedNameDialogAssets::default()
        } else {
            let entries = index_title_images(game, &mut diagnostics);
            let (_title_assets, resolved, _family) =
                resolve_title_assets_internal(game, pack, &entries, &mut diagnostics, true);
            resolved
        };
        let mask_spec = pack.name_dialog.mask.clone();
        let mask = game.params.name_edit_permissions;
        let family_enabled = (mask & mask_spec.family_bit) != 0;
        let given_enabled = (mask & mask_spec.given_bit) != 0;
        let mut field_defaults = |role: &str| -> String {
            // A field's default follows which field it is.
            let value = match role {
                "given" => game.params.given_name.clone(),
                _ => game.params.family_name.clone(),
            };
            match value {
                text if !text.is_empty() => text,
                _ => {
                    diagnostics.push(Diagnostic::new(
                        "warning",
                        "title.name_default_missing",
                        format!(
                            "params.dat default for name dialog field {role} is missing; using empty default"
                        ),
                        None,
                    ));
                    String::new()
                }
            }
        };
        let defaults_family = field_defaults("family");
        let defaults_given = field_defaults("given");
        let template = pack.name_dialog.template.clone();
        let field_limit = |spec: &NameFieldSpec, fallback: usize| -> usize {
            if spec.limit_present && spec.limit_valid {
                spec.limit
            } else {
                fallback
            }
        };
        let (limits, rects) = if let Some(template) = &template {
            (
                [
                    field_limit(&pack.name_dialog.fields.family, 6),
                    field_limit(&pack.name_dialog.fields.given, 6),
                ],
                [
                    template
                        .control_rect("family")
                        .unwrap_or(NAME_DIALOG_FAMILY_RECT),
                    template
                        .control_rect("given")
                        .unwrap_or(NAME_DIALOG_GIVEN_RECT),
                ],
            )
        } else {
            (
                [
                    field_limit(&pack.name_dialog.fields.family, 4),
                    field_limit(&pack.name_dialog.fields.given, 8),
                ],
                [
                    pack.name_dialog.fields.family.rect,
                    pack.name_dialog.fields.given.rect,
                ],
            )
        };
        let initial_family = if profile.family_name.is_empty() {
            defaults_family.clone()
        } else {
            profile.family_name.clone()
        };
        let initial_given = if profile.given_name.is_empty() {
            defaults_given.clone()
        } else {
            profile.given_name.clone()
        };
        let family_text = truncate_to_cp932_characters(&initial_family, limits[0]);
        let given_text = truncate_to_cp932_characters(&initial_given, limits[1]);
        let active_field = if family_enabled {
            Some(0)
        } else if given_enabled {
            Some(1)
        } else {
            None
        };
        diagnostics.extend(overlay_diagnostics);
        let dialog = NameDialog {
            pack: pack.name_dialog.clone(),
            assets: resolved.clone(),
            mask,
            family_enabled,
            given_enabled,
            family_text,
            given_text,
            active_field,
            defaults_family,
            defaults_given,
            limits,
            rects,
            radio_yes: false,
            radio_no: false,
            skip_checked: profile.name_registration_skip,
            template,
            result: None,
            latched_key: None,
            controls_destroyed: false,
            context_flag: true,
            hovered: None,
            pressed: None,
            hovered_field: None,
            diagnostics: diagnostics.clone(),
            overlay,
            failed_images: BTreeSet::new(),
            cleaned_cache: BTreeMap::new(),
            palette_cache: BTreeMap::new(),
        };
        NameDialogBuild {
            dialog: Some(dialog),
            pack: pack.name_dialog.clone(),
            assets: resolved,
            diagnostics,
            mask,
        }
    }

    pub fn field_text(&self, index: usize) -> &str {
        match index {
            0 => &self.family_text,
            1 => &self.given_text,
            _ => "",
        }
    }

    pub fn field_enabled(&self, index: usize) -> bool {
        match index {
            0 => self.family_enabled,
            1 => self.given_enabled,
            _ => false,
        }
    }

    pub fn field_limit(&self, index: usize) -> usize {
        self.limits.get(index).copied().unwrap_or(0)
    }

    pub fn field_rect(&self, index: usize) -> Option<Rect> {
        self.rects.get(index).copied()
    }

    pub fn field_palette(&self, index: usize) -> ([u8; 4], [u8; 4]) {
        if self.field_enabled(index) {
            (NAME_DIALOG_ENABLED_BG, NAME_DIALOG_ENABLED_FG)
        } else {
            (NAME_DIALOG_DISABLED_BG, NAME_DIALOG_DISABLED_FG)
        }
    }

    pub fn lock_overlay_visible(&self) -> bool {
        !self.family_enabled
    }

    pub fn radio_value(&self) -> i32 {
        match (self.radio_yes, self.radio_no) {
            (true, false) => 0,
            (false, true) => 1,
            _ => -1,
        }
    }

    pub fn selected_skip_value(&self) -> Option<i32> {
        match self.radio_value() {
            0 => Some(self.pack.radio_semantics.yes_skip_value),
            1 => Some(self.pack.radio_semantics.no_skip_value),
            _ => None,
        }
    }

    pub fn set_radio_yes(&mut self) {
        self.radio_yes = true;
        self.radio_no = false;
    }

    pub fn set_radio_no(&mut self) {
        self.radio_yes = false;
        self.radio_no = true;
    }

    pub fn focus_field(&mut self, index: usize) -> bool {
        if index <= 1 && self.field_enabled(index) {
            self.active_field = Some(index);
            self.hovered_field = Some(index);
            true
        } else {
            false
        }
    }

    pub fn cycle_focus(&mut self, delta: i32) -> Option<usize> {
        let enabled: Vec<usize> = (0..2).filter(|idx| self.field_enabled(*idx)).collect();
        if enabled.is_empty() {
            self.active_field = None;
            return None;
        }
        let current = self
            .active_field
            .filter(|idx| self.field_enabled(*idx))
            .or_else(|| enabled.first().copied());
        let Some(current) = current else {
            self.active_field = None;
            return None;
        };
        let pos = enabled.iter().position(|idx| *idx == current).unwrap_or(0) as i32;
        let next_pos = (pos + delta).rem_euclid(enabled.len() as i32) as usize;
        let next = enabled[next_pos];
        self.active_field = Some(next);
        Some(next)
    }

    pub fn latch_key(&mut self, code: u8) {
        self.latched_key = Some(code);
    }

    /// Use up a latched Tab (code 3) by moving the focus to the next enabled
    /// field. Enter (1) and Escape (2) neither accept nor cancel the dialog.
    pub fn consume_key_latch(&mut self) -> Option<u8> {
        let code = self.latched_key?;
        if code == 3 {
            self.latched_key = None;
            self.cycle_focus(1);
            Some(3)
        } else {
            None
        }
    }

    pub fn press_tab(&mut self) -> Option<usize> {
        self.latch_key(3);
        self.consume_key_latch();
        self.active_field
    }

    pub fn press_arrow_focus(&mut self, delta: i32) -> Option<usize> {
        self.cycle_focus(delta)
    }

    pub fn insert_text(&mut self, text: &str) -> bool {
        let Some(index) = self.active_field else {
            return false;
        };
        if !self.field_enabled(index) {
            return false;
        }
        let limit = self.field_limit(index);
        let mut current = self.field_text(index).to_string();
        let before = current.clone();
        for ch in text.chars() {
            if ch == '\r' || ch == '\n' || (ch.is_control() && ch != '\t') {
                continue;
            }
            let mut candidate = current.clone();
            candidate.push(ch);
            if cp932_character_count(&candidate) <= limit {
                current = candidate;
            } else {
                break;
            }
        }
        if current == before {
            return false;
        }
        match index {
            0 => self.family_text = current,
            1 => self.given_text = current,
            _ => return false,
        }
        true
    }

    pub fn backspace(&mut self) -> bool {
        let Some(index) = self.active_field else {
            return false;
        };
        if !self.field_enabled(index) {
            return false;
        }
        let field = match index {
            0 => &mut self.family_text,
            1 => &mut self.given_text,
            _ => return false,
        };
        if field.pop().is_some() {
            true
        } else {
            false
        }
    }

    pub fn delete(&mut self) -> bool {
        // Clean-room single-line edit: Delete removes the trailing character
        // when the implicit caret is at the end of the field.
        self.backspace()
    }

    pub fn reset(&mut self) -> bool {
        let mut changed = false;
        if self.given_enabled {
            let next = truncate_to_cp932_characters(&self.defaults_given, self.limits[1]);
            if next != self.given_text {
                changed = true;
            }
            self.given_text = next;
        }
        if self.family_enabled {
            let next = truncate_to_cp932_characters(&self.defaults_family, self.limits[0]);
            if next != self.family_text {
                changed = true;
            }
            self.family_text = next;
        }
        changed
    }

    pub fn confirm(&mut self) -> bool {
        let family_ok = !self.family_enabled || !self.family_text.is_empty();
        let given_ok = !self.given_enabled || !self.given_text.is_empty();
        // Disabled fields are ignored.
        if family_ok && given_ok {
            self.result = Some(6);
            true
        } else {
            false
        }
    }

    pub fn close(&mut self) -> bool {
        self.result = Some(7);
        true
    }

    pub fn set_hover(&mut self, control: Option<u32>) {
        self.hovered = control;
    }

    pub fn set_pressed(&mut self, control: Option<u32>) {
        self.pressed = control;
    }

    pub fn clear_pressed(&mut self) {
        self.pressed = None;
    }

    pub fn activate_hit(&mut self, id: u32) -> NameDialogAction {
        if let Some(template) = self.template.clone() {
            let Some(control) = template.controls.values().find(|c| c.id == id) else {
                return NameDialogAction::None;
            };
            return match control.role.as_str() {
                "family" => {
                    self.focus_field(0);
                    NameDialogAction::None
                }
                "given" => {
                    self.focus_field(1);
                    NameDialogAction::None
                }
                "reset" => {
                    self.reset();
                    NameDialogAction::Reset
                }
                "confirm" => {
                    if self.confirm() {
                        NameDialogAction::ConfirmAccepted
                    } else {
                        NameDialogAction::ConfirmRejected
                    }
                }
                "close" => {
                    self.close();
                    NameDialogAction::Closed
                }
                "show_next_skip" => {
                    self.skip_checked = !self.skip_checked;
                    NameDialogAction::CheckboxToggled
                }
                _ => NameDialogAction::None,
            };
        }
        match id {
            6 => {
                self.reset();
                NameDialogAction::Reset
            }
            7 => {
                if self.confirm() {
                    NameDialogAction::ConfirmAccepted
                } else {
                    NameDialogAction::ConfirmRejected
                }
            }
            8 => {
                self.close();
                NameDialogAction::Closed
            }
            9 => {
                self.set_radio_yes();
                NameDialogAction::RadioChanged
            }
            10 => {
                self.set_radio_no();
                NameDialogAction::RadioChanged
            }
            _ => NameDialogAction::None,
        }
    }

    pub fn finalize(&mut self, profile: &mut PlayerProfile) -> NameDialogOutcome {
        let result = self.result;
        let mut names_written = false;
        let mut skip_written = false;
        if result == Some(6) {
            if let Some(template) = &self.template {
                if template.controls.contains_key("show_next_skip") {
                    profile.name_registration_skip = self.skip_checked;
                    skip_written = true;
                }
                if self.family_enabled && !self.family_text.is_empty() {
                    profile.family_name = self.family_text.clone();
                    names_written = true;
                }
                if self.given_enabled && !self.given_text.is_empty() {
                    profile.given_name = self.given_text.clone();
                    names_written = true;
                }
            } else {
                if let Some(skip_value) = self.selected_skip_value() {
                    profile.name_registration_skip = skip_value != 0;
                    skip_written = true;
                }
                if !self.family_text.is_empty() {
                    profile.family_name = self.family_text.clone();
                    names_written = true;
                }
                if !self.given_text.is_empty() {
                    profile.given_name = self.given_text.clone();
                    names_written = true;
                }
            }
        }
        self.controls_destroyed = true;
        self.context_flag = false;
        NameDialogOutcome {
            result,
            names_written,
            skip_written,
            controls_destroyed: self.controls_destroyed,
            context_flag_cleared: !self.context_flag,
        }
    }

    pub fn display_label(&self, key: &str) -> String {
        let labels = &self.pack.display_labels;
        let configured = match key {
            "heading" => labels.heading.as_deref(),
            "family" => labels.family.as_deref(),
            "given" => labels.given.as_deref(),
            "reset" => labels.reset.as_deref(),
            "confirm" => labels.confirm.as_deref(),
            "close" => labels.close.as_deref(),
            "show_next" => labels.show_next.as_deref(),
            "show_next_skip" => labels.show_next.as_deref(),
            "yes" => labels.yes.as_deref(),
            "no" => labels.no.as_deref(),
            _ => None,
        };
        configured
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| match key {
                "heading" => "Enter your name".into(),
                "family" => "Family".into(),
                "given" => "Given".into(),
                "reset" => "Reset".into(),
                "confirm" => "Confirm".into(),
                "close" => "Close".into(),
                "show_next" => "Show next time?".into(),
                "show_next_skip" => "Do not show next time".into(),
                "yes" => "Yes".into(),
                "no" => "No".into(),
                other => other.to_string(),
            })
    }

    fn control_rect(&self, id: u32) -> Option<Rect> {
        if let Some(template) = &self.template {
            let control = template.controls.values().find(|c| c.id == id)?;
            return template.control_rect(&control.role);
        }
        match id {
            6 => Some(
                self.assets
                    .geometry.button_hit_rects
                    .get("reset")
                    .copied()
                    .unwrap_or(NAME_DIALOG_BUTTON_RECTS[0]),
            ),
            7 => Some(
                self.assets
                    .geometry.button_hit_rects
                    .get("confirm")
                    .copied()
                    .unwrap_or(NAME_DIALOG_BUTTON_RECTS[1]),
            ),
            8 => Some(
                self.assets
                    .geometry.button_hit_rects
                    .get("close")
                    .copied()
                    .unwrap_or(NAME_DIALOG_BUTTON_RECTS[2]),
            ),
            9 => Some(
                self.assets
                    .geometry.radio_hit_rects
                    .get("show_next_yes")
                    .copied()
                    .unwrap_or(NAME_DIALOG_RADIO_RECTS[0]),
            ),
            10 => Some(
                self.assets
                    .geometry.radio_hit_rects
                    .get("show_next_no")
                    .copied()
                    .unwrap_or(NAME_DIALOG_RADIO_RECTS[1]),
            ),
            _ => None,
        }
    }

    fn control_label(&self, id: u32) -> String {
        if let Some(template) = &self.template {
            let Some(control) = template.controls.values().find(|c| c.id == id) else {
                return String::new();
            };
            return self.template_label(&control.role);
        }
        match id {
            6 => self.display_label("reset"),
            7 => self.display_label("confirm"),
            8 => self.display_label("close"),
            9 => self.display_label("yes"),
            10 => self.display_label("no"),
            _ => String::new(),
        }
    }

    pub fn hit_regions(&self, frame_width: i32, frame_height: i32) -> Vec<MenuHitRegion> {
        let mut out = Vec::new();
        if let Some(template) = &self.template {
            for role in ["reset", "confirm", "close", "show_next_skip"] {
                let Some(control) = template.controls.get(role) else {
                    continue;
                };
                if let Some(rect) = template.control_rect(role) {
                    out.push(MenuHitRegion {
                        index: control.id as i32,
                        label: self.display_label(role),
                        rect: scaled_rect(rect, frame_width, frame_height),
                    });
                }
            }
            return out;
        }
        for id in [6u32, 7, 8, 9, 10] {
            if let Some(rect) = self.control_rect(id) {
                out.push(MenuHitRegion {
                    index: id as i32,
                    label: self.control_label(id),
                    rect: scaled_rect(rect, frame_width, frame_height),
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
    ) -> Option<u32> {
        for region in self.hit_regions(frame_width, frame_height) {
            let rect = region.rect;
            if rect.contains_point(x, y) {
                return Some(region.index as u32);
            }
        }
        None
    }

    pub fn field_at(
        &self,
        x: f32,
        y: f32,
        frame_width: i32,
        frame_height: i32,
    ) -> Option<usize> {
        for index in 0..2usize {
            let rect = scaled_rect(self.rects[index], frame_width, frame_height);
            if rect.contains_point(x, y) {
                return Some(index);
            }
        }
        None
    }

    fn load_asset_image(&mut self, game: &Game, asset: &TitleAssetRef) -> Option<Rc<Image>> {
        load_cached_image(&mut self.failed_images, game, asset, "title", |exc, key| {
            push_diag(
                &mut self.diagnostics,
                "warning",
                "title.name_asset_decode_failed",
                format!(
                    "could not decode name-dialog asset {:?} ({key}): {exc}",
                    asset.label()
                ),
            );
        })
    }

    fn draw_asset_in_rect(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        asset: &TitleAssetRef,
        rect: Rect,
    ) -> bool {
        let Some(image) = self.load_asset_image(game, asset) else {
            return false;
        };
        // An empty target still counts as handled.
        draw_in_design_rect(frame, &image, rect);
        true
    }

    fn draw_fallback_label(
        frame: &mut FrameBuffer,
        rect: Rect,
        label: &str,
        color: [u8; 4],
    ) {
        if rect.width < 16 || rect.height < 8 || label.is_empty() {
            return;
        }
        let scale = if rect.width >= 100 && rect.height >= 30 { 2 } else { 1 };
        let max_chars = (rect.width / (6 * scale).max(1)).max(1) as usize;
        let clipped: String = label.chars().take(max_chars).collect();
        let tx = rect.x + ((rect.width - clipped.chars().count() as i32 * 6 * scale) / 2).max(1);
        let ty = rect.y + ((rect.height - 7 * scale) / 2).max(1);
        draw_text(frame, &clipped, tx, ty, color, scale, 0);
    }

    fn draw_field(
        &self,
        frame: &mut FrameBuffer,
        index: usize,
        renderer: Option<&mut TextRenderer>,
    ) {
        let rect = scaled_rect(self.rects[index], frame.width, frame.height);
        let (bg, fg) = self.field_palette(index);
        frame.fill_rect(rect.x, rect.y, rect.width, rect.height, bg);
        if self.active_field == Some(index) && self.field_enabled(index) {
            frame.draw_rect_outline(rect, [58, 112, 214, 255], 1);
        }
        let text = self.field_text(index);
        if text.is_empty() {
            return;
        }
        if let Some(renderer) = renderer {
            let scale = (rect.height as f32 / 22.0).clamp(0.75, 2.5);
            let max_width = (rect.width - 6).max(1);
            let (_, line_height) = renderer.measure(text, scale);
            let y = rect.y + ((rect.height - line_height) / 2).max(0);
            renderer.draw(
                frame,
                text,
                rect.x + 3,
                y,
                fg,
                scale,
                Some(max_width),
                "center",
                false,
            );
        } else {
            Self::draw_fallback_label(frame, rect, text, fg);
        }
    }

    fn radio_state_name(&self, role: &str) -> &'static str {
        let (id, selected) = if role == "show_next_yes" {
            (9u32, self.radio_yes)
        } else {
            (10u32, self.radio_no)
        };
        if self.pressed == Some(id) {
            "click"
        } else if self.hovered == Some(id) {
            "target"
        } else if selected {
            "on"
        } else {
            "off"
        }
    }

    pub fn strip_state_name(&self) -> &'static str {
        if self.radio_yes || self.radio_no {
            "on"
        } else {
            "normal"
        }
    }

    pub fn button_state_name(&self, role: &str) -> &'static str {
        let id = NAME_DIALOG_BUTTON_ROLES
            .iter()
            .zip(NAME_DIALOG_BUTTON_IDS.iter())
            .find(|(r, _)| **r == role)
            .map(|(_, id)| *id);
        let Some(id) = id else {
            return "off";
        };
        if self.pressed == Some(id) {
            "click"
        } else if self.hovered == Some(id) {
            "target"
        } else {
            "off"
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_name_overlay_label(
        &self,
        frame: &mut FrameBuffer,
        kind: UiLabelKind,
        label: &str,
        safe: Rect,
        align_x: UiLabelAlignX,
        align_y: UiLabelAlignY,
        default_max_width: i32,
        sampled: Option<([u8; 4], [u8; 4])>,
        renderer: Option<&mut TextRenderer>,
    ) {
        let style = resolve_label_style(&self.overlay, kind, false, sampled);
        let max_width = style
            .max_width
            .unwrap_or(default_max_width)
            .max(1)
            .min(safe.width.max(1));
        let spec = UiLabelDrawSpec {
            text: label,
            safe,
            align_x,
            align_y,
            font_height: style.font_height,
            min_font_height: style.min_font_height,
            max_width,
            fill: style.fill,
            outline: style.outline,
            outline_px: style.outline_px,
        };
        let _ = draw_label(frame, &spec, renderer);
    }

    fn name_button_safe(role: &str) -> Rect {
        match role {
            "reset" => Rect::new(363 + 14, 440 + 8, 122, 31),
            "confirm" => Rect::new(543 + 48, 440 + 8, 96, 31),
            "close" => Rect::new(763 + 14, 440 + 8, 122, 31),
            _ => Rect::new(0, 0, 1, 1),
        }
    }

    fn template_label(&self, role: &str) -> String {
        if role != "show_next_skip" {
            if let Some(label) = self
                .overlay
                .name_dialog_label(role)
                .map(str::to_string)
                .filter(|text| !text.trim().is_empty())
            {
                return label;
            }
        }
        self.display_label(role)
    }

    /// Draw one line at the template's font size in `rect` (design units),
    /// shrinking only a text that does not fit and clipping what still
    /// does not.
    #[allow(clippy::too_many_arguments)]
    fn draw_template_text(
        frame: &mut FrameBuffer,
        template: &NameDialogTemplate,
        rect: Rect,
        text: &str,
        color: [u8; 4],
        align_left: bool,
        renderer: Option<&mut TextRenderer>,
    ) {
        let target = scaled_rect(rect, frame.width, frame.height);
        if target.width <= 0 || target.height <= 0 || text.is_empty() {
            return;
        }
        let Ok(mut layer) = FrameBuffer::new(target.width, target.height) else {
            return;
        };
        let sy = f64::from(frame.height) / 720.0;
        let full = (f64::from(template.font_height()) * sy).round().max(1.0) as i32;
        let least = ((8.0 * sy).round() as i32).clamp(1, full);
        let inset = if align_left {
            (target.width / 16).min(4)
        } else {
            0
        };
        let room = (target.width - inset).max(1);
        let place = |width: i32| {
            if align_left {
                inset
            } else {
                ((target.width - width) / 2).max(0)
            }
        };
        let weight = if template.bold() { 700 } else { 400 };
        if let Some(renderer) = renderer {
            let mut px = full.min(target.height).max(least);
            while px > least && renderer.styled_advance_width(text, px, weight) > room {
                px -= 1;
            }
            let x = place(renderer.styled_advance_width(text, px, weight));
            let y = renderer.styled_center_offset(px, target.height);
            renderer.draw_styled_antialiased_outlined_weighted(
                &mut layer,
                text,
                x,
                y,
                px,
                weight,
                color,
                [0; 4],
                0,
            );
        } else {
            let chars = text.chars().count() as i32;
            let mut scale = (full / 7).max(1);
            while scale > 1 && (7 * scale > target.height || chars * 6 * scale > room) {
                scale -= 1;
            }
            let x = place(chars * 6 * scale);
            let y = (target.height - 7 * scale) / 2;
            draw_text(&mut layer, text, x, y, color, scale, 0);
            if template.bold() {
                draw_text(&mut layer, text, x + 1, y, color, scale, 0);
            }
        }
        for row in 0..target.height {
            for col in 0..target.width {
                let at = (row * target.width + col) as usize * 4;
                let pixel = &layer.rgba[at..at + 4];
                frame.blend_pixel_at(
                    target.x + col,
                    target.y + row,
                    pixel[0],
                    pixel[1],
                    pixel[2],
                    pixel[3],
                );
            }
        }
    }

    /// `label` is the field's box above it; without one the label shares the
    /// field with the text.
    fn draw_template_field(
        &self,
        frame: &mut FrameBuffer,
        template: &NameDialogTemplate,
        index: usize,
        rect: Rect,
        label: Option<Rect>,
        mut renderer: Option<&mut TextRenderer>,
    ) {
        let target = scaled_rect(rect, frame.width, frame.height);
        let (bg, fg) = self.field_palette(index);
        frame.fill_rect(target.x, target.y, target.width, target.height, bg);
        frame.draw_rect_outline(target, [130, 136, 150, 255], 1);
        if self.active_field == Some(index) && self.field_enabled(index) {
            frame.draw_rect_outline(target, [58, 112, 214, 255], 2);
        }
        let caption = self.template_label(if index == 0 { "family" } else { "given" });
        let enabled = self.field_enabled(index);
        let (label_rect, text_rect, label_color) = match label {
            Some(above) => (
                above,
                rect,
                if enabled {
                    [220, 224, 232, 255]
                } else {
                    [140, 144, 154, 255]
                },
            ),
            None => {
                let half = rect.height / 2;
                (
                    Rect::new(rect.x, rect.y, rect.width, half),
                    Rect::new(rect.x, rect.y + half, rect.width, rect.height - half),
                    if enabled {
                        [70, 74, 84, 255]
                    } else {
                        [120, 120, 126, 255]
                    },
                )
            }
        };
        Self::draw_template_text(
            frame,
            template,
            label_rect,
            &caption,
            label_color,
            true,
            renderer.as_deref_mut(),
        );
        Self::draw_template_text(
            frame,
            template,
            text_rect,
            self.field_text(index),
            fg,
            true,
            renderer,
        );
    }

    /// Everything the dialog places when it has no base picture, with room
    /// for the heading and the field labels.
    fn plain_panel_rect(&self) -> Rect {
        let geometry = &self.assets.geometry;
        let mut rects = vec![geometry.strip_normal_rect];
        rects.extend(self.rects.iter().copied());
        for (index, role) in NAME_DIALOG_BUTTON_ROLES.iter().enumerate() {
            let hit = geometry.button_hit_rects.get(*role).copied();
            rects.push(hit.unwrap_or(NAME_DIALOG_BUTTON_RECTS[index]));
        }
        for (index, role) in NAME_DIALOG_RADIO_ROLES.iter().enumerate() {
            let hit = geometry.radio_hit_rects.get(*role).copied();
            rects.push(hit.unwrap_or(NAME_DIALOG_RADIO_RECTS[index]));
        }
        let heading = self.overlay.name_dialog_box("heading");
        rects.push(heading.unwrap_or_else(|| Rect::new(465, 221, 350, 34)));
        let left = rects.iter().map(|r| r.x).min().unwrap_or(0) - 24;
        let top = rects.iter().map(|r| r.y).min().unwrap_or(0) - 16;
        let right = rects.iter().map(|r| r.x + r.width).max().unwrap_or(1280) + 24;
        let bottom = rects.iter().map(|r| r.y + r.height).max().unwrap_or(720) + 16;
        Rect::new(left, top, right - left, bottom - top)
    }

    fn render_template(
        &mut self,
        frame: &mut FrameBuffer,
        mut renderer: Option<&mut TextRenderer>,
    ) -> Vec<MenuHitRegion> {
        let Some(template) = self.template.clone() else {
            return Vec::new();
        };
        let dialog = template.dialog_rect();
        let layout = template.layout();
        let panel = scaled_rect(dialog, frame.width, frame.height);
        frame.fill_rect(panel.x, panel.y, panel.width, panel.height, [38, 42, 54, 255]);
        frame.draw_rect_outline(panel, [210, 214, 226, 255], 2);

        if let Some(band) = layout.heading {
            Self::draw_template_text(
                frame,
                &template,
                band,
                &self.template_label("heading"),
                [238, 240, 248, 255],
                false,
                renderer.as_deref_mut(),
            );
        }

        for role in ["reset", "confirm", "close"] {
            let Some(control) = template.controls.get(role) else {
                continue;
            };
            let Some(rect) = template.control_rect(role) else {
                continue;
            };
            let target = scaled_rect(rect, frame.width, frame.height);
            let state = if self.pressed == Some(control.id) {
                "click"
            } else if self.hovered == Some(control.id) {
                "target"
            } else {
                "off"
            };
            let fill = match state {
                "click" => [150, 100, 180, 255],
                "target" => [84, 116, 164, 255],
                _ => [62, 74, 96, 255],
            };
            frame.fill_rect(target.x, target.y, target.width, target.height, fill);
            frame.draw_rect_outline(target, [210, 214, 226, 255], 1);
            let label = self.template_label(role);
            Self::draw_template_text(
                frame,
                &template,
                rect,
                &label,
                [245, 246, 250, 255],
                false,
                renderer.as_deref_mut(),
            );
        }

        if let Some(control) = template.controls.get("show_next_skip") {
            let _ = control;
            if let Some(rect) = template.control_rect("show_next_skip") {
                let target = scaled_rect(rect, frame.width, frame.height);
                frame.fill_rect(target.x, target.y, target.width, target.height, [54, 60, 76, 220]);
                frame.draw_rect_outline(target, [160, 168, 184, 255], 1);
                let box_size = (target.height - 8).clamp(8, 28);
                let bx = target.x + 6;
                let by = target.y + (target.height - box_size) / 2;
                frame.fill_rect(bx, by, box_size, box_size, [245, 246, 252, 255]);
                frame.draw_rect_outline(
                    Rect::new(bx, by, box_size, box_size),
                    [40, 44, 56, 255],
                    1,
                );
                if self.skip_checked {
                    let cx = bx + box_size / 2;
                    let cy = by + box_size / 2;
                    frame.fill_rect(cx - box_size / 4, cy - 2, box_size / 2 + 2, 4, [44, 110, 200, 255]);
                    frame.fill_rect(cx - 2, cy - box_size / 4, 4, box_size / 2 + 2, [44, 110, 200, 255]);
                }
                let label = self.template_label("show_next_skip");
                let used = (box_size + 10) * 1280 / frame.width.max(1);
                let text_rect = Rect::new(
                    rect.x + used,
                    rect.y,
                    (rect.width - used).max(1),
                    rect.height,
                );
                Self::draw_template_text(
                    frame,
                    &template,
                    text_rect,
                    &label,
                    [232, 236, 246, 255],
                    true,
                    renderer.as_deref_mut(),
                );
            }
        }

        // Edit controls last so they sit above the panel.
        for (index, role) in ["family", "given"].iter().enumerate() {
            if let Some(rect) = template.control_rect(role) {
                self.draw_template_field(
                    frame,
                    &template,
                    index,
                    rect,
                    layout.labels[index],
                    renderer.as_deref_mut(),
                );
            }
        }
        self.hit_regions(frame.width, frame.height)
    }

    pub fn render(&mut self, game: &Game, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        self.render_with_renderer(game, frame, None)
    }

    pub fn render_with_renderer(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        mut renderer: Option<&mut TextRenderer>,
    ) -> Vec<MenuHitRegion> {
        if self.template.is_some() {
            return self.render_template(frame, renderer);
        }
        let overlay_enabled = self.overlay.is_enabled();
        let boxes = self.overlay.boxes.clone();
        let mut base_active: Vec<&str> = Vec::new();
        for role in ["heading", "family", "given", "reset", "confirm", "close"] {
            if self.overlay.name_dialog_label(role).is_some() {
                base_active.push(role);
            }
        }
        let mut base_drawn = false;
        if let Some(base_asset) = self.assets.base.clone() {
            let base_image = if base_active.is_empty() {
                self.load_asset_image(game, &base_asset)
            } else {
                let key = format!(
                    "base|{}|{}",
                    base_asset.cache_key(),
                    base_active.join(",")
                );
                if !self.cleaned_cache.contains_key(&key) {
                    if let Some(raw) = self.load_asset_image(game, &base_asset) {
                        for role in &base_active {
                            let sampled = sample_name_base_role_colors(
                                &raw,
                                role,
                                &boxes,
                            );
                            self.palette_cache.insert(
                                format!("base|{role}|normal"),
                                sampled,
                            );
                        }
                        let cleaned = clean_name_base_image(&raw, &base_active, &boxes);
                        self.cleaned_cache.insert(key.clone(), Rc::new(cleaned));
                    }
                }
                self.cleaned_cache.get(&key).cloned()
            };
            if let Some(image) = base_image {
                base_drawn =
                    draw_in_design_rect(frame, &image, self.assets.geometry.base_rect);
            }
        }
        if !base_drawn {
            // A panel around the controls; the title stays visible outside it.
            let panel = scaled_rect(self.plain_panel_rect(), frame.width, frame.height);
            frame.fill_rect(panel.x, panel.y, panel.width, panel.height, [34, 38, 48, 255]);
            if !overlay_enabled {
                for (index, key) in [(0usize, "family"), (1, "given")] {
                    if let Some(design_rect) = self.rects.get(index).copied() {
                        let rect = scaled_rect(design_rect, frame.width, frame.height);
                        let label_rect = Rect::new(
                            rect.x,
                            (rect.y - 18).max(0),
                            rect.width.max(80),
                            16,
                        );
                        let label = self.display_label(key);
                        Self::draw_fallback_label(
                            frame,
                            label_rect,
                            &label,
                            [220, 224, 232, 255],
                        );
                    }
                }
            }
        }
        // Prompt/radio strip.
        let strip_state = self.strip_state_name();
        let (strip_asset, strip_rect) = if strip_state == "on" {
            if let Some(on) = self.assets.strip_on.clone() {
                (Some(on), self.assets.geometry.strip_on_rect)
            } else {
                (
                    self.assets.strip_normal.clone(),
                    self.assets.geometry.strip_normal_rect,
                )
            }
        } else if let Some(normal) = self.assets.strip_normal.clone() {
            (Some(normal), self.assets.geometry.strip_normal_rect)
        } else {
            (self.assets.strip_on.clone(), self.assets.geometry.strip_on_rect)
        };
        let mut strip_active: Vec<&str> = Vec::new();
        for role in ["show_next", "yes", "no"] {
            if self.overlay.name_dialog_label(role).is_some() {
                strip_active.push(role);
            }
        }
        let mut strip_drawn = false;
        if let Some(asset) = strip_asset.as_ref() {
            let image = if strip_active.is_empty() {
                self.load_asset_image(game, asset)
            } else {
                let key = format!(
                    "strip|{}|{}|{}",
                    asset.cache_key(),
                    strip_state,
                    strip_active.join(",")
                );
                if !self.cleaned_cache.contains_key(&key) {
                    if let Some(raw) = self.load_asset_image(game, asset) {
                        for role in &strip_active {
                            let sampled = sample_name_strip_role_colors(
                                &raw,
                                role,
                                &boxes,
                            );
                            let palette_key = if *role == "show_next" {
                                format!("strip|show_next|{strip_state}")
                            } else {
                                format!("strip|{role}")
                            };
                            self.palette_cache.insert(palette_key, sampled);
                        }
                        let cleaned =
                            clean_name_strip_image(&raw, &strip_active, &boxes);
                        self.cleaned_cache.insert(key.clone(), Rc::new(cleaned));
                    }
                }
                self.cleaned_cache.get(&key).cloned()
            };
            if let Some(image) = image {
                strip_drawn =
                    draw_in_design_rect(frame, &image, strip_rect);
            }
        }
        if !strip_drawn {
            let rect = scaled_rect(strip_rect, frame.width, frame.height);
            frame.fill_rect(rect.x, rect.y, rect.width, rect.height, [66, 72, 88, 255]);
            frame.draw_rect_outline(rect, [150, 158, 176, 255], 1);
            if !overlay_enabled {
                let label = self.display_label("show_next");
                Self::draw_fallback_label(
                    frame,
                    Rect::new(rect.x + 2, rect.y, (rect.width * 2 / 3).max(1), rect.height),
                    &label,
                    [230, 232, 238, 255],
                );
            }
        }
        // Radios (overlay on strip; unselected pills come from the strip art).
        for (role_index, role) in NAME_DIALOG_RADIO_ROLES.iter().enumerate() {
            let default_rect = NAME_DIALOG_RADIO_RECTS[role_index];
            let label_role = if *role == "show_next_yes" { "yes" } else { "no" };
            let state = self.radio_state_name(role);
            let images = self.assets.radios.get(*role);
            let mut actual_state = state;
            let asset = if state == "off" {
                None
            } else if let Some(asset) = images.and_then(|states| states.get(state)) {
                Some(asset.clone())
            } else if let Some(asset) = images.and_then(|states| states.get("on")) {
                actual_state = "on";
                Some(asset.clone())
            } else {
                None
            };
            let rect = self
                .assets
                .geometry.radio_draw_rects
                .get(*role)
                .and_then(|rects| rects.get(actual_state).or_else(|| rects.get(state)))
                .copied()
                .or_else(|| self.assets.geometry.radio_hit_rects.get(*role).copied())
                .unwrap_or(default_rect);
            let mut drawn = false;
            if let Some(asset) = asset.as_ref() {
                if self.overlay.name_dialog_label(label_role).is_some() {
                    let key = format!(
                        "radio|{}|{}|{}|{}",
                        role,
                        label_role,
                        state,
                        asset.cache_key()
                    );
                    if !self.cleaned_cache.contains_key(&key) {
                        if let Some(raw) = self.load_asset_image(game, asset) {
                            let sampled =
                                sample_name_button_role_colors(&raw, label_role, &boxes);
                            self.palette_cache.insert(
                                format!("radio|{label_role}|{state}"),
                                sampled,
                            );
                            let cleaned =
                                clean_name_radio_image(&raw, label_role, &boxes);
                            self.cleaned_cache.insert(key.clone(), Rc::new(cleaned));
                        }
                    }
                    if let Some(cleaned) = self.cleaned_cache.get(&key).cloned() {
                        drawn = draw_in_design_rect(frame, &cleaned, rect);
                    }
                } else if let Some(raw) = self.load_asset_image(game, asset) {
                    drawn = draw_in_design_rect(frame, &raw, rect);
                }
            }
            if state != "off" && !drawn {
                let target = scaled_rect(rect, frame.width, frame.height);
                let fill = match state {
                    "click" => [150, 100, 180, 255],
                    "target" => [90, 120, 170, 255],
                    _ => [72, 120, 164, 255],
                };
                frame.fill_rect(target.x, target.y, target.width, target.height, fill);
                frame.draw_rect_outline(target, [235, 238, 244, 255], 1);
                if !overlay_enabled {
                    let label = if *role == "show_next_yes" {
                        self.display_label("yes")
                    } else {
                        self.display_label("no")
                    };
                    Self::draw_fallback_label(
                        frame,
                        target,
                        &label,
                        [255, 255, 255, 255],
                    );
                }
            } else if !strip_drawn && state == "off" {
                let target = scaled_rect(rect, frame.width, frame.height);
                frame.fill_rect(target.x, target.y, target.width, target.height, [90, 94, 104, 255]);
                frame.draw_rect_outline(target, [170, 174, 184, 255], 1);
                if !overlay_enabled {
                    let label = if *role == "show_next_yes" {
                        self.display_label("yes")
                    } else {
                        self.display_label("no")
                    };
                    Self::draw_fallback_label(
                        frame,
                        target,
                        &label,
                        [220, 222, 228, 255],
                    );
                }
            }
        }
        // Reset/confirm/close buttons.
        for (role_index, role) in NAME_DIALOG_BUTTON_ROLES.iter().enumerate() {
            let default_rect = NAME_DIALOG_BUTTON_RECTS[role_index];
            let state = self.button_state_name(role);
            let asset = if state == "off" {
                None
            } else {
                self.assets
                    .buttons
                    .get(*role)
                    .and_then(|states| states.get(state))
                    .cloned()
            };
            let rect = self
                .assets
                .geometry.button_draw_rects
                .get(*role)
                .and_then(|rects| rects.get(state))
                .copied()
                .or_else(|| self.assets.geometry.button_hit_rects.get(*role).copied())
                .unwrap_or(default_rect);
            let mut drawn = false;
            if let Some(asset) = asset.as_ref() {
                if self.overlay.name_dialog_label(role).is_some() {
                    let key = format!(
                        "button|{}|{}|{}",
                        role,
                        state,
                        asset.cache_key()
                    );
                    if !self.cleaned_cache.contains_key(&key) {
                        if let Some(raw) = self.load_asset_image(game, asset) {
                            let sampled =
                                sample_name_button_role_colors(&raw, role, &boxes);
                            self.palette_cache.insert(
                                format!("button|{role}|{state}"),
                                sampled,
                            );
                            let cleaned =
                                clean_name_button_image(&raw, role, &boxes);
                            self.cleaned_cache.insert(key.clone(), Rc::new(cleaned));
                        }
                    }
                    if let Some(cleaned) = self.cleaned_cache.get(&key).cloned() {
                        drawn = draw_in_design_rect(frame, &cleaned, rect);
                    }
                } else if let Some(raw) = self.load_asset_image(game, asset) {
                    drawn = draw_in_design_rect(frame, &raw, rect);
                }
            }
            if state != "off" && !drawn {
                let target = scaled_rect(rect, frame.width, frame.height);
                let fill = if state == "click" {
                    [150, 100, 180, 255]
                } else {
                    [84, 116, 164, 255]
                };
                frame.fill_rect(target.x, target.y, target.width, target.height, fill);
                frame.draw_rect_outline(target, [235, 238, 244, 255], 1);
                if !overlay_enabled {
                    let label = self.display_label(role);
                    Self::draw_fallback_label(frame, target, &label, [255, 255, 255, 255]);
                }
            } else if !base_drawn && state == "off" {
                let target = scaled_rect(rect, frame.width, frame.height);
                frame.fill_rect(target.x, target.y, target.width, target.height, [62, 74, 96, 255]);
                frame.draw_rect_outline(target, [190, 196, 210, 255], 1);
                if !overlay_enabled {
                    let label = self.display_label(role);
                    Self::draw_fallback_label(frame, target, &label, [240, 242, 248, 255]);
                }
            }
        }
        // Overlay labels are drawn after cleaned art and before lock/fields.
        if let Some(label) = self.overlay.name_dialog_label("heading").map(str::to_string) {
            let style = resolve_label_style(
                &self.overlay,
                UiLabelKind::NameHeading,
                false,
                self.palette_cache
                    .get("base|heading|normal")
                    .copied()
                    .flatten(),
            );
            let width = style.max_width.unwrap_or(350).max(1);
            let safe = self
                .overlay
                .name_dialog_box("heading")
                .unwrap_or_else(|| Rect::new(640 - width / 2, 221, width, 34));
            self.draw_name_overlay_label(
                frame,
                UiLabelKind::NameHeading,
                &label,
                safe,
                UiLabelAlignX::Center,
                UiLabelAlignY::Center,
                350,
                self.palette_cache
                    .get("base|heading|normal")
                    .copied()
                    .flatten(),
                renderer.as_deref_mut(),
            );
        }
        for (role, x, y, default_width) in [
            ("family", 423, 281, 150),
            ("given", 656, 282, 205),
        ] {
            if let Some(label) = self.overlay.name_dialog_label(role).map(str::to_string) {
                let sampled = self
                    .palette_cache
                    .get(&format!("base|{role}|normal"))
                    .copied()
                    .flatten();
                let style = resolve_label_style(
                    &self.overlay,
                    UiLabelKind::NameField,
                    false,
                    sampled,
                );
                let width = style.max_width.unwrap_or(default_width).max(1);
                let safe = self
                    .overlay
                    .name_dialog_box(role)
                    .unwrap_or_else(|| Rect::new(x, y, width, 33));
                self.draw_name_overlay_label(
                    frame,
                    UiLabelKind::NameField,
                    &label,
                    safe,
                    UiLabelAlignX::Left,
                    UiLabelAlignY::Center,
                    default_width,
                    sampled,
                    renderer.as_deref_mut(),
                );
            }
        }
        if let Some(label) = self.overlay.name_dialog_label("show_next").map(str::to_string) {
            let sampled = self
                .palette_cache
                .get(&format!("strip|show_next|{strip_state}"))
                .copied()
                .flatten();
            let style = resolve_label_style(
                &self.overlay,
                UiLabelKind::NamePrompt,
                false,
                sampled,
            );
            let width = style.max_width.unwrap_or(365).max(1);
            let safe = self
                .overlay
                .name_dialog_box("show_next")
                .map(|rect| Rect::new(349 + rect.x, 392 + rect.y, rect.width, rect.height))
                .unwrap_or_else(|| Rect::new(349, 392, width, 32));
            self.draw_name_overlay_label(
                frame,
                UiLabelKind::NamePrompt,
                &label,
                safe,
                UiLabelAlignX::Left,
                UiLabelAlignY::Center,
                365,
                sampled,
                renderer.as_deref_mut(),
            );
        }
        for (label_role, radio_role, center_x) in [
            ("yes", "show_next_yes", 764.5f32),
            ("no", "show_next_no", 882.5f32),
        ] {
            if let Some(label) = self
                .overlay
                .name_dialog_label(label_role)
                .map(str::to_string)
            {
                let state = self.radio_state_name(radio_role);
                let sampled = if state != "off" {
                    self.palette_cache
                        .get(&format!("radio|{label_role}|{state}"))
                        .copied()
                        .flatten()
                } else if strip_drawn {
                    self.palette_cache
                        .get(&format!("strip|{label_role}"))
                        .copied()
                        .flatten()
                } else {
                    None
                };
                let style = resolve_label_style(
                    &self.overlay,
                    UiLabelKind::NameRadio,
                    false,
                    sampled,
                );
                let width = style.max_width.unwrap_or(75).max(1);
                let safe = Rect::new(
                    (center_x - width as f32 / 2.0).round() as i32,
                    396,
                    width,
                    25,
                );
                self.draw_name_overlay_label(
                    frame,
                    UiLabelKind::NameRadio,
                    &label,
                    safe,
                    UiLabelAlignX::Center,
                    UiLabelAlignY::Center,
                    75,
                    sampled,
                    renderer.as_deref_mut(),
                );
            }
        }
        for role in ["reset", "confirm", "close"] {
            if let Some(label) = self.overlay.name_dialog_label(role).map(str::to_string) {
                let state = self.button_state_name(role);
                let sampled = if state == "off" {
                    self.palette_cache
                        .get(&format!("base|{role}|normal"))
                        .copied()
                        .flatten()
                } else {
                    self.palette_cache
                        .get(&format!("button|{role}|{state}"))
                        .copied()
                        .flatten()
                };
                let default_width = if role == "confirm" { 96 } else { 121 };
                let style = resolve_label_style(
                    &self.overlay,
                    UiLabelKind::NameButton,
                    false,
                    sampled,
                );
                let _max_width = style.max_width.unwrap_or(default_width);
                let safe = if let Some(override_rect) = self.overlay.name_dialog_box(role) {
                    let button_rect = match role {
                        "reset" => NAME_DIALOG_BUTTON_RECTS[0],
                        "confirm" => NAME_DIALOG_BUTTON_RECTS[1],
                        "close" => NAME_DIALOG_BUTTON_RECTS[2],
                        _ => Rect::new(0, 0, 1, 1),
                    };
                    Rect::new(
                        button_rect.x + override_rect.x,
                        button_rect.y + override_rect.y,
                        override_rect.width,
                        override_rect.height,
                    )
                } else {
                    Self::name_button_safe(role)
                };
                self.draw_name_overlay_label(
                    frame,
                    UiLabelKind::NameButton,
                    &label,
                    safe,
                    UiLabelAlignX::Center,
                    UiLabelAlignY::Center,
                    default_width,
                    sampled,
                    renderer.as_deref_mut(),
                );
            }
        }
        // Lock overlay and native edit fields keep their existing draw order
        // after the cleaned art/labels.
        if self.lock_overlay_visible() {
            let lock = self.assets.lock_overlay.clone();
            let drawn = match lock.as_ref() {
                Some(asset) => {
                    self.draw_asset_in_rect(game, frame, asset, self.assets.geometry.lock_overlay_rect)
                }
                None => false,
            };
            if !drawn {
                let rect = scaled_rect(self.assets.geometry.lock_overlay_rect, frame.width, frame.height);
                frame.fill_rect(
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    NAME_DIALOG_DISABLED_BG,
                );
            }
        }
        // Native edit fields are always created and drawn above panel art.
        self.draw_field(frame, 0, renderer.as_deref_mut());
        self.draw_field(frame, 1, renderer.as_deref_mut());
        self.hit_regions(frame.width, frame.height)
    }
}
