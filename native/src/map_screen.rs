//! Location map screen (script program id 2, UI-pack `map.kind == "locations"`)
//! and the shared missing-data choice list.
//!
//! All geometry and asset names come from the UI pack and image headers; this
//! module contains no title-specific data.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::rc::Rc;

use serde_json::Value;

use crate::alp::Image;
use crate::fonts::TextRenderer;
use crate::game::Game;
use crate::render::{FrameBuffer, MenuHitRegion, draw_text};
use crate::ui::{Rect, scaled_rect};
use crate::scr::{Instruction, Script};
use crate::screen_assets::{AssetRef, entry_stem};
use crate::screen_util::{as_object, warn_unknown_keys};
use crate::variables::VariableStore;

pub const MAP_DEFAULT_RESULT_VARIABLE: i32 = 12;
pub const MAP_PROGRAM_ARGUMENT_VARIABLE: i32 = 13;
pub const MAP_FALLBACK_LAST_CHOICE: i32 = 16;
pub const MAP_FALLBACK_WARNING: &str = "The map data for this game is missing. All places are listed, including ones the story may not have opened yet.";

pub const MAP_LIST_PANEL: Rect = Rect::new(140, 80, 1000, 580);
pub const MAP_LIST_TOP: i32 = 190;
pub const MAP_LIST_ROW_HEIGHT: i32 = 38;
pub const MAP_LIST_VISIBLE_ROWS: usize = 11;

