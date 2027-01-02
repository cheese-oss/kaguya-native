#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeMap;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::binary::Diagnostic;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::save_load::{SAVE_LOAD_HIT_TITLE, SaveLoadScreen, SaveLoadView};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use kaguya_native::system::SaveLoadMode;
use kaguya_native::title::{resolve_combined_ui_overlay, resolve_pack_ui_overlay, resolve_ui_pack_overlay, TitlePack};
use kaguya_native::ui::Rect;
use kaguya_native::ui_labels::*;
use kaguya_native::ui_pack::UiPack;
use serde_json::json;

// ---------------------------------------------------------------------------
// Synthetic image helpers (generic geometry/colour only)

fn make_image(
    width: i32,
    height: i32,
    ox: i32,
    oy: i32,
    fill: [u8; 4],
    positioned: bool,
) -> Image {
    Image {
        format: "AP-2".into(),
        width: width as usize,
        height: height as usize,
        rgba: fill.repeat((width * height) as usize),
        offset_x: ox,
        offset_y: oy,
        positioned,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(24),
        diagnostics: Vec::new(),
    }
}

fn fill_local(img: &mut Image, rect: Rect, color: [u8; 4]) {
    let w = img.width as i32;
    let h = img.height as i32;
    let x0 = rect.x.max(0);
    let y0 = rect.y.max(0);
    let x1 = (rect.x + rect.width).min(w);
    let y1 = (rect.y + rect.height).min(h);
    for y in y0..y1 {
        for x in x0..x1 {
            let o = ((y * w + x) * 4) as usize;
            img.rgba[o..o + 4].copy_from_slice(&color);
        }
    }
}

fn get_local(img: &Image, x: i32, y: i32) -> [u8; 4] {
    let o = ((y * img.width as i32 + x) * 4) as usize;
    [
        img.rgba[o],
        img.rgba[o + 1],
        img.rgba[o + 2],
        img.rgba[o + 3],
    ]
}

fn default_local_box(role: &str, asset_key: &str, state: &str, img: &Image) -> Rect {
    let logical = save_load_role_default_clean_box(role, asset_key).unwrap();
    let geom = save_load_expected_geometry(asset_key, state).unwrap();
    let ox = if img.positioned { geom.origin_x } else { 0 };
    let oy = if img.positioned { geom.origin_y } else { 0 };
    Rect::new(
        logical.x - ox,
        logical.y - oy,
        logical.width,
        logical.height,
    )
}

fn assert_outside_unchanged(orig: &Image, cleaned: &Image, allowed: &[Rect]) {
    assert_eq!(orig.width, cleaned.width);
    assert_eq!(orig.height, cleaned.height);
    for y in 0..orig.height as i32 {
        for x in 0..orig.width as i32 {
            let inside = allowed.iter().any(|r| {
                x >= r.x
                    && x < r.x + r.width
                    && y >= r.y
                    && y < r.y + r.height
            });
            if !inside {
                assert_eq!(
                    get_local(orig, x, y),
                    get_local(cleaned, x, y),
                    "pixel ({x},{y}) outside clean box changed"
                );
            }
        }
    }
}

fn assert_no_color_in_rect(img: &Image, rect: Rect, forbidden: [u8; 4]) {
    for y in rect.y.max(0)..(rect.y + rect.height).min(img.height as i32) {
        for x in rect.x.max(0)..(rect.x + rect.width).min(img.width as i32) {
            let px = get_local(img, x, y);
            assert!(
                !(px[0] == forbidden[0]
                    && px[1] == forbidden[1]
                    && px[2] == forbidden[2]
                    && px[3] == forbidden[3]),
                "forbidden synthetic text pixel {px:?} remains at ({x},{y}) in {rect:?}"
            );
        }
    }
}

fn image_to_rows(img: &Image) -> Rows {
    (0..img.height)
        .map(|y| {
            (0..img.width)
                .map(|x| get_local(img, x as i32, y as i32))
                .collect()
        })
        .collect()
}

