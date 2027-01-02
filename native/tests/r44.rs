#[path = "common/mod.rs"]
mod common;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use kaguya_native::selection::*;
use kaguya_native::title::resolve_ui_pack_overlay;
use kaguya_native::ui::Rect;
use kaguya_native::ui_labels::*;
use kaguya_native::ui_pack::UiPack;
use serde_json::json;
use std::fs;
use std::path::Path;

fn empty_image(w: i32, h: i32, ox: i32, oy: i32) -> Image {
    Image {
        format: "AP-2".into(),
        width: w as usize,
        height: h as usize,
        rgba: vec![0; (w * h * 4) as usize],
        offset_x: ox,
        offset_y: oy,
        positioned: true,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(24),
        diagnostics: Vec::new(),
    }
}

fn px(img: &Image, x: i32, y: i32) -> [u8; 4] {
    let o = ((y * img.width as i32 + x) * 4) as usize;
    [
        img.rgba[o],
        img.rgba[o + 1],
        img.rgba[o + 2],
        img.rgba[o + 3],
    ]
}

fn set_px(img: &mut Image, x: i32, y: i32, c: [u8; 4]) {
    if x < 0 || y < 0 || x >= img.width as i32 || y >= img.height as i32 {
        return;
    }
    let o = ((y * img.width as i32 + x) * 4) as usize;
    img.rgba[o..o + 4].copy_from_slice(&c);
}

fn fill_rect(img: &mut Image, r: Rect, c: [u8; 4]) {
    for y in r.y..r.y + r.height {
        for x in r.x..r.x + r.width {
            set_px(img, x, y, c);
        }
    }
}

fn rows_solid(w: u32, h: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; w as usize]; h as usize]
}

fn ap2_rows(ox: i32, oy: i32, w: u32, h: u32, rows: &Rows) -> Vec<u8> {
    build_ap2(ox, oy, w, h, rows, 24, b"")
}

fn image_rows(img: &Image) -> Rows {
    (0..img.height)
        .map(|y| {
            (0..img.width)
                .map(|x| px(img, x as i32, y as i32))
                .collect()
        })
        .collect()
}

fn assert_outside_unchanged(orig: &Image, cleaned: &Image, allowed: &[Rect]) {
    for y in 0..orig.height as i32 {
        for x in 0..orig.width as i32 {
            let inside = allowed
                .iter()
                .any(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height);
            if !inside {
                assert_eq!(
                    px(orig, x, y),
                    px(cleaned, x, y),
                    "pixel ({x},{y}) outside allowed ROI changed"
                );
            }
        }
    }
}

const BAKED: [u8; 4] = [210, 30, 190, 255];

fn synth_small(role: &str, state: &str) -> Image {
    let g = command_strip_expected_geometry(role, state).unwrap();
    let mut img = empty_image(g.width, g.height, g.origin_x, g.origin_y);
    if let Some(icon) = command_strip_icon_safe_rect(role, state) {
        if role != "hide" {
            fill_rect(&mut img, icon, [20, 210, 230, 255]);
        } else {
            fill_rect(
                &mut img,
                Rect::new(2, 2, g.width - 4, g.height - 4),
                [240, 220, 40, 255],
            );
        }
    }
    if let Some(box_) = command_strip_default_text_box(role, state) {
        fill_rect(&mut img, box_, BAKED);
    }
    img
}

fn synth_target_like(role: &str, state: &str, border: [u8; 4], fill_interior: [u8; 4]) -> Image {
    let g = command_strip_expected_geometry(role, state).unwrap();
    let mut img = empty_image(g.width, g.height, g.origin_x, g.origin_y);
    for y in 0..g.height {
        for x in 0..g.width {
            let border_px = y < 2 || y >= g.height - 2 || x < 2 || x >= g.width - 2;
            if border_px {
                set_px(&mut img, x, y, border);
            } else {
                set_px(&mut img, x, y, fill_interior);
            }
        }
    }
    if let Some(icon) = command_strip_icon_safe_rect(role, state) {
        fill_rect(&mut img, icon, [20, 210, 230, 255]);
    }
    if let Some(box_) = command_strip_default_text_box(role, state) {
        fill_rect(&mut img, box_, BAKED);
    }
    img
}

fn glass_row_bg(y: i32, height: i32, play: bool) -> [u8; 4] {
    let top = if play {
        [200, 235, 255, 158]
    } else {
        [255, 255, 255, 158]
    };
    let upper = if play {
        [180, 230, 252, 77]
    } else {
        [255, 255, 255, 77]
    };
    let lower = if play {
        [170, 225, 250, 80]
    } else {
        [255, 255, 255, 80]
    };
    let bottom = if play {
        [210, 240, 255, 161]
    } else {
        [255, 255, 255, 161]
    };
    if y == 0 || y == height - 1 {
        bottom
    } else if y == 1 {
        top
    } else if y == 2 {
        upper
    } else if y == height - 3 {
        lower
    } else if y == height - 2 {
        bottom
    } else {
        [0, 0, 0, 0]
    }
}

fn synth_glass(role: &str, state: &str, play: bool, visible_right: Option<i32>) -> Image {
    let g = command_strip_expected_geometry(role, state).unwrap();
    let mut img = empty_image(g.width, g.height, g.origin_x, g.origin_y);
    let right = visible_right.unwrap_or(g.width - 1);
    for y in 0..g.height {
        let bg = glass_row_bg(y, g.height, play);
        for x in 0..=right.min(g.width - 1) {
            let border = x < 3 || x >= right - 2 || y == 0 || y == g.height - 1;
            let c = if border {
                if play {
                    [155, 222, 250, 255]
                } else {
                    [255, 255, 255, 255]
                }
            } else {
                bg
            };
            set_px(&mut img, x, y, c);
        }
    }
    if let Some(rest) = visible_right {
        for x in rest + 16..=rest + 22 {
            set_px(&mut img, x, 0, [40, 60, 80, 10]);
        }
    }
    if let Some(icon) = command_strip_icon_safe_rect(role, state) {
        fill_rect(&mut img, icon, [20, 210, 230, 255]);
    }
    if let Some(box_) = command_strip_default_text_box(role, state) {
        fill_rect(&mut img, box_, BAKED);
    }
    img
}

