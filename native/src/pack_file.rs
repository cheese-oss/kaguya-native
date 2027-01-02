//! One pack file for a game: the root keys every reader knows, and the title
//! and selection data a UI pack carries for the other two roles.

use serde_json::{Map, Value};

use crate::selection::SelectionPack;
use crate::title::TitlePack;
use crate::variables::MAX_PACK_VARIABLE_INDEX;

/// Root keys known to every reader in every role. `backlog`, `layout`,
/// `five_card` and `five_cards` are player sections beyond the common list.
pub const KNOWN_ROOT_KEYS: &[&str] = &[
    "schema_version",
    "engine_family",
    "variables",
    "ui_label_overlay",
    "selection",
    "assets",
    "display_labels",
    "bgm_ref",
    "title",
    "name_dialog",
    "gallery",
    "music",
    "save_load",
    "save_load_config",
    "map",
    "page_screen",
    "backlog",
    "layout",
    "five_card",
    "five_cards",
];

/// Entries of the shared `variables` object that some reader takes.
pub const KNOWN_VARIABLE_KEYS: &[&str] = &[
    "replay",
    "likability",
    "result",
    "time",
    "date",
    "month",
    "appearance_flag",
    "branch_cards",
    "extra_card_event_type",
    "direct_card_event_types",
    "explore_event_type",
    "layout",
];

/// The warning a reader records for an unknown root key.
pub fn unknown_key_warning(key: &str) -> String {
    format!("{key}: unknown key ignored")
}

/// Record a warning for each root key nothing knows and return those keys.
pub fn note_unknown_root_keys(
    root: &Map<String, Value>,
    warnings: &mut Vec<String>,
) -> Vec<String> {
    let unknown: Vec<String> = root
        .keys()
        .filter(|key| !KNOWN_ROOT_KEYS.contains(&key.as_str()))
        .cloned()
        .collect();
    warnings.extend(unknown.iter().map(|key| unknown_key_warning(key)));
    unknown
}

/// Parse one variable entry: an index from 0 to 511 or, when legacy integers
/// are allowed, a plain integer in that range.
///
/// A variable is named by `{"index": n}` with an integer `n` from 0 to 511.
/// Other members (notably `name`) are ignored. A missing entry, `null`, or an
/// object without a non-null `index` is a missing entry (`Ok(None)`). When
/// `allow_legacy_integer` is true, a plain integer from 0 to 511 is also
/// accepted.
pub fn parse_variable_entry_value(
    value: &Value,
    path: &str,
    allow_legacy_integer: bool,
) -> std::result::Result<Option<i32>, String> {
    fn parse_index(value: &Value, path: &str) -> std::result::Result<i32, String> {
        let Some(index) = value.as_i64() else {
            return Err(format!(
                "{path} must be an integer from 0 to {MAX_PACK_VARIABLE_INDEX}"
            ));
        };
        if index < 0 {
            return Err(format!(
                "{path} must be an integer from 0 to {MAX_PACK_VARIABLE_INDEX}"
            ));
        }
        if index > i64::from(MAX_PACK_VARIABLE_INDEX) {
            return Err(format!(
                "{path} index {index} exceeds maximum supported variable index {MAX_PACK_VARIABLE_INDEX}"
            ));
        }
        Ok(index as i32)
    }
    match value {
        Value::Null => Ok(None),
        Value::Object(obj) => match obj.get("index") {
            None | Some(Value::Null) => Ok(None),
            Some(index_value) => {
                parse_index(index_value, &format!("{path}.index")).map(Some)
            }
        },
        Value::Number(_) if allow_legacy_integer => parse_index(value, path).map(Some),
        Value::Number(_) => Err(format!("{path} must be an object with an index field")),
        _ => Err(if allow_legacy_integer {
            format!(
                "{path} must be an integer from 0 to {MAX_PACK_VARIABLE_INDEX} or an object with an index field"
            )
        } else {
            format!("{path} must be an object with an index field")
        }),
    }
}

/// Parse `variables.replay` of a pack root. `variables.replay` accepts the
/// legacy plain integer form as well as `{"index": n}`.
pub fn parse_replay_variable(
    root: &Map<String, Value>,
) -> std::result::Result<Option<i32>, String> {
    let Some(variables) = root.get("variables") else {
        return Ok(None);
    };
    if variables.is_null() {
        return Ok(None);
    }
    let Some(obj) = variables.as_object() else {
        return Err("variables must be a JSON object".into());
    };
    match obj.get("replay") {
        None | Some(Value::Null) => Ok(None),
        Some(value) => parse_variable_entry_value(value, "variables.replay", true),
    }
}

/// `variables.replay` when it is a usable variable number.
pub fn replay_variable_of(root: &Map<String, Value>) -> Option<i32> {
    parse_replay_variable(root).ok().flatten()
}

fn copy_keys(root: &Map<String, Value>, keys: &[&str]) -> Map<String, Value> {
    keys.iter()
        .filter_map(|key| root.get(*key).map(|v| (key.to_string(), v.clone())))
        .collect()
}

fn present(root: &Map<String, Value>, key: &str) -> bool {
    root.get(key).is_some_and(|value| !value.is_null())
}

/// The title data of a UI pack, when it has `title` or `name_dialog`.
pub fn title_data(root: &Map<String, Value>) -> Option<Result<TitlePack, String>> {
    if !present(root, "title") && !present(root, "name_dialog") {
        return None;
    }
    let replay_variable = match parse_replay_variable(root) {
        Ok(value) => value,
        Err(error) => return Some(Err(error)),
    };
    let mut own = copy_keys(
        root,
        &["schema_version", "title", "name_dialog", "ui_label_overlay"],
    );
    if let Some(family) = root.get("engine_family").filter(|v| v.is_string()) {
        own.insert("engine_family".into(), family.clone());
    }
    Some(TitlePack::from_value(&Value::Object(own)).map(move |mut pack| {
        pack.replay_variable = replay_variable;
        pack
    }))
}

/// The selection data of a UI pack, when it has `selection`, `assets` or
/// `five_card` (or its alias `five_cards`).
pub fn selection_data(root: &Map<String, Value>) -> Option<Result<SelectionPack, String>> {
    let supplies = ["selection", "assets", "five_card", "five_cards"];
    if !supplies.iter().any(|key| present(root, key)) {
        return None;
    }
    let mut own = copy_keys(
        root,
        &[
            "schema_version",
            "variables",
            "assets",
            "display_labels",
            "bgm_ref",
            "selection",
            "ui_label_overlay",
            "layout",
            "five_card",
            "five_cards",
        ],
    );
    if let Some(family) = root.get("engine_family").filter(|v| v.is_string()) {
        own.insert("engine_family".into(), family.clone());
    }
    Some(SelectionPack::from_value(&Value::Object(own)).map(|mut pack| {
        // `selection` may also hold a whole nested selection pack; its
        // command-strip art fills what the root leaves unnamed.
        if let Some(nested) = root
            .get("selection")
            .and_then(|value| SelectionPack::from_value(value).ok())
        {
            let strip = &mut pack.assets.command_strip;
            for (key, token) in nested.assets.command_strip.state_tokens {
                strip.state_tokens.entry(key).or_insert(token);
            }
            if strip.underlay.is_none() {
                strip.underlay = nested.assets.command_strip.underlay;
            }
            for (role, states) in nested.assets.command_strip.buttons {
                let target = strip.buttons.entry(role).or_default();
                for (state, selector) in states {
                    target.entry(state).or_insert(selector);
                }
            }
        }
        pack
    }))
}