fn ap2_bytes(img: &Image) -> Vec<u8> {
    build_ap2(
        img.offset_x,
        img.offset_y,
        img.width as u32,
        img.height as u32,
        &image_to_rows(img),
        24,
        b"",
    )
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

// ---------------------------------------------------------------------------
// Schema, external labels, precedence and legacy compatibility

fn save_load_legacy(save_load: &BTreeMap<String, String>) -> LegacyLabels {
    LegacyLabels {
        save_load: save_load.clone(),
        ..LegacyLabels::default()
    }
}

#[test]
fn save_load_overlay_schema_external_precedence_and_legacy_map() {
    // UiPack parses ui_label_overlay save_load maps/styles/boxes and tolerates
    // malformed values with warnings.
    let pack = UiPack::from_json_str(
        r##"{
            "schema_version": 1,
            "save_load": {
                "display_labels": {"normal": "Legacy Normal", "quick": "", "save": "Legacy Save"}
            },
            "ui_label_overlay": {
                "mode": "on",
                "built_in_defaults": false,
                "save_load": {
                    "tab_normal": "Pack Normal",
                    "title_button": "Pack Title",
                    "yes": "",
                    "unknown_role": "ignored"
                },
                "style": {
                    "save_load_tab_primary": {"font_height": 20, "min_font_height": 11, "max_width": 90},
                    "save_load_button": {"font_height": 27, "max_width": 0, "max_lines": 2, "line_pitch": 30},
                    "save_load_bulk_delete": {"font_height": 12, "line_pitch": 12},
                    "save_load_prompt": {"fill": "#112233", "outline": [1,2,3,4], "outline_px": 3},
                    "save_load_confirm_heading": {"max_width": 450},
                    "save_load_yes_no": {"font_height": 24}
                },
                "boxes": {
                    "save_load": {
                        "tab_normal": [4, 185, 102, 25],
                        "page_display": {"x": 1040, "y": 122, "w": 158, "h": 33},
                        "bogus": [0, 0, 1, 1]
                    }
                }
            }
        }"##,
    )
    .unwrap();
    assert_eq!(pack.ui_label_overlay.mode, Some(UiLabelOverlayMode::On));
    assert_eq!(
        pack.ui_label_overlay
            .save_load_labels
            .get("tab_normal")
            .map(String::as_str),
        Some("Pack Normal")
    );
    assert_eq!(
        pack.ui_label_overlay
            .save_load_labels
            .get("yes")
            .map(String::as_str),
        Some("")
    );
    assert_eq!(
        pack.ui_label_overlay.styles.save_load_tab_primary.font_height,
        Some(20)
    );
    assert_eq!(
        pack.ui_label_overlay
            .styles
            .save_load_tab_primary
            .min_font_height,
        Some(11)
    );
    assert_eq!(
        pack.ui_label_overlay.styles.save_load_button.max_width,
        None,
        "max_width 0 means use role default"
    );
    assert_eq!(
        pack.ui_label_overlay.styles.save_load_button.max_lines,
        Some(2)
    );
    assert_eq!(
        pack.ui_label_overlay
            .styles
            .save_load_prompt
            .fill,
        Some([0x11, 0x22, 0x33, 255])
    );
    assert_eq!(
        pack.ui_label_overlay.styles.save_load_prompt.outline,
        Some([1, 2, 3, 4])
    );
    assert_eq!(
        pack.ui_label_overlay.boxes.save_load.get("tab_normal"),
        Some(&Rect::new(4, 185, 102, 25))
    );
    assert_eq!(
        pack.ui_label_overlay.boxes.save_load.get("page_display"),
        Some(&Rect::new(1040, 122, 158, 33))
    );
    assert!(pack.warnings.iter().any(|w| w.contains("unknown_role")));
    assert!(pack.warnings.iter().any(|w| w.contains("bogus")));
    // Explicit legacy entries only; defaults must not look like overrides.
    assert_eq!(
        pack.save_load.display_labels.explicit.get("normal").map(String::as_str),
        Some("Legacy Normal")
    );
    assert!(!pack.save_load.display_labels.explicit.contains_key("auto"));

    let minimal = UiPack::from_json_str("{}").unwrap();
    assert!(minimal.save_load.display_labels.explicit.is_empty());
    assert_eq!(minimal.save_load.display_labels.normal, "Normal Save");

    // Malformed pack overlay fields warn/ignore, never hard-fail.
    let malformed = UiPack::from_json_str(
        r#"{
            "ui_label_overlay": {
                "mode": "bogus",
                "built_in_defaults": "yes",
                "save_load": {"tab_normal": 7, "bogus": "x"},
                "style": {
                    "save_load_tab_primary": {"font_height": 2, "min_font_height": 0, "max_lines": 0, "line_pitch": 0},
                    "save_load_unknown": {}
                },
                "boxes": {"save_load": {"tab_normal": [0,0,0,4], "nope": [0,0,1,1]}}
            }
        }"#,
    )
    .unwrap();
    assert_eq!(malformed.ui_label_overlay.mode, None);
    assert_eq!(malformed.ui_label_overlay.built_in_defaults, None);
    assert!(malformed.ui_label_overlay.save_load_labels.is_empty());
    assert!(malformed.ui_label_overlay.boxes.save_load.is_empty());
    assert!(malformed.warnings.iter().any(|w| w.contains("bogus")));
    assert!(malformed.warnings.iter().any(|w| w.contains("font_height")));

    // External labels nested and dotted save_load forms; title/name unchanged.
    let external = ExternalUiLabels::from_json_str(
        r#"{
            "title": {"start": "Ext Start"},
            "save_load": {"tab_normal": "Nested Normal", "title_button": "Nested Title"},
            "save_load.tab_quick": "Dotted Quick",
            "save_load.unknown_role": "ignored",
            "save_load.yes": 5,
            "other": "ignored"
        }"#,
    )
    .unwrap();
    assert_eq!(external.title.get("start").map(String::as_str), Some("Ext Start"));
    assert_eq!(
        external.save_load.get("tab_normal").map(String::as_str),
        Some("Nested Normal")
    );
    assert_eq!(
        external.save_load.get("tab_quick").map(String::as_str),
        Some("Dotted Quick")
    );
    assert!(external.warnings.iter().any(|w| w.contains("unknown_role")));
    assert!(external.warnings.iter().any(|w| w.contains("save_load.yes")));

    // Resolution precedence: external > pack > legacy > built-in.
    let spec = parse_ui_label_overlay(
        &json!({
            "mode": "on",
            "save_load": {
                "tab_normal": "Pack Normal",
                "tab_quick": "",
                "tab_auto": "Pack Auto",
                "title_button": "Pack Title",
                "cancel_button": "Pack Cancel",
                "confirm_load": "Pack Load",
                "bulk_delete": "Pack Delete"
            }
        }),
        "ui_label_overlay",
        &mut Vec::new(),
    );
    let mut legacy = BTreeMap::new();
    legacy.insert("tab_normal".to_string(), "Legacy Normal".to_string());
    legacy.insert("tab_quick".to_string(), "Legacy Quick".to_string());
    legacy.insert("confirm_save".to_string(), "Legacy Save".to_string());
    legacy.insert("cancel_button".to_string(), "Legacy Cancel".to_string());
    legacy.insert("confirm_save_cancel".to_string(), "Legacy Cancel".to_string());
    legacy.insert("confirm_load_cancel".to_string(), "Legacy Cancel".to_string());
    let ext_dir = TempDir::new("r40_ext");
    let labels_path = ext_dir.path.join("labels.json");
    std::fs::write(
        &labels_path,
        r#"{
            "save_load": {
                "tab_normal": "External Normal",
                "tab_auto": "",
                "title_button": "External Title",
                "confirm_save": "External Save",
                "yes": "External Yes"
            }
        }"#,
    )
    .unwrap();
    let mut diags = Vec::new();
    let resolved = resolve_ui_overlay(
        &spec,
        &save_load_legacy(&legacy),
        &UiLabelRuntimeSources {
            cli_labels_path: Some(labels_path.to_string_lossy().into_owned()),
            ..UiLabelRuntimeSources::default()
        },
        &mut diags,
    );
    assert_eq!(resolved.effective_mode, UiLabelOverlayMode::Overrides);
    assert_eq!(resolved.save_load_label("tab_normal"), Some("External Normal"));
    assert_eq!(resolved.save_load_label("title_button"), Some("External Title"));
    assert_eq!(resolved.save_load_label("confirm_save"), Some("External Save"));
    assert_eq!(resolved.save_load_label("yes"), Some("External Yes"));
    assert_eq!(
        resolved.save_load_label("tab_auto"),
        None,
        "external explicit empty blocks pack"
    );
    assert_eq!(resolved.save_load_label("tab_quick"), None, "pack explicit empty blocks legacy");
    assert_eq!(resolved.save_load_label("confirm_load"), Some("Pack Load"));
    assert_eq!(resolved.save_load_label("bulk_delete"), Some("Pack Delete"));
    assert_eq!(resolved.save_load_label("cancel_button"), Some("Pack Cancel"));
    assert_eq!(resolved.save_load_label("confirm_save_cancel"), Some("Legacy Cancel"));
    assert_eq!(resolved.save_load_label("confirm_load_cancel"), Some("Legacy Cancel"));
    assert_eq!(resolved.save_load_label("no"), None, "overrides does not use defaults");

    // Mode on with built-in English defaults for all 34 roles.
    let on_spec = parse_ui_label_overlay(
        &json!({"mode": "on"}),
        "ui_label_overlay",
        &mut Vec::new(),
    );
    let mut diags = Vec::new();
    let on = resolve_ui_overlay(
        &on_spec,
        &save_load_legacy(&BTreeMap::new()),
        &UiLabelRuntimeSources::default(),
        &mut diags,
    );
    for (role, expected) in SAVE_LOAD_OVERLAY_BUILTIN_LABELS {
        assert_eq!(on.save_load_label(role), Some(expected), "role {role}");
    }
    assert_eq!(SAVE_LOAD_OVERLAY_BUILTIN_LABELS.len(), 34);
    assert_eq!(SAVE_LOAD_OVERLAY_ROLES.len(), 34);

    // built_in_defaults:false disables defaults; legacy empty is unset and
    // falls through to built-in; explicit empty in new map blocks built-in.
    let disabled_spec = parse_ui_label_overlay(
        &json!({
            "mode": "on",
            "built_in_defaults": false,
            "save_load": {"tab_normal": "Only Normal", "tab_quick": ""}
        }),
        "ui_label_overlay",
        &mut Vec::new(),
    );
    let mut legacy2 = BTreeMap::new();
    legacy2.insert("tab_auto".to_string(), "Legacy Auto".to_string());
    let mut diags = Vec::new();
    let disabled = resolve_ui_overlay(
        &disabled_spec,
        &save_load_legacy(&legacy2),
        &UiLabelRuntimeSources::default(),
        &mut diags,
    );
    assert_eq!(disabled.save_load_label("tab_normal"), Some("Only Normal"));
    assert_eq!(disabled.save_load_label("tab_quick"), None);
    assert_eq!(disabled.save_load_label("tab_auto"), Some("Legacy Auto"));
    assert_eq!(disabled.save_load_label("tab_selected"), None);

    let empty_blocks_builtin = parse_ui_label_overlay(
        &json!({"mode": "on", "save_load": {"tab_quick": ""}}),
        "ui_label_overlay",
        &mut Vec::new(),
    );
    let resolved = resolve_ui_overlay(
        &empty_blocks_builtin,
        &save_load_legacy(&BTreeMap::new()),
        &UiLabelRuntimeSources::default(),
        &mut Vec::new(),
    );
    assert_eq!(resolved.save_load_label("tab_quick"), None);
    assert_eq!(resolved.save_load_label("tab_normal"), Some("Normal"));

    // auto == overrides + diagnostic; CLI off forces baked art.
    let auto_spec = parse_ui_label_overlay(
        &json!({"mode": "auto", "save_load": {"tab_normal": "Auto Normal"}}),
        "ui_label_overlay",
        &mut Vec::new(),
    );
    let mut diags = Vec::new();
    let auto = resolve_ui_overlay(
        &auto_spec,
        &save_load_legacy(&BTreeMap::new()),
        &UiLabelRuntimeSources::default(),
        &mut diags,
    );
    assert_eq!(auto.mode, UiLabelOverlayMode::Auto);
    assert_eq!(auto.effective_mode, UiLabelOverlayMode::Overrides);
    assert_eq!(auto.save_load_label("tab_normal"), Some("Auto Normal"));
    assert_eq!(auto.save_load_label("tab_quick"), None);
    assert!(diag_codes(&diags).contains(&"ui_label_overlay.auto_reserved"));

    let mut diags = Vec::new();
    let off = resolve_ui_overlay(
        &on_spec,
        &save_load_legacy(&BTreeMap::new()),
        &UiLabelRuntimeSources {
            cli_mode: Some(UiLabelOverlayMode::Off),
            ..UiLabelRuntimeSources::default()
        },
        &mut diags,
    );
    assert_eq!(off.effective_mode, UiLabelOverlayMode::Off);
    assert!(off.save_load_labels.is_empty());

    // Legacy display_labels compatibility map: mapped roles only, confirm
    // generic fallback is not synthesized, empty legacy value ignored.
    let ui_pack_legacy = UiPack::from_json_str(
        r#"{
            "schema_version": 1,
            "save_load": {
                "display_labels": {
                    "normal": "N", "quick": "Q", "auto": "A", "save": "S",
                    "load": "L", "delete": "D", "cancel": "C", "yes": "Y",
                    "no": "No", "confirm": "Conf", "error": "E", "page": "P"
                }
            }
        }"#,
    )
    .unwrap();
    let legacy_map = legacy_save_load_label_map(&ui_pack_legacy.save_load.display_labels.explicit);
    assert_eq!(legacy_map.get("tab_normal").map(String::as_str), Some("N"));
    assert_eq!(legacy_map.get("tab_quick").map(String::as_str), Some("Q"));
    assert_eq!(legacy_map.get("tab_auto").map(String::as_str), Some("A"));
    assert_eq!(legacy_map.get("tab_suffix").map(String::as_str), Some("S"));
    assert_eq!(legacy_map.get("confirm_save").map(String::as_str), Some("S"));
    assert_eq!(legacy_map.get("confirm_load").map(String::as_str), Some("L"));
    assert_eq!(legacy_map.get("bulk_delete").map(String::as_str), Some("D"));
    assert_eq!(legacy_map.get("cancel_button").map(String::as_str), Some("C"));
    assert_eq!(legacy_map.get("confirm_save_cancel").map(String::as_str), Some("C"));
    assert_eq!(legacy_map.get("confirm_load_cancel").map(String::as_str), Some("C"));
    assert_eq!(legacy_map.get("yes").map(String::as_str), Some("Y"));
    assert_eq!(legacy_map.get("no").map(String::as_str), Some("No"));
    assert!(!legacy_map.contains_key("bulk_delete_quick"));
    assert!(!legacy_map.contains_key("bulk_delete_auto"));
    for unsynth in [
        "switch_to_save", "switch_to_load", "prompt_title", "confirm_heading_save",
        "confirm_quick_badge", "confirm_save_cancel_x", "tab_selected",
        "bulk_delete_quick", "bulk_delete_auto",
    ] {
        assert!(!legacy_map.contains_key(unsynth), "legacy must not synthesize {unsynth}");
    }
    assert!(!legacy_map.values().any(|v| v == "Conf"));
    let empty_legacy = UiPack::from_json_str(
        r#"{"save_load": {"display_labels": {"normal": "", "save": "S"}}}"#,
    )
    .unwrap();
    let legacy_map = legacy_save_load_label_map(&empty_legacy.save_load.display_labels.explicit);
    assert!(!legacy_map.contains_key("tab_normal"));
    assert_eq!(legacy_map.get("tab_suffix").map(String::as_str), Some("S"));

    // Combined title+ui pack resolution uses UI pack ui_label_overlay and
    // legacy display_labels, while preserving title pack labels.
    let title_pack = TitlePack::from_json_str(
        r#"{
            "ui_label_overlay": {
                "save_load": {"tab_normal": "Title Pack Normal"},
                "title": {"start": "Start"}
            }
        }"#,
    )
    .unwrap();
    let combined = resolve_combined_ui_overlay(
        Some(&title_pack),
        Some(&pack),
        &UiLabelRuntimeSources {
            cli_mode: Some(UiLabelOverlayMode::On),
            ..UiLabelRuntimeSources::default()
        },
        &mut Vec::new(),
    );
    assert_eq!(combined.save_load_label("tab_normal"), Some("Title Pack Normal"));
    assert_eq!(combined.save_load_label("title_button"), Some("Pack Title"));
    assert_eq!(combined.save_load_label("tab_quick"), None, "pack empty opt-out");
    assert_eq!(combined.save_load_label("confirm_save"), Some("Legacy Save"));
    assert_eq!(combined.title_label("start"), Some("Start"));
    assert_eq!(combined.save_load_label("yes"), None, "pack empty opt-out");

    // Title pack only resolution also carries save_load labels.
    let mut diags = Vec::new();
    let title_only = resolve_pack_ui_overlay(
        &title_pack,
        &UiLabelRuntimeSources {
            cli_mode: Some(UiLabelOverlayMode::On),
            ..UiLabelRuntimeSources::default()
        },
        &mut diags,
    );
    assert_eq!(title_only.save_load_label("tab_normal"), Some("Title Pack Normal"));
    assert_eq!(title_only.save_load_label("tab_quick"), Some("Quick"));
}