fn synth_popup() -> Image {
    let mut img = empty_image(282, 68, 778, 652);
    fill_rect(&mut img, Rect::new(29, 0, 253, 68), [228, 239, 251, 246]);
    fill_rect(&mut img, Rect::new(29, 0, 253, 2), [255, 255, 255, 243]);
    fill_rect(&mut img, Rect::new(29, 2, 253, 2), [103, 164, 233, 255]);
    fill_rect(&mut img, Rect::new(29, 64, 176, 4), [103, 164, 233, 255]);
    fill_rect(&mut img, Rect::new(95, 37, 7, 1), [103, 164, 233, 255]);
    fill_rect(&mut img, Rect::new(198, 37, 7, 1), [103, 164, 233, 255]);
    for y in 15..=22 {
        for x in 67..=229 {
            let t = (x - 67) as u8;
            let c = if y == 15 || y == 22 {
                [157, 247, 255, 255]
            } else {
                [
                    106u8.saturating_sub(t / 2),
                    205u8.saturating_sub(t / 2),
                    254u8.saturating_sub(t / 4),
                    255,
                ]
            };
            set_px(&mut img, x, y, c);
        }
    }
    for x in 0..=70 {
        set_px(&mut img, x, 38, [189, 227, 242, 10]);
    }
    for role in OPACITY_POPUP_OVERLAY_ROLES {
        let b = opacity_popup_role_clean_box(role).unwrap();
        fill_rect(&mut img, b, [30, 59, 152, 255]);
    }
    img
}

fn synth_prompt(role: &str) -> Image {
    let g = confirm_prompt_expected_geometry(role).unwrap();
    let mut img = empty_image(g.width, g.height, g.origin_x, g.origin_y);
    fill_rect(
        &mut img,
        Rect::new(2, 2, g.width - 4, g.height - 4),
        [255, 255, 255, 255],
    );
    fill_rect(
        &mut img,
        Rect::new(10, 8, g.width - 20, g.height - 16),
        [87, 46, 84, 255],
    );
    img
}

fn confirm_button_row_bg(role: &str, _state: &str, _y: i32) -> [u8; 4] {
    let (pink, blue) = ([255, 126, 196, 255], [94, 163, 240, 255]);
    let base = if role == "yes" { pink } else { blue };
    if _state == "cursor" {
        [255, 255, 255, 255]
    } else {
        base
    }
}

fn synth_confirm_button(role: &str, state: &str) -> Image {
    let g = confirm_button_expected_geometry(role, state).unwrap();
    let mut img = empty_image(153, 48, g.origin_x, 360);
    let border_color = match (role, state) {
        ("yes", "cursor") => [255, 126, 196, 255],
        ("no", "cursor") => [94, 163, 240, 255],
        ("yes", "click") => [251, 82, 174, 255],
        ("no", "click") => [62, 130, 232, 255],
        _ => [255, 255, 255, 255],
    };
    for y in 0..48 {
        let bg = confirm_button_row_bg(role, state, y);
        for x in 0..153 {
            let border = x < 4 || x >= 149 || y < 4 || y >= 44;
            let c = if border { border_color } else { bg };
            set_px(&mut img, x, y, c);
        }
    }
    let box_ = confirm_button_text_box(role, state).unwrap();
    fill_rect(&mut img, box_, BAKED);
    img
}

fn expand_for_test(r: Rect, amount: i32) -> Rect {
    Rect::new(
        r.x - amount,
        r.y - amount,
        r.width + amount * 2,
        r.height + amount * 2,
    )
}