// ---------------------------------------------------------------------------
// UI-pack `map` section

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapVariableRef {
    pub index: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapVariablesDef {
    pub result: i32,
    pub time: i32,
    pub day: i32,
    pub open_all: i32,
}

impl Default for MapVariablesDef {
    fn default() -> Self {
        Self {
            result: MAP_DEFAULT_RESULT_VARIABLE,
            time: 0,
            day: 0,
            open_all: 0,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapLocationDef {
    pub result: i32,
    pub hit: Option<String>,
    pub hover: Option<String>,
    pub pressed: Option<String>,
    pub lock: Option<String>,
    pub marker_at: Option<[i32; 2]>,
    pub background: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapCardDef {
    pub result: i32,
    pub normal: Option<String>,
    pub lock: Option<String>,
    pub hover: Option<String>,
    pub pressed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapCharacterDef {
    pub route_index: i32,
    pub location_index: i32,
    pub event_index: Option<i32>,
    pub marker: Option<String>,
    pub card: MapCardDef,
    pub badge_at: Option<[i32; 2]>,
    pub badges: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapBackDef {
    pub normal: Option<String>,
    pub hover: Option<String>,
    pub pressed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapLocationsPack {
    pub variables: MapVariablesDef,
    pub base: Vec<String>,
    pub day_digits: Option<Vec<String>>,
    pub day_ones_at: Option<[i32; 2]>,
    pub day_tens_at: Option<[i32; 2]>,
    pub marker_step: [i32; 2],
    pub digit_keys: Vec<i32>,
    pub locations: Vec<MapLocationDef>,
    pub characters: Vec<MapCharacterDef>,
    pub explore_card: MapCardDef,
    pub back: MapBackDef,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapCharacterButtonDef {
    pub normal: Option<String>,
    pub selected: Option<String>,
    pub hover: Option<String>,
    pub pressed: Option<String>,
    pub locked: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapPreviewDef {
    pub picture: Option<String>,
    pub choices: u8,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapCharacterGaugeDef {
    pub panel: Option<String>,
    pub portrait: Option<String>,
    /// Variable indexes of the one or two affection values.
    pub values: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapCharacterScreenDef {
    pub result: i32,
    pub route_index: i32,
    pub requires_route: bool,
    pub background: Option<String>,
    pub button: MapCharacterButtonDef,
    pub previews: Vec<MapPreviewDef>,
    pub gauge: Option<MapCharacterGaugeDef>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapChoiceButtonDef {
    pub normal: Option<String>,
    pub hover: Option<String>,
    pub pressed: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapGaugePack {
    pub mark: String,
    pub area: Rect,
    pub panel_at: [i32; 2],
    /// Two lists of ten screen positions (top row of five, then lower row).
    pub mark_at: Vec<Vec<[i32; 2]>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapCharacterSounds {
    pub hover: Option<String>,
    pub select: Option<String>,
    pub confirm: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapCharactersPack {
    pub result_index: i32,
    pub choice_index: i32,
    pub sounds: MapCharacterSounds,
    pub gauge: Option<MapGaugePack>,
    pub confirm: MapChoiceButtonDef,
    /// Empty if absent or invalid; otherwise exactly two option buttons.
    pub choice_buttons: Vec<MapChoiceButtonDef>,
    pub characters: Vec<MapCharacterScreenDef>,
}

/// Parsed root `map` object of the UI pack. When `kind == "locations"` and the
/// rest is valid, `locations` holds the screen data. A `map` object carrying
/// only `bgm_ref` is valid and has no location screen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapPackSection {
    pub kind: Option<String>,
    pub bgm_ref: Vec<Option<String>>,
    pub locations: Option<MapLocationsPack>,
    pub characters_pack: Option<MapCharactersPack>,
    pub unusable_reason: Option<String>,
    /// Best-effort result variable index even when the section is rejected.
    pub result_var_index: i32,
    pub time_index_hint: Option<i32>,
}

impl MapPackSection {
    pub fn is_locations_kind(&self) -> bool {
        self.kind.as_deref() == Some("locations")
    }

    pub fn is_characters_kind(&self) -> bool {
        self.kind.as_deref() == Some("characters")
    }

    pub fn has_bgm(&self) -> bool {
        !self.bgm_ref.is_empty()
    }
}

fn parse_i32(value: &Value, path: &str) -> Result<i32, String> {
    value
        .as_i64()
        .and_then(|v| i32::try_from(v).ok())
        .ok_or_else(|| format!("{path} must be a 32-bit integer"))
}

fn parse_nonnegative_i32(value: &Value, path: &str) -> Result<i32, String> {
    let v = parse_i32(value, path)?;
    if v < 0 {
        return Err(format!("{path} must be a non-negative integer"));
    }
    Ok(v)
}

fn parse_pair(value: &Value, path: &str) -> Result<[i32; 2], String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{path} must be an array [x, y]"));
    };
    if items.len() != 2 {
        return Err(format!("{path} must contain exactly 2 integers"));
    }
    Ok([
        parse_i32(&items[0], &format!("{path}[0]"))?,
        parse_i32(&items[1], &format!("{path}[1]"))?,
    ])
}

fn parse_optional_var_index(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Result<Option<MapVariableRef>, String> {
    if value.is_null() {
        return Ok(None);
    }
    let obj = as_object(value, path)?;
    warn_unknown_keys(obj, &["index", "name"], path, warnings);
    let index_value = match obj.get("index") {
        // A variable entry without an index (or with a null index) is handled
        // like a missing entry by the section's rules.
        None | Some(Value::Null) => return Ok(None),
        Some(v) => v,
    };
    let index = parse_i32(index_value, &format!("{path}.index"))?;
    if !(0..=511).contains(&index) {
        return Err(format!("{path}.index {index} is outside 0 to 511"));
    }
    Ok(Some(MapVariableRef { index }))
}

fn parse_var_index(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Result<MapVariableRef, String> {
    parse_optional_var_index(value, path, warnings)?
        .ok_or_else(|| format!("{path}.index is required"))
}

fn parse_opt_name(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<String> {
    match obj.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => {
            if s.trim().is_empty() {
                warnings.push(format!("{path}.{key}: empty name ignored"));
                None
            } else {
                Some(s.clone())
            }
        }
        Some(_) => {
            warnings.push(format!("{path}.{key}: must be a string; ignored"));
            None
        }
    }
}

fn parse_name_or_three(
    value: &Value,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<Vec<String>> {
    match value {
        Value::String(s) if !s.trim().is_empty() => Some(vec![s.clone()]),
        Value::Array(items) if items.len() == 3 => {
            let mut out = Vec::with_capacity(3);
            for (index, item) in items.iter().enumerate() {
                match item {
                    Value::String(s) if !s.trim().is_empty() => out.push(s.clone()),
                    _ => {
                        warnings.push(format!(
                            "{path}[{index}]: must be a non-empty string; ignored"
                        ));
                        return None;
                    }
                }
            }
            Some(out)
        }
        _ => {
            warnings.push(format!(
                "{path}: must be a non-empty string or a list of 3 names; ignored"
            ));
            None
        }
    }
}

fn parse_name_list(
    value: &Value,
    path: &str,
    exact_len: Option<usize>,
    warnings: &mut Vec<String>,
) -> Option<Vec<String>> {
    let Some(items) = value.as_array() else {
        warnings.push(format!("{path}: must be a list of names; ignored"));
        return None;
    };
    if let Some(expected) = exact_len {
        if items.len() != expected {
            warnings.push(format!(
                "{path}: must contain exactly {expected} entries; ignored"
            ));
            return None;
        }
    }
    let mut out = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        match item {
            Value::String(s) if !s.trim().is_empty() => out.push(s.clone()),
            _ => {
                warnings.push(format!(
                    "{path}[{index}]: must be a non-empty string; entry ignored"
                ));
                return None;
            }
        }
    }
    Some(out)
}

fn parse_picture_fields(
    value: Option<&Value>,
    path: &str,
    warnings: &mut Vec<String>,
) -> MapCardDef {
    let mut out = MapCardDef::default();
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return out;
    };
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be an object; ignored"));
        return out;
    };
    warn_unknown_keys(obj, &["normal", "lock", "hover", "pressed"], path, warnings);
    out.normal = parse_opt_name(obj, "normal", path, warnings);
    out.lock = parse_opt_name(obj, "lock", path, warnings);
    out.hover = parse_opt_name(obj, "hover", path, warnings);
    out.pressed = parse_opt_name(obj, "pressed", path, warnings);
    out
}

fn parse_locations_pack(
    obj: &serde_json::Map<String, Value>,
    warnings: &mut Vec<String>,
    result_hint: &mut i32,
    time_hint: &mut Option<i32>,
) -> Result<MapLocationsPack, String> {
    // variables
    let vars_value = obj
        .get("variables")
        .filter(|v| !v.is_null())
        .ok_or_else(|| "map.variables is required".to_string())?;
    let vars_obj = as_object(vars_value, "map.variables")?;
    warn_unknown_keys(
        vars_obj,
        &["result", "time", "day", "open_all"],
        "map.variables",
        warnings,
    );
    let result = match vars_obj.get("result").filter(|v| !v.is_null()) {
        None => MAP_DEFAULT_RESULT_VARIABLE,
        Some(v) => parse_optional_var_index(v, "map.variables.result", warnings)?
            .map(|parsed| parsed.index)
            .unwrap_or(MAP_DEFAULT_RESULT_VARIABLE),
    };
    *result_hint = result;
    let time = parse_var_index(
        vars_obj
            .get("time")
            .filter(|v| !v.is_null())
            .ok_or_else(|| "map.variables.time is required".to_string())?,
        "map.variables.time",
        warnings,
    )?
    .index;
    *time_hint = Some(time);
    let day = parse_var_index(
        vars_obj
            .get("day")
            .filter(|v| !v.is_null())
            .ok_or_else(|| "map.variables.day is required".to_string())?,
        "map.variables.day",
        warnings,
    )?
    .index;
    let open_all = parse_var_index(
        vars_obj
            .get("open_all")
            .filter(|v| !v.is_null())
            .ok_or_else(|| "map.variables.open_all is required".to_string())?,
        "map.variables.open_all",
        warnings,
    )?
    .index;
    let variables = MapVariablesDef {
        result,
        time,
        day,
        open_all,
    };

    // base
    let base = match obj.get("base").filter(|v| !v.is_null()) {
        None => Vec::new(),
        Some(v) => parse_name_or_three(v, "map.base", warnings).unwrap_or_default(),
    };

    // day digits
    let day_digits = match obj.get("day_digits").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => parse_name_list(v, "map.day_digits", Some(10), warnings),
    };
    let day_ones_at = match obj.get("day_ones_at").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => match parse_pair(v, "map.day_ones_at") {
            Ok(pair) => Some(pair),
            Err(message) => {
                warnings.push(format!("{message}; ignored"));
                None
            }
        },
    };
    let day_tens_at = match obj.get("day_tens_at").filter(|v| !v.is_null()) {
        None => None,
        Some(v) => match parse_pair(v, "map.day_tens_at") {
            Ok(pair) => Some(pair),
            Err(message) => {
                warnings.push(format!("{message}; ignored"));
                None
            }
        },
    };

    // marker_step required
    let marker_step = parse_pair(
        obj.get("marker_step")
            .filter(|v| !v.is_null())
            .ok_or_else(|| "map.marker_step is required".to_string())?,
        "map.marker_step",
    )?;

    // locations required
    let locations_value = obj
        .get("locations")
        .filter(|v| !v.is_null())
        .ok_or_else(|| "map.locations is required".to_string())?;
    let location_items = locations_value
        .as_array()
        .ok_or_else(|| "map.locations must be a list".to_string())?;
    if location_items.is_empty() || location_items.len() > 64 {
        return Err(format!(
            "map.locations must contain 1 to 64 entries (got {})",
            location_items.len()
        ));
    }
    let mut locations = Vec::with_capacity(location_items.len());
    for (index, item) in location_items.iter().enumerate() {
        let path = format!("map.locations[{index}]");
        let loc_obj = as_object(item, &path)?;
        warn_unknown_keys(
            loc_obj,
            &[
                "result",
                "hit",
                "hover",
                "pressed",
                "lock",
                "marker_at",
                "background",
            ],
            &path,
            warnings,
        );
        let result = parse_nonnegative_i32(
            loc_obj
                .get("result")
                .filter(|v| !v.is_null())
                .ok_or_else(|| format!("{path}.result is required"))?,
            &format!("{path}.result"),
        )?;
        let hit = parse_opt_name(loc_obj, "hit", &path, warnings);
        let hover = parse_opt_name(loc_obj, "hover", &path, warnings);
        let pressed = parse_opt_name(loc_obj, "pressed", &path, warnings);
        let lock = parse_opt_name(loc_obj, "lock", &path, warnings);
        let marker_at = match loc_obj.get("marker_at").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => match parse_pair(v, &format!("{path}.marker_at")) {
                Ok(pair) => Some(pair),
                Err(message) => {
                    warnings.push(format!("{message}; ignored"));
                    None
                }
            },
        };
        let background = match loc_obj.get("background").filter(|v| !v.is_null()) {
            None => Vec::new(),
            Some(v) => parse_name_or_three(v, &format!("{path}.background"), warnings)
                .unwrap_or_default(),
        };
        locations.push(MapLocationDef {
            result,
            hit,
            hover,
            pressed,
            lock,
            marker_at,
            background,
        });
    }

    // optional digit_keys
    let mut digit_keys = Vec::new();
    if let Some(value) = obj.get("digit_keys").filter(|v| !v.is_null()) {
        match value.as_array() {
            None => warnings.push("map.digit_keys: must be a list of location numbers; ignored".into()),
            Some(items) => {
                if items.len() > 9 {
                    return Err(format!(
                        "map.digit_keys may hold at most 9 location numbers (got {})",
                        items.len()
                    ));
                }
                for (index, item) in items.iter().enumerate() {
                    let key = parse_i32(item, &format!("map.digit_keys[{index}]"))?;
                    if key < 0 || key as usize >= locations.len() {
                        return Err(format!(
                            "map.digit_keys[{index}] {key} is outside 0 to {}",
                            locations.len().saturating_sub(1)
                        ));
                    }
                    digit_keys.push(key);
                }
            }
        }
    }

    // characters required
    let characters_value = obj
        .get("characters")
        .filter(|v| !v.is_null())
        .ok_or_else(|| "map.characters is required".to_string())?;
    let character_items = characters_value
        .as_array()
        .ok_or_else(|| "map.characters must be a list".to_string())?;
    if character_items.is_empty() || character_items.len() > 16 {
        return Err(format!(
            "map.characters must contain 1 to 16 entries (got {})",
            character_items.len()
        ));
    }
    let mut characters = Vec::with_capacity(character_items.len());
    for (index, item) in character_items.iter().enumerate() {
        let path = format!("map.characters[{index}]");
        let char_obj = as_object(item, &path)?;
        warn_unknown_keys(
            char_obj,
            &["variables", "marker", "card", "badge_at", "badges"],
            &path,
            warnings,
        );
        let cvars = char_obj
            .get("variables")
            .filter(|v| !v.is_null())
            .ok_or_else(|| format!("{path}.variables is required"))?;
        let cvars_obj = as_object(cvars, &format!("{path}.variables"))?;
        warn_unknown_keys(
            cvars_obj,
            &["route", "location", "event"],
            &format!("{path}.variables"),
            warnings,
        );
        let route_index = parse_var_index(
            cvars_obj
                .get("route")
                .filter(|v| !v.is_null())
                .ok_or_else(|| format!("{path}.variables.route is required"))?,
            &format!("{path}.variables.route"),
            warnings,
        )?
        .index;
        let location_index = parse_var_index(
            cvars_obj
                .get("location")
                .filter(|v| !v.is_null())
                .ok_or_else(|| format!("{path}.variables.location is required"))?,
            &format!("{path}.variables.location"),
            warnings,
        )?
        .index;
        let event_index = match cvars_obj.get("event").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => match parse_var_index(v, &format!("{path}.variables.event"), warnings) {
                Ok(var) => Some(var.index),
                Err(message) => {
                    warnings.push(format!("{message}; ignored"));
                    None
                }
            },
        };
        let card_value = char_obj
            .get("card")
            .filter(|v| !v.is_null())
            .ok_or_else(|| format!("{path}.card is required"))?;
        let card_obj = as_object(card_value, &format!("{path}.card"))?;
        warn_unknown_keys(
            card_obj,
            &["result", "normal", "lock", "hover", "pressed"],
            &format!("{path}.card"),
            warnings,
        );
        let card_result = parse_nonnegative_i32(
            card_obj
                .get("result")
                .filter(|v| !v.is_null())
                .ok_or_else(|| format!("{path}.card.result is required"))?,
            &format!("{path}.card.result"),
        )?;
        let card = MapCardDef {
            result: card_result,
            normal: parse_opt_name(card_obj, "normal", &format!("{path}.card"), warnings),
            lock: parse_opt_name(card_obj, "lock", &format!("{path}.card"), warnings),
            hover: parse_opt_name(card_obj, "hover", &format!("{path}.card"), warnings),
            pressed: parse_opt_name(card_obj, "pressed", &format!("{path}.card"), warnings),
        };
        let marker = parse_opt_name(char_obj, "marker", &path, warnings);
        let badge_at = match char_obj.get("badge_at").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => match parse_pair(v, &format!("{path}.badge_at")) {
                Ok(pair) => Some(pair),
                Err(message) => {
                    warnings.push(format!("{message}; ignored"));
                    None
                }
            },
        };
        let badges = match char_obj.get("badges").filter(|v| !v.is_null()) {
            None => Vec::new(),
            Some(v) => parse_name_list(v, &format!("{path}.badges"), None, warnings)
                .unwrap_or_default(),
        };
        characters.push(MapCharacterDef {
            route_index,
            location_index,
            event_index,
            marker,
            card,
            badge_at,
            badges,
        });
    }

    let explore_card = parse_picture_fields(
        obj.get("explore_card"),
        "map.explore_card",
        warnings,
    );
    let back_obj_present = obj.get("back").filter(|v| !v.is_null());
    let back = if let Some(back_value) = back_obj_present {
        let mut parsed = MapBackDef::default();
        if let Some(back_obj) = back_value.as_object() {
            warn_unknown_keys(
                back_obj,
                &["normal", "hover", "pressed"],
                "map.back",
                warnings,
            );
            parsed.normal = parse_opt_name(back_obj, "normal", "map.back", warnings);
            parsed.hover = parse_opt_name(back_obj, "hover", "map.back", warnings);
            parsed.pressed = parse_opt_name(back_obj, "pressed", "map.back", warnings);
        } else {
            warnings.push("map.back: must be an object; ignored".into());
        }
        parsed
    } else {
        MapBackDef::default()
    };

    // All result values over cards and locations must differ.
    let mut seen = BTreeSet::new();
    for (index, location) in locations.iter().enumerate() {
        if !seen.insert(location.result) {
            return Err(format!(
                "duplicate result value {} (map.locations[{index}])",
                location.result
            ));
        }
    }
    for (index, character) in characters.iter().enumerate() {
        if !seen.insert(character.card.result) {
            return Err(format!(
                "duplicate result value {} (map.characters[{index}].card.result)",
                character.card.result
            ));
        }
    }

    Ok(MapLocationsPack {
        variables,
        base,
        day_digits,
        day_ones_at,
        day_tens_at,
        marker_step,
        digit_keys,
        locations,
        characters,
        explore_card,
        back,
    })
}

fn parse_rect_i32(value: &Value, path: &str) -> Result<Rect, String> {
    let Some(items) = value.as_array() else {
        return Err(format!("{path} must be an array [x, y, w, h]"));
    };
    if items.len() != 4 {
        return Err(format!("{path} must contain exactly 4 integers"));
    }
    let x = parse_i32(&items[0], &format!("{path}[0]"))?;
    let y = parse_i32(&items[1], &format!("{path}[1]"))?;
    let w = parse_i32(&items[2], &format!("{path}[2]"))?;
    let h = parse_i32(&items[3], &format!("{path}[3]"))?;
    if w <= 0 || h <= 0 {
        return Err(format!("{path}: width and height must be positive"));
    }
    Ok(Rect::new(x, y, w, h))
}

fn parse_opt_bool(
    obj: &serde_json::Map<String, Value>,
    key: &str,
    path: &str,
    warnings: &mut Vec<String>,
) -> bool {
    match obj.get(key) {
        None | Some(Value::Null) => false,
        Some(Value::Bool(v)) => *v,
        Some(_) => {
            warnings.push(format!("{path}.{key}: must be a boolean; ignored"));
            false
        }
    }
}

fn parse_character_button(
    value: Option<&Value>,
    path: &str,
    warnings: &mut Vec<String>,
) -> MapCharacterButtonDef {
    let mut out = MapCharacterButtonDef::default();
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return out;
    };
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be an object; ignored"));
        return out;
    };
    warn_unknown_keys(
        obj,
        &["normal", "selected", "hover", "pressed", "locked"],
        path,
        warnings,
    );
    out.normal = parse_opt_name(obj, "normal", path, warnings);
    out.selected = parse_opt_name(obj, "selected", path, warnings);
    out.hover = parse_opt_name(obj, "hover", path, warnings);
    out.pressed = parse_opt_name(obj, "pressed", path, warnings);
    out.locked = parse_opt_name(obj, "locked", path, warnings);
    out
}

fn parse_choice_button(
    value: Option<&Value>,
    path: &str,
    warnings: &mut Vec<String>,
) -> MapChoiceButtonDef {
    let mut out = MapChoiceButtonDef::default();
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return out;
    };
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be an object; ignored"));
        return out;
    };
    warn_unknown_keys(obj, &["normal", "hover", "pressed"], path, warnings);
    out.normal = parse_opt_name(obj, "normal", path, warnings);
    out.hover = parse_opt_name(obj, "hover", path, warnings);
    out.pressed = parse_opt_name(obj, "pressed", path, warnings);
    out
}

fn parse_sounds(
    value: Option<&Value>,
    path: &str,
    warnings: &mut Vec<String>,
) -> MapCharacterSounds {
    let mut out = MapCharacterSounds::default();
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return out;
    };
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be an object; ignored"));
        return out;
    };
    warn_unknown_keys(obj, &["hover", "select", "confirm"], path, warnings);
    out.hover = parse_opt_name(obj, "hover", path, warnings);
    out.select = parse_opt_name(obj, "select", path, warnings);
    out.confirm = parse_opt_name(obj, "confirm", path, warnings);
    out
}

fn parse_gauge_pack(
    value: Option<&Value>,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<MapGaugePack> {
    let value = value.filter(|v| !v.is_null())?;
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be an object; ignored"));
        return None;
    };
    warn_unknown_keys(obj, &["mark", "area", "panel_at", "mark_at"], path, warnings);
    let mark = match obj.get("mark") {
        Some(Value::String(s)) if !s.trim().is_empty() => s.clone(),
        Some(_) => {
            warnings.push(format!("{path}.mark: must be a non-empty string; gauges ignored"));
            return None;
        }
        None => {
            warnings.push(format!("{path}.mark is missing; gauges ignored"));
            return None;
        }
    };
    let area = match obj.get("area") {
        Some(v) if !v.is_null() => match parse_rect_i32(v, &format!("{path}.area")) {
            Ok(rect) => rect,
            Err(message) => {
                warnings.push(format!("{message}; gauges ignored"));
                return None;
            }
        },
        _ => {
            warnings.push(format!("{path}.area is missing; gauges ignored"));
            return None;
        }
    };
    let panel_at = match obj.get("panel_at") {
        Some(v) if !v.is_null() => match parse_pair(v, &format!("{path}.panel_at")) {
            Ok(pair) => pair,
            Err(message) => {
                warnings.push(format!("{message}; gauges ignored"));
                return None;
            }
        },
        _ => {
            warnings.push(format!("{path}.panel_at is missing; gauges ignored"));
            return None;
        }
    };
    let mark_at = match obj.get("mark_at") {
        Some(Value::Array(rows)) if rows.len() == 2 => {
            let mut parsed = Vec::with_capacity(2);
            let mut ok = true;
            for (row_index, row) in rows.iter().enumerate() {
                let row_path = format!("{path}.mark_at[{row_index}]");
                let Some(cols) = row.as_array() else {
                    warnings.push(format!("{row_path}: must be a list of 10 [x, y] pairs; gauges ignored"));
                    ok = false;
                    break;
                };
                if cols.len() != 10 {
                    warnings.push(format!(
                        "{row_path}: must contain exactly 10 [x, y] pairs; gauges ignored"
                    ));
                    ok = false;
                    break;
                }
                let mut positions = Vec::with_capacity(10);
                for (col_index, item) in cols.iter().enumerate() {
                    match parse_pair(item, &format!("{row_path}[{col_index}]")) {
                        Ok(pair) => positions.push(pair),
                        Err(message) => {
                            warnings.push(format!("{message}; gauges ignored"));
                            ok = false;
                            break;
                        }
                    }
                }
                if !ok {
                    break;
                }
                parsed.push(positions);
            }
            if !ok {
                return None;
            }
            parsed
        }
        Some(_) => {
            warnings.push(format!(
                "{path}.mark_at: must be 2 lists of 10 [x, y] pairs; gauges ignored"
            ));
            return None;
        }
        None => {
            warnings.push(format!("{path}.mark_at is missing; gauges ignored"));
            return None;
        }
    };
    Some(MapGaugePack {
        mark,
        area,
        panel_at,
        mark_at,
    })
}

fn parse_character_gauge(
    value: Option<&Value>,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<MapCharacterGaugeDef> {
    let value = value.filter(|v| !v.is_null())?;
    let Some(obj) = value.as_object() else {
        warnings.push(format!("{path}: must be an object; ignored"));
        return None;
    };
    warn_unknown_keys(obj, &["panel", "portrait", "values"], path, warnings);
    let panel = match parse_opt_name(obj, "panel", path, warnings) {
        Some(name) => name,
        None => {
            warnings.push(format!("{path}.panel is missing; gauge ignored"));
            return None;
        }
    };
    let portrait = match parse_opt_name(obj, "portrait", path, warnings) {
        Some(name) => name,
        None => {
            warnings.push(format!("{path}.portrait is missing; gauge ignored"));
            return None;
        }
    };
    let Some(values_value) = obj.get("values").filter(|v| !v.is_null()) else {
        warnings.push(format!("{path}.values is missing; gauge ignored"));
        return None;
    };
    let Some(items) = values_value.as_array() else {
        warnings.push(format!("{path}.values: must be a list of 1 or 2 indexes; gauge ignored"));
        return None;
    };
    if items.is_empty() || items.len() > 2 {
        warnings.push(format!(
            "{path}.values: must contain 1 or 2 entries; gauge ignored"
        ));
        return None;
    }
    let mut values = Vec::with_capacity(items.len());
    for (index, item) in items.iter().enumerate() {
        match parse_var_index(item, &format!("{path}.values[{index}]"), warnings) {
            Ok(var) => values.push(var.index),
            Err(message) => {
                warnings.push(format!("{message}; gauge ignored"));
                return None;
            }
        }
    }
    Some(MapCharacterGaugeDef {
        panel: Some(panel),
        portrait: Some(portrait),
        values,
    })
}

fn parse_characters_pack(
    obj: &serde_json::Map<String, Value>,
    warnings: &mut Vec<String>,
    result_hint: &mut i32,
) -> Result<MapCharactersPack, String> {
    let mut result_index = MAP_DEFAULT_RESULT_VARIABLE;
    let mut choice_index = MAP_PROGRAM_ARGUMENT_VARIABLE;
    if let Some(vars_value) = obj.get("variables").filter(|v| !v.is_null()) {
        match vars_value.as_object() {
            Some(vars_obj) => {
                warn_unknown_keys(vars_obj, &["result", "choice"], "map.variables", warnings);
                if let Some(v) = vars_obj.get("result").filter(|v| !v.is_null()) {
                    if let Some(parsed) =
                        parse_optional_var_index(v, "map.variables.result", warnings)?
                    {
                        result_index = parsed.index;
                        *result_hint = result_index;
                    }
                }
                if let Some(v) = vars_obj.get("choice").filter(|v| !v.is_null()) {
                    if let Some(parsed) =
                        parse_optional_var_index(v, "map.variables.choice", warnings)?
                    {
                        choice_index = parsed.index;
                    }
                }
            }
            None => warnings.push("map.variables: must be an object; using defaults".into()),
        }
    }
    *result_hint = result_index;

    let sounds = parse_sounds(obj.get("sounds"), "map.sounds", warnings);
    let gauge = parse_gauge_pack(obj.get("gauge"), "map.gauge", warnings);
    let confirm = parse_choice_button(obj.get("confirm"), "map.confirm", warnings);

    let mut choice_buttons = Vec::new();
    if let Some(value) = obj.get("choice_buttons").filter(|v| !v.is_null()) {
        match value.as_array() {
            Some(items) if items.len() == 2 => {
                let mut parsed = Vec::with_capacity(2);
                let mut ok = true;
                for (index, item) in items.iter().enumerate() {
                    if !item.is_object() {
                        warnings.push(format!(
                            "map.choice_buttons[{index}]: must be an object; choice buttons ignored"
                        ));
                        ok = false;
                        break;
                    }
                    parsed.push(parse_choice_button(
                        Some(item),
                        &format!("map.choice_buttons[{index}]"),
                        warnings,
                    ));
                }
                if ok {
                    choice_buttons = parsed;
                }
            }
            Some(items) => warnings.push(format!(
                "map.choice_buttons: must contain exactly 2 entries (got {}); ignored",
                items.len()
            )),
            None => warnings.push(
                "map.choice_buttons: must be a list of 2 button objects; ignored".into(),
            ),
        }
    }

    let characters_value = obj
        .get("characters")
        .filter(|v| !v.is_null())
        .ok_or_else(|| "map.characters is required".to_string())?;
    let character_items = characters_value
        .as_array()
        .ok_or_else(|| "map.characters must be a list".to_string())?;
    if character_items.is_empty() || character_items.len() > 16 {
        return Err(format!(
            "map.characters must contain 1 to 16 entries (got {})",
            character_items.len()
        ));
    }
    let mut characters = Vec::with_capacity(character_items.len());
    let mut seen_results = BTreeSet::new();
    for (index, item) in character_items.iter().enumerate() {
        let path = format!("map.characters[{index}]");
        let char_obj = as_object(item, &path)?;
        warn_unknown_keys(
            char_obj,
            &[
                "result",
                "route",
                "requires_route",
                "background",
                "button",
                "previews",
                "gauge",
            ],
            &path,
            warnings,
        );
        let result = parse_nonnegative_i32(
            char_obj
                .get("result")
                .filter(|v| !v.is_null())
                .ok_or_else(|| format!("{path}.result is required"))?,
            &format!("{path}.result"),
        )?;
        if !seen_results.insert(result) {
            return Err(format!(
                "duplicate result value {} ({path}.result)",
                result
            ));
        }
        let route_value = char_obj
            .get("route")
            .filter(|v| !v.is_null())
            .ok_or_else(|| format!("{path}.route is required"))?;
        let route_index = parse_var_index(route_value, &format!("{path}.route"), warnings)?.index;
        let requires_route = parse_opt_bool(char_obj, "requires_route", &path, warnings);
        let background = parse_opt_name(char_obj, "background", &path, warnings);
        let button = parse_character_button(char_obj.get("button"), &format!("{path}.button"), warnings);
        let previews_value = char_obj
            .get("previews")
            .filter(|v| !v.is_null())
            .ok_or_else(|| format!("{path}.previews is required"))?;
        let preview_items = previews_value
            .as_array()
            .ok_or_else(|| format!("{path}.previews must be a list"))?;
        if preview_items.is_empty() || preview_items.len() > 64 {
            return Err(format!(
                "{path}.previews must contain 1 to 64 entries (got {})",
                preview_items.len()
            ));
        }
        let mut previews = Vec::with_capacity(preview_items.len());
        for (preview_index, preview_item) in preview_items.iter().enumerate() {
            let preview_path = format!("{path}.previews[{preview_index}]");
            let preview_obj = as_object(preview_item, &preview_path)?;
            warn_unknown_keys(preview_obj, &["picture", "choices"], &preview_path, warnings);
            let picture = parse_opt_name(preview_obj, "picture", &preview_path, warnings);
            let choices = match preview_obj.get("choices").filter(|v| !v.is_null()) {
                None => 1u8,
                Some(v) => {
                    let n = parse_i32(v, &format!("{preview_path}.choices"))?;
                    if n == 1 || n == 2 {
                        n as u8
                    } else {
                        return Err(format!(
                            "{preview_path}.choices must be 1 or 2 (got {n})"
                        ));
                    }
                }
            };
            previews.push(MapPreviewDef { picture, choices });
        }
        let gauge = parse_character_gauge(char_obj.get("gauge"), &format!("{path}.gauge"), warnings);
        characters.push(MapCharacterScreenDef {
            result,
            route_index,
            requires_route,
            background,
            button,
            previews,
            gauge,
        });
    }

    Ok(MapCharactersPack {
        result_index,
        choice_index,
        sounds,
        gauge,
        confirm,
        choice_buttons,
        characters,
    })
}

/// Parse the root `map` object of a UI pack. Invalid optional fields warn and
/// are treated as absent; a missing/invalid required field or repeated result
/// rejects the screen data (`locations: None`, `unusable_reason: Some`).
pub fn parse_map_pack(value: &Value, warnings: &mut Vec<String>) -> MapPackSection {
    let mut section = MapPackSection {
        result_var_index: MAP_DEFAULT_RESULT_VARIABLE,
        ..MapPackSection::default()
    };
    let Some(obj) = value.as_object() else {
        warnings.push("map: must be a JSON object; ignored".into());
        return section;
    };
    let kind = match obj.get("kind") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            warnings.push("map.kind: must be a string; ignored".into());
            None
        }
    };
    section.kind = kind.clone();
    section.bgm_ref = crate::selection::parse_selection_music(
        obj.get("bgm_ref"),
        "map.bgm_ref",
        warnings,
    );

    if kind.as_deref() == Some("characters") {
        warn_unknown_keys(
            obj,
            &[
                "kind",
                "bgm_ref",
                "variables",
                "sounds",
                "gauge",
                "confirm",
                "choice_buttons",
                "characters",
            ],
            "map",
            warnings,
        );
        let mut result_hint = MAP_DEFAULT_RESULT_VARIABLE;
        match parse_characters_pack(obj, warnings, &mut result_hint) {
            Ok(pack) => {
                section.result_var_index = pack.result_index;
                section.characters_pack = Some(pack);
            }
            Err(reason) => {
                section.result_var_index = result_hint;
                section.unusable_reason = Some(reason);
            }
        }
        return section;
    }

    if kind.as_deref() != Some("locations") {
        // Only `bgm_ref` matters when this is not the map screen kind.
        if kind.is_none() {
            warn_unknown_keys(obj, &["kind", "bgm_ref"], "map", warnings);
        }
        return section;
    }

    warn_unknown_keys(
        obj,
        &[
            "kind",
            "bgm_ref",
            "variables",
            "base",
            "day_digits",
            "day_ones_at",
            "day_tens_at",
            "marker_step",
            "digit_keys",
            "locations",
            "characters",
            "explore_card",
            "back",
        ],
        "map",
        warnings,
    );
    let mut result_hint = MAP_DEFAULT_RESULT_VARIABLE;
    let mut time_hint = None;
    match parse_locations_pack(obj, warnings, &mut result_hint, &mut time_hint) {
        Ok(pack) => {
            section.result_var_index = pack.variables.result;
            section.time_index_hint = Some(pack.variables.time);
            section.locations = Some(pack);
        }
        Err(reason) => {
            section.result_var_index = result_hint;
            section.time_index_hint = time_hint;
            section.unusable_reason = Some(reason);
        }
    }
    section
}

// ---------------------------------------------------------------------------
// Script result-branch scanning

fn decoded_i64(inst: &Instruction, key: &str) -> Option<i64> {
    inst.decoded.get(key).and_then(Value::as_i64)
}

/// Constants that `var_index` is compared with for equality after the program
/// call at `call_position`, in ascending order.
pub fn scan_equality_constants(
    script: Option<&Script>,
    call_position: usize,
    var_index: i32,
) -> Vec<i32> {
    let Some(script) = script else {
        return Vec::new();
    };
    let Some(call_index) = script
        .instructions
        .iter()
        .position(|inst| inst.file_offset == call_position)
    else {
        return Vec::new();
    };
    let mut constants = BTreeSet::new();
    for inst in &script.instructions[call_index + 1..] {
        if inst.opcode != 0x0D {
            continue;
        }
        let Some(flags) = decoded_i64(inst, "flags") else {
            continue;
        };
        let Some(op) = decoded_i64(inst, "op") else {
            continue;
        };
        if op != 0 {
            continue;
        }
        let Some(a) = decoded_i64(inst, "a") else {
            continue;
        };
        let Some(b) = decoded_i64(inst, "b") else {
            continue;
        };
        let a_is_var = flags & 0x02 != 0;
        let b_is_var = flags & 0x20 != 0;
        let constant = if a_is_var && !b_is_var && a == i64::from(var_index) {
            Some(b)
        } else if !a_is_var && b_is_var && b == i64::from(var_index) {
            Some(a)
        } else {
            None
        };
        if let Some(value) = constant.and_then(|v| i32::try_from(v).ok()) {
            constants.insert(value);
        }
    }
    constants.into_iter().collect()
}

pub fn script_compares_variable(script: Option<&Script>, call_position: usize, var_index: i32) -> bool {
    !scan_equality_constants(script, call_position, var_index).is_empty()
}

// ---------------------------------------------------------------------------
// Runtime values, choices and geometry

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapCharacterValues {
    pub route: i32,
    pub location: i32,
    pub event: Option<i32>,
}

impl Default for MapCharacterValues {
    fn default() -> Self {
        Self {
            route: -1,
            location: -1,
            event: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MapValues {
    pub result: i32,
    pub time: i32,
    pub day: i32,
    pub open_all: i32,
    pub characters: Vec<MapCharacterValues>,
}

fn read_var(vars: &VariableStore, index: i32) -> i32 {
    if !(0..=511).contains(&index) {
        return 0;
    }
    vars.values.get(index as usize).copied().unwrap_or(0)
}

impl MapLocationsPack {
    pub fn values_at(&self, vars: &VariableStore) -> MapValues {
        MapValues {
            result: read_var(vars, self.variables.result),
            time: read_var(vars, self.variables.time),
            day: read_var(vars, self.variables.day),
            open_all: read_var(vars, self.variables.open_all),
            characters: self
                .characters
                .iter()
                .map(|character| MapCharacterValues {
                    route: read_var(vars, character.route_index),
                    location: read_var(vars, character.location_index),
                    event: character.event_index.map(|index| read_var(vars, index)),
                })
                .collect(),
        }
    }
}

impl MapCharactersPack {
    pub fn values_at(&self, vars: &VariableStore) -> MapValues {
        MapValues {
            result: read_var(vars, self.result_index),
            time: 0,
            day: 0,
            open_all: 0,
            characters: self
                .characters
                .iter()
                .map(|character| MapCharacterValues {
                    route: read_var(vars, character.route_index),
                    location: -1,
                    event: None,
                })
                .collect(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapChoice {
    pub result: i32,
    pub arg: Option<i32>,
    pub label: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapHit {
    Location(usize),
    Card(usize),
    Back,
    CharTab(usize),
    CharConfirm,
    CharOption(usize),
    Command(u8),
    ListRow(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapView {
    Map,
    Location(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MapPhase {
    Opening,
    Idle,
    Closing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MapChosen {
    pub result: i32,
    pub arg: Option<i32>,
}

#[derive(Debug, Clone)]
pub struct LoadedImage {
    pub asset: AssetRef,
    pub image: Rc<Image>,
    pub design_rect: Option<Rect>,
}

impl LoadedImage {
    fn rect(&self) -> Option<Rect> {
        self.design_rect
    }
}

fn design_rect_for_image(image: &Image) -> Option<Rect> {
    if image.positioned {
        Some(Rect::new(
            image.offset_x,
            image.offset_y,
            image.width as i32,
            image.height as i32,
        ))
    } else if image.format == "BMP" {
        Some(Rect::new(0, 0, image.width as i32, image.height as i32))
    } else {
        None
    }
}

#[derive(Debug, Clone, Default)]
struct LocationRuntime {
    hit: Option<LoadedImage>,
    hover: Option<LoadedImage>,
    pressed: Option<LoadedImage>,
    lock: Option<LoadedImage>,
    background: Vec<Option<LoadedImage>>,
    rect: Option<Rect>,
    marker_at: Option<[i32; 2]>,
}

#[derive(Debug, Clone, Default)]
struct CardRuntime {
    normal: Option<LoadedImage>,
    lock: Option<LoadedImage>,
    hover: Option<LoadedImage>,
    pressed: Option<LoadedImage>,
    rect: Option<Rect>,
}

#[derive(Debug, Clone, Default)]
struct CharacterRuntime {
    marker: Option<LoadedImage>,
    card: CardRuntime,
    badge_at: Option<[i32; 2]>,
    badges: Vec<Option<LoadedImage>>,
}

#[derive(Debug, Clone, Default)]
struct BackRuntime {
    normal: Option<LoadedImage>,
    hover: Option<LoadedImage>,
    pressed: Option<LoadedImage>,
    rect: Option<Rect>,
}

#[derive(Debug, Clone)]
pub struct LocationsRuntime {
    pub pack: MapLocationsPack,
    base: Vec<Option<LoadedImage>>,
    day_digits: Option<Vec<Option<LoadedImage>>>,
    locations: Vec<LocationRuntime>,
    characters: Vec<CharacterRuntime>,
    explore: CardRuntime,
    back: BackRuntime,
}

impl LocationsRuntime {
    fn location_rect(&self, index: usize) -> Option<Rect> {
        self.locations.get(index).and_then(|loc| loc.rect)
    }

    fn card_runtime(&self, slot: usize) -> Option<&CardRuntime> {
        if slot < self.characters.len() {
            Some(&self.characters[slot].card)
        } else if slot == self.characters.len() {
            Some(&self.explore)
        } else {
            None
        }
    }

    fn explore_card_index(&self) -> usize {
        self.characters.len()
    }

    pub fn location_available(&self, index: usize, values: &MapValues) -> bool {
        if index >= self.pack.locations.len() {
            return false;
        }
        if values.open_all != 0 {
            return true;
        }
        self.pack
            .characters
            .iter()
            .zip(values.characters.iter())
            .any(|(def, value)| {
                let _ = def;
                value.location == index as i32
            })
    }

    pub fn character_card_available(
        &self,
        char_index: usize,
        location: usize,
        values: &MapValues,
    ) -> bool {
        let Some(value) = values.characters.get(char_index) else {
            return false;
        };
        value.route >= 0 && value.location == location as i32
    }

    pub fn card_available(&self, slot: usize, location: usize, values: &MapValues) -> bool {
        if slot < self.characters.len() {
            self.character_card_available(slot, location, values)
        } else if slot == self.characters.len() {
            values.open_all != 0
        } else {
            false
        }
    }

    fn location_opaque_at(&self, index: usize, x: f32, y: f32) -> bool {
        let Some(loc) = self.locations.get(index) else {
            return false;
        };
        let Some(rect) = loc.rect else {
            return false;
        };
        let Some(hit) = loc.hit.as_ref() else {
            return true;
        };
        if rect.width <= 0 || rect.height <= 0 {
            return false;
        }
        let rel_x = (x - rect.x as f32) / rect.width as f32;
        let rel_y = (y - rect.y as f32) / rect.height as f32;
        if !(0.0..1.0).contains(&rel_x) || !(0.0..1.0).contains(&rel_y) {
            return false;
        }
        let image = &hit.image;
        if image.width == 0 || image.height == 0 {
            return false;
        }
        let ix = ((rel_x * image.width as f32).floor() as i64)
            .clamp(0, image.width as i64 - 1) as usize;
        let iy = ((rel_y * image.height as f32).floor() as i64)
            .clamp(0, image.height as i64 - 1) as usize;
        image.rgba[(iy * image.width + ix) * 4 + 3] != 0
    }
}

#[derive(Debug, Clone, Default)]
struct CharacterTabRuntime {
    normal: Option<LoadedImage>,
    selected: Option<LoadedImage>,
    hover: Option<LoadedImage>,
    pressed: Option<LoadedImage>,
    locked: Option<LoadedImage>,
    rect: Option<Rect>,
}

#[derive(Debug, Clone, Default)]
struct ChoiceButtonRuntime {
    normal: Option<LoadedImage>,
    hover: Option<LoadedImage>,
    pressed: Option<LoadedImage>,
    rect: Option<Rect>,
}

#[derive(Debug, Clone)]
struct CharacterGaugeRuntime {
    panel: Option<LoadedImage>,
    portrait: Option<LoadedImage>,
    values: Vec<i32>,
}

#[derive(Debug, Clone)]
struct CharacterEntryRuntime {
    background: Option<LoadedImage>,
    button: CharacterTabRuntime,
    previews: Vec<Option<LoadedImage>>,
    gauge: Option<CharacterGaugeRuntime>,
}

#[derive(Debug, Clone)]
struct GaugeRuntime {
    mark: Option<LoadedImage>,
    area: Rect,
    panel_at: [i32; 2],
    mark_at: Vec<Vec<[i32; 2]>>,
}

#[derive(Debug, Clone)]
pub struct CharactersRuntime {
    pub pack: MapCharactersPack,
    characters: Vec<CharacterEntryRuntime>,
    confirm: ChoiceButtonRuntime,
    choice_buttons: Vec<ChoiceButtonRuntime>,
    gauge: Option<GaugeRuntime>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharacterButtons {
    None,
    Confirm,
    TwoOptions,
}

fn fallback_tab_rect(index: usize, count: usize) -> Rect {
    let count = count.max(1) as i32;
    let total_width = 1200i32;
    let slot = (total_width / count).max(40);
    let x = 40 + index as i32 * slot;
    Rect::new(x + 4, 604, (slot - 8).max(32), 72)
}

fn fallback_confirm_rect() -> Rect {
    Rect::new(520, 500, 240, 80)
}

fn fallback_option_rect(index: usize) -> Rect {
    if index == 0 {
        Rect::new(340, 500, 240, 80)
    } else {
        Rect::new(700, 500, 240, 80)
    }
}

fn load_choice_button(
    game: &Game,
    def: Option<&MapChoiceButtonDef>,
    pictures: &mut PictureLoader,
    fallback_rect: Rect,
) -> ChoiceButtonRuntime {
    let normal = pictures.load(game, def.and_then(|d| d.normal.as_deref()));
    let hover = pictures.load(game, def.and_then(|d| d.hover.as_deref()));
    let pressed = pictures.load(game, def.and_then(|d| d.pressed.as_deref()));
    let rect = first_rect(&[normal.as_ref(), hover.as_ref(), pressed.as_ref()])
        .or(Some(fallback_rect));
    ChoiceButtonRuntime {
        normal,
        hover,
        pressed,
        rect,
    }
}

fn build_characters_runtime(
    game: &Game,
    pack: &MapCharactersPack,
    vars: &VariableStore,
    pictures: &mut PictureLoader,
) -> CharactersRuntime {
    let gauge = pack.gauge.as_ref().map(|g| {
        let mark = pictures.load(game, Some(&g.mark));
        GaugeRuntime {
            mark,
            area: g.area,
            panel_at: g.panel_at,
            mark_at: g.mark_at.clone(),
        }
    });
    let count = pack.characters.len();
    let mut characters = Vec::with_capacity(count);
    for (index, def) in pack.characters.iter().enumerate() {
        let background = pictures.load(game, def.background.as_deref());
        let normal = pictures.load(game, def.button.normal.as_deref());
        let selected = pictures.load(game, def.button.selected.as_deref());
        let hover = pictures.load(game, def.button.hover.as_deref());
        let pressed = pictures.load(game, def.button.pressed.as_deref());
        let locked = pictures.load(game, def.button.locked.as_deref());
        let rect = first_rect(&[
            normal.as_ref(),
            selected.as_ref(),
            hover.as_ref(),
            pressed.as_ref(),
            locked.as_ref(),
        ])
        .or_else(|| Some(fallback_tab_rect(index, count)));
        let button = CharacterTabRuntime {
            normal,
            selected,
            hover,
            pressed,
            locked,
            rect,
        };
        let previews = def
            .previews
            .iter()
            .map(|preview| pictures.load(game, preview.picture.as_deref()))
            .collect();
        let char_gauge = if gauge.is_some() {
            def.gauge.as_ref().map(|g| {
                let panel = pictures.load(game, g.panel.as_deref());
                let portrait = pictures.load(game, g.portrait.as_deref());
                let values = g
                    .values
                    .iter()
                    .map(|index| read_var(vars, *index))
                    .collect();
                CharacterGaugeRuntime {
                    panel,
                    portrait,
                    values,
                }
            })
        } else {
            None
        };
        characters.push(CharacterEntryRuntime {
            background,
            button,
            previews,
            gauge: char_gauge,
        });
    }
    let confirm = load_choice_button(game, Some(&pack.confirm), pictures, fallback_confirm_rect());
    let mut choice_buttons = Vec::with_capacity(2);
    for index in 0..2 {
        choice_buttons.push(load_choice_button(
            game,
            pack.choice_buttons.get(index),
            pictures,
            fallback_option_rect(index),
        ));
    }
    CharactersRuntime {
        pack: pack.clone(),
        characters,
        confirm,
        choice_buttons,
        gauge,
    }
}

impl CharactersRuntime {
    pub fn route(&self, index: usize, values: &MapValues) -> i32 {
        values
            .characters
            .get(index)
            .map(|value| value.route)
            .unwrap_or(-1)
    }

    pub fn is_locked(&self, index: usize, values: &MapValues) -> bool {
        self.pack
            .characters
            .get(index)
            .map(|def| def.requires_route && self.route(index, values) < 0)
            .unwrap_or(true)
    }

    pub fn button_mode(&self, index: usize, values: &MapValues) -> CharacterButtons {
        let Some(def) = self.pack.characters.get(index) else {
            return CharacterButtons::None;
        };
        let step = self.route(index, values);
        if step < 0 {
            return CharacterButtons::None;
        }
        let step = step as usize;
        if let Some(preview) = def.previews.get(step) {
            if preview.choices == 2 {
                CharacterButtons::TwoOptions
            } else {
                CharacterButtons::Confirm
            }
        } else {
            // Past the last preview: no preview, confirm button.
            CharacterButtons::Confirm
        }
    }

    pub fn can_show_button(&self, index: usize, values: &MapValues) -> bool {
        !self.is_locked(index, values) && self.button_mode(index, values) != CharacterButtons::None
    }

    pub fn any_unlocked_can_show_button(&self, values: &MapValues) -> bool {
        (0..self.pack.characters.len()).any(|index| self.can_show_button(index, values))
    }

    pub fn first_unlocked(&self, values: &MapValues) -> Option<usize> {
        (0..self.pack.characters.len()).find(|index| !self.is_locked(*index, values))
    }

    pub fn preview_image(&self, index: usize, values: &MapValues) -> Option<&LoadedImage> {
        let step = self.route(index, values);
        if step < 0 {
            return None;
        }
        self.characters
            .get(index)
            .and_then(|char| char.previews.get(step as usize))
            .and_then(|preview| preview.as_ref())
    }

    pub fn tab_rect(&self, index: usize) -> Option<Rect> {
        self.characters.get(index).and_then(|c| c.button.rect)
    }

    pub fn button_rect(&self, hit: MapHit) -> Option<Rect> {
        match hit {
            MapHit::CharConfirm => self.confirm.rect,
            MapHit::CharOption(index) => self
                .choice_buttons
                .get(index)
                .and_then(|button| button.rect),
            _ => None,
        }
    }

    pub fn gauge_usable(&self, index: usize) -> bool {
        let Some(gauge) = self.gauge.as_ref() else {
            return false;
        };
        if gauge.mark.is_none() {
            return false;
        }
        let Some(char) = self.characters.get(index) else {
            return false;
        };
        let Some(char_gauge) = char.gauge.as_ref() else {
            return false;
        };
        char_gauge.panel.is_some() && char_gauge.portrait.is_some()
    }

    pub fn gauge_area_contains(&self, index: usize, x: f32, y: f32) -> bool {
        if !self.gauge_usable(index) {
            return false;
        }
        self.gauge
            .as_ref()
            .is_some_and(|gauge| gauge.area.contains_point(x, y))
    }

    pub fn gauge_values(&self, index: usize) -> Option<&[i32]> {
        self.characters
            .get(index)
            .and_then(|c| c.gauge.as_ref())
            .map(|g| g.values.as_slice())
    }
}

#[derive(Debug, Clone)]
pub enum MapMode {
    Locations(Box<LocationsRuntime>),
    Characters(Box<CharactersRuntime>),
    ChoiceList {
        choices: Vec<MapChoice>,
        kind_locations: bool,
        reason: String,
        warning: Option<String>,
    },
}

#[derive(Debug, Clone)]
pub struct MapScreen {
    pub mode: MapMode,
    pub view: MapView,
    pub phase: MapPhase,
    pub progress: i32,
    pub step: i32,
    pub hovered: Option<MapHit>,
    pub pressed: Option<MapHit>,
    pub focus_location: Option<usize>,
    pub focus_card: Option<usize>,
    pub selected_character: usize,
    pub gauge_visible: bool,
    pub pointer: Option<(f32, f32)>,
    pub list_selected: usize,
    pub list_scroll: usize,
    pub result_var: i32,
    pub arg_var: Option<i32>,
    pub chosen: Option<MapChosen>,
    pub bgm_ref: Vec<Option<String>>,
    pub time_var: Option<i32>,
    pub kind_locations: bool,
}

pub struct MapBuild {
    pub screen: MapScreen,
    /// Code and message of each warning to log: pictures that could not be
    /// loaded and fallback lists.
    pub warnings: Vec<(&'static str, String)>,
}

fn resolve_picture(game: &Game, name: &str) -> Option<AssetRef> {
    let selector = name.trim();
    if selector.is_empty() {
        return None;
    }
    let mut exact = Vec::new();
    for (index, source) in game.archive_sources.iter().enumerate() {
        for entry in &source.archive.entries {
            if entry.name == selector {
                exact.push((index, entry.index, entry.name.clone()));
            }
        }
    }
    if exact.is_empty() {
        for (index, source) in game.archive_sources.iter().enumerate() {
            for entry in &source.archive.entries {
                if entry.name.eq_ignore_ascii_case(selector) {
                    exact.push((index, entry.index, entry.name.clone()));
                }
            }
        }
    }
    if !exact.is_empty() {
        // Prefer vrm, then archive order.
        let vrm = crate::screen_assets::find_vrm_archive(game);
        exact.sort_by_key(|(archive_index, entry_index, _)| {
            (*archive_index != vrm.unwrap_or(usize::MAX), *archive_index, *entry_index)
        });
        let (archive_index, entry_index, entry_name) = exact.remove(0);
        return Some(AssetRef::Archive {
            archive_index,
            entry_index,
            entry_name,
        });
    }
    let resolved = game.resolve_name(selector, None);
    match resolved.kind.as_str() {
        "archive" => {
            if let (Some(ai), Some(ei)) = (resolved.archive_index, resolved.entry_index) {
                return Some(AssetRef::Archive {
                    archive_index: ai,
                    entry_index: ei,
                    entry_name: resolved
                        .resolved_name
                        .unwrap_or_else(|| selector.to_string()),
                });
            }
        }
        "loose" => {
            if let Some(path) = resolved.path {
                return Some(AssetRef::Loose {
                    name: selector.to_string(),
                    path,
                });
            }
        }
        _ => {}
    }
    let mut stem_matches = Vec::new();
    for (index, source) in game.archive_sources.iter().enumerate() {
        for entry in &source.archive.entries {
            if entry_stem(&entry.name).eq_ignore_ascii_case(entry_stem(selector)) {
                stem_matches.push((index, entry.index, entry.name.clone()));
            }
        }
    }
    if !stem_matches.is_empty() {
        let vrm = crate::screen_assets::find_vrm_archive(game);
        stem_matches.sort_by_key(|(archive_index, entry_index, _)| {
            (*archive_index != vrm.unwrap_or(usize::MAX), *archive_index, *entry_index)
        });
        let (archive_index, entry_index, entry_name) = stem_matches.remove(0);
        return Some(AssetRef::Archive {
            archive_index,
            entry_index,
            entry_name,
        });
    }
    None
}

/// The pictures of one screen build.
#[derive(Default)]
struct PictureLoader {
    cache: HashMap<String, Option<LoadedImage>>,
    /// Warning for each picture name that gave no picture.
    failures: BTreeMap<String, (&'static str, String)>,
}

impl PictureLoader {
    fn load(&mut self, game: &Game, name: Option<&str>) -> Option<LoadedImage> {
        let name = name?;
        let Some(asset) = resolve_picture(game, name) else {
            self.failures.insert(
                name.to_string(),
                (
                    "map.picture_not_found",
                    format!("map picture {name:?} was not found"),
                ),
            );
            return None;
        };
        let key = asset.cache_key();
        let loaded = match self.cache.get(&key) {
            Some(cached) => cached.clone(),
            None => {
                let resolved = asset.to_resolved_file("map_screen");
                let mut diagnostics = Vec::new();
                let loaded = game.get_image(&resolved, &mut diagnostics).ok().map(|image| {
                    LoadedImage {
                        design_rect: design_rect_for_image(&image),
                        image,
                        asset,
                    }
                });
                self.cache.insert(key, loaded.clone());
                loaded
            }
        };
        if loaded.is_none() {
            self.failures.insert(
                name.to_string(),
                (
                    "map.picture_undecodable",
                    format!("map picture {name:?} could not be decoded"),
                ),
            );
        }
        loaded
    }
}

fn first_rect(images: &[Option<&LoadedImage>]) -> Option<Rect> {
    images.iter().flatten().find_map(|image| image.rect())
}

fn build_card_runtime(
    game: &Game,
    def: &MapCardDef,
    pictures: &mut PictureLoader,
) -> CardRuntime {
    let normal = pictures.load(game, def.normal.as_deref());
    let lock = pictures.load(game, def.lock.as_deref());
    let hover = pictures.load(game, def.hover.as_deref());
    let pressed = pictures.load(game, def.pressed.as_deref());
    let rect = first_rect(&[
        normal.as_ref(),
        lock.as_ref(),
        hover.as_ref(),
        pressed.as_ref(),
    ]);
    CardRuntime {
        normal,
        lock,
        hover,
        pressed,
        rect,
    }
}

fn build_locations_runtime(
    game: &Game,
    pack: &MapLocationsPack,
    pictures: &mut PictureLoader,
) -> LocationsRuntime {
    let base = pack
        .base
        .iter()
        .map(|name| pictures.load(game, Some(name)))
        .collect();
    let day_digits = pack.day_digits.as_ref().map(|names| {
        names
            .iter()
            .map(|name| pictures.load(game, Some(name)))
            .collect()
    });
    let mut locations = Vec::with_capacity(pack.locations.len());
    for def in &pack.locations {
        let hit = pictures.load(game, def.hit.as_deref());
        let hover = pictures.load(game, def.hover.as_deref());
        let pressed = pictures.load(game, def.pressed.as_deref());
        let lock = pictures.load(game, def.lock.as_deref());
        let background = def
            .background
            .iter()
            .map(|name| pictures.load(game, Some(name)))
            .collect();
        let rect = first_rect(&[
            hit.as_ref(),
            hover.as_ref(),
            pressed.as_ref(),
            lock.as_ref(),
        ]);
        locations.push(LocationRuntime {
            hit,
            hover,
            pressed,
            lock,
            background,
            rect,
            marker_at: def.marker_at,
        });
    }
    let characters = pack
        .characters
        .iter()
        .map(|def| CharacterRuntime {
            marker: pictures.load(game, def.marker.as_deref()),
            card: build_card_runtime(game, &def.card, pictures),
            badge_at: def.badge_at,
            badges: def
                .badges
                .iter()
                .map(|name| pictures.load(game, Some(name)))
                .collect(),
        })
        .collect();
    let explore = build_card_runtime(game, &pack.explore_card, pictures);
    let back_normal = pictures.load(game, pack.back.normal.as_deref());
    let back_hover = pictures.load(game, pack.back.hover.as_deref());
    let back_pressed = pictures.load(game, pack.back.pressed.as_deref());
    let back = BackRuntime {
        rect: first_rect(&[
            back_normal.as_ref(),
            back_hover.as_ref(),
            back_pressed.as_ref(),
        ]),
        normal: back_normal,
        hover: back_hover,
        pressed: back_pressed,
    };
    LocationsRuntime {
        pack: pack.clone(),
        base,
        day_digits,
        locations,
        characters,
        explore,
        back,
    }
}

fn choose_time_image<'a, T>(images: &'a [T], time: i32) -> Option<&'a T> {
    if images.is_empty() {
        return None;
    }
    if images.len() == 1 {
        images.first()
    } else if (0..=2).contains(&time) {
        images.get(time as usize)
    } else {
        images.first()
    }
}

fn stem_label(name: Option<&str>, fallback: &str) -> String {
    match name {
        Some(name) if !name.trim().is_empty() && !entry_stem(name).is_empty() => {
            entry_stem(name).to_string()
        }
        _ => fallback.to_string(),
    }
}

fn build_pack_choice_list(pack: &MapLocationsPack, values: &MapValues) -> Vec<MapChoice> {
    let mut out = Vec::new();
    let explore_label = stem_label(
        pack.explore_card
            .normal
            .as_deref()
            .or(pack.explore_card.lock.as_deref()),
        "Explore",
    );
    for (location_index, location) in pack.locations.iter().enumerate() {
        for (char_index, character) in pack.characters.iter().enumerate() {
            let Some(value) = values.characters.get(char_index) else {
                continue;
            };
            if value.route >= 0 && value.location == location_index as i32 {
                let label = stem_label(
                    character
                        .card
                        .normal
                        .as_deref()
                        .or(character.card.lock.as_deref()),
                    &format!("Card {}", char_index + 1),
                );
                out.push(MapChoice {
                    result: character.card.result,
                    arg: None,
                    label,
                });
            }
        }
        if values.open_all != 0 {
            out.push(MapChoice {
                result: location.result,
                arg: None,
                label: explore_label.clone(),
            });
        }
    }
    out
}

fn build_missing_data_choices(
    script: Option<&Script>,
    call_position: usize,
    result_var: i32,
    kind_locations: bool,
) -> (Vec<MapChoice>, bool) {
    let constants = scan_equality_constants(script, call_position, result_var);
    let constants_empty = constants.is_empty();
    let arg_compared = !kind_locations
        && script_compares_variable(script, call_position, MAP_PROGRAM_ARGUMENT_VARIABLE);
    let mut values: Vec<i32> = if constants_empty {
        (0..=MAP_FALLBACK_LAST_CHOICE).collect()
    } else {
        constants
    };
    if !kind_locations && !constants_empty {
        if let Some(&max) = values.last() {
            if let Some(next) = max.checked_add(1) {
                values.push(next);
            }
        }
    }
    let mut choices = Vec::new();
    let mut number = 1usize;
    for value in values {
        if kind_locations {
            choices.push(MapChoice {
                result: value,
                arg: None,
                label: format!("Choice {number}"),
            });
            number += 1;
        } else if arg_compared {
            for arg in [0, 1] {
                choices.push(MapChoice {
                    result: value,
                    arg: Some(arg),
                    label: format!("Choice {number}"),
                });
                number += 1;
            }
        } else {
            choices.push(MapChoice {
                result: value,
                arg: Some(0),
                label: format!("Choice {number}"),
            });
            number += 1;
        }
    }
    (choices, arg_compared)
}

impl MapScreen {
    pub fn build(
        game: &Game,
        section: Option<&MapPackSection>,
        script: Option<&Script>,
        call_position: usize,
        vars: &VariableStore,
    ) -> MapBuild {
        let kind_locations = section.is_some_and(MapPackSection::is_locations_kind);
        let result_var = section
            .map(|s| s.result_var_index)
            .filter(|index| (0..=511).contains(index))
            .unwrap_or(MAP_DEFAULT_RESULT_VARIABLE);
        let bgm_ref = section.map(|s| s.bgm_ref.clone()).unwrap_or_default();
        let time_var = section.and_then(|s| s.time_index_hint);
        let mut warnings = Vec::new();

        if let Some(pack) = section.and_then(|s| s.locations.as_ref()) {
            let mut pictures = PictureLoader::default();
            let runtime = build_locations_runtime(game, pack, &mut pictures);
            warnings.extend(pictures.failures.into_values());
            let values = pack.values_at(vars);
            let usable = runtime
                .locations
                .iter()
                .all(|location| location.rect.is_some())
                && runtime.characters.iter().all(|character| character.card.rect.is_some())
                && runtime.explore.rect.is_some();
            if usable {
                let screen = MapScreen {
                    mode: MapMode::Locations(Box::new(runtime)),
                    view: MapView::Map,
                    phase: MapPhase::Opening,
                    progress: 0,
                    step: 16,
                    hovered: None,
                    pressed: None,
                    focus_location: None,
                    focus_card: None,
                    selected_character: 0,
                    gauge_visible: false,
                    pointer: None,
                    list_selected: 0,
                    list_scroll: 0,
                    result_var,
                    arg_var: None,
                    chosen: None,
                    bgm_ref,
                    time_var,
                    kind_locations: true,
                };
                return MapBuild {
                    screen,
                    warnings,
                };
            }
            // 10.2 fallback list of choices available under the rules.
            let choices = build_pack_choice_list(pack, &values);
            if !choices.is_empty() {
                warnings.push((
                    "map.fallback_control_list",
                    format!(
                        "map controls have no usable rectangle; listing the available choices instead of the map: {} entries",
                        choices.len()
                    ),
                ));
                let screen = MapScreen {
                    mode: MapMode::ChoiceList {
                        choices,
                        kind_locations: true,
                        reason: "map controls have no usable rectangle".into(),
                        warning: None,
                    },
                    view: MapView::Map,
                    phase: MapPhase::Opening,
                    progress: 0,
                    step: 16,
                    hovered: None,
                    pressed: None,
                    focus_location: None,
                    focus_card: None,
                    selected_character: 0,
                    gauge_visible: false,
                    pointer: None,
                    list_selected: 0,
                    list_scroll: 0,
                    result_var,
                    arg_var: None,
                    chosen: None,
                    bgm_ref,
                    time_var,
                    kind_locations: true,
                };
                return MapBuild {
                    screen,
                    warnings,
                };
            }
            let reason = "the map controls have no usable pictures and the variables offer no choices".to_string();
            let (choices, arg_compared) = build_missing_data_choices(
                script,
                call_position,
                result_var,
                true,
            );
            let warning = Some(MAP_FALLBACK_WARNING.to_string());
            let message = format!(
                "location map screen data is unusable ({reason}); listing all possible choices (suggest saving before choosing): {} entries",
                choices.len()
            );
            warnings.push(("map.fallback_choice_list", message));
            let _ = arg_compared;
            let screen = MapScreen {
                mode: MapMode::ChoiceList {
                    choices,
                    kind_locations: true,
                    reason,
                    warning,
                },
                view: MapView::Map,
                phase: MapPhase::Opening,
                progress: 0,
                step: 16,
                hovered: None,
                pressed: None,
                focus_location: None,
                focus_card: None,
                selected_character: 0,
                gauge_visible: false,
                pointer: None,
                list_selected: 0,
                list_scroll: 0,
                result_var,
                arg_var: None,
                chosen: None,
                bgm_ref,
                time_var,
                kind_locations: true,
            };
            return MapBuild {
                screen,
                warnings,
            };
        }

        if let Some(pack) = section.and_then(|s| s.characters_pack.as_ref()) {
            let mut pictures = PictureLoader::default();
            let runtime = build_characters_runtime(game, pack, vars, &mut pictures);
            warnings.extend(pictures.failures.into_values());
            let values = pack.values_at(vars);
            if runtime.any_unlocked_can_show_button(&values) {
                let selected_character = if runtime.is_locked(0, &values) {
                    runtime.first_unlocked(&values).unwrap_or(0)
                } else {
                    0
                };
                let character_result_var = pack.result_index;
                let screen = MapScreen {
                    mode: MapMode::Characters(Box::new(runtime)),
                    view: MapView::Map,
                    phase: MapPhase::Opening,
                    progress: 0,
                    step: 16,
                    hovered: None,
                    pressed: None,
                    focus_location: None,
                    focus_card: None,
                    selected_character,
                    gauge_visible: false,
                    pointer: None,
                    list_selected: 0,
                    list_scroll: 0,
                    result_var: character_result_var,
                    arg_var: Some(pack.choice_index),
                    chosen: None,
                    bgm_ref: bgm_ref.clone(),
                    time_var: None,
                    kind_locations: false,
                };
                return MapBuild {
                    screen,
                    warnings,
                };
            }
            let reason = "no unlocked character can show a button".to_string();
            let (choices, arg_compared) = build_missing_data_choices(
                script,
                call_position,
                result_var,
                false,
            );
            let warning = {
                let mut text = MAP_FALLBACK_WARNING.to_string();
                if arg_compared {
                    text.push_str("\nNot every pair differs.");
                }
                text
            };
            let message = format!(
                "character map screen data is unusable ({reason}); listing all possible choices (suggest saving before choosing): {} entries",
                choices.len()
            );
            warnings.push(("map.fallback_choice_list", message));
            let screen = MapScreen {
                mode: MapMode::ChoiceList {
                    choices,
                    kind_locations: false,
                    reason,
                    warning: Some(warning),
                },
                view: MapView::Map,
                phase: MapPhase::Opening,
                progress: 0,
                step: 16,
                hovered: None,
                pressed: None,
                focus_location: None,
                focus_card: None,
                selected_character: 0,
                gauge_visible: false,
                pointer: None,
                list_selected: 0,
                list_scroll: 0,
                result_var: pack.result_index,
                arg_var: Some(pack.choice_index),
                chosen: None,
                bgm_ref,
                time_var: None,
                kind_locations: false,
            };
            return MapBuild {
                screen,
                warnings,
            };
        }

        let kind_characters = section.is_some_and(MapPackSection::is_characters_kind);
        let reason = match section {
            Some(s) if s.is_locations_kind() || s.is_characters_kind() => s
                .unusable_reason
                .clone()
                .unwrap_or_else(|| "map data is unusable".into()),
            Some(s) if s.kind.is_some() => format!(
                "map kind {:?} is not a supported map screen",
                s.kind.clone().unwrap_or_default()
            ),
            _ => "the map section is missing".to_string(),
        };
        let (choices, arg_compared) =
            build_missing_data_choices(script, call_position, result_var, kind_locations);
        let warning = {
            let mut text = MAP_FALLBACK_WARNING.to_string();
            if arg_compared {
                text.push_str("\nNot every pair differs.");
            }
            text
        };
        let map_label = if kind_characters {
            "character map screen"
        } else {
            "location map screen"
        };
        let message = format!(
            "{map_label} data is unusable ({reason}); listing all possible choices (suggest saving before choosing): {} entries",
            choices.len()
        );
        warnings.push(("map.fallback_choice_list", message));
        let screen = MapScreen {
            mode: MapMode::ChoiceList {
                choices,
                kind_locations,
                reason,
                warning: Some(warning),
            },
            view: MapView::Map,
            phase: MapPhase::Opening,
            progress: 0,
            step: 16,
            hovered: None,
            pressed: None,
            focus_location: None,
            focus_card: None,
            selected_character: 0,
            gauge_visible: false,
            pointer: None,
            list_selected: 0,
            list_scroll: 0,
            result_var,
            arg_var: if kind_locations {
                None
            } else {
                Some(MAP_PROGRAM_ARGUMENT_VARIABLE)
            },
            chosen: None,
            bgm_ref,
            time_var,
            kind_locations,
        };
        MapBuild { screen, warnings }
    }

    pub fn is_locations_mode(&self) -> bool {
        matches!(self.mode, MapMode::Locations(_))
    }

    pub fn is_characters_mode(&self) -> bool {
        matches!(self.mode, MapMode::Characters(_))
    }

    pub fn locations(&self) -> Option<&LocationsRuntime> {
        match &self.mode {
            MapMode::Locations(runtime) => Some(runtime),
            _ => None,
        }
    }

    pub fn characters(&self) -> Option<&CharactersRuntime> {
        match &self.mode {
            MapMode::Characters(runtime) => Some(runtime),
            _ => None,
        }
    }

    pub fn choices(&self) -> &[MapChoice] {
        match &self.mode {
            MapMode::ChoiceList { choices, .. } => choices,
            _ => &[],
        }
    }

    pub fn values_at(&self, vars: &VariableStore) -> MapValues {
        match &self.mode {
            MapMode::Locations(runtime) => runtime.pack.values_at(vars),
            MapMode::Characters(runtime) => runtime.pack.values_at(vars),
            MapMode::ChoiceList { .. } => MapValues {
                result: read_var(vars, self.result_var),
                time: self.time_var.map(|index| read_var(vars, index)).unwrap_or(0),
                day: 0,
                open_all: 0,
                characters: Vec::new(),
            },
        }
    }

    pub fn time_value(&self, vars: &VariableStore) -> i32 {
        self.time_var.map(|index| read_var(vars, index)).unwrap_or(0)
    }

    pub fn start_opening(&mut self, step: i32) {
        self.phase = MapPhase::Opening;
        self.progress = 0;
        self.step = step.max(1);
    }

    pub fn start_closing(&mut self, step: i32) {
        self.phase = MapPhase::Closing;
        self.progress = 0;
        self.step = step.max(1);
    }

    pub fn restore_idle(&mut self, step: i32) {
        self.phase = MapPhase::Idle;
        self.progress = 255;
        self.step = step.max(1);
        self.hovered = None;
        self.pressed = None;
        self.focus_location = None;
        self.focus_card = None;
    }

    pub fn restore_selected_character(&mut self, index: usize, values: &MapValues) -> bool {
        let Some(runtime) = self.characters() else {
            return false;
        };
        if index >= runtime.pack.characters.len() || runtime.is_locked(index, values) {
            return false;
        }
        self.selected_character = index;
        self.refresh_gauge_visibility(values);
        true
    }

    fn refresh_gauge_visibility(&mut self, values: &MapValues) {
        let visible = match (&self.mode, self.pointer) {
            (MapMode::Characters(runtime), Some((x, y))) => {
                runtime.gauge_area_contains(self.selected_character, x, y)
            }
            _ => false,
        };
        let _ = values;
        self.gauge_visible = visible;
    }

    pub fn update_pointer(&mut self, point: Option<(f32, f32)>, values: &MapValues) {
        self.pointer = point;
        self.refresh_gauge_visibility(values);
    }

    pub fn select_character(&mut self, index: usize, values: &MapValues) -> bool {
        let Some(runtime) = self.characters() else {
            return false;
        };
        if index >= runtime.pack.characters.len()
            || runtime.is_locked(index, values)
            || index == self.selected_character
        {
            return false;
        }
        self.selected_character = index;
        self.hovered = None;
        self.pressed = None;
        self.refresh_gauge_visibility(values);
        true
    }

    pub fn character_hit_at(
        &self,
        x: f32,
        y: f32,
        values: &MapValues,
    ) -> Option<MapHit> {
        let runtime = self.characters()?;
        for index in (0..runtime.characters.len()).rev() {
            if let Some(rect) = runtime.tab_rect(index) {
                if rect.contains_point(x, y) {
                    return Some(MapHit::CharTab(index));
                }
            }
        }
        match runtime.button_mode(self.selected_character, values) {
            CharacterButtons::Confirm => {
                if runtime
                    .confirm
                    .rect
                    .is_some_and(|rect| rect.contains_point(x, y))
                {
                    return Some(MapHit::CharConfirm);
                }
            }
            CharacterButtons::TwoOptions => {
                for index in (0..2).rev() {
                    if runtime
                        .choice_buttons
                        .get(index)
                        .and_then(|button| button.rect)
                        .is_some_and(|rect| rect.contains_point(x, y))
                    {
                        return Some(MapHit::CharOption(index));
                    }
                }
            }
            CharacterButtons::None => {}
        }
        None
    }

    pub fn character_hover_sound_target(
        &self,
        hit: Option<MapHit>,
        values: &MapValues,
    ) -> bool {
        let Some(runtime) = self.characters() else {
            return false;
        };
        match hit {
            Some(MapHit::CharTab(index)) => {
                index < runtime.pack.characters.len()
                    && index != self.selected_character
                    && !runtime.is_locked(index, values)
            }
            Some(MapHit::CharConfirm) => {
                runtime.button_mode(self.selected_character, values) == CharacterButtons::Confirm
            }
            Some(MapHit::CharOption(index)) => {
                runtime.button_mode(self.selected_character, values)
                    == CharacterButtons::TwoOptions
                    && index < 2
            }
            _ => false,
        }
    }

    pub fn character_confirm_choice(
        &self,
        hit: MapHit,
        values: &MapValues,
    ) -> Option<MapChoice> {
        let runtime = self.characters()?;
        let def = runtime.pack.characters.get(self.selected_character)?;
        let mode = runtime.button_mode(self.selected_character, values);
        match hit {
            MapHit::CharConfirm if mode == CharacterButtons::Confirm => Some(MapChoice {
                result: def.result,
                arg: Some(0),
                label: format!("OK ({})", self.selected_character + 1),
            }),
            MapHit::CharOption(index) if mode == CharacterButtons::TwoOptions && index < 2 => {
                Some(MapChoice {
                    result: def.result,
                    arg: Some(if index == 0 { 0 } else { 1 }),
                    label: format!("Option {}", index + 1),
                })
            }
            _ => None,
        }
    }

    /// Advance the running transition. Returns true when a closing transition
    /// has finished (the screen should close).
    pub fn advance_transition(&mut self, force: bool) -> bool {
        match self.phase {
            MapPhase::Idle => false,
            MapPhase::Opening => {
                if force {
                    self.progress = 255;
                } else {
                    self.progress = (self.progress + self.step).min(255);
                }
                if self.progress >= 255 {
                    self.phase = MapPhase::Idle;
                }
                false
            }
            MapPhase::Closing => {
                if force {
                    self.progress = 255;
                } else {
                    self.progress = (self.progress + self.step).min(255);
                }
                self.progress >= 255
            }
        }
    }

    pub fn open_location(&mut self, index: usize) {
        self.view = MapView::Location(index);
        self.hovered = None;
        self.pressed = None;
        self.focus_card = None;
    }

    pub fn back_to_map(&mut self) {
        self.view = MapView::Map;
        self.hovered = None;
        self.pressed = None;
        self.focus_card = None;
    }

    pub fn set_hover(&mut self, hit: Option<MapHit>) {
        self.hovered = hit;
    }

    pub fn set_pressed(&mut self, hit: Option<MapHit>) {
        self.pressed = hit;
    }

    pub fn focus_digit_key(&mut self, key_index: usize, values: &MapValues) -> bool {
        let Some(runtime) = self.locations() else {
            return false;
        };
        let Some(location) = runtime.pack.digit_keys.get(key_index).copied() else {
            return false;
        };
        let location_index = location as usize;
        if runtime.location_available(location_index, values) {
            self.focus_location = Some(location_index);
            true
        } else {
            false
        }
    }

    fn location_opaque_at(&self, index: usize, x: f32, y: f32) -> bool {
        self.locations()
            .is_some_and(|runtime| runtime.location_opaque_at(index, x, y))
    }

    pub fn location_at(&self, x: f32, y: f32, values: &MapValues) -> Option<usize> {
        let runtime = self.locations()?;
        let mut candidates = Vec::new();
        for index in 0..runtime.locations.len() {
            if !runtime.location_available(index, values) {
                continue;
            }
            if let Some(rect) = runtime.location_rect(index) {
                if rect.contains_point(x, y) {
                    candidates.push(index);
                }
            }
        }
        if candidates.is_empty() {
            return None;
        }
        if candidates.len() == 1 {
            return Some(candidates[0]);
        }
        let opaque: Vec<usize> = candidates
            .iter()
            .copied()
            .filter(|index| self.location_opaque_at(*index, x, y))
            .collect();
        if !opaque.is_empty() {
            // If several candidates are opaque, the later opaque one wins; a
            // transparent later candidate must not override them.
            opaque.into_iter().max()
        } else {
            // None transparent at the pointer: fall back to the later
            // candidate in the location list.
            candidates.into_iter().max()
        }
    }

    pub fn card_reading_order(&self, values: &MapValues, location: usize) -> Vec<usize> {
        let Some(runtime) = self.locations() else {
            return Vec::new();
        };
        let count = runtime.characters.len() + 1;
        let mut slots: Vec<(i32, i32, usize)> = Vec::new();
        for slot in 0..count {
            let Some(card) = runtime.card_runtime(slot) else {
                continue;
            };
            let rect = card.rect.unwrap_or(Rect::new(0, 0, 0, 0));
            slots.push((rect.y, rect.x, slot));
        }
        slots.sort_by_key(|(y, x, slot)| (*y, *x, *slot));
        slots
            .into_iter()
            .map(|(_, _, slot)| slot)
            .filter(|slot| runtime.card_available(*slot, location, values))
            .collect()
    }

    pub fn all_cards_reading_order(&self) -> Vec<usize> {
        let Some(runtime) = self.locations() else {
            return Vec::new();
        };
        let count = runtime.characters.len() + 1;
        let mut slots: Vec<(i32, i32, usize)> = Vec::new();
        for slot in 0..count {
            let Some(card) = runtime.card_runtime(slot) else {
                continue;
            };
            let rect = card.rect.unwrap_or(Rect::new(0, 0, 0, 0));
            slots.push((rect.y, rect.x, slot));
        }
        slots.sort_by_key(|(y, x, slot)| (*y, *x, *slot));
        slots.into_iter().map(|(_, _, slot)| slot).collect()
    }

    pub fn move_card_focus_horizontal(
        &mut self,
        values: &MapValues,
        location: usize,
        forward: bool,
    ) {
        let available = self.card_reading_order(values, location);
        if available.is_empty() {
            self.focus_card = None;
            return;
        }
        let next = match self.focus_card {
            None => Some(available[0]),
            Some(current) => {
                let Some(position) = available.iter().position(|slot| *slot == current) else {
                    self.focus_card = Some(available[0]);
                    return;
                };
                let len = available.len();
                let index = if forward {
                    (position + 1) % len
                } else {
                    (position + len - 1) % len
                };
                Some(available[index])
            }
        };
        self.focus_card = next;
    }

    pub fn move_card_focus_vertical(
        &mut self,
        values: &MapValues,
        location: usize,
        up: bool,
    ) {
        let Some(runtime) = self.locations() else {
            return;
        };
        let Some(current) = self.focus_card else {
            let available = self.card_reading_order(values, location);
            self.focus_card = available.first().copied();
            return;
        };
        if !runtime.card_available(current, location, values) {
            let available = self.card_reading_order(values, location);
            self.focus_card = available.first().copied();
            return;
        }
        let Some(current_rect) = runtime.card_runtime(current).and_then(|card| card.rect) else {
            return;
        };
        let current_center_x = current_rect.x as f32 + current_rect.width as f32 / 2.0;
        let mut best: Option<(i32, usize)> = None;
        for slot in 0..runtime.characters.len() + 1 {
            if slot == current {
                continue;
            }
            let Some(card) = runtime.card_runtime(slot) else {
                continue;
            };
            let Some(rect) = card.rect else {
                continue;
            };
            let center_x = rect.x as f32 + rect.width as f32 / 2.0;
            let overlap = (current_rect.x + current_rect.width)
                .min(rect.x + rect.width)
                .saturating_sub(current_rect.x.max(rect.x));
            let min_width = current_rect.width.min(rect.width).max(1);
            let same_column = rect.x == current_rect.x
                || (overlap >= min_width / 2)
                || (center_x - current_center_x).abs() <= 16.0;
            if !same_column {
                continue;
            }
            if up && rect.y >= current_rect.y {
                continue;
            }
            if !up && rect.y <= current_rect.y {
                continue;
            }
            let distance = (rect.y - current_rect.y).abs();
            if best.is_none_or(|(best_distance, _)| distance < best_distance) {
                best = Some((distance, slot));
            }
        }
        if let Some((_, slot)) = best {
            if runtime.card_available(slot, location, values) {
                self.focus_card = Some(slot);
            }
        }
    }

    pub fn card_hit_at(
        &self,
        x: f32,
        y: f32,
        values: &MapValues,
        location: usize,
    ) -> Option<MapHit> {
        let runtime = self.locations()?;
        if let Some(back_rect) = runtime.back.rect {
            if back_rect.contains_point(x, y) {
                return Some(MapHit::Back);
            }
        }
        for slot in (0..runtime.characters.len() + 1).rev() {
            let Some(card) = runtime.card_runtime(slot) else {
                continue;
            };
            let Some(rect) = card.rect else {
                continue;
            };
            if rect.contains_point(x, y) {
                let _ = values;
                let _ = location;
                return Some(MapHit::Card(slot));
            }
        }
        None
    }

    pub fn list_row_hit_at(&self, x: f32, y: f32) -> Option<MapHit> {
        let MapMode::ChoiceList { choices, .. } = &self.mode else {
            return None;
        };
        if choices.is_empty() {
            return None;
        }
        let row_rect = Rect::new(180, MAP_LIST_TOP, 920, MAP_LIST_ROW_HEIGHT - 4);
        if !(x >= row_rect.x as f32
            && x < (row_rect.x + row_rect.width) as f32
            && y >= MAP_LIST_TOP as f32)
        {
            return None;
        }
        let visible = MAP_LIST_VISIBLE_ROWS.min(choices.len().saturating_sub(self.list_scroll));
        for visible_index in 0..visible {
            let top = MAP_LIST_TOP + visible_index as i32 * MAP_LIST_ROW_HEIGHT;
            let bottom = top + MAP_LIST_ROW_HEIGHT - 4;
            if (y >= top as f32) && (y < bottom as f32) {
                return Some(MapHit::ListRow(self.list_scroll + visible_index));
            }
        }
        None
    }

    pub fn hit_at(
        &self,
        x: f32,
        y: f32,
        values: &MapValues,
    ) -> Option<MapHit> {
        match &self.mode {
            MapMode::Locations(_) => match self.view {
                MapView::Map => self.location_at(x, y, values).map(MapHit::Location),
                MapView::Location(index) => self.card_hit_at(x, y, values, index),
            },
            MapMode::Characters(_) => self.character_hit_at(x, y, values),
            MapMode::ChoiceList { .. } => self.list_row_hit_at(x, y),
        }
    }

    pub fn activate_card_result(
        &self,
        slot: usize,
        location: usize,
        values: &MapValues,
    ) -> Option<MapChoice> {
        let runtime = self.locations()?;
        if !runtime.card_available(slot, location, values) {
            return None;
        }
        if slot < runtime.characters.len() {
            Some(MapChoice {
                result: runtime.pack.characters[slot].card.result,
                arg: None,
                label: format!("Card {}", slot + 1),
            })
        } else if slot == runtime.characters.len() {
            Some(MapChoice {
                result: runtime.pack.locations.get(location)?.result,
                arg: None,
                label: "Explore".into(),
            })
        } else {
            None
        }
    }

    pub fn activate_list_row(&self, row: usize) -> Option<MapChoice> {
        match &self.mode {
            MapMode::ChoiceList { choices, .. } => choices.get(row).cloned(),
            _ => None,
        }
    }

    pub fn move_list_selection(&mut self, delta: i32, wrap: bool) {
        let MapMode::ChoiceList { choices, .. } = &self.mode else {
            return;
        };
        let count = choices.len();
        if count == 0 {
            self.list_selected = 0;
            self.list_scroll = 0;
            return;
        }
        let current = self.list_selected.min(count - 1) as i32;
        let next = if wrap {
            ((current + delta) % count as i32 + count as i32) % count as i32
        } else {
            (current + delta).clamp(0, count as i32 - 1)
        };
        self.list_selected = next as usize;
        self.ensure_list_visible();
    }

    pub fn ensure_list_visible(&mut self) {
        let MapMode::ChoiceList { choices, .. } = &self.mode else {
            return;
        };
        let count = choices.len();
        if count == 0 {
            self.list_scroll = 0;
            return;
        }
        let selected = self.list_selected.min(count - 1);
        let max_scroll = count.saturating_sub(MAP_LIST_VISIBLE_ROWS);
        self.list_scroll = self.list_scroll.min(max_scroll);
        if selected < self.list_scroll {
            self.list_scroll = selected;
        } else if selected >= self.list_scroll + MAP_LIST_VISIBLE_ROWS {
            self.list_scroll = selected + 1 - MAP_LIST_VISIBLE_ROWS;
        }
        self.list_scroll = self.list_scroll.min(max_scroll);
    }

    pub fn scroll_list(&mut self, delta: i32) {
        let MapMode::ChoiceList { choices, .. } = &self.mode else {
            return;
        };
        let count = choices.len();
        if count == 0 {
            return;
        }
        let max_scroll = count.saturating_sub(MAP_LIST_VISIBLE_ROWS) as i32;
        let new_scroll = (self.list_scroll as i32 + delta).clamp(0, max_scroll);
        self.list_scroll = new_scroll as usize;
        self.list_selected = self
            .list_selected
            .clamp(self.list_scroll, (self.list_scroll + MAP_LIST_VISIBLE_ROWS - 1).min(count - 1));
    }

    pub fn warning_text(&self) -> Option<&str> {
        match &self.mode {
            MapMode::ChoiceList { warning, .. } => warning.as_deref(),
            _ => None,
        }
    }

    pub fn list_choices(&self) -> Vec<MapChoice> {
        self.choices().to_vec()
    }

    pub fn list_items_for_display(&self) -> Vec<String> {
        self.choices().iter().map(|choice| choice.label.clone()).collect()
    }
}

fn draw_string(
    frame: &mut FrameBuffer,
    renderer: &mut Option<&mut TextRenderer>,
    text: &str,
    rect_design: Rect,
    color: [u8; 4],
    wrap: bool,
    scale_hint: i32,
) {
    if text.is_empty() || rect_design.width <= 0 || rect_design.height <= 0 {
        return;
    }
    let rect = scaled_rect(rect_design, frame.width, frame.height);
    if rect.width <= 0 || rect.height <= 0 {
        return;
    }
    if let Some(renderer) = renderer.as_deref_mut() {
        let scale = (scale_hint.max(1)) as f32;
        renderer.draw(
            frame,
            text,
            rect.x,
            rect.y,
            color,
            scale,
            Some(rect.width.max(1)),
            "left",
            wrap,
        );
    } else {
        let scale = scale_hint.max(1);
        let max_chars = (rect.width / (6 * scale).max(1)).max(1) as usize;
        let mut lines: Vec<String> = Vec::new();
        for line in text.lines() {
            if wrap && line.chars().count() > max_chars {
                let chars: Vec<char> = line.chars().collect();
                for chunk in chars.chunks(max_chars) {
                    lines.push(chunk.iter().collect());
                }
            } else {
                lines.push(line.to_string());
            }
        }
        for (line_index, line) in lines.iter().enumerate() {
            let y = rect.y + line_index as i32 * (8 * scale).max(7);
            if y >= rect.y + rect.height {
                break;
            }
            let clipped: String = line.chars().take(max_chars).collect();
            draw_text(frame, &clipped, rect.x, y, color, scale, 0);
        }
    }
}

fn draw_plain_button(
    frame: &mut FrameBuffer,
    renderer: &mut Option<&mut TextRenderer>,
    rect: Rect,
    label: &str,
    locked: bool,
    hovered: bool,
    pressed: bool,
) {
    draw_plain_button_state(frame, renderer, rect, label, locked, false, hovered, pressed);
}

fn draw_plain_button_state(
    frame: &mut FrameBuffer,
    renderer: &mut Option<&mut TextRenderer>,
    rect: Rect,
    label: &str,
    locked: bool,
    selected: bool,
    hovered: bool,
    pressed: bool,
) {
    let r = scaled_rect(rect, frame.width, frame.height);
    if r.width <= 0 || r.height <= 0 {
        return;
    }
    let fill = if locked {
        if pressed {
            [82, 84, 90, 240]
        } else if hovered {
            [105, 108, 116, 240]
        } else {
            [96, 99, 106, 240]
        }
    } else if selected {
        [120, 98, 44, 245]
    } else if pressed {
        [44, 66, 92, 245]
    } else if hovered {
        [72, 104, 142, 245]
    } else {
        [54, 78, 108, 240]
    };
    frame.fill_rect(r.x, r.y, r.width, r.height, fill);
    frame.draw_rect_outline(
        r,
        if locked {
            [150, 152, 160, 255]
        } else if selected {
            [255, 224, 120, 255]
        } else if hovered || pressed {
            [230, 236, 244, 255]
        } else {
            [170, 184, 202, 255]
        },
        if selected { 3 } else { 1 },
    );
    let text_rect = Rect::new(rect.x + 2, rect.y + rect.height / 2 - 8, rect.width - 4, 18);
    draw_string(
        frame,
        renderer,
        label,
        text_rect,
        if locked {
            [220, 220, 224, 255]
        } else {
            [250, 250, 255, 255]
        },
        false,
        if rect.width >= 96 && rect.height >= 32 { 2 } else { 1 },
    );
}

fn draw_plain_outline(frame: &mut FrameBuffer, rect: Rect, strong: bool) {
    let r = scaled_rect(rect, frame.width, frame.height);
    if r.width <= 0 || r.height <= 0 {
        return;
    }
    let color = if strong {
        [232, 236, 244, 255]
    } else {
        [190, 200, 214, 255]
    };
    frame.draw_rect_outline(r, color, if strong { 2 } else { 1 });
}

fn draw_image_at_rect(frame: &mut FrameBuffer, image: &Image, rect: Rect) {
    let target = scaled_rect(rect, frame.width, frame.height);
    if target.width <= 0 || target.height <= 0 {
        return;
    }
    frame.draw_image_scaled(image, target.x, target.y, target.width, target.height);
}

fn draw_image_at_own_size(
    frame: &mut FrameBuffer,
    image: &Image,
    position: [i32; 2],
) {
    let rect = Rect::new(
        position[0],
        position[1],
        image.width as i32,
        image.height as i32,
    );
    draw_image_at_rect(frame, image, rect);
}

fn draw_loaded_at_design(frame: &mut FrameBuffer, loaded: &LoadedImage) {
    if let Some(rect) = loaded.design_rect {
        draw_image_at_rect(frame, &loaded.image, rect);
    }
}

fn render_character_button(
    frame: &mut FrameBuffer,
    renderer: &mut Option<&mut TextRenderer>,
    button: &ChoiceButtonRuntime,
    rect: Rect,
    label: &str,
    hovered: bool,
    pressed: bool,
) {
    let (image, state_missing) = if pressed {
        (
            button.pressed.as_ref(),
            button.pressed.as_ref().map(|i| i.design_rect.is_none()).unwrap_or(true),
        )
    } else if hovered {
        (
            button.hover.as_ref(),
            button.hover.as_ref().map(|i| i.design_rect.is_none()).unwrap_or(true),
        )
    } else {
        (
            button.normal.as_ref(),
            button.normal.as_ref().map(|i| i.design_rect.is_none()).unwrap_or(true),
        )
    };
    if state_missing {
        draw_plain_button_state(
            frame, renderer, rect, label, false, false, hovered, pressed,
        );
    } else if let Some(image) = image {
        if let Some(design_rect) = image.design_rect {
            draw_image_at_rect(frame, &image.image, design_rect);
        } else {
            draw_plain_button_state(
                frame, renderer, rect, label, false, false, hovered, pressed,
            );
        }
    } else {
        draw_plain_button_state(
            frame, renderer, rect, label, false, false, hovered, pressed,
        );
    }
}

fn cross_fade(old: &FrameBuffer, new: &mut FrameBuffer, progress: i32) {
    if old.width != new.width || old.height != new.height || old.rgba.len() != new.rgba.len() {
        return;
    }
    let p = progress.clamp(0, 255) as u8;
    if p == 0 {
        new.rgba.copy_from_slice(&old.rgba);
        return;
    }
    if p == 255 {
        return;
    }
    for (dst, src) in new.rgba.chunks_exact_mut(4).zip(old.rgba.chunks_exact(4)) {
        let blended = crate::render::blend_transition_pixel(
            [src[0], src[1], src[2], 255],
            [dst[0], dst[1], dst[2], 255],
            i32::from(p),
        );
        dst[0] = blended[0];
        dst[1] = blended[1];
        dst[2] = blended[2];
        dst[3] = 255;
    }
}

fn fade_to_black(frame: &mut FrameBuffer, progress: i32) {
    let p = progress.clamp(0, 255) as u8;
    if p == 0 {
        return;
    }
    if p == 255 {
        for pixel in frame.rgba.chunks_exact_mut(4) {
            pixel.copy_from_slice(&[0, 0, 0, 255]);
        }
        return;
    }
    for pixel in frame.rgba.chunks_exact_mut(4) {
        let blended = crate::render::blend_transition_pixel(
            [pixel[0], pixel[1], pixel[2], 255],
            [0, 0, 0, 255],
            i32::from(p),
        );
        pixel[0] = blended[0];
        pixel[1] = blended[1];
        pixel[2] = blended[2];
        pixel[3] = 255;
    }
}

impl MapScreen {
    pub fn render(
        &mut self,
        frame: &mut FrameBuffer,
        values: &MapValues,
        mut renderer: Option<&mut TextRenderer>,
    ) -> Vec<MenuHitRegion> {
        match &self.mode {
            MapMode::Locations(runtime) => {
                let runtime = (**runtime).clone();
                self.render_locations(frame, &runtime, values, &mut renderer)
            }
            MapMode::Characters(runtime) => {
                let runtime = (**runtime).clone();
                self.render_characters(frame, &runtime, values, &mut renderer)
            }
            MapMode::ChoiceList {
                choices,
                warning,
                ..
            } => {
                let choices = choices.clone();
                let warning = warning.clone();
                self.render_choice_list(frame, &choices, warning.as_deref(), &mut renderer)
            }
        }
    }

    fn render_locations(
        &mut self,
        frame: &mut FrameBuffer,
        runtime: &LocationsRuntime,
        values: &MapValues,
        renderer: &mut Option<&mut TextRenderer>,
    ) -> Vec<MenuHitRegion> {
        // Base map picture / plain backdrop.
        frame.fill_rect(0, 0, frame.width, frame.height, [18, 26, 36, 255]);
        let base = choose_time_image(&runtime.base, values.time)
            .and_then(|entry| entry.as_ref());
        if let Some(base) = base {
            if let Some(rect) = base.design_rect {
                draw_image_at_rect(frame, &base.image, rect);
            } else {
                draw_image_at_rect(
                    frame,
                    &base.image,
                    Rect::new(0, 0, base.image.width as i32, base.image.height as i32),
                );
            }
        }

        // Day number (old-style AP digits, positions from pack).
        if values.day >= 0 {
            if let (Some(digits), Some(ones_at), Some(tens_at)) = (
                runtime.day_digits.as_ref(),
                runtime.pack.day_ones_at,
                runtime.pack.day_tens_at,
            ) {
                let n = i64::from(values.day) + 1;
                let ones = (n.rem_euclid(10)) as usize;
                if let Some(Some(image)) = digits.get(ones) {
                    draw_image_at_own_size(frame, &image.image, ones_at);
                }
                let tens = ((n / 10).rem_euclid(10)) as usize;
                if tens != 0 {
                    if let Some(Some(image)) = digits.get(tens) {
                        draw_image_at_own_size(frame, &image.image, tens_at);
                    }
                }
            }
        }

        // Locations.
        for (index, location) in runtime.locations.iter().enumerate() {
            let available = runtime.location_available(index, values);
            if !available {
                if let Some(lock) = location.lock.as_ref() {
                    draw_loaded_at_design(frame, lock);
                }
                continue;
            }
            let focused = self.focus_location == Some(index);
            let hovered = self.hovered == Some(MapHit::Location(index));
            let pressed = self.pressed == Some(MapHit::Location(index));
            let rect = location.rect;
            if pressed {
                if let Some(pressed_image) = location.pressed.as_ref() {
                    draw_loaded_at_design(frame, pressed_image);
                } else if let Some(rect) = rect {
                    draw_plain_outline(frame, rect, true);
                }
            } else if hovered || focused {
                if let Some(hover_image) = location.hover.as_ref() {
                    draw_loaded_at_design(frame, hover_image);
                } else if let Some(rect) = rect {
                    draw_plain_outline(frame, rect, true);
                }
            }
        }

        // Character markers.
        let mut same_location_count = vec![0i32; runtime.pack.locations.len()];
        for (char_index, character) in runtime.characters.iter().enumerate() {
            let Some(value) = values.characters.get(char_index) else {
                continue;
            };
            let loc = value.location;
            if loc < 0 {
                continue;
            }
            let loc_index = loc as usize;
            if loc_index >= runtime.locations.len() {
                continue;
            }
            let k = same_location_count[loc_index];
            same_location_count[loc_index] += 1;
            let Some(marker) = character.marker.as_ref() else {
                continue;
            };
            let Some(marker_at) = runtime.locations[loc_index].marker_at else {
                continue;
            };
            let pos = [
                marker_at[0] + k * runtime.pack.marker_step[0],
                marker_at[1] + k * runtime.pack.marker_step[1],
            ];
            draw_image_at_own_size(frame, &marker.image, pos);
        }

        // Location page.
        if let MapView::Location(location_index) = self.view {
            if let Some(location_runtime) = runtime.locations.get(location_index) {
                // Background: picture per time or single; else plain dimmed backdrop.
                let background = choose_time_image(&location_runtime.background, values.time)
                    .and_then(|entry| entry.as_ref());
                if let Some(background) = background {
                    if let Some(rect) = background.design_rect {
                        draw_image_at_rect(frame, &background.image, rect);
                    } else {
                        frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 120]);
                    }
                } else {
                    frame.fill_rect(0, 0, frame.width, frame.height, [0, 0, 0, 120]);
                }

                // Cards: characters then explore.
                let card_count = runtime.characters.len() + 1;
                for slot in 0..card_count {
                    let Some(card) = runtime.card_runtime(slot) else {
                        continue;
                    };
                    let available = runtime.card_available(slot, location_index, values);
                    let hovered = self.hovered == Some(MapHit::Card(slot))
                        || (available && self.focus_card == Some(slot));
                    let pressed = self.pressed == Some(MapHit::Card(slot));
                    let state_name = if !available {
                        "lock"
                    } else if pressed {
                        "pressed"
                    } else if hovered {
                        "hover"
                    } else {
                        "normal"
                    };
                    let (image, picture_name) = match (slot, state_name) {
                        (_, "lock") => (
                            card.lock.as_ref(),
                            runtime
                                .pack
                                .characters
                                .get(slot)
                                .and_then(|c| c.card.lock.as_deref())
                                .or_else(|| {
                                    (slot == runtime.explore_card_index())
                                        .then_some(runtime.pack.explore_card.lock.as_deref())
                                        .flatten()
                                }),
                        ),
                        (_, "pressed") => (
                            card.pressed.as_ref(),
                            runtime
                                .pack
                                .characters
                                .get(slot)
                                .and_then(|c| c.card.pressed.as_deref())
                                .or_else(|| {
                                    (slot == runtime.explore_card_index())
                                        .then_some(runtime.pack.explore_card.pressed.as_deref())
                                        .flatten()
                                }),
                        ),
                        (_, "hover") => (
                            card.hover.as_ref(),
                            runtime
                                .pack
                                .characters
                                .get(slot)
                                .and_then(|c| c.card.hover.as_deref())
                                .or_else(|| {
                                    (slot == runtime.explore_card_index())
                                        .then_some(runtime.pack.explore_card.hover.as_deref())
                                        .flatten()
                                }),
                        ),
                        _ => (
                            card.normal.as_ref(),
                            runtime
                                .pack
                                .characters
                                .get(slot)
                                .map(|c| c.card.normal.as_deref())
                                .or_else(|| {
                                    (slot == runtime.explore_card_index())
                                        .then_some(runtime.pack.explore_card.normal.as_deref())
                                })
                                .flatten(),
                        ),
                    };
                    if let Some(image) = image {
                        draw_loaded_at_design(frame, image);
                    } else if let Some(rect) = card.rect {
                        let fallback_name = if slot == runtime.explore_card_index() {
                            "Explore"
                        } else {
                            "Card"
                        };
                        let label = stem_label(picture_name, fallback_name);
                        draw_plain_button(
                            frame,
                            renderer,
                            rect,
                            &label,
                            !available,
                            hovered,
                            pressed,
                        );
                    }
                }

                // Badges above cards.
                for (char_index, character) in runtime.characters.iter().enumerate() {
                    if !runtime.character_card_available(char_index, location_index, values) {
                        continue;
                    }
                    let Some(event) = values.characters.get(char_index).and_then(|v| v.event)
                    else {
                        continue;
                    };
                    if event < 0 {
                        continue;
                    }
                    let Some(badge_at) = character.badge_at else {
                        continue;
                    };
                    let Some(Some(badge)) = character.badges.get(event as usize) else {
                        continue;
                    };
                    draw_image_at_own_size(frame, &badge.image, badge_at);
                }

                // Back control.
                if let Some(rect) = runtime.back.rect {
                    let hovered = self.hovered == Some(MapHit::Back);
                    let pressed = self.pressed == Some(MapHit::Back);
                    let (image, picture_name, state) = if pressed {
                        (
                            runtime.back.pressed.as_ref(),
                            runtime.pack.back.pressed.as_deref(),
                            "pressed",
                        )
                    } else if hovered {
                        (
                            runtime.back.hover.as_ref(),
                            runtime.pack.back.hover.as_deref(),
                            "hover",
                        )
                    } else {
                        (
                            runtime.back.normal.as_ref(),
                            runtime.pack.back.normal.as_deref(),
                            "normal",
                        )
                    };
                    if let Some(image) = image {
                        draw_loaded_at_design(frame, image);
                    } else {
                        let _ = state;
                        let label = stem_label(picture_name, "Back");
                        draw_plain_button(frame, renderer, rect, &label, false, hovered, pressed);
                    }
                }
            }
        }

        // Hit regions (content only; the app adds the command strip).
        let mut hits = Vec::new();
        match self.view {
            MapView::Map => {
                for index in 0..runtime.locations.len() {
                    if !runtime.location_available(index, values) {
                        continue;
                    }
                    if let Some(rect) = runtime.locations[index].rect {
                        hits.push(MenuHitRegion {
                            index: index as i32,
                            label: format!("Location {}", index),
                            rect: scaled_rect(rect, frame.width, frame.height),
                        });
                    }
                }
            }
            MapView::Location(location_index) => {
                for slot in 0..runtime.characters.len() + 1 {
                    let Some(card) = runtime.card_runtime(slot) else {
                        continue;
                    };
                    if let Some(rect) = card.rect {
                        hits.push(MenuHitRegion {
                            index: 1000 + slot as i32,
                            label: if slot == runtime.explore_card_index() {
                                "Explore".into()
                            } else {
                                format!("Card {}", slot + 1)
                            },
                            rect: scaled_rect(rect, frame.width, frame.height),
                        });
                    }
                }
                if let Some(rect) = runtime.back.rect {
                    hits.push(MenuHitRegion {
                        index: 900,
                        label: "Back".into(),
                        rect: scaled_rect(rect, frame.width, frame.height),
                    });
                }
                let _ = location_index;
            }
        }
        hits
    }

    fn render_characters(
        &mut self,
        frame: &mut FrameBuffer,
        runtime: &CharactersRuntime,
        values: &MapValues,
        renderer: &mut Option<&mut TextRenderer>,
    ) -> Vec<MenuHitRegion> {
        frame.fill_rect(0, 0, frame.width, frame.height, [18, 26, 36, 255]);
        let count = runtime.characters.len();
        if count == 0 {
            return Vec::new();
        }
        let selected = self.selected_character.min(count - 1);
        let character = &runtime.characters[selected];

        // 1. Background of the selected character.
        if let Some(background) = character.background.as_ref() {
            if let Some(rect) = background.design_rect {
                draw_image_at_rect(frame, &background.image, rect);
            }
        }

        // 2. Gauge pictures while the pointer is in the gauge area.
        if self.gauge_visible && runtime.gauge_usable(selected) {
            if let (Some(gauge), Some(char_gauge)) =
                (runtime.gauge.as_ref(), character.gauge.as_ref())
            {
                if let Some(portrait) = char_gauge.portrait.as_ref() {
                    if let Some(rect) = portrait.design_rect {
                        draw_image_at_rect(frame, &portrait.image, rect);
                    }
                }
                if let Some(panel) = char_gauge.panel.as_ref() {
                    draw_image_at_own_size(frame, &panel.image, gauge.panel_at);
                }
                if let Some(mark) = gauge.mark.as_ref() {
                    for (value_index, value) in char_gauge.values.iter().enumerate().take(2) {
                        let marks = (*value).clamp(0, 10) as usize;
                        let Some(positions) = gauge.mark_at.get(value_index) else {
                            continue;
                        };
                        for position in positions.iter().take(marks) {
                            draw_image_at_own_size(frame, &mark.image, *position);
                        }
                    }
                }
            }
        }

        // 3. Message preview of the selected character.
        if let Some(preview) = runtime.preview_image(selected, values) {
            if let Some(rect) = preview.design_rect {
                draw_image_at_rect(frame, &preview.image, rect);
            }
        }

        // 4. Confirm button or the two option buttons.
        let mut hits = Vec::new();
        match runtime.button_mode(selected, values) {
            CharacterButtons::Confirm => {
                if let Some(rect) = runtime.confirm.rect {
                    let hovered = self.hovered == Some(MapHit::CharConfirm);
                    let pressed = self.pressed == Some(MapHit::CharConfirm);
                    render_character_button(
                        frame,
                        renderer,
                        &runtime.confirm,
                        rect,
                        "OK",
                        hovered,
                        pressed,
                    );
                    hits.push(MenuHitRegion {
                        index: 3100,
                        label: "OK".into(),
                        rect: scaled_rect(rect, frame.width, frame.height),
                    });
                }
            }
            CharacterButtons::TwoOptions => {
                for index in 0..2 {
                    let Some(button) = runtime.choice_buttons.get(index) else {
                        continue;
                    };
                    let Some(rect) = button.rect else {
                        continue;
                    };
                    let hit = MapHit::CharOption(index);
                    let hovered = self.hovered == Some(hit);
                    let pressed = self.pressed == Some(hit);
                    render_character_button(
                        frame,
                        renderer,
                        button,
                        rect,
                        if index == 0 { "1" } else { "2" },
                        hovered,
                        pressed,
                    );
                    hits.push(MenuHitRegion {
                        index: 3101 + index as i32,
                        label: format!("Option {}", index + 1),
                        rect: scaled_rect(rect, frame.width, frame.height),
                    });
                }
            }
            CharacterButtons::None => {}
        }

        // 5. Character tabs, drawn in list order.
        for index in 0..count {
            let char_rt = &runtime.characters[index];
            let tab = &char_rt.button;
            let locked = runtime.is_locked(index, values);
            let is_selected = index == selected;
            let hovered = !locked
                && !is_selected
                && self.hovered == Some(MapHit::CharTab(index));
            let pressed = !locked
                && !is_selected
                && self.pressed == Some(MapHit::CharTab(index));
            let image = if locked {
                tab.locked.as_ref()
            } else if is_selected {
                tab.selected.as_ref()
            } else if pressed {
                tab.pressed.as_ref()
            } else if hovered {
                tab.hover.as_ref()
            } else {
                tab.normal.as_ref()
            };
            let rect = tab.rect;
            if let Some(rect) = rect {
                if let Some(image) = image.filter(|image| image.design_rect.is_some()) {
                    draw_loaded_at_design(frame, image);
                } else if image.is_none() {
                    draw_plain_button_state(
                        frame,
                        renderer,
                        rect,
                        &format!("{}", index + 1),
                        locked,
                        is_selected,
                        hovered,
                        pressed,
                    );
                } else if let Some(image) = image {
                    // A loaded image without a quad: draw at its own size in
                    // the control rectangle.
                    draw_image_at_rect(frame, &image.image, rect);
                }
                hits.push(MenuHitRegion {
                    index: 3000 + index as i32,
                    label: format!("Character {}", index + 1),
                    rect: scaled_rect(rect, frame.width, frame.height),
                });
            }
        }
        hits
    }

    fn render_choice_list(
        &mut self,
        frame: &mut FrameBuffer,
        choices: &[MapChoice],
        warning: Option<&str>,
        renderer: &mut Option<&mut TextRenderer>,
    ) -> Vec<MenuHitRegion> {
        frame.fill_rect(0, 0, frame.width, frame.height, [20, 26, 36, 255]);
        let panel = scaled_rect(MAP_LIST_PANEL, frame.width, frame.height);
        frame.fill_rect(panel.x, panel.y, panel.width, panel.height, [28, 36, 48, 240]);
        frame.draw_rect_outline(panel, [170, 186, 206, 255], 1);
        if let Some(warning) = warning {
            draw_string(
                frame,
                renderer,
                warning,
                Rect::new(180, 100, 920, 72),
                [255, 238, 180, 255],
                true,
                2,
            );
        }
        let mut hits = Vec::new();
        let visible = MAP_LIST_VISIBLE_ROWS.min(choices.len().saturating_sub(self.list_scroll));
        for visible_index in 0..visible {
            let list_index = self.list_scroll + visible_index;
            let Some(choice) = choices.get(list_index) else {
                continue;
            };
            let row = Rect::new(
                180,
                MAP_LIST_TOP + visible_index as i32 * MAP_LIST_ROW_HEIGHT,
                920,
                MAP_LIST_ROW_HEIGHT - 4,
            );
            let r = scaled_rect(row, frame.width, frame.height);
            let selected = list_index == self.list_selected;
            let hovered = self.hovered == Some(MapHit::ListRow(list_index));
            if selected || hovered {
                frame.fill_rect(
                    r.x,
                    r.y,
                    r.width,
                    r.height,
                    if selected {
                        [66, 92, 126, 235]
                    } else {
                        [46, 62, 84, 220]
                    },
                );
            }
            frame.draw_rect_outline(
                r,
                if selected || hovered {
                    [220, 230, 244, 255]
                } else {
                    [90, 104, 122, 255]
                },
                1,
            );
            draw_string(
                frame,
                renderer,
                &choice.label,
                Rect::new(row.x + 10, row.y + 5, row.width - 20, row.height - 6),
                [248, 248, 255, 255],
                false,
                2,
            );
            hits.push(MenuHitRegion {
                index: 2000 + list_index as i32,
                label: choice.label.clone(),
                rect: r,
            });
        }
        hits
    }

    pub fn apply_opening_fade(&mut self, frame: &mut FrameBuffer, previous: Option<&FrameBuffer>) {
        if self.phase == MapPhase::Opening {
            if let Some(previous) = previous {
                cross_fade(previous, frame, self.progress);
            } else {
                fade_to_black(frame, 255 - self.progress);
            }
        } else if self.phase == MapPhase::Closing {
            fade_to_black(frame, self.progress);
        }
    }
}