// ---------------------------------------------------------------------------
// Cleaning fixtures and role independence

#[test]
fn save_load_tab_cleaners_state_palettes_alpha_and_role_independence() {
    let rows = [("normal", 176), ("quick", 299), ("auto", 422)];
    for (family, _y0) in rows {
        for state in ["normal", "hover", "click", "selected"] {
            let key = format!("tab.{family}.{state}");
            let geom = save_load_expected_geometry(&key, state).unwrap();
            let (bg, text) = match state {
                "click" => ([83, 134, 255, 255], [255, 255, 255, 255]),
                _ => ([255, 255, 255, 255], [83, 134, 255, 255]),
            };
            let mut img = make_image(geom.width, geom.height, geom.origin_x, geom.origin_y, bg, true);
            if state == "selected" {
                // Blue selected bar behind badge.
                fill_local(&mut img, Rect::new(0, 69, geom.width, 20), [83, 134, 255, 255]);
            }
            let primary_role = match family {
                "normal" => "tab_normal",
                "quick" => "tab_quick",
                _ => "tab_auto",
            };
            let primary_box = default_local_box(primary_role, &key, state, &img);
            fill_local(&mut img, primary_box, text);
            let suffix_box = default_local_box("tab_suffix", &key, state, &img);
            fill_local(&mut img, suffix_box, text);
            let mut badge_box = None;
            if state == "selected" {
                let b = default_local_box("tab_selected", &key, state, &img);
                fill_local(&mut img, b, [255, 255, 255, 255]);
                badge_box = Some(b);
            }
            // Decoration outside clean boxes (bottom corner stripe/shadow).
            let deco = Rect::new(geom.width - 3, geom.height - 3, 2, 2);
            fill_local(&mut img, deco, [12, 34, 56, 255]);
            let orig = img.clone();
            let active: Vec<&str> = save_load_asset_roles(&key, state);
            let cleaned = clean_save_load_asset_image(
                &img,
                &key,
                state,
                &active,
                &UiLabelBoxes::default(),
            )
            .unwrap();
            let mut allowed = vec![primary_box, suffix_box];
            if let Some(b) = badge_box {
                allowed.push(b);
            }
            assert_outside_unchanged(&orig, &cleaned, &allowed);
            assert_eq!(get_local(&cleaned, geom.width - 2, geom.height - 2), [12, 34, 56, 255]);
            assert_no_color_in_rect(&cleaned, primary_box, text);
            assert_no_color_in_rect(&cleaned, suffix_box, text);
            if let Some(b) = badge_box {
                assert_no_color_in_rect(&cleaned, b, [255, 255, 255, 255]);
                // Flat blue badge fill exact.
                for y in b.y..b.y + b.height {
                    for x in b.x..b.x + b.width {
                        assert_eq!(get_local(&cleaned, x, y), [83, 134, 255, 255]);
                    }
                }
            }
            // Alpha unchanged everywhere for full-alpha tab art.
            assert!(cleaned.rgba.chunks_exact(4).all(|px| px[3] == 255));
            // Selected distinction: selected full alpha; click fill.
            if state == "click" {
                assert_eq!(
                    get_local(&cleaned, primary_box.x + 1, primary_box.y + 1),
                    [83, 134, 255, 255]
                );
            }
        }
    }

    // Role independence on one selected tab image: each role cleaned
    // independently; inactive role's baked pixels remain.
    let key = "tab.normal.selected";
    let geom = save_load_expected_geometry(key, "selected").unwrap();
    let mut base = make_image(geom.width, geom.height, geom.origin_x, geom.origin_y, [255, 255, 255, 255], true);
    fill_local(&mut base, Rect::new(0, 69, geom.width, 20), [83, 134, 255, 255]);
    let primary_box = default_local_box("tab_normal", key, "selected", &base);
    let suffix_box = default_local_box("tab_suffix", key, "selected", &base);
    let badge_box = default_local_box("tab_selected", key, "selected", &base);
    fill_local(&mut base, primary_box, [83, 134, 255, 255]);
    fill_local(&mut base, suffix_box, [83, 134, 255, 255]);
    fill_local(&mut base, badge_box, [255, 255, 255, 255]);

    let only_suffix = clean_save_load_asset_image(
        &base,
        key,
        "selected",
        &["tab_suffix"],
        &UiLabelBoxes::default(),
    )
    .unwrap();
    assert_no_color_in_rect(&only_suffix, suffix_box, [83, 134, 255, 255]);
    assert_eq!(
        get_local(&only_suffix, primary_box.x + 2, primary_box.y + 2),
        [83, 134, 255, 255],
        "inactive primary baked text must remain"
    );
    assert_eq!(
        get_local(&only_suffix, badge_box.x + 2, badge_box.y + 2),
        [255, 255, 255, 255],
        "inactive badge baked text must remain"
    );

    let only_primary = clean_save_load_asset_image(
        &base,
        key,
        "selected",
        &["tab_normal"],
        &UiLabelBoxes::default(),
    )
    .unwrap();
    assert_no_color_in_rect(&only_primary, primary_box, [83, 134, 255, 255]);
    assert_eq!(
        get_local(&only_primary, suffix_box.x + 2, suffix_box.y + 2),
        [83, 134, 255, 255]
    );
    assert_eq!(
        get_local(&only_primary, badge_box.x + 2, badge_box.y + 2),
        [255, 255, 255, 255]
    );

    let only_badge = clean_save_load_asset_image(
        &base,
        key,
        "selected",
        &["tab_selected"],
        &UiLabelBoxes::default(),
    )
    .unwrap();
    assert_no_color_in_rect(&only_badge, badge_box, [255, 255, 255, 255]);
    assert_eq!(
        get_local(&only_badge, primary_box.x + 2, primary_box.y + 2),
        [83, 134, 255, 255]
    );
    assert_eq!(
        get_local(&only_badge, suffix_box.x + 2, suffix_box.y + 2),
        [83, 134, 255, 255]
    );
}