#[test]
fn command_strip_overlay_schema_precedence_and_defaults() {
    let pack = UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "on",
                "built_in_defaults": false,
                "hide_label": true,
                "command_strip": {
                    "quick_load": "Pack QL",
                    "stop": "Pack Stop",
                    "hide": "",
                    "bogus": "ignored"
                },
                "opacity_popup": {"title": "Pack Opacity", "min": "Low"},
                "confirm": {"title": "Pack Return?", "yes": "Pack Yes", "nope": "x"},
                "style": {
                    "command_small": {"font_height": 16, "fill": "#112233", "outline": [1,2,3,4], "outline_px": 2, "max_width": 42},
                    "command_target": {"font_height": 18},
                    "command_click": {"font_height": 19},
                    "command_play": {"font_height": 20},
                    "command_play_off": {"font_height": 17},
                    "popup_title": {"font_height": 16, "max_width": 80},
                    "popup_endpoint": {"font_height": 12},
                    "confirm_prompt": {"font_height": 25, "max_width": 500},
                    "confirm_button": {"font_height": 24, "max_width": 100}
                },
                "boxes": {
                    "command_strip": {"quick_load": [2, 3, 40, 12], "stop.click": [5, 6, 50, 20]},
                    "opacity_popup": {"title": [10, 10, 80, 16]},
                    "confirm": {"yes": [12, 7, 120, 34]}
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let spec = &pack.ui_label_overlay;
    assert_eq!(spec.mode, Some(UiLabelOverlayMode::On));
    assert_eq!(spec.built_in_defaults, Some(false));
    assert_eq!(spec.command_strip_hide_label, Some(true));
    assert_eq!(
        spec.command_strip_labels
            .get("quick_load")
            .map(String::as_str),
        Some("Pack QL")
    );
    assert_eq!(
        spec.command_strip_labels.get("hide").map(String::as_str),
        Some("")
    );
    assert!(pack.warnings.iter().any(|w| w.contains("unknown role")));
    assert_eq!(spec.styles.command_small.font_height, Some(16));
    assert_eq!(spec.styles.command_small.fill, Some([17, 34, 51, 255]));
    assert_eq!(spec.styles.confirm_prompt.max_width, Some(500));
    assert_eq!(
        spec.boxes.command_strip.get("quick_load").copied(),
        Some(Rect::new(2, 3, 40, 12))
    );
    assert_eq!(
        spec.boxes.command_strip.get("stop.click").copied(),
        Some(Rect::new(5, 6, 50, 20))
    );
    assert_eq!(
        spec.boxes.opacity_popup.get("title").copied(),
        Some(Rect::new(10, 10, 80, 16))
    );
    assert_eq!(
        spec.boxes.confirm.get("yes").copied(),
        Some(Rect::new(12, 7, 120, 34))
    );

    let tmp = TempDir::new("r44_schema");
    let labels_path = tmp.path.join("labels.json");
    fs::write(
        &labels_path,
        json!({
            "command_strip": {"quick_load": "External QL", "save": "External Save", "title": "External Title"},
            "opacity_popup": {"max": "Full"},
            "confirm": {"title": "", "yes": "External Yes"}
        })
        .to_string(),
    )
    .unwrap();
    let overlay_pack = UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "on",
                "command_strip": {
                    "quick_load": "Pack QL",
                    "save": "Pack Save",
                    "title": "Pack Title",
                    "stop": "Pack Stop",
                    "load": ""
                },
                "opacity_popup": {"title": "Pack Opacity", "min": "Low", "max": "Pack Max"},
                "confirm": {"title": "Pack Return?", "quick_save": "Pack quick", "yes": "Pack Yes"}
            }
        })
        .to_string(),
    )
    .unwrap();
    let mut diags = Vec::new();
    let overlay = resolve_ui_pack_overlay(
        &overlay_pack,
        &UiLabelRuntimeSources {
            cli_labels_path: Some(labels_path.to_string_lossy().into_owned()),
            ..UiLabelRuntimeSources::default()
        },
        &mut diags,
    );
    assert_eq!(
        overlay.command_strip_label("quick_load"),
        Some("External QL")
    );
    assert_eq!(overlay.command_strip_label("save"), Some("External Save"));
    assert_eq!(overlay.command_strip_label("title"), Some("External Title"));
    assert_eq!(overlay.command_strip_label("stop"), Some("Pack Stop"));
    assert_eq!(overlay.command_strip_label("load"), None);
    assert_eq!(overlay.opacity_popup_label("max"), Some("Full"));
    assert_eq!(overlay.opacity_popup_label("min"), Some("Low"));
    assert_eq!(overlay.opacity_popup_label("title"), Some("Pack Opacity"));
    assert_eq!(overlay.confirm_label("title"), None);
    assert_eq!(overlay.confirm_label("yes"), Some("External Yes"));
    assert_eq!(overlay.confirm_label("quick_save"), Some("Pack quick"));

    let defaults_pack = UiPack::from_json_str(r#"{"ui_label_overlay":{"mode":"on"}}"#).unwrap();
    let defaults = resolve_ui_pack_overlay(
        &defaults_pack,
        &UiLabelRuntimeSources::default(),
        &mut diags,
    );
    assert_eq!(
        defaults.command_strip_label("quick_load"),
        Some("Quick Load")
    );
    assert_eq!(defaults.command_strip_label("likability"), Some("Status"));
    assert_eq!(defaults.command_strip_label("stop"), Some("Stop"));
    assert_eq!(defaults.command_strip_label("hide"), Some("Hide"));
    assert_eq!(defaults.opacity_popup_label("title"), Some("Opacity"));
    assert_eq!(defaults.opacity_popup_label("min"), Some("0%"));
    assert_eq!(defaults.opacity_popup_label("max"), Some("100%"));
    assert_eq!(defaults.confirm_label("title"), Some("Return to title?"));
    assert_eq!(defaults.confirm_label("yes"), Some("Yes"));
    assert_eq!(defaults.confirm_label("no"), Some("No"));
    assert!(!defaults.boxes.command_strip_hide_label);

    let nodef_pack = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"on","built_in_defaults":false,"command_strip":{"auto":"A"}}}"#,
    )
    .unwrap();
    let nodef = resolve_ui_pack_overlay(&nodef_pack, &UiLabelRuntimeSources::default(), &mut diags);
    assert_eq!(nodef.command_strip_label("auto"), Some("A"));
    assert_eq!(nodef.command_strip_label("skip"), None);
    let ovr_pack = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"overrides","command_strip":{"voice":"V"},"confirm":{"yes":"Y"}}}"#,
    )
    .unwrap();
    let ovr = resolve_ui_pack_overlay(&ovr_pack, &UiLabelRuntimeSources::default(), &mut diags);
    assert_eq!(ovr.command_strip_label("voice"), Some("V"));
    assert_eq!(ovr.command_strip_label("load"), None);
    assert_eq!(ovr.confirm_label("yes"), Some("Y"));
    assert_eq!(ovr.confirm_label("no"), None);
    let auto_pack = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"auto","command_strip":{"save":"S"}}}"#,
    )
    .unwrap();
    let mut auto_diags = Vec::new();
    let auto_ov = resolve_ui_pack_overlay(
        &auto_pack,
        &UiLabelRuntimeSources::default(),
        &mut auto_diags,
    );
    assert_eq!(auto_ov.effective_mode, UiLabelOverlayMode::Overrides);
    assert_eq!(auto_ov.command_strip_label("save"), Some("S"));
    assert_eq!(auto_ov.command_strip_label("load"), None);
    assert!(
        auto_diags
            .iter()
            .any(|d| d.code == "ui_label_overlay.auto_reserved")
    );
    let off_pack = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"off","command_strip":{"save":"Ignored"}}}"#,
    )
    .unwrap();
    let off = resolve_ui_pack_overlay(&off_pack, &UiLabelRuntimeSources::default(), &mut diags);
    assert_eq!(off.command_strip_label("save"), None);
    assert_eq!(off.confirm_label("yes"), None);

    let legacy_pack = UiPack::from_json_str(
        &json!({
            "display_labels": {
                "command_strip": {"load": "Legacy Load"},
                "opacity_popup": {"title": "Legacy Title"},
                "confirm": {"no": "Legacy No"}
            },
            "ui_label_overlay": {"mode": "overrides"}
        })
        .to_string(),
    )
    .unwrap();
    let legacy =
        resolve_ui_pack_overlay(&legacy_pack, &UiLabelRuntimeSources::default(), &mut diags);
    assert_eq!(legacy.command_strip_label("load"), Some("Legacy Load"));
    assert_eq!(legacy.opacity_popup_label("title"), Some("Legacy Title"));
    assert_eq!(legacy.confirm_label("no"), Some("Legacy No"));

    let styled = resolve_ui_pack_overlay(
        &UiPack::from_json_str(
            &json!({
                "ui_label_overlay": {
                    "mode": "on",
                    "style": {
                        "command_small": {"font_height": 14, "fill": "#FF00FF", "outline": "#000000", "outline_px": 1, "max_width": 40},
                        "command_target": {"font_height": 18, "fill": "#00FF00"},
                        "command_click": {"font_height": 20, "fill": "#0000FF"},
                        "command_play": {"font_height": 21, "fill": "#00FFFF"},
                        "command_play_off": {"font_height": 17, "fill": "#808080"},
                        "popup_title": {"font_height": 16},
                        "popup_endpoint": {"font_height": 12},
                        "confirm_prompt": {"font_height": 25, "max_width": 500},
                        "confirm_button": {"font_height": 24, "max_width": 100}
                    },
                    "boxes": {"command_strip": {"load": [2, 2, 30, 12]}}
                }
            })
            .to_string(),
        )
        .unwrap(),
        &UiLabelRuntimeSources::default(),
        &mut diags,
    );
    assert_eq!(
        resolve_command_strip_label_style(&styled, "load", "on", None).fill,
        [255, 0, 255, 255]
    );
    assert_eq!(
        resolve_command_strip_label_style(&styled, "load", "on", None).max_width,
        Some(40)
    );
    assert_eq!(
        resolve_command_strip_label_style(&styled, "load", "target", None).fill,
        [0, 255, 0, 255]
    );
    assert_eq!(
        resolve_command_strip_label_style(&styled, "auto", "click", None).fill,
        [0, 0, 255, 255]
    );
    assert_eq!(
        resolve_command_strip_label_style(&styled, "auto", "play", None).fill,
        [0, 255, 255, 255]
    );
    assert_eq!(
        resolve_command_strip_label_style(&styled, "skip", "play_off", None).fill,
        [128, 128, 128, 255]
    );
    assert_eq!(
        resolve_opacity_popup_label_style(&styled, "title", None).font_height,
        16
    );
    assert_eq!(
        resolve_opacity_popup_label_style(&styled, "min", None).font_height,
        12
    );
    assert_eq!(
        resolve_confirm_label_style(&styled, "title", "normal", None).max_width,
        Some(500)
    );
    assert_eq!(
        resolve_confirm_label_style(&styled, "yes", "normal", None).max_width,
        Some(100)
    );
    assert_eq!(
        command_strip_safe_box("load", "on", &styled.boxes),
        Some(Rect::new(2, 2, 30, 12))
    );
    assert_eq!(
        confirm_label_safe_box("yes", "normal", &styled.boxes),
        Some(Rect::new(9, 6, 135, 36))
    );
}

