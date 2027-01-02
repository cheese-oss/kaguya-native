//! Reading saved states and settings written by earlier versions of this
//! program, which used other names for a few members. This is the only place
//! that knows about them. An old member is recognised by the ending of its key
//! or by the members of its object; an old screen key by parts of its text.
//! Everything is renamed to the current name before it is read.

use serde_json::{Map, Value};

/// A saved runtime state with current names. Current states pass unchanged.
pub(crate) fn upgrade_state(state: &Value) -> Value {
    let mut state = state.clone();
    let Some(root) = state.as_object_mut() else {
        return state;
    };
    // The layer group number of each scene layer.
    if let Some(layers) = root.get_mut("layer_state").and_then(Value::as_object_mut) {
        for record in layers.values_mut().filter_map(Value::as_object_mut) {
            rename_by_ending(record, "_map", "layer_group");
        }
    }
    // Voices started by the voice instruction.
    if let Some(audio) = root.get_mut("audio_state").and_then(Value::as_object_mut) {
        rename_by_ending(audio, "_voices", "script_voices");
    }
    // What the current message and choice menu remember about variables.
    if let Some(text) = root.get_mut("current_text").and_then(Value::as_object_mut) {
        rename_by_ending(text, "_point", "resume_position");
    }
    for key in ["current_menu", "last_menu"] {
        if let Some(menu) = root.get_mut(key).and_then(Value::as_object_mut) {
            rename_by_ending(menu, "_result", "call_result");
        }
    }
    if let Some(runtime) = root.get_mut("runtime").and_then(Value::as_object_mut) {
        upgrade_names(runtime);
        upgrade_selection_menu(runtime);
    }
    state
}

/// The main character's names, in saved states and in the settings file.
pub(crate) fn upgrade_names(object: &mut Map<String, Value>) {
    rename_by_ending(object, "_first_name", "given_name");
    rename_by_ending(object, "_last_name", "family_name");
}

/// Members that the selection screen's state has had in every version. Later
/// versions added more; each of those has a default when it is read.
const SELECTION_MENU_MEMBERS: [&str; 4] = ["state", "entered", "exit_prompt_active", "queued"];

fn upgrade_selection_menu(runtime: &mut Map<String, Value>) {
    let found = runtime.iter().find_map(|(key, value)| {
        let members = value.as_object()?;
        SELECTION_MENU_MEMBERS
            .iter()
            .all(|member| members.contains_key(*member))
            .then(|| key.clone())
    });
    let Some(mut menu) = found.and_then(|key| runtime.remove(&key)) else {
        return;
    };
    if let Some(queued) = menu.get_mut("queued").and_then(Value::as_array_mut) {
        *queued = queued
            .iter()
            .filter_map(Value::as_str)
            .filter_map(current_screen_key)
            .map(Value::from)
            .collect();
    }
    runtime.insert("selection_menu".into(), menu);
}

/// The current key of a queued screen, or `None` for one that is not known.
fn current_screen_key(stored: &str) -> Option<&'static str> {
    const CURRENT: [&str; 8] = [
        "save screen",
        "load screen",
        "after load",
        "quick save",
        "quick load",
        "settings screen",
        "return to title",
        "likability screen",
    ];
    if let Some(key) = CURRENT.into_iter().find(|key| *key == stored) {
        return Some(key);
    }
    let parts = |start: &str, end: &str| stored.starts_with(start) && stored.ends_with(end);
    [
        ("セーブ", "", "save screen"),
        ("ロード", "処理", "after load"),
        ("ロード", "", "load screen"),
        ("クイック", "セーブ", "quick save"),
        ("クイック", "ロード", "quick load"),
        ("設定", "", "settings screen"),
        ("タイトル", "へ", "return to title"),
        ("好感度", "", "likability screen"),
    ]
    .into_iter()
    .find_map(|(start, end, key)| parts(start, end).then_some(key))
}

/// Rename the member whose key has `ending` to `current`. A member already
/// under the current name wins.
fn rename_by_ending(object: &mut Map<String, Value>, ending: &str, current: &str) {
    let old = object
        .keys()
        .find(|key| key.as_str() != current && key.ends_with(ending))
        .cloned();
    if let Some(value) = old.and_then(|key| object.remove(&key)) {
        object.entry(current).or_insert(value);
    }
}