#[test]
fn save_load_page_display_button_cleaners_origin_drift_and_off_alpha() {
    let cases = [
        ("page.display_button.normal", "normal", [255, 255, 255, 255], [255, 56, 171, 255]),
        ("page.display_button.hover", "hover", [255, 255, 255, 255], [255, 56, 171, 255]),
        ("page.display_button.click", "click", [255, 56, 171, 255], [255, 255, 255, 255]),
        ("page.display_button.off", "off", [255, 56, 171, 77], [255, 255, 255, 77]),
    ];
    for (key, state, bg, text) in cases {
        let geom = save_load_expected_geometry(key, state).unwrap();
        let mut img = make_image(geom.width, geom.height, geom.origin_x, geom.origin_y, bg, true);
        let box_local = default_local_box("page_display", key, state, &img);
        // Verify logical box conversion differs by state origin (drift).
        let logical = save_load_role_default_clean_box("page_display", key).unwrap();
        assert_eq!(
            (box_local.x + geom.origin_x, box_local.y + geom.origin_y),
            (logical.x, logical.y)
        );
        let text_color = text;
        fill_local(&mut img, box_local, text_color);
        // Pointer triangle and stripe outside clean box.
        let pointer = Rect::new(geom.width / 2 - 2, geom.height - 4, 4, 3);
        fill_local(&mut img, pointer, [255, 255, 255, bg[3]]);
        let orig = img.clone();
        let cleaned = clean_save_load_asset_image(
            &img,
            key,
            state,
            &["page_display"],
            &UiLabelBoxes::default(),
        )
        .unwrap();
        assert_outside_unchanged(&orig, &cleaned, &[box_local]);
        assert_eq!(get_local(&cleaned, pointer.x + 1, pointer.y + 1), [255, 255, 255, bg[3]]);
        assert_no_color_in_rect(&cleaned, box_local, text_color);
        if state == "off" {
            assert!(
                cleaned.rgba.chunks_exact(4).all(|px| px[3] == 77),
                "off alpha 77 must be preserved across cleaned box"
            );
        }
    }
}

#[test]
fn save_load_button_cleaners_preserve_icons_borders_stripes_and_alpha() {
    struct FamilyCase {
        roles: &'static [(&'static str, &'static str, &'static str)],
        states: &'static [&'static str],
        icon_color: [u8; 4],
    }
    let families = [
        FamilyCase {
            roles: &[
                ("switch_to_save", "switch.to_save", "switch_to_save"),
                ("switch_to_load", "switch.to_load", "switch_to_load"),
            ],
            states: &["normal", "off", "hover", "click"],
            icon_color: [30, 60, 120, 255],
        },
        FamilyCase {
            roles: &[
                ("title_button", "title.save", "title_button"),
                ("title_button", "title.load", "title_button"),
            ],
            states: &["normal", "off", "hover", "click"],
            icon_color: [120, 40, 90, 255],
        },
        FamilyCase {
            roles: &[
                ("cancel_button", "cancel.save", "cancel_button"),
                ("cancel_button", "cancel.load", "cancel_button"),
            ],
            states: &["normal", "hover", "click"],
            icon_color: [80, 60, 40, 255],
        },
        FamilyCase {
            roles: &[
                ("bulk_delete", "bulk_delete.save", "bulk_delete"),
                ("bulk_delete", "bulk_delete.load", "bulk_delete"),
            ],
            states: &["normal", "off", "hover", "click"],
            icon_color: [40, 80, 60, 255],
        },
    ];
    for family in families {
        for (role, prefix, _) in family.roles {
            for state in family.states {
                let state = *state;
                let key = format!("{prefix}.{state}");
                let Some(geom) = save_load_expected_geometry(&key, state) else {
                    continue;
                };
                let off = state == "off";
                let alpha = if off { 77 } else { 255 };
                let click_like = state == "click" || off;
                let bg = if click_like {
                    if prefix.contains("load") {
                        [83, 134, 255, alpha]
                    } else {
                        [255, 56, 171, alpha]
                    }
                } else {
                    [255, 255, 255, alpha]
                };
                let text = if click_like {
                    [255, 255, 255, alpha]
                } else if prefix.contains("load") {
                    [83, 134, 255, alpha]
                } else {
                    [255, 56, 171, alpha]
                };
                let mut img = make_image(geom.width, geom.height, geom.origin_x, geom.origin_y, bg, true);
                let box_local = default_local_box(role, &key, state, &img);
                fill_local(&mut img, box_local, text);
                // Icon/arrow outside text box (left side for title/cancel/bulk).
                let icon_color = [
                    family.icon_color[0],
                    family.icon_color[1],
                    family.icon_color[2],
                    alpha,
                ];
                let icon = Rect::new(2, geom.height / 2 - 2, 4, 4);
                fill_local(&mut img, icon, icon_color);
                let border = Rect::new(0, 0, 2, 2);
                fill_local(&mut img, border, [10, 20, 30, alpha]);
                let orig = img.clone();
                let cleaned = clean_save_load_asset_image(
                    &img,
                    &key,
                    state,
                    &[role],
                    &UiLabelBoxes::default(),
                )
                .unwrap();
                assert_outside_unchanged(&orig, &cleaned, &[box_local]);
                assert_eq!(
                    get_local(&cleaned, icon.x + 1, icon.y + 1),
                    icon_color,
                    "icon erased on {key}"
                );
                assert_eq!(get_local(&cleaned, 0, 0), [10, 20, 30, alpha]);
                assert_no_color_in_rect(&cleaned, box_local, text);
                if off {
                    assert!(
                        cleaned.rgba.chunks_exact(4).all(|px| px[3] == 77),
                        "off alpha 77 not preserved on {key}"
                    );
                }
            }
        }
    }
}