#[test]
fn command_strip_geometry_and_cleaning_preserves_art() {
    assert_eq!(
        command_strip_expected_geometry("quick_load", "on")
            .unwrap()
            .width,
        77
    );
    assert_eq!(
        command_strip_expected_geometry("save", "off")
            .unwrap()
            .height,
        17
    );
    assert_eq!(
        command_strip_expected_geometry("skip", "play")
            .unwrap()
            .width,
        145
    );
    assert_eq!(
        command_strip_expected_geometry("auto", "play")
            .unwrap()
            .width,
        118
    );
    assert_eq!(
        command_strip_expected_geometry("auto", "on2")
            .unwrap()
            .width,
        121
    );
    assert_eq!(
        command_strip_expected_geometry("auto", "click2")
            .unwrap()
            .width,
        121
    );
    assert_eq!(
        command_strip_expected_geometry("skip", "play_off")
            .unwrap()
            .width,
        117
    );
    assert_eq!(
        command_strip_expected_geometry("hide", "range")
            .unwrap()
            .width,
        28
    );
    assert_eq!(
        command_strip_expected_geometry("hide", "on").unwrap().width,
        18
    );
    assert!(command_strip_expected_geometry("quick_load", "play").is_none());
    assert_eq!(
        command_strip_expected_geometry("title", "click")
            .unwrap()
            .origin_x,
        1125
    );
    assert_eq!(
        command_strip_expected_geometry("stop", "click")
            .unwrap()
            .origin_x,
        1125
    );

    let boxes = UiLabelBoxes::default();
    let small = synth_small("quick_load", "on");
    let orig_small = small.clone();
    let cleaned = clean_command_strip_asset_image(&small, "quick_load", "on", &boxes).unwrap();
    assert_eq!(small.rgba, orig_small.rgba);
    for y in 0..small.height as i32 {
        for x in 0..small.width as i32 {
            assert_eq!(px(&cleaned, x, y), [0, 0, 0, 0]);
        }
    }

    let load = synth_small("load", "on");
    let icon = command_strip_icon_safe_rect("load", "on").unwrap();
    let cleaned = clean_command_strip_asset_image(&load, "load", "on", &boxes).unwrap();
    let text = command_strip_default_text_box("load", "on").unwrap();
    assert_outside_unchanged(&load, &cleaned, &[text]);
    for y in icon.y..icon.y + icon.height {
        for x in icon.x..icon.x + icon.width {
            assert_eq!(px(&load, x, y), px(&cleaned, x, y));
        }
    }
    for y in text.y..text.y + text.height {
        for x in text.x..text.x + text.width {
            assert_eq!(px(&cleaned, x, y), [0, 0, 0, 0]);
        }
    }

    let target = synth_target_like("load", "target", [152, 223, 255, 255], [0, 0, 0, 0]);
    let tbox = command_strip_default_text_box("load", "target").unwrap();
    let cleaned = clean_command_strip_asset_image(&target, "load", "target", &boxes).unwrap();
    assert_outside_unchanged(&target, &cleaned, &[tbox]);
    for y in tbox.y..tbox.y + tbox.height {
        for x in tbox.x..tbox.x + tbox.width {
            assert_eq!(px(&cleaned, x, y), [0, 0, 0, 0]);
        }
    }
    let ticon = command_strip_icon_safe_rect("load", "target").unwrap();
    for y in ticon.y..ticon.y + ticon.height {
        for x in ticon.x..ticon.x + ticon.width {
            assert_eq!(px(&cleaned, x, y), px(&target, x, y));
        }
    }

    let poff = synth_target_like("skip", "play_off", [112, 107, 106, 255], [0, 0, 0, 0]);
    let pbox = command_strip_default_text_box("skip", "play_off").unwrap();
    let cleaned = clean_command_strip_asset_image(&poff, "skip", "play_off", &boxes).unwrap();
    assert_outside_unchanged(&poff, &cleaned, &[pbox]);
    for y in pbox.y..pbox.y + pbox.height {
        for x in pbox.x..pbox.x + pbox.width {
            assert_eq!(px(&cleaned, x, y), [0, 0, 0, 0]);
        }
    }

    let click = synth_glass("quick_load", "click", false, None);
    let cbox = command_strip_default_text_box("quick_load", "click").unwrap();
    let cleaned = clean_command_strip_asset_image(&click, "quick_load", "click", &boxes).unwrap();
    assert_outside_unchanged(&click, &cleaned, &[cbox]);
    for y in cbox.y..cbox.y + cbox.height {
        let expected = glass_row_bg(y, 30, false);
        for x in cbox.x..cbox.x + cbox.width {
            assert_eq!(px(&cleaned, x, y), expected, "glass click ({x},{y})");
        }
    }

    let play = synth_glass("skip", "play", true, Some(122));
    let playbox = command_strip_default_text_box("skip", "play").unwrap();
    let cleaned = clean_command_strip_asset_image(&play, "skip", "play", &boxes).unwrap();
    assert_outside_unchanged(&play, &cleaned, &[playbox]);
    for y in 0..30 {
        for x in 123..145 {
            assert_eq!(
                px(&cleaned, x, y),
                px(&play, x, y),
                "padded residue changed ({x},{y})"
            );
        }
    }
    assert_eq!(px(&play, 140, 0), [40, 60, 80, 10]);
    for y in playbox.y..playbox.y + playbox.height {
        let expected = glass_row_bg(y, 30, true);
        for x in playbox.x..playbox.x + playbox.width {
            assert_eq!(px(&cleaned, x, y), expected);
        }
    }

    let range = synth_small("quick_load", "range");
    let cleaned_range =
        clean_command_strip_asset_image(&range, "quick_load", "range", &boxes).unwrap();
    assert_eq!(range.rgba, cleaned_range.rgba);
    let hide = synth_small("hide", "on");
    let cleaned_hide = clean_command_strip_asset_image(&hide, "hide", "on", &boxes).unwrap();
    assert_eq!(hide.rgba, cleaned_hide.rgba);

    let mut custom_boxes = UiLabelBoxes::default();
    let custom = Rect::new(5, 5, 20, 8);
    custom_boxes
        .command_strip
        .insert("quick_load".into(), custom);
    let custom_img = synth_small("quick_load", "on");
    let cleaned =
        clean_command_strip_asset_image(&custom_img, "quick_load", "on", &custom_boxes).unwrap();
    assert_outside_unchanged(&custom_img, &cleaned, &[custom]);
    for y in custom.y..custom.y + custom.height {
        for x in custom.x..custom.x + custom.width {
            assert_eq!(px(&cleaned, x, y), [0, 0, 0, 0]);
        }
    }
    let wrong = empty_image(40, 20, 0, 0);
    assert!(clean_command_strip_asset_image(&wrong, "quick_load", "on", &boxes).is_err());
    assert!(clean_command_strip_asset_image(&wrong, "quick_load", "on", &custom_boxes).is_ok());
}

