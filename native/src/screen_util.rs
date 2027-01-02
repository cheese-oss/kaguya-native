//! Diagnostic and JSON-field helpers shared by the screen modules.

use serde_json::{Map, Value};

use crate::binary::Diagnostic;

pub(crate) fn push_diag(
    diagnostics: &mut Vec<Diagnostic>,
    level: &str,
    code: &str,
    message: impl Into<String>,
) {
    diagnostics.push(Diagnostic::new(level, code, message.into(), None));
}

pub(crate) fn warn_diag(code: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new("warning", code, message.into(), None)
}

pub(crate) fn info_diag(code: &str, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new("info", code, message.into(), None)
}

pub(crate) fn as_object<'a>(
    value: &'a Value,
    path: &str,
) -> std::result::Result<&'a Map<String, Value>, String> {
    value
        .as_object()
        .ok_or_else(|| format!("{path} must be a JSON object"))
}

/// A string field that must be a string, null or absent. Empty means absent.
pub(crate) fn optional_string_field(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
) -> std::result::Result<Option<String>, String> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => Ok(if s.is_empty() { None } else { Some(s.clone()) }),
        Some(_) => Err(format!("{path}.{key} must be a string")),
    }
}

/// Like [`optional_string_field`], but a wrong type only warns.
pub(crate) fn opt_string(
    obj: &Map<String, Value>,
    key: &str,
    path: &str,
    warnings: &mut Vec<String>,
) -> Option<String> {
    match obj.get(key) {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) if s.is_empty() => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => {
            warnings.push(format!("{path}.{key}: must be a string; ignored"));
            None
        }
    }
}

/// Warn about each key not in `allowed`. An empty `path` is the top level.
pub(crate) fn warn_unknown_keys(
    obj: &Map<String, Value>,
    allowed: &[&str],
    path: &str,
    warnings: &mut Vec<String>,
) {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            let prefix = if path.is_empty() {
                String::new()
            } else {
                format!("{path}.")
            };
            warnings.push(format!("{prefix}{key}: unknown key ignored"));
        }
    }
}

/// Map structured UI-pack warning strings (`code: message`) carrying one of
/// the documented player diagnostic codes to that code instead of wrapping
/// every pack warning as a generic `*.pack_warning`.
pub(crate) fn pack_warning_diagnostic(
    warning: &str,
    fallback_code: &str,
    prefix: &str,
) -> Diagnostic {
    const STRUCTURED_CODES: [&str; 8] = [
        "gallery.detail_layout_invalid",
        "music.play_icon_rect_invalid",
        "music.row_states_invalid",
        "music.row_states_empty",
        "music.track_invalid",
        "title.state_rect_invalid",
        "title.name_template_invalid",
        "title.name_template_control_ignored",
    ];
    const EXTRA_TITLE_CODES: [&str; 4] = [
        "title.name_limit_invalid",
        "title.name_mask_default",
        "title.name_default_missing",
        "title.name_default_source_unknown",
    ];
    for code in STRUCTURED_CODES.into_iter().chain(EXTRA_TITLE_CODES) {
        let marker = format!("{code}:");
        if let Some(rest) = warning.strip_prefix(&marker) {
            return Diagnostic::new("warning", code, rest.trim().to_string(), None);
        }
        if warning == code {
            return Diagnostic::new("warning", code, code.to_string(), None);
        }
    }
    Diagnostic::new(
        "warning",
        fallback_code,
        format!("{prefix}: {warning}"),
        None,
    )
}