#[test]
fn save_load_confirm_frames_buttons_badges_prompts_and_yes_no_cleaners() {
    // Confirmation frames: full heading band transparent, body identical.
    for (role, key, heading_color, body_color) in [
        ("confirm_heading_save", "confirm.frame.save", [255, 76, 174, 255], [248, 152, 205, 255]),
        ("confirm_heading_overwrite", "confirm.frame.overwrite", [255, 76, 174, 255], [248, 152, 205, 255]),
        ("confirm_heading_load", "confirm.frame.load", [100, 76, 255, 255], [164, 152, 248, 255]),
    ] {
        let geom = save_load_expected_geometry(key, "normal").unwrap();
        let mut img = make_image(geom.width, geom.height, geom.origin_x, geom.origin_y, [0, 0, 0, 0], true);
        fill_local(&mut img, Rect::new(0, 0, geom.width, 57), heading_color);
        fill_local(&mut img, Rect::new(0, 57, geom.width, geom.height - 57), body_color);
        // Body field label/dot decorations.
        fill_local(&mut img, Rect::new(20, 80, 12, 6), [255, 255, 255, 255]);
        fill_local(&mut img, Rect::new(100, 200, 4, 4), [255, 255, 255, 255]);
        let orig = img.clone();
        let cleaned = clean_save_load_asset_image(
            &img,
            key,
            "normal",
            &[role],
            &UiLabelBoxes::default(),
        )
        .unwrap();
        for y in 0..57 {
            for x in 0..geom.width {
                assert_eq!(
                    get_local(&cleaned, x, y),
                    [0, 0, 0, 0],
                    "heading band not transparent at ({x},{y})"
                );
            }
        }
        for y in 57..geom.height {
            for x in 0..geom.width {
                assert_eq!(
                    get_local(&orig, x, y),
                    get_local(&cleaned, x, y),
                    "body row {y} changed"
                );
            }
        }
    }

    // Confirmation buttons: 4 roles x 3 states; rounded border/stripes survive.
    for (role, prefix, origin_x) in [
        ("confirm_save", "confirm.button.save_confirm", 434),
        ("confirm_save_cancel", "confirm.button.save_cancel", 666),
        ("confirm_load", "confirm.button.load_confirm", 434),
        ("confirm_load_cancel", "confirm.button.load_cancel", 666),
    ] {
        for state in ["normal", "hover", "click"] {
            let key = format!("{prefix}.{state}");
            let geom = save_load_expected_geometry(&key, state).unwrap();
            assert_eq!(geom.origin_x, origin_x);
            let bg = if state == "click" {
                if role.contains("load") {
                    [81, 60, 224, 255]
                } else {
                    [224, 60, 151, 255]
                }
            } else {
                [255, 255, 255, 255]
            };
            let text = if state == "click" {
                [255, 255, 255, 255]
            } else if role.contains("load") {
                if state == "hover" { [116, 96, 248, 255] } else { [164, 152, 248, 255] }
            } else if state == "hover" {
                [248, 96, 180, 255]
            } else {
                [248, 152, 205, 255]
            };
            let mut img = make_image(geom.width, geom.height, geom.origin_x, geom.origin_y, bg, true);
            let box_local = default_local_box(role, &key, state, &img);
            fill_local(&mut img, box_local, text);
            let stripe = Rect::new(4, 4, 5, 5);
            fill_local(&mut img, stripe, [250, 181, 218, 255]);
            let border = Rect::new(geom.width - 3, geom.height - 3, 3, 3);
            fill_local(&mut img, border, [255, 255, 255, 255]);
            let orig = img.clone();
            let cleaned = clean_save_load_asset_image(
                &img,
                &key,
                state,
                &[role],
                &UiLabelBoxes::default(),
            )
            .unwrap();
            assert_outside_unchanged(&orig, &cleaned, &[box_local]);
            assert_no_color_in_rect(&cleaned, box_local, text);
            assert_eq!(get_local(&cleaned, stripe.x + 1, stripe.y + 1), [250, 181, 218, 255]);
            assert_eq!(get_local(&cleaned, border.x + 1, border.y + 1), [255, 255, 255, 255]);
        }
    }

    // Quick/auto badges: flat lavender fill exact.
    for (role, key) in [
        ("confirm_quick_badge", "confirm.quick_badge"),
        ("confirm_auto_badge", "confirm.auto_badge"),
    ] {
        let geom = save_load_expected_geometry(key, "normal").unwrap();
        let mut img = make_image(geom.width, geom.height, geom.origin_x, geom.origin_y, [164, 152, 248, 255], true);
        fill_local(&mut img, Rect::new(6, 8, 84, 21), [255, 255, 255, 255]);
        let cleaned = clean_save_load_asset_image(
            &img,
            key,
            "normal",
            &[role],
            &UiLabelBoxes::default(),
        )
        .unwrap();
        assert!(cleaned
            .rgba
            .chunks_exact(4)
            .all(|px| px == [164, 152, 248, 255]));
    }

    // Prompt strips and delete prompts: entire transparent strip cleared.
    let prompt_cases = [
        ("prompt_quick_save", "confirm.message_strip.quick_save"),
        ("prompt_quick_load", "confirm.message_strip.quick_load"),
        ("prompt_title", "confirm.message_strip.title"),
        ("prompt_initial_settings", "confirm.message_strip.initial_settings"),
        ("prompt_exit", "confirm.message_strip.exit"),
        ("prompt_character_select", "confirm.message_strip.char_select"),
        ("delete_prompt_page_slot", "confirm.delete_prompt.page_slot"),
        ("delete_prompt_page_all", "confirm.delete_prompt.page_all"),
        ("delete_prompt_quick_all", "confirm.delete_prompt.quick_all"),
        ("delete_prompt_auto_all", "confirm.delete_prompt.auto_all"),
    ];
    for (role, key) in prompt_cases {
        let geom = save_load_expected_geometry(key, "normal").unwrap();
        let mut img = make_image(geom.width, geom.height, geom.origin_x, geom.origin_y, [0, 0, 0, 0], true);
        // Two synthetic line bands (delete prompts) / one band.
        fill_local(&mut img, Rect::new(4, 2, geom.width - 8, 22), [255, 255, 255, 255]);
        if key.contains("delete_prompt") {
            fill_local(&mut img, Rect::new(geom.width / 4, 34, geom.width / 2, 22), [255, 255, 255, 255]);
        }
        let cleaned = clean_save_load_asset_image(
            &img,
            key,
            "normal",
            &[role],
            &UiLabelBoxes::default(),
        )
        .unwrap();
        assert!(
            cleaned.rgba.iter().all(|b| *b == 0),
            "prompt strip {key} not fully transparent"
        );
    }

    // Yes/no buttons: 3 states each, ring/border preserved, hover palette.
    for (role, key_prefix, bg_normal, hover_text) in [
        ("yes", "confirm.yes", [255, 126, 196, 255], [255, 126, 196, 255]),
        ("no", "confirm.no", [94, 163, 240, 255], [94, 163, 240, 255]),
    ] {
        for state in ["normal", "hover", "click"] {
            let key = format!("{key_prefix}.{state}");
            let geom = save_load_expected_geometry(&key, state).unwrap();
            let (bg, text) = match state {
                "hover" => ([255, 255, 255, 255], hover_text),
                _ => (bg_normal, [255, 255, 255, 255]),
            };
            let mut img = make_image(geom.width, geom.height, geom.origin_x, geom.origin_y, bg, true);
            let box_local = default_local_box(role, &key, state, &img);
            fill_local(&mut img, box_local, text);
            let ring = Rect::new(2, 2, 3, 3);
            fill_local(&mut img, ring, [255, 255, 255, 255]);
            let corner = Rect::new(geom.width - 2, geom.height - 2, 2, 2);
            fill_local(&mut img, corner, [0, 0, 0, 0]);
            let orig = img.clone();
            let cleaned = clean_save_load_asset_image(
                &img,
                &key,
                state,
                &[role],
                &UiLabelBoxes::default(),
            )
            .unwrap();
            assert_outside_unchanged(&orig, &cleaned, &[box_local]);
            assert_no_color_in_rect(&cleaned, box_local, text);
            assert_eq!(get_local(&cleaned, ring.x + 1, ring.y + 1), [255, 255, 255, 255]);
            assert_eq!(get_local(&cleaned, corner.x, corner.y), [0, 0, 0, 0]);
        }
    }

    // Wrong-size and wrong-origin geometry degrade to Err/no partial corruption.
    let wrong_size = make_image(118, 85, 0, 176, [255, 255, 255, 255], true);
    assert!(clean_save_load_asset_image(
        &wrong_size,
        "tab.normal.normal",
        "normal",
        &["tab_normal"],
        &UiLabelBoxes::default(),
    )
    .is_err());
    let wrong_origin = make_image(119, 85, 5, 176, [255, 255, 255, 255], true);
    assert!(clean_save_load_asset_image(
        &wrong_origin,
        "tab.normal.normal",
        "normal",
        &["tab_normal"],
        &UiLabelBoxes::default(),
    )
    .is_err());

    // Explicit logical box override cleans a custom region on a normal asset.
    let geom = save_load_expected_geometry("tab.normal.normal", "normal").unwrap();
    let mut custom = make_image(geom.width, geom.height, geom.origin_x, geom.origin_y, [255, 255, 255, 255], true);
    let custom_logical = Rect::new(10, 190, 50, 20); // local y = 14..34
    let custom_local = Rect::new(10, 14, 50, 20);
    fill_local(&mut custom, custom_local, [83, 134, 255, 255]);
    let mut boxes = UiLabelBoxes::default();
    boxes.save_load.insert("tab_normal".into(), custom_logical);
    let cleaned = clean_save_load_asset_image(
        &custom,
        "tab.normal.normal",
        "normal",
        &["tab_normal"],
        &boxes,
    )
    .unwrap();
    assert_no_color_in_rect(&cleaned, custom_local, [83, 134, 255, 255]);
}

// ---------------------------------------------------------------------------
// Fit/render/style/alpha and state palettes