#[test]
fn opacity_popup_and_confirm_cleaning_preserves_art() {
    let boxes = UiLabelBoxes::default();
    let popup = synth_popup();
    assert_eq!(
        confirm_prompt_expected_geometry("title").unwrap().width,
        293
    );
    assert_eq!(
        confirm_button_expected_geometry("yes", "normal")
            .unwrap()
            .origin_x,
        473
    );
    assert_eq!(
        confirm_button_expected_geometry("no", "click")
            .unwrap()
            .origin_y,
        360
    );
    assert_eq!(
        confirm_label_safe_box("no", "cursor", &boxes),
        Some(Rect::new(9, 6, 135, 36))
    );

    let all_boxes = [
        opacity_popup_role_clean_box("title").unwrap(),
        opacity_popup_role_clean_box("min").unwrap(),
        opacity_popup_role_clean_box("max").unwrap(),
    ];
    let cleaned = clean_opacity_popup_asset_image(&popup, &OPACITY_POPUP_OVERLAY_ROLES, &boxes).unwrap();
    assert_outside_unchanged(&popup, &cleaned, &all_boxes);
    for b in all_boxes {
        for y in b.y..b.y + b.height {
            for x in b.x..b.x + b.width {
                assert_eq!(px(&cleaned, x, y), [228, 239, 251, 246], "popup ({x},{y})");
            }
        }
    }
    for y in 15..=22 {
        for x in 67..=229 {
            assert_eq!(px(&cleaned, x, y), px(&popup, x, y));
        }
    }
    assert_eq!(px(&cleaned, 0, 38), [189, 227, 242, 10]);
    assert_eq!(px(&cleaned, 70, 38), [189, 227, 242, 10]);
    let title_only = clean_opacity_popup_asset_image(&popup, &["title"], &boxes).unwrap();
    let title_box = opacity_popup_role_clean_box("title").unwrap();
    let min_box = opacity_popup_role_clean_box("min").unwrap();
    for y in min_box.y..min_box.y + min_box.height {
        for x in min_box.x..min_box.x + min_box.width {
            assert_eq!(px(&title_only, x, y), [30, 59, 152, 255]);
        }
    }
    for y in title_box.y..title_box.y + title_box.height {
        for x in title_box.x..title_box.x + title_box.width {
            assert_eq!(px(&title_only, x, y), [228, 239, 251, 246]);
        }
    }

    for role in CONFIRM_PROMPT_OVERLAY_ROLES {
        let prompt = synth_prompt(role);
        let cleaned = clean_confirm_prompt_image(&prompt, role, &boxes).unwrap();
        assert!(
            cleaned.rgba.iter().all(|b| *b == 0),
            "prompt {role} not cleared"
        );
    }

    for role in ["yes", "no"] {
        for state in ["normal", "cursor", "click"] {
            let button = synth_confirm_button(role, state);
            let state_norm = normalize_confirm_button_state(state);
            let clean_box = expand_for_test(confirm_button_text_box(role, state_norm).unwrap(), 1);
            let cleaned = clean_confirm_button_image(&button, role, state, &boxes).unwrap();
            assert_outside_unchanged(&button, &cleaned, &[clean_box]);
            for y in clean_box.y..clean_box.y + clean_box.height {
                let bg = confirm_button_row_bg(role, state_norm, y);
                for x in clean_box.x..clean_box.x + clean_box.width {
                    assert_eq!(px(&cleaned, x, y), bg, "confirm {role}/{state} ({x},{y})");
                }
            }
            assert_eq!(px(&cleaned, 0, 24), px(&button, 0, 24));
            assert_eq!(px(&cleaned, 76, 0), px(&button, 76, 0));
        }
    }
    let overlay = ResolvedUiLabelOverlay::default();
    assert_eq!(
        resolve_confirm_label_style(&overlay, "yes", "normal", None).fill,
        [255, 255, 255, 255]
    );
    assert_eq!(
        resolve_confirm_label_style(&overlay, "yes", "cursor", None).fill,
        [255, 126, 196, 255]
    );
    assert_eq!(
        resolve_confirm_label_style(&overlay, "no", "cursor", None).fill,
        [94, 163, 240, 255]
    );
    assert_eq!(
        resolve_confirm_label_style(&overlay, "yes", "click", None).outline,
        [251, 82, 174, 255]
    );
    assert_eq!(
        resolve_confirm_label_style(&overlay, "no", "click", None).outline,
        [62, 130, 232, 255]
    );
}