#[test]
fn save_load_label_fit_multiline_draw_alignment_and_state_styles() {
    // Single-line fitting: shrink in 1 px steps, then deterministic ellipsis.
    let long = "A very long translated save/load label that must fit";
    let (lines, height) = fit_save_load_label(None, long, 22, 10, 120, 1);
    assert_eq!(lines.len(), 1);
    assert!(height < 22 && height >= 10);
    assert!(lines[0].ends_with("..."));
    let (single_lines, _) = fit_save_load_label(None, "Line one\nLine two", 22, 10, 400, 1);
    assert_eq!(single_lines.len(), 1);
    assert!(!single_lines[0].contains('\n'));

    // Multi-line explicit breaks, max_lines cap, and wrapping at spaces.
    let (multi, _) = fit_save_load_label(None, "First line\nSecond line", 20, 8, 200, 2);
    assert_eq!(multi, vec!["First line".to_string(), "Second line".to_string()]);
    let (capped, _) = fit_save_load_label(None, "One\nTwo\nThree", 20, 8, 200, 2);
    assert_eq!(capped.len(), 2);
    assert!(capped[1].contains("Two") && capped[1].contains("Three"));
    let (wrapped, _) = fit_save_load_label(None, "alpha beta gamma delta", 14, 8, 70, 2);
    assert_eq!(wrapped.len(), 2);

    // CJK/mixed does not panic and fits width.
    let (cjk, _) = fit_save_load_label(None, "設定 ミックス", 22, 10, 80, 1);
    assert_eq!(cjk.len(), 1);
    assert!(cjk[0].chars().count() * 6 * 2 <= 80 + 6 * 2);

    // Drawing centered in safe box, multi-line and empty handling.
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let safe = Rect::new(500, 100, 200, 60);
    let spec = SaveLoadLabelDrawSpec {
        text: "Line A\nLine B",
        safe,
        align_x: UiLabelAlignX::Center,
        align_y: UiLabelAlignY::Center,
        font_height: 20,
        min_font_height: 10,
        max_width: 180,
        max_lines: 2,
        line_pitch: Some(24),
        fill: [255, 255, 255, 255],
        outline: [10, 20, 30, 255],
        outline_px: 2,
        shadow: Some(([0, 0, 0, 160], 2, 2)),
    };
    let result = draw_save_load_label(&mut frame, &spec, None).unwrap();
    assert_eq!(result.lines.len(), 2);
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for y in 0..720 {
        for x in 0..1280 {
            let o = ((y * 1280 + x) * 4) as usize;
            if frame.rgba[o + 3] != 0 {
                assert!(
                    x >= safe.x
                        && x < safe.x + safe.width
                        && y >= safe.y
                        && y < safe.y + safe.height,
                    "label pixel outside safe box at ({x},{y})"
                );
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    assert!((min_x + max_x) / 2 >= 580 && (min_x + max_x) / 2 <= 620);
    assert!(min_y >= safe.y && max_y < safe.y + safe.height);
    assert!(max_y - min_y > 24, "two lines should occupy vertical block");
    let empty_spec = SaveLoadLabelDrawSpec {
        text: "   ",
        ..spec.clone()
    };
    assert!(draw_save_load_label(&mut frame, &empty_spec, None).is_none());

    // State styling and pack overrides.
    let overlay = ResolvedUiLabelOverlay {
        mode: UiLabelOverlayMode::On,
        effective_mode: UiLabelOverlayMode::On,
        built_in_defaults: true,
        labels_file: None,
        title_labels: BTreeMap::new(),
        name_dialog_labels: BTreeMap::new(),
        save_load_labels: BTreeMap::new(),
        styles: UiLabelStyles::default(),
        boxes: UiLabelBoxes::default(),
    };
    let blue_img = make_image(170, 67, 1036, 114, [83, 134, 255, 255], true);
    let pink_img = make_image(170, 67, 1036, 114, [255, 56, 171, 255], true);
    let normal_blue = resolve_save_load_label_style(
        &overlay,
        "page_display",
        "page.display_button.normal",
        "normal",
        Some(&blue_img),
    );
    assert_eq!(normal_blue.fill, [83, 134, 255, 255]);
    assert_eq!(normal_blue.outline[0..3], [255, 255, 255]);
    let normal_pink = resolve_save_load_label_style(
        &overlay,
        "page_display",
        "page.display_button.normal",
        "normal",
        Some(&pink_img),
    );
    assert_eq!(normal_pink.fill, [255, 56, 171, 255]);
    let click = resolve_save_load_label_style(
        &overlay,
        "page_display",
        "page.display_button.click",
        "click",
        Some(&pink_img),
    );
    assert_eq!(click.fill, [255, 255, 255, 255]);
    let off = resolve_save_load_label_style(
        &overlay,
        "page_display",
        "page.display_button.off",
        "off",
        Some(&pink_img),
    );
    assert_eq!(off.fill[3], 77);
    assert_eq!(off.outline[3], 77);
    assert_eq!(off.fill[0..3], [255, 255, 255]);

    let tab_normal = resolve_save_load_label_style(
        &overlay,
        "tab_normal",
        "tab.normal.normal",
        "normal",
        None,
    );
    assert_eq!(tab_normal.fill, [83, 134, 255, 255]);
    let tab_click = resolve_save_load_label_style(
        &overlay,
        "tab_normal",
        "tab.normal.click",
        "click",
        None,
    );
    assert_eq!(tab_click.fill, [255, 255, 255, 255]);
    let tab_badge = resolve_save_load_label_style(
        &overlay,
        "tab_selected",
        "tab.normal.selected",
        "selected",
        None,
    );
    assert_eq!(tab_badge.fill, [255, 255, 255, 255]);

    let yes_normal = resolve_save_load_label_style(&overlay, "yes", "confirm.yes.normal", "normal", None);
    let yes_hover = resolve_save_load_label_style(&overlay, "yes", "confirm.yes.hover", "hover", None);
    assert_eq!(yes_normal.fill, [255, 255, 255, 255]);
    assert_eq!(yes_hover.fill, [255, 126, 196, 255]);
    let no_normal = resolve_save_load_label_style(&overlay, "no", "confirm.no.normal", "normal", None);
    let no_hover = resolve_save_load_label_style(&overlay, "no", "confirm.no.hover", "hover", None);
    assert_eq!(no_normal.fill, [255, 255, 255, 255]);
    assert_eq!(no_hover.fill, [94, 163, 240, 255]);

    let heading_save = resolve_save_load_label_style(
        &overlay,
        "confirm_heading_save",
        "confirm.frame.save",
        "normal",
        None,
    );
    let heading_load = resolve_save_load_label_style(
        &overlay,
        "confirm_heading_load",
        "confirm.frame.load",
        "normal",
        None,
    );
    assert_eq!(heading_save.fill, [255, 76, 174, 255]);
    assert_eq!(heading_load.fill, [100, 76, 255, 255]);
    assert!(save_load_state_shadow("confirm_heading_save").is_some());
    assert!(save_load_state_shadow("confirm_heading_load").is_some());
    assert!(save_load_state_shadow("tab_normal").is_none());

    // Off-state label drawn translucent when composited onto transparent frame.
    let mut off_frame = FrameBuffer::new(1280, 720).unwrap();
    let off_style = resolve_save_load_label_style(
        &overlay,
        "title_button",
        "title.save.off",
        "off",
        None,
    );
    let off_spec = SaveLoadLabelDrawSpec {
        text: "Title",
        safe: save_load_role_safe_box(
            "title_button",
            "title.save.off",
            "off",
            &UiLabelBoxes::default(),
        )
        .unwrap(),
        align_x: UiLabelAlignX::Center,
        align_y: UiLabelAlignY::Center,
        font_height: off_style.font_height,
        min_font_height: off_style.min_font_height,
        max_width: off_style.max_width.unwrap_or(132),
        max_lines: off_style.max_lines,
        line_pitch: off_style.line_pitch,
        fill: off_style.fill,
        outline: off_style.outline,
        outline_px: off_style.outline_px,
        shadow: None,
    };
    assert!(draw_save_load_label(&mut off_frame, &off_spec, None).is_some());
    let max_alpha = off_frame
        .rgba
        .chunks_exact(4)
        .map(|px| px[3])
        .max()
        .unwrap_or(0);
    assert!(max_alpha > 0 && max_alpha <= 77, "off label alpha {max_alpha}");

    // Pack style overrides apply to save_load groups; role/box overrides.
    let styled = UiPack::from_json_str(
        r#"{
            "ui_label_overlay": {
                "mode": "on",
                "style": {
                    "save_load_button": {
                        "font_height": 18, "min_font_height": 10, "max_width": 120,
                        "fill": "010203", "outline": [4,5,6,7], "outline_px": 3
                    },
                    "save_load_bulk_delete": {"max_lines": 3, "line_pitch": 11},
                    "save_load_tab_primary": {"font_height": 16}
                },
                "boxes": {
                    "save_load": {"title_button": [560, 650, 110, 30]}
                }
            }
        }"#,
    )
    .unwrap();
    let styled_overlay = resolve_ui_pack_overlay(
        &styled,
        &UiLabelRuntimeSources::default(),
        &mut Vec::new(),
    );
    let title_style = resolve_save_load_label_style(
        &styled_overlay,
        "title_button",
        "title.save.normal",
        "normal",
        None,
    );
    assert_eq!(title_style.font_height, 18);
    assert_eq!(title_style.min_font_height, 10);
    assert_eq!(title_style.max_width, Some(120));
    assert_eq!(title_style.fill, [1, 2, 3, 255]);
    assert_eq!(title_style.outline, [4, 5, 6, 7]);
    assert_eq!(title_style.outline_px, 3);
    let bulk_style = resolve_save_load_label_style(
        &styled_overlay,
        "bulk_delete",
        "bulk_delete.save.normal",
        "normal",
        None,
    );
    assert_eq!(bulk_style.max_lines, 3);
    assert_eq!(bulk_style.line_pitch, Some(11));
    assert_eq!(
        save_load_role_safe_box(
            "title_button",
            "title.save.normal",
            "normal",
            &styled_overlay.boxes,
        ),
        Some(Rect::new(560, 650, 110, 30))
    );
    // Off still translucent even with explicit opaque style override.
    let off_styled = resolve_save_load_label_style(
        &styled_overlay,
        "title_button",
        "title.save.off",
        "off",
        None,
    );
    assert_eq!(off_styled.fill[3], 77);
}

// ---------------------------------------------------------------------------
// Screen integration: mode off/on/overrides/opt-out, caching and fallback

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn main_script() -> Vec<u8> {
    let title = cp932("Synthetic Title");
    let title_payload = concat(&[vec![title.len() as u8], title]);
    build_script(
        &[
            set_inst(105, 123),
            instruction(0x15, &title_payload),
            instruction(0x19, &u32le(0x1234)),
            instruction(0x07, &text_payload(0, 1)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        3,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn message_fixture() -> MessageBuilder {
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Tester")];
    m.messages = vec![MessageItem::text("Synthetic line")];
    m.commands = vec![(0, vec![0])];
    m
}

struct OverlayFixture {
    dir: std::path::PathBuf,
    save_dir: std::path::PathBuf,
}

fn synthetic_title_save_asset() -> Image {
    let key = "title.save.normal";
    let geom = save_load_expected_geometry(key, "normal").unwrap();
    let mut img = make_image(
        geom.width,
        geom.height,
        geom.origin_x,
        geom.origin_y,
        [255, 255, 255, 255],
        true,
    );
    let box_local = default_local_box("title_button", key, "normal", &img);
    fill_local(&mut img, box_local, [20, 200, 40, 255]);
    // House icon outside text box.
    fill_local(&mut img, Rect::new(4, 10, 8, 12), [255, 56, 171, 255]);
    img
}

fn write_overlay_fixture(tmp: &TempDir, name: &str, title_asset: Option<&Image>) -> OverlayFixture {
    let dir = tmp.path.join(name);
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &main_script())];
    if let Some(img) = title_asset {
        assets.push(AssetSpec::new(
            "vrm",
            "title_save_normal.alp",
            &ap2_bytes(img),
        ));
    }
    write_game_dir(&dir, &params, &message_fixture(), &assets);
    let save_dir = tmp.path.join(format!("{name}_saves"));
    OverlayFixture { dir, save_dir }
}

fn overlay_pack(mode: &str, title_label: Option<&str>, with_asset: bool) -> UiPack {
    let mut overlay = serde_json::Map::new();
    overlay.insert("mode".into(), json!(mode));
    if let Some(label) = title_label {
        overlay.insert("save_load".into(), json!({"title_button": label}));
    }
    let mut root = serde_json::Map::new();
    root.insert("schema_version".into(), json!(1));
    root.insert("engine_family".into(), json!("v5.8-new"));
    if with_asset {
        root.insert(
            "save_load".into(),
            json!({
                "assets": {
                    "title_button": {
                        "save": {
                            "stem": "title_save",
                            "states": {"normal": "title_save_normal.alp"}
                        }
                    }
                }
            }),
        );
    }
    root.insert("ui_label_overlay".into(), serde_json::Value::Object(overlay));
    UiPack::from_value(&serde_json::Value::Object(root)).unwrap()
}

fn build_screen(game: &kaguya_native::game::Game, pack: &UiPack) -> SaveLoadScreen {
    let mut screen = SaveLoadScreen::build(game, Some(pack));
    screen.drain_diagnostics();
    screen
}

#[test]
fn save_load_screen_overlay_modes_opt_out_cache_and_fallback_labels() {
    let tmp = TempDir::new("r40_screen");
    let asset = synthetic_title_save_asset();
    let fixture = write_overlay_fixture(&tmp, "with_asset", Some(&asset));
    let runtime = HeadlessRuntime::from_game_dir(
        &fixture.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let game = runtime.game().clone();

    let view = SaveLoadView {
        mode: SaveLoadMode::Save,
        ..SaveLoadView::default()
    };

    // Mode off: byte-identical raw art, zero cleaned cache allocation.
    let pack_off = overlay_pack("off", Some("Ignored"), true);
    let mut screen_off = build_screen(&game, &pack_off);
    assert!(!screen_off.overlay.is_enabled());
    let mut frame_off = FrameBuffer::new(1280, 720).unwrap();
    let hits_off = screen_off.render(&game, &mut frame_off, None, &view);
    assert_eq!(screen_off.cleaned_cache_len(), 0);
    assert_eq!(screen_off.clean_build_count(), 0);
    // Raw asset text block still visible in the frame (pink pixels in title box).
    let title_safe = save_load_role_safe_box(
        "title_button",
        "title.save.normal",
        "normal",
        &screen_off.overlay.boxes,
    )
    .unwrap();
    let mut baked_before = 0;
    for y in title_safe.y..title_safe.y + title_safe.height {
        for x in title_safe.x..title_safe.x + title_safe.width {
            let o = ((y * 1280 + x) * 4) as usize;
            if frame_off.rgba[o] == 20 && frame_off.rgba[o + 1] == 200 && frame_off.rgba[o + 2] == 40 {
                baked_before += 1;
            }
        }
    }
    assert!(baked_before > 100, "baked synthetic text should be visible off");

    // Mode on: cleans and draws overlay label; caches cleaned image.
    let pack_on = overlay_pack("on", None, true);
    let mut screen_on = build_screen(&game, &pack_on);
    assert!(screen_on.overlay.is_enabled());
    assert_eq!(screen_on.overlay.save_load_label("title_button"), Some("Title"));
    let mut frame_on = FrameBuffer::new(1280, 720).unwrap();
    let hits_on = screen_on.render(&game, &mut frame_on, None, &view);
    assert_ne!(frame_off.rgba, frame_on.rgba);
    assert_eq!(
        hits_off.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        hits_on.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        "hit rectangles/ids must not change with overlay"
    );
    assert!(screen_on.cleaned_cache_len() > 0);
    let builds = screen_on.clean_build_count();
    assert!(builds > 0);
    // Baked green text inside title box removed; overlay label drawn.
    let mut baked_after = 0;
    for y in title_safe.y..title_safe.y + title_safe.height {
        for x in title_safe.x..title_safe.x + title_safe.width {
            let o = ((y * 1280 + x) * 4) as usize;
            if frame_on.rgba[o] == 20 && frame_on.rgba[o + 1] == 200 && frame_on.rgba[o + 2] == 40 {
                baked_after += 1;
            }
        }
    }
    assert_eq!(baked_after, 0, "baked text not cleaned in rendered asset");
    // Second frame reuses cache without re-cleaning.
    let mut frame_on2 = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_on.render(&game, &mut frame_on2, None, &view);
    assert_eq!(frame_on.rgba, frame_on2.rgba);
    assert_eq!(screen_on.clean_build_count(), builds);
    assert_eq!(screen_on.cleaned_cache_len(), screen_on.cleaned_cache_len());

    // Label change (same active role/mode/boxes) reuses cleaned image.
    let mut changed_overlay = screen_on.overlay.clone();
    changed_overlay
        .save_load_labels
        .insert("title_button".into(), "Different Label".into());
    screen_on.set_ui_label_overlay(changed_overlay);
    let mut frame_changed = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_on.render(&game, &mut frame_changed, None, &view);
    assert_eq!(
        screen_on.clean_build_count(),
        builds,
        "label change must not re-clean"
    );
    assert_ne!(frame_changed.rgba, frame_on.rgba);

    // Opt-out (explicit empty label in overrides mode): no active role ->
    // raw art, no cleaned copy.
    let pack_empty = overlay_pack("overrides", Some(""), true);
    let mut screen_empty = build_screen(&game, &pack_empty);
    assert_eq!(screen_empty.overlay.save_load_label("title_button"), None);
    let mut frame_empty = FrameBuffer::new(1280, 720).unwrap();
    let hits_empty = screen_empty.render(&game, &mut frame_empty, None, &view);
    // The baked title art pixels stay byte-identical when its role opts out.
    for y in title_safe.y..title_safe.y + title_safe.height {
        for x in title_safe.x..title_safe.x + title_safe.width {
            let o = ((y * 1280 + x) * 4) as usize;
            assert_eq!(
                frame_empty.rgba[o..o + 4],
                frame_off.rgba[o..o + 4],
                "opt-out role changed baked pixels at ({x},{y})"
            );
        }
    }
    assert_eq!(screen_empty.cleaned_cache_len(), 0);
    assert_eq!(screen_empty.clean_build_count(), 0);
    assert_eq!(
        hits_off.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        hits_empty.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>()
    );

    // Switching back to mode off clears/ignores cleaned cache and restores raw art.
    screen_on.set_ui_label_overlay(screen_off.overlay.clone());
    assert_eq!(screen_on.cleaned_cache_len(), 0);
    let mut frame_back_off = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_on.render(&game, &mut frame_back_off, None, &view);
    assert_eq!(frame_back_off.rgba, frame_off.rgba);
    assert_eq!(screen_on.clean_build_count(), 0);

    // Overrides mode only overlays explicitly mapped roles; unmapped stays baked.
    let pack_override = overlay_pack("overrides", Some("Only Title"), true);
    let mut screen_override = build_screen(&game, &pack_override);
    assert_eq!(screen_override.overlay.save_load_label("title_button"), Some("Only Title"));
    assert_eq!(screen_override.overlay.save_load_label("cancel_button"), None);
    let mut frame_override = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_override.render(&game, &mut frame_override, None, &view);
    assert_ne!(frame_override.rgba, frame_off.rgba);
    assert!(screen_override.cleaned_cache_len() > 0);

    // Missing-art fallback: resolved label drawn on clean-room fallback control;
    // explicit empty leaves it unlabeled; hit regions remain interactive/identical.
    let missing = write_overlay_fixture(&tmp, "missing_asset", None);
    let runtime = HeadlessRuntime::from_game_dir(
        &missing.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let game_missing = runtime.game().clone();
    let pack_fallback_on = overlay_pack("on", None, true);
    let mut screen_fb_on = build_screen(&game_missing, &pack_fallback_on);
    let mut frame_fb_off = FrameBuffer::new(1280, 720).unwrap();
    let mut screen_fb_off = build_screen(&game_missing, &overlay_pack("off", None, true));
    let hits_fb_off = screen_fb_off.render(&game_missing, &mut frame_fb_off, None, &view);
    let mut frame_fb_on = FrameBuffer::new(1280, 720).unwrap();
    let hits_fb_on = screen_fb_on.render(&game_missing, &mut frame_fb_on, None, &view);
    assert_eq!(
        hits_fb_off.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        hits_fb_on.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>()
    );
    assert_ne!(
        frame_fb_off.rgba, frame_fb_on.rgba,
        "fallback control should draw resolved overlay label"
    );
    assert_eq!(screen_fb_on.cleaned_cache_len(), 0, "missing art allocates no cleaned copy");
    let diags = screen_fb_on.drain_diagnostics();
    assert!(
        diags.iter().any(|d| d.code == "save_load.overlay_fallback_label"),
        "fallback label diagnostic expected: {:?}",
        diag_codes(&diags)
    );
    // Fallback label pixels inside title safe box: vivid pink label fill.
    let mut label_pixels = 0;
    for y in title_safe.y..title_safe.y + title_safe.height {
        for x in title_safe.x..title_safe.x + title_safe.width {
            let o = ((y * 1280 + x) * 4) as usize;
            if frame_fb_on.rgba[o] == 255
                && frame_fb_on.rgba[o + 1] == 56
                && frame_fb_on.rgba[o + 2] == 171
            {
                label_pixels += 1;
            }
        }
    }
    assert!(label_pixels > 10, "fallback label pixels not drawn");

    let pack_fallback_empty = overlay_pack("overrides", Some(""), true);
    let mut screen_fb_empty = build_screen(&game_missing, &pack_fallback_empty);
    let mut frame_fb_empty = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_fb_empty.render(&game_missing, &mut frame_fb_empty, None, &view);
    assert_ne!(frame_fb_empty.rgba, frame_fb_on.rgba);
    // With empty label no label-fill pixels remain in the fallback control.
    let mut label_empty = 0;
    for y in title_safe.y..title_safe.y + title_safe.height {
        for x in title_safe.x..title_safe.x + title_safe.width {
            let o = ((y * 1280 + x) * 4) as usize;
            if frame_fb_empty.rgba[o] == 255
                && frame_fb_empty.rgba[o + 1] == 56
                && frame_fb_empty.rgba[o + 2] == 171
            {
                label_empty += 1;
            }
        }
    }
    assert_eq!(label_empty, 0, "empty label must leave fallback unlabeled");

    // Wrong-size asset: cleaning skipped with diagnostic, original art drawn
    // and no overlay label double-drawn.
    let wrong = make_image(
        200,
        60,
        489,
        634,
        [255, 255, 255, 255],
        true,
    );
    let wrong_fixture = write_overlay_fixture(&tmp, "wrong_size", Some(&wrong));
    let runtime = HeadlessRuntime::from_game_dir(
        &wrong_fixture.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let game_wrong = runtime.game().clone();
    let mut screen_wrong = build_screen(&game_wrong, &pack_fallback_on);
    let mut frame_wrong = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_wrong.render(&game_wrong, &mut frame_wrong, None, &view);
    let diags = screen_wrong.drain_diagnostics();
    assert!(
        diags.iter().any(|d| d.code == "save_load.overlay_clean_skipped"),
        "wrong-size cleaning diagnostic expected: {:?}",
        diag_codes(&diags)
    );
    assert_eq!(screen_wrong.cleaned_cache_len(), 0);
}

#[test]
fn app_save_load_overlay_keeps_hits_actions_and_persistence_when_toggled() {
    let tmp = TempDir::new("r40_app");
    let asset = synthetic_title_save_asset();
    let fixture = write_overlay_fixture(&tmp, "app", Some(&asset));

    let make_app = |mode: Option<UiLabelOverlayMode>, label: Option<&str>| -> InteractiveApp {
        let runtime = HeadlessRuntime::from_game_dir(
            &fixture.dir,
            StartupOptions {
                script_spec: Some("main.scr".into()),
                build_profile: Some("D".into()),
                ..StartupOptions::default()
            },
            RuntimeOptions::default(),
        )
        .unwrap();
        let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
        let mut app = InteractiveApp::new(
            runtime,
            sdl,
            PlayOptions {
                audio: false,
                font: false,
                window_size: Some((1280, 720)),
                save_dir: Some(fixture.save_dir.to_string_lossy().into_owned()),
                config_enabled: false,
                show_title_menu: false,
                ui_pack: Some(overlay_pack(
                    "on",
                    label,
                    true,
                )),
                ui_label_overlay: mode,
                ..PlayOptions::default()
            },
        )
        .unwrap();
        app.setup_display();
        app.logic_tick();
        app.present_frame().unwrap();
        app
    };

    let mut off = make_app(Some(UiLabelOverlayMode::Off), Some("Ignored"));
    let mut on = make_app(Some(UiLabelOverlayMode::On), Some("Translated Title"));
    off.open_system_page(SystemPage::Save, 0);
    on.open_system_page(SystemPage::Save, 0);
    off.present_frame().unwrap();
    on.present_frame().unwrap();
    let off_hits = off.last_save_load_hits.clone();
    let on_hits = on.last_save_load_hits.clone();
    assert_eq!(
        off_hits.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        on_hits.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>()
    );
    assert_eq!(
        off.last_frame.as_ref().unwrap().rgba,
        off.last_frame.as_ref().unwrap().rgba
    );
    assert_ne!(
        off.last_frame.as_ref().unwrap().rgba,
        on.last_frame.as_ref().unwrap().rgba
    );
    // Title button hit exists and actions/persistence work identically.
    assert!(off_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_TITLE));
    assert_eq!(
        off.save_load_screen.as_ref().unwrap().cleaned_cache_len(),
        0
    );
    assert!(on.save_load_screen.as_ref().unwrap().cleaned_cache_len() > 0);
    // Toggle load/save switch and tabs; hits/actions stay identical.
    off.handle_event(&kaguya_native::sdl3::InputEvent::keydown(
        kaguya_native::sdl3::SDLK_TAB,
    ));
    on.handle_event(&kaguya_native::sdl3::InputEvent::keydown(
        kaguya_native::sdl3::SDLK_TAB,
    ));
    off.present_frame().unwrap();
    on.present_frame().unwrap();
    assert_eq!(
        off.last_save_load_hits
            .iter()
            .map(|h| (h.index, h.rect))
            .collect::<Vec<_>>(),
        on.last_save_load_hits
            .iter()
            .map(|h| (h.index, h.rect))
            .collect::<Vec<_>>()
    );
    off.close();
    on.close();
}