fn write_command_fixture(dir: &Path, include_assets: bool) {
    let mut assets = vec![AssetSpec::new(
        "scr",
        "main.scr",
        &build_script(&[instruction(0x04, b"")], 3, Some(vec![]), &[], b""),
    )];
    assets.push(AssetSpec::new(
        "vrm",
        "syn_base.bmp",
        &build_bmp(
            1280,
            720,
            &rows_solid(1280, 720, [20, 30, 40, 255]),
            24,
            false,
            None,
            0,
            b"",
        ),
    ));
    if include_assets {
        for slot in 0..10usize {
            let role = SELECTION_COMMAND_SLOT_ROLES[slot];
            let role = if role == "title_stop" { "title" } else { role };
            let g = command_strip_expected_geometry(role, "on").unwrap();
            let img = synth_small(role, "on");
            assets.push(AssetSpec::new(
                "vrm",
                &format!("cmd_{role}_on.ap2"),
                &ap2_rows(
                    g.origin_x,
                    g.origin_y,
                    g.width as u32,
                    g.height as u32,
                    &image_rows(&img),
                ),
            ));
        }
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(dir, &params, &MessageBuilder::default(), &assets);
}

fn selection_pack(with_overlay: bool) -> SelectionPack {
    let mut root = json!({});
    if with_overlay {
        root["ui_label_overlay"] = json!({
            "mode": "on",
            "built_in_defaults": false,
            "command_strip": {
                "quick_load": "Translated QL",
                "load": "Translated Load",
                "stop": "Translated Stop"
            },
            "style": {
                "command_small": {
                    "font_height": 13,
                    "fill": "#FF00FF",
                    "outline": "#000000FF",
                    "outline_px": 0,
                    "max_width": 70
                }
            }
        });
    }
    SelectionPack::from_value(&root).unwrap()
}

fn load_game(dir: &Path) -> Game {
    Game::load_with_options(dir, None, Some("D")).expect("load synthetic game")
}

#[test]
fn selection_overlay_cleaning_draw_cache_and_modes() {
    let tmp = TempDir::new("r44_selection");
    let dir = tmp.path.join("game");
    write_command_fixture(&dir, true);
    let game = load_game(&dir);
    let pack = selection_pack(true);
    let build = SelectionScreen::build(&game, pack.clone());
    let mut screen = build.screen.expect("selection screen built");
    screen.set_ui_label_overlay(resolve_selection_pack_overlay(
        &pack,
        &UiLabelRuntimeSources::default(),
        &mut Vec::new(),
    ));
    screen.drain_diagnostics();
    let values = SelectionValues::default();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, &values);
    assert_eq!(hits.iter().filter(|h| h.index >= 100).count(), 10);
    assert!(hits.iter().all(|h| h.index < 110));
    let builds = screen.clean_build_count();
    assert!(builds > 0 && screen.cleaned_cache_len() > 0);
    let ql = command_strip_expected_geometry("quick_load", "on").unwrap();
    let mut magenta = 0usize;
    let mut green_removed = true;
    for y in ql.origin_y..ql.origin_y + ql.height {
        for x in ql.origin_x..ql.origin_x + ql.width {
            let c = {
                let o = ((y * frame.width + x) * 4) as usize;
                [
                    frame.rgba[o],
                    frame.rgba[o + 1],
                    frame.rgba[o + 2],
                    frame.rgba[o + 3],
                ]
            };
            if c == [255, 0, 255, 255] {
                magenta += 1;
            }
            if c == BAKED {
                green_removed = false;
            }
        }
    }
    assert!(green_removed, "baked command-strip label remained");
    assert!(magenta > 5, "translated command-strip label missing");
    let mut frame2 = FrameBuffer::new(1280, 720).unwrap();
    let hits2 = screen.render(&game, &mut frame2, &values);
    assert_eq!(
        hits.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        hits2.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>()
    );
    assert_eq!(screen.clean_build_count(), builds, "cleaned cache reused");
    assert_eq!(frame.rgba, frame2.rgba);
    let resolved = game.resolve_name("vrm:cmd_quick_load_on.ap2", None);
    let original = game.get_image(&resolved, &mut Vec::new()).unwrap();
    assert_eq!(original.rgba, synth_small("quick_load", "on").rgba);

    let mut opt_pack = selection_pack(true);
    opt_pack
        .ui_label_overlay
        .command_strip_labels
        .insert("load".into(), "".into());
    opt_pack
        .ui_label_overlay
        .command_strip_labels
        .remove("quick_load");
    let opt_overlay = resolve_selection_pack_overlay(
        &opt_pack,
        &UiLabelRuntimeSources::default(),
        &mut Vec::new(),
    );
    let mut screen_opt = SelectionScreen::build(&game, opt_pack).screen.unwrap();
    screen_opt.set_ui_label_overlay(opt_overlay);
    screen_opt.drain_diagnostics();
    let mut frame_opt = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_opt.render(&game, &mut frame_opt, &values);
    assert!(frame_opt.rgba.chunks_exact(4).any(|c| c == BAKED));

    let off_pack = SelectionPack::from_value(&json!({
        "ui_label_overlay": {"mode": "off", "command_strip": {"quick_load": "Ignored"}}
    }))
    .unwrap();
    let mut screen_off = SelectionScreen::build(&game, off_pack).screen.unwrap();
    screen_off.drain_diagnostics();
    let mut frame_off = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_off.render(&game, &mut frame_off, &values);
    assert_eq!(screen_off.clean_build_count(), 0);
    assert!(frame_off.rgba.chunks_exact(4).any(|c| c == BAKED));

    let missing_dir = tmp.path.join("missing_game");
    write_command_fixture(&missing_dir, false);
    let game_missing = load_game(&missing_dir);
    let mut screen_missing = SelectionScreen::build(&game_missing, selection_pack(true))
        .screen
        .unwrap();
    screen_missing.drain_diagnostics();
    let mut frame_missing = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_missing.render(&game_missing, &mut frame_missing, &values);
    assert!(
        frame_missing
            .rgba
            .chunks_exact(4)
            .any(|c| c == [255, 0, 255, 255])
    );
    let diags = screen_missing.drain_diagnostics();
    assert!(diags.iter().any(|d| d.code.contains("fallback")));

    let stop_only = SelectionPack::from_value(&json!({
        "ui_label_overlay": {
            "mode": "on",
            "built_in_defaults": false,
            "command_strip": {"title": "", "stop": "Stop Only"}
        }
    }))
    .unwrap();
    let stop_overlay = resolve_selection_pack_overlay(
        &stop_only,
        &UiLabelRuntimeSources::default(),
        &mut Vec::new(),
    );
    assert_eq!(stop_overlay.command_strip_label("title"), None);
    assert_eq!(stop_overlay.command_strip_label("stop"), Some("Stop Only"));
}

#[test]
fn app_in_game_overlay_fallback_and_mode_off_regression() {
    let tmp = TempDir::new("r44_app");
    let dir = tmp.path.join("game");
    write_command_fixture(&dir, false);
    let save_dir = tmp.path.join("saves");
    let runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let synthetic = SyntheticSDL3::new((1280, 720));
    let sdl = Sdl::new(synthetic);
    let pack = UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "on",
                "built_in_defaults": false,
                "command_strip": {"quick_load": "QL App"},
                "style": {"command_small": {"fill": "#00FF00", "outline": "#000000", "outline_px": 0}}
            }
        })
        .to_string(),
    )
    .unwrap();
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            ui_pack: Some(pack),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.command_strip_active = true;
    app.waiting_text = true;
    let frame = app.render_frame().unwrap().0;
    assert_eq!(app.last_command_strip_hits.len(), 11);
    assert!(frame.rgba.chunks_exact(4).any(|c| c == [0, 255, 0, 255]));
}

fn write_overlay_asset_fixture(dir: &Path) {
    write_command_fixture(dir, true);
    // Additional popup/cursor/confirm assets in the same vrm archive require
    // regenerating the game directory with all assets together.
    let mut assets = vec![AssetSpec::new(
        "scr",
        "main.scr",
        &build_script(&[instruction(0x04, b"")], 3, Some(vec![]), &[], b""),
    )];
    assets.push(AssetSpec::new(
        "vrm",
        "syn_base.bmp",
        &build_bmp(
            1280,
            720,
            &rows_solid(1280, 720, [20, 30, 40, 255]),
            24,
            false,
            None,
            0,
            b"",
        ),
    ));
    for slot in 0..10usize {
        let role = SELECTION_COMMAND_SLOT_ROLES[slot];
        let role = if role == "title_stop" { "title" } else { role };
        let g = command_strip_expected_geometry(role, "on").unwrap();
        let img = synth_small(role, "on");
        assets.push(AssetSpec::new(
            "vrm",
            &format!("cmd_{role}_on.ap2"),
            &ap2_rows(
                g.origin_x,
                g.origin_y,
                g.width as u32,
                g.height as u32,
                &image_rows(&img),
            ),
        ));
    }
    let popup = synth_popup();
    assets.push(AssetSpec::new(
        "vrm",
        "op_popup.ap2",
        &ap2_rows(778, 652, 282, 68, &image_rows(&popup)),
    ));
    let cursor = empty_image(12, 19, 275, 117);
    let mut cursor_img = cursor;
    fill_rect(
        &mut cursor_img,
        Rect::new(2, 2, 8, 15),
        [250, 250, 250, 255],
    );
    assets.push(AssetSpec::new(
        "vrm",
        "op_cursor_on.ap2",
        &ap2_rows(275, 117, 12, 19, &image_rows(&cursor_img)),
    ));
    for role in CONFIRM_PROMPT_OVERLAY_ROLES {
        let g = confirm_prompt_expected_geometry(role).unwrap();
        let prompt = synth_prompt(role);
        assets.push(AssetSpec::new(
            "vrm",
            &format!("cf_prompt_{role}.ap2"),
            &ap2_rows(
                g.origin_x,
                g.origin_y,
                g.width as u32,
                g.height as u32,
                &image_rows(&prompt),
            ),
        ));
    }
    for role in ["yes", "no"] {
        for state in ["normal", "cursor", "click"] {
            let g = confirm_button_expected_geometry(role, state).unwrap();
            let button = synth_confirm_button(role, state);
            assets.push(AssetSpec::new(
                "vrm",
                &format!("cf_{role}_{state}.ap2"),
                &ap2_rows(g.origin_x, g.origin_y, 153, 48, &image_rows(&button)),
            ));
        }
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(dir, &params, &MessageBuilder::default(), &assets);
}

fn app_with_ui_pack(dir: &Path, save_dir: &Path, pack: UiPack) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let synthetic = SyntheticSDL3::new((1280, 720));
    let sdl = Sdl::new(synthetic);
    InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            ui_pack: Some(pack),
            ..PlayOptions::default()
        },
    )
    .unwrap()
}

fn frame_pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = ((y * frame.width + x) * 4) as usize;
    [
        frame.rgba[o],
        frame.rgba[o + 1],
        frame.rgba[o + 2],
        frame.rgba[o + 3],
    ]
}

#[test]
fn app_opacity_popup_and_confirm_asset_overlay_cleaning_and_drawing() {
    let tmp = TempDir::new("r44_app_popup");
    let dir = tmp.path.join("game");
    write_overlay_asset_fixture(&dir);
    let save_dir = tmp.path.join("saves");
    let pack = UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "on",
                "built_in_defaults": false,
                "opacity_popup": {"title": "Popup Title", "min": "Lo", "max": "Hi"},
                "confirm": {"title": "Confirm Title", "yes": "Aye", "no": "Nope"},
                "style": {
                    "popup_title": {"fill": "#FF00FF", "outline": "#FF00FF", "outline_px": 0},
                    "popup_endpoint": {"fill": "#00FFFF", "outline": "#00FFFF", "outline_px": 0},
                    "confirm_prompt": {"fill": "#00FF00", "outline": "#00FF00", "outline_px": 0},
                    "confirm_button": {"fill": "#FFFF00", "outline": "#FFFF00", "outline_px": 0}
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let mut app = app_with_ui_pack(&dir, &save_dir, pack);
    app.transparency_popup_active = true;
    app.transparency_popup_value = 50;
    let frame = app.render_frame().unwrap().0;
    // Popup title box local x106..190 y39..55 at origin 778,652.
    let popup_title = opacity_popup_role_clean_box("title").unwrap();
    let mut magenta = 0usize;
    let mut baked_blue = 0usize;
    for y in 652 + popup_title.y..652 + popup_title.y + popup_title.height {
        for x in 778 + popup_title.x..778 + popup_title.x + popup_title.width {
            let c = frame_pixel(&frame, x, y);
            if c == [255, 0, 255, 255] {
                magenta += 1;
            }
            if c == [30, 59, 152, 255] {
                baked_blue += 1;
            }
        }
    }
    assert!(magenta > 5, "popup translated title missing");
    assert_eq!(baked_blue, 0, "popup baked title remained");
    // Endpoint boxes also cleaned/drawn cyan.
    let min_box = opacity_popup_role_clean_box("min").unwrap();
    let mut cyan = 0usize;
    for y in 652 + min_box.y..652 + min_box.y + min_box.height {
        for x in 778 + min_box.x..778 + min_box.x + min_box.width {
            if frame_pixel(&frame, x, y) == [0, 255, 255, 255] {
                cyan += 1;
            }
        }
    }
    assert!(cyan > 1, "popup translated endpoint missing");
    // Cursor art is drawn over the track and never cleaned to transparent.
    let mut cursor_pixels = 0usize;
    for y in 652..720 {
        for x in 778..1060 {
            if frame_pixel(&frame, x, y) == [250, 250, 250, 255] {
                cursor_pixels += 1;
            }
        }
    }
    assert!(cursor_pixels > 10, "popup cursor not drawn");

    // Confirm title-return overlay uses discovered prompt/button assets with cleaned labels.
    let mut app = app_with_ui_pack(&dir, &save_dir, UiPack::default());
    app.title_return_confirm_active = true;
    let frame = app.render_frame().unwrap().0;
    // Confirm prompt title geometry at (492,316) 293x30; baked white glyph removed.
    let g = confirm_prompt_expected_geometry("title").unwrap();
    let mut green = 0usize;
    let mut baked_white = 0usize;
    for y in g.origin_y..g.origin_y + g.height {
        for x in g.origin_x..g.origin_x + g.width {
            let c = frame_pixel(&frame, x, y);
            if c == [0, 255, 0, 255] {
                green += 1;
            }
            if c == [255, 255, 255, 255] {
                baked_white += 1;
            }
        }
    }
    // UiPack default resolves labels only in mode on; with default off no overlay
    // is enabled, so rebuild with explicit on mode and styles.
    assert_eq!(green, 0);
    let _ = baked_white;
    let pack_on = UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "on",
                "built_in_defaults": false,
                "confirm": {"title": "Confirm Title", "yes": "Aye", "no": "Nope"},
                "style": {
                    "confirm_prompt": {"fill": "#00FF00", "outline": "#00FF00", "outline_px": 0},
                    "confirm_button": {"fill": "#FFFF00", "outline": "#FFFF00", "outline_px": 0}
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let mut app = app_with_ui_pack(&dir, &save_dir, pack_on);
    app.title_return_confirm_active = true;
    let frame = app.render_frame().unwrap().0;
    let mut green = 0usize;
    let mut yellow = 0usize;
    for y in g.origin_y..g.origin_y + g.height {
        for x in g.origin_x..g.origin_x + g.width {
            if frame_pixel(&frame, x, y) == [0, 255, 0, 255] {
                green += 1;
            }
        }
    }
    for y in 360..408 {
        for x in 473..626 {
            if frame_pixel(&frame, x, y) == [255, 255, 0, 255] {
                yellow += 1;
            }
        }
    }
    assert!(green > 5, "confirm prompt translated label missing");
    assert!(yellow > 5, "confirm yes button translated label missing");
}
