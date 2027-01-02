#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use std::process::Command;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::binary::Diagnostic;
use kaguya_native::persistence::{
    CONFIG_FORMAT, GameConfig, SaveStore, SlotFamily, SlotMetadata, V58_NORMAL_MAX_SLOTS,
    V58_QUICK_AUTO_MAX_SLOTS, v58_max_slots_for_family,
};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::save_load::*;
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_DOWN, SDLK_ESCAPE, SDLK_LEFT, SDLK_PAGEDOWN,
    SDLK_PAGEUP, SDLK_RIGHT, SDLK_TAB, SDLK_UP, Sdl, SyntheticSDL3,
};
use kaguya_native::system::{SaveLoadMode, SaveLoadTab};
use kaguya_native::ui::{Rect, scaled_rect};
use kaguya_native::ui_pack::*;
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Synthetic clean-room fixture builders (geometry/colour only)

fn rows_solid(w: u32, h: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; w as usize]; h as usize]
}

fn ap2(rect: Rect, color: [u8; 4]) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &rows_solid(rect.width as u32, rect.height as u32, color),
        24,
        b"",
    )
}

fn ap2_rows(rect: Rect, rows: &Rows) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        rows,
        24,
        b"",
    )
}

fn ap_legacy(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    build_ap(w, h, &rows_solid(w, h, color), 32, b"")
}

fn bmp_solid(w: i32, h: i32, color: [u8; 4]) -> Vec<u8> {
    build_bmp(w, h, &rows_solid(w as u32, h as u32, color), 24, false, None, 0, b"")
}

fn chrome_base_rows(bg: [u8; 4], header: [u8; 4]) -> Rows {
    let mut rows = rows_solid(1280, 720, bg);
    for row in rows.iter_mut().take(120) {
        for px in row.iter_mut() {
            *px = header;
        }
    }
    rows
}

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

fn state_colors(role: u8, state: &str) -> [u8; 4] {
    let offset = match state {
        "normal" => 0u8,
        "off" => 1,
        "selected" => 2,
        "hover" => 3,
        "click" => 4,
        "off_hover" => 5,
        _ => 6,
    };
    [
        20u8.wrapping_add(role.wrapping_mul(17)).wrapping_add(offset * 3),
        40u8.wrapping_add(offset.wrapping_mul(25)),
        60u8.wrapping_add(role.wrapping_mul(11)),
        255,
    ]
}

struct Fixture {
    dir: PathBuf,
    save_dir: PathBuf,
}

fn write_fixture(tmp: &TempDir, name: &str, localized_tokens: bool) -> Fixture {
    let dir = tmp.path.join(name);
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![("scr.arc".into(), "DVD-ROM".into()), ("vrm.arc".into(), "DVD-ROM".into())];
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &main_script())];

    // Chrome bases (dominant alpha 179 + opaque header >=5%).
    for (stem, bg, header) in [
        ("save_base", [212, 118, 158, 179], [250, 220, 236, 255]),
        ("load_base", [86, 126, 190, 179], [210, 228, 252, 255]),
        ("quick_base", [96, 138, 186, 179], [212, 230, 252, 255]),
        ("auto_base", [104, 128, 178, 179], [214, 226, 248, 255]),
    ] {
        let rows = chrome_base_rows(bg, header);
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{stem}.alp"),
            &ap2_rows(Rect::new(0, 0, 1280, 720), &rows),
        ));
    }
    // Dim primary (uniform alpha 161) and legacy fallback (uniform alpha 44).
    assets.push(AssetSpec::new(
        "vrm",
        "dim_overlay.alp",
        &ap2(Rect::new(0, 0, 1280, 720), [0, 0, 0, 161]),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "dim_legacy.alp",
        &ap_legacy(1280, 720, [0, 0, 0, 44]),
    ));
    // Unrelated full-screen overlay with dominant alpha 102 must be excluded.
    let mut other_rows = rows_solid(1280, 720, [10, 20, 30, 102]);
    for row in other_rows.iter_mut().take(100) {
        for px in row.iter_mut() {
            *px = [10, 20, 30, 228];
        }
    }
    assets.push(AssetSpec::new(
        "vrm",
        "other_overlay.alp",
        &ap2_rows(Rect::new(0, 0, 1280, 720), &other_rows),
    ));

    // Tabs at rows/states.
    for (family, y_normal, y_selected, y_hover, y_click) in [
        ("normal", 176, 166, 169, 169),
        ("quick", 299, 289, 292, 292),
        ("auto", 422, 412, 415, 415),
    ] {
        let base = format!("tab_{family}");
        for (state, rect) in [
            ("normal", Rect::new(0, y_normal, 119, 85)),
            ("selected", Rect::new(0, y_selected, 131, 105)),
            ("hover", Rect::new(0, y_hover, 128, 99)),
            ("click", Rect::new(0, y_click, 128, 96)),
        ] {
            let color = state_colors(family.len() as u8, state);
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{base}_{state}.alp"),
                &ap2(rect, color),
            ));
        }
    }

    // Page arrows and display button.
    for (role, x) in [("prev", 351), ("next", 766)] {
        for state in ["normal", "off", "hover", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("pg_{role}_{state}.alp"),
                &ap2(
                    Rect::new(x, 125, 56, 56),
                    state_colors(role.len() as u8, state),
                ),
            ));
        }
    }
    for (state, rect) in [
        ("normal", Rect::new(1036, 114, 170, 67)),
        ("off", Rect::new(1036, 114, 170, 66)),
        ("hover", Rect::new(1033, 111, 176, 73)),
        ("click", Rect::new(1031, 110, 179, 72)),
    ] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("pg_disp_{state}.alp"),
            &ap2(rect, state_colors(77, state)),
        ));
    }

    // Page header digits 18x35 legacy AP.
    for digit in 0..10u8 {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("ph{digit}.alp"),
            &ap_legacy(18, 35, [30 + digit * 10, 40, 80, 255]),
        ));
    }

    // Popup legacy assets.
    assets.push(AssetSpec::new("vrm", "pop_bar.alp", &ap_legacy(25, 398, [80, 90, 120, 255])));
    assets.push(AssetSpec::new("vrm", "pop_new.alp", &ap_legacy(41, 30, [240, 60, 120, 255])));
    for state in ["normal", "click"] {
        let color = state_colors(3, state);
        assets.push(AssetSpec::new("vrm", &format!("pop_slide_{state}.alp"), &ap_legacy(25, 51, color)));
    }
    for state in ["normal", "off", "hover", "click", "off_hover"] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("pop_btn_{state}.alp"),
            &ap_legacy(170, 33, state_colors(4, state)),
        ));
    }
    for digit in 0..10u8 {
        for state in ["normal", "hover", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("pd{digit}_{state}.alp"),
                &ap_legacy(13, 24, state_colors(5, state)),
            ));
        }
    }
    for state in ["normal", "off", "hover", "click"] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("pop_up_{state}.alp"),
            &ap_legacy(170, 35, state_colors(6, state)),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("pop_down_{state}.alp"),
            &ap_legacy(170, 35, state_colors(7, state)),
        ));
    }

    // Save/load switch families: to_save has off state; to_load has 3 states.
    for (role, states, rects) in [
        (
            "to_save",
            vec!["normal", "off", "hover", "click"],
            vec![
                ("normal", Rect::new(12, 634, 263, 77)),
                ("off", Rect::new(12, 634, 263, 77)),
                ("hover", Rect::new(7, 629, 273, 87)),
                ("click", Rect::new(7, 629, 273, 84)),
            ],
        ),
        (
            "to_load",
            vec!["normal", "hover", "click"],
            vec![
                ("normal", Rect::new(12, 634, 263, 77)),
                ("hover", Rect::new(7, 629, 273, 87)),
                ("click", Rect::new(7, 629, 273, 84)),
            ],
        ),
    ] {
        let _ = states;
        for (state, rect) in rects {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("sw_{role}_{state}.alp"),
                &ap2(rect, state_colors(role.len() as u8, state)),
            ));
        }
    }

    // Title / cancel / bulk-delete save families and L-prefixed load twins.
    for (variant, prefix) in [("save", ""), ("load", "L")] {
        for state in ["normal", "hover", "click"] {
            let (rect, role) = match state {
                "hover" => (Rect::new(484, 629, 237, 87), 11),
                "click" => (Rect::new(484, 629, 236, 83), 12),
                _ => (Rect::new(489, 634, 227, 77), 10),
            };
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}ttl_{state}.alp"),
                &ap2(rect, state_colors(role, state)),
            ));
        }
        if variant == "load" {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}ttl_off.alp"),
                &ap2(Rect::new(489, 634, 227, 77), state_colors(13, "off")),
            ));
        }
        for (state, rect) in [
            ("normal", Rect::new(745, 634, 190, 77)),
            ("hover", Rect::new(740, 629, 200, 87)),
            ("click", Rect::new(740, 629, 200, 84)),
        ] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}cancel_{state}.alp"),
                &ap2(rect, state_colors(14, state)),
            ));
        }
        for (state, rect) in [
            ("normal", Rect::new(1046, 664, 154, 48)),
            ("off", Rect::new(1046, 664, 154, 48)),
            ("hover", Rect::new(1043, 661, 160, 54)),
            ("click", Rect::new(1039, 657, 168, 59)),
        ] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}bulk_{state}.alp"),
                &ap2(rect, state_colors(15, state)),
            ));
        }
        // Card frame legacy AP 259x194.
        for state in ["normal", "hover"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}card_{state}.alp"),
                &ap_legacy(259, 194, state_colors(16, state)),
            ));
        }
        // Empty/NEW/blank/colons/slash/delete-X.
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}nodata.alp"),
            &ap_legacy(236, 133, [190 + prefix.len() as u8 * 10, 194, 206, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}blank.bmp"),
            &bmp_solid(294, 166, [110 + prefix.len() as u8 * 30, 140, 170, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}newbadge.alp"),
            &ap_legacy(60, 37, [244, 54, 118, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}colon.alp"),
            &ap_legacy(4, 14, [40, 44, 58, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}slash.alp"),
            &ap_legacy(6, 19, [40, 44, 58, 255]),
        ));
        for state in ["normal", "off", "hover", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}delx_{state}.alp"),
                &ap_legacy(24, 21, state_colors(18, state)),
            ));
        }
        for digit in 1..=8u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}slot{digit}.alp"),
                &ap_legacy(15, 17, [50, 60, 90, 255]),
            ));
        }
        for digit in 0..10u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}ts{digit}.alp"),
                &ap_legacy(10, 18, [50, 60, 90, 255]),
            ));
        }
    }

    // Confirmation frames (3 x 556x413 @378,116).
    for (stem, color) in [
        ("save_frame", [232, 148, 186, 255]),
        ("overwrite_frame", [238, 164, 196, 255]),
        ("load_frame", [126, 156, 226, 255]),
    ] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{stem}.alp"),
            &ap2(Rect::new(378, 116, 556, 413), color),
        ));
    }
    // Confirm buttons (left/right, save + L-prefixed load twins).
    for (prefix, role_base, role) in [("", "save", 20u8), ("L", "load", 21u8)] {
        for state in ["normal", "hover", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}btn_{role_base}_confirm_{state}.alp"),
                &ap2(
                    Rect::new(434, 458, 200, 47),
                    state_colors(role, state),
                ),
            ));
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}btn_{role_base}_cancel_{state}.alp"),
                &ap2(
                    Rect::new(666, 458, 200, 47),
                    state_colors(role + 1, state),
                ),
            ));
        }
    }
    // Confirm glyph sets.
    for (_variant, prefix) in [("save", ""), ("load", "L")] {
        for digit in 1..=8u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}fi{digit}.alp"),
                &ap_legacy(22, 34, [54, 60, 78, 255]),
            ));
        }
        for digit in 0..10u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}fp{digit}.alp"),
                &ap_legacy(20, 28, [54, 60, 78, 255]),
            ));
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}fd{digit}.alp"),
                &ap_legacy(12, 17, [54, 60, 78, 255]),
            ));
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}ft{digit}.alp"),
                &ap_legacy(16, 23, [54, 60, 78, 255]),
            ));
        }
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}cs.alp"),
            &ap_legacy(10, 20, [54, 60, 78, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}cc.alp"),
            &ap_legacy(5, 17, [54, 60, 78, 255]),
        ));
    }
    for digit in 0..10u8 {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("cp{digit}.alp"),
            &ap_legacy(18, 26, [54, 60, 78, 255]),
        ));
    }
    for (stem, color) in [
        ("quick_badge", [230, 130, 170, 255]),
        ("auto_badge", [120, 150, 214, 255]),
    ] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{stem}.alp"),
            &ap2(Rect::new(501, 189, 100, 37), color),
        ));
    }
    // Prompt strips and generic frames by exact rectangle.
    for (stem, rect, color) in [
        ("msg_qsave", Rect::new(480, 315, 318, 31), [70, 80, 110, 255]),
        ("msg_qload", Rect::new(480, 316, 318, 30), [72, 84, 116, 255]),
        ("msg_title", Rect::new(492, 316, 293, 30), [74, 88, 120, 255]),
        ("msg_init", Rect::new(489, 316, 295, 30), [76, 90, 124, 255]),
        ("msg_exit", Rect::new(491, 315, 294, 31), [78, 92, 128, 255]),
        ("msg_char", Rect::new(494, 327, 314, 26), [80, 94, 132, 255]),
        ("dp_slot", Rect::new(366, 281, 560, 65), [180, 90, 130, 255]),
        ("dp_page", Rect::new(366, 281, 576, 65), [184, 96, 134, 255]),
        ("dp_quick", Rect::new(332, 281, 616, 65), [188, 102, 138, 255]),
        ("dp_auto", Rect::new(350, 281, 578, 65), [192, 108, 142, 255]),
        ("small_frame", Rect::new(399, 298, 491, 122), [42, 48, 68, 255]),
        ("large_frame", Rect::new(289, 253, 701, 173), [44, 50, 72, 255]),
    ] {
        assets.push(AssetSpec::new("vrm", &format!("{stem}.alp"), &ap2(rect, color)));
    }
    for (role, rect) in [("yes", Rect::new(473, 360, 153, 48)), ("no", Rect::new(654, 360, 153, 48))] {
        for state in ["normal", "hover", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{role}_{state}.alp"),
                &ap2(rect, state_colors(if role == "yes" { 24 } else { 26 }, state)),
            ));
        }
    }
    if localized_tokens {
        // Replace page arrows with an unknown token vocabulary to test pack
        // state_tokens discovery resolution.
        assets.retain(|asset| {
            !(asset.archive == "vrm"
                && (asset.name.starts_with("pg_prev_") || asset.name.starts_with("pg_next_")))
        });
        for (role, x) in [("prev", 351), ("next", 766)] {
            for (token, color) in [
                ("alpha", [10, 20, 40, 255]),
                ("beta", [50, 60, 80, 255]),
                ("gamma", [90, 100, 120, 255]),
                ("delta", [130, 140, 160, 255]),
            ] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("pg_{role}_{token}.alp"),
                    &ap2(Rect::new(x, 125, 56, 56), color),
                ));
            }
        }
    }
    write_game_dir(&dir, &params, &message_fixture(), &assets);
    let save_dir = tmp.path.join(format!("{name}_saves"));
    Fixture { dir, save_dir }
}

fn headless_app(fixture: &Fixture, ui_pack: Option<UiPack>, show_title: bool) -> InteractiveApp {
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
            show_title_menu: show_title,
            ui_pack,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    app.present_frame().unwrap();
    app
}

fn all_selector_pack() -> UiPack {
    // Explicit selectors for every save/load role using synthetic stems/entries.
    UiPack::from_value(&json!({
        "schema_version": 1,
        "engine_family": "v5.8-new",
        "save_load": {
            "assets": {
                "load_variant_prefix": "L",
                "state_tokens": {"normal":"normal","off":"off","hover":"hover","click":"click","selected":"selected"},
                "bases": {
                    "save": "save_base.alp",
                    "load_normal": "load_base.alp",
                    "load_quick": "quick_base.alp",
                    "load_auto": "auto_base.alp"
                },
                "dim_layer": {"primary": "dim_overlay.alp", "fallback": "dim_legacy.alp"},
                "tabs": {
                    "normal": {"stem": "tab_normal", "states": {"normal":"tab_normal_normal.alp","selected":"tab_normal_selected.alp","hover":"tab_normal_hover.alp","click":"tab_normal_click.alp"}},
                    "quick": {"stem": "tab_quick", "states": {"normal":"tab_quick_normal.alp","selected":"tab_quick_selected.alp","hover":"tab_quick_hover.alp","click":"tab_quick_click.alp"}},
                    "auto": {"stem": "tab_auto", "states": {"normal":"tab_auto_normal.alp","selected":"tab_auto_selected.alp","hover":"tab_auto_hover.alp","click":"tab_auto_click.alp"}}
                },
                "page": {
                    "prev": {"stem": "pg_prev", "states": {"normal":"pg_prev_normal.alp","off":"pg_prev_off.alp","hover":"pg_prev_hover.alp","click":"pg_prev_click.alp"}},
                    "next": {"stem": "pg_next", "states": {"normal":"pg_next_normal.alp","off":"pg_next_off.alp","hover":"pg_next_hover.alp","click":"pg_next_click.alp"}},
                    "display_button": {"stem": "pg_disp", "states": {"normal":"pg_disp_normal.alp","off":"pg_disp_off.alp","hover":"pg_disp_hover.alp","click":"pg_disp_click.alp"}},
                    "popup_bar": "pop_bar.alp",
                    "popup_button": {"stem": "pop_btn", "states": {"normal":"pop_btn_normal.alp","off":"pop_btn_off.alp","hover":"pop_btn_hover.alp","click":"pop_btn_click.alp","off_hover":"pop_btn_off_hover.alp"}},
                    "popup_up": {"stem": "pop_up", "states": {"normal":"pop_up_normal.alp","off":"pop_up_off.alp","hover":"pop_up_hover.alp","click":"pop_up_click.alp"}},
                    "popup_down": {"stem": "pop_down", "states": {"normal":"pop_down_normal.alp","off":"pop_down_off.alp","hover":"pop_down_hover.alp","click":"pop_down_click.alp"}},
                    "popup_new": "pop_new.alp",
                    "slide": {"stem": "pop_slide", "states": {"normal":"pop_slide_normal.alp","click":"pop_slide_click.alp"}}
                },
                "card": {
                    "save": {"stem": "card", "states": {"normal":"card_normal.alp","hover":"card_hover.alp"}},
                    "load": {"stem": "Lcard", "states": {"normal":"Lcard_normal.alp","hover":"Lcard_hover.alp"}},
                    "nodata": {"save": "nodata.alp", "load": "Lnodata.alp"},
                    "blank_thumbnail": {"save": "blank.bmp", "load": "Lblank.bmp"},
                    "new_badge": {"save": "newbadge.alp", "load": "Lnewbadge.alp"},
                    "slot_digits": {
                        "save": ["slot1.alp","slot2.alp","slot3.alp","slot4.alp","slot5.alp","slot6.alp","slot7.alp","slot8.alp"],
                        "load": ["Lslot1.alp","Lslot2.alp","Lslot3.alp","Lslot4.alp","Lslot5.alp","Lslot6.alp","Lslot7.alp","Lslot8.alp"]
                    },
                    "timestamp_digits": {
                        "save": ["ts0.alp","ts1.alp","ts2.alp","ts3.alp","ts4.alp","ts5.alp","ts6.alp","ts7.alp","ts8.alp","ts9.alp"],
                        "load": ["Lts0.alp","Lts1.alp","Lts2.alp","Lts3.alp","Lts4.alp","Lts5.alp","Lts6.alp","Lts7.alp","Lts8.alp","Lts9.alp"]
                    },
                    "colon": {"save": "colon.alp", "load": "Lcolon.alp"},
                    "slash": {"save": "slash.alp", "load": "Lslash.alp"},
                    "delete_x": {
                        "save": {"stem": "delx", "states": {"normal":"delx_normal.alp","off":"delx_off.alp","hover":"delx_hover.alp","click":"delx_click.alp"}},
                        "load": {"stem": "Ldelx", "states": {"normal":"Ldelx_normal.alp","off":"Ldelx_off.alp","hover":"Ldelx_hover.alp","click":"Ldelx_click.alp"}}
                    }
                },
                "switch_buttons": {
                    "to_save": {"stem": "sw_to_save", "states": {"normal":"sw_to_save_normal.alp","off":"sw_to_save_off.alp","hover":"sw_to_save_hover.alp","click":"sw_to_save_click.alp"}},
                    "to_load": {"stem": "sw_to_load", "states": {"normal":"sw_to_load_normal.alp","hover":"sw_to_load_hover.alp","click":"sw_to_load_click.alp"}}
                },
                "title_button": {
                    "save": {"stem": "ttl", "states": {"normal":"ttl_normal.alp","hover":"ttl_hover.alp","click":"ttl_click.alp"}},
                    "load": {"stem": "Lttl", "states": {"normal":"Lttl_normal.alp","off":"Lttl_off.alp","hover":"Lttl_hover.alp","click":"Lttl_click.alp"}}
                },
                "cancel_button": {
                    "save": {"stem": "cancel", "states": {"normal":"cancel_normal.alp","hover":"cancel_hover.alp","click":"cancel_click.alp"}},
                    "load": {"stem": "Lcancel", "states": {"normal":"Lcancel_normal.alp","hover":"Lcancel_hover.alp","click":"Lcancel_click.alp"}}
                },
                "bulk_delete_button": {
                    "save": {"stem": "bulk", "states": {"normal":"bulk_normal.alp","off":"bulk_off.alp","hover":"bulk_hover.alp","click":"bulk_click.alp"}},
                    "load": {"stem": "Lbulk", "states": {"normal":"Lbulk_normal.alp","off":"Lbulk_off.alp","hover":"Lbulk_hover.alp","click":"Lbulk_click.alp"}}
                },
                "confirm": {
                    "frames": {"save": "save_frame.alp", "overwrite": "overwrite_frame.alp", "load": "load_frame.alp"},
                    "buttons": {
                        "save_confirm": {"stem": "btn_save_confirm", "states": {"normal":"btn_save_confirm_normal.alp","hover":"btn_save_confirm_hover.alp","click":"btn_save_confirm_click.alp"}},
                        "save_cancel": {"stem": "btn_save_cancel", "states": {"normal":"btn_save_cancel_normal.alp","hover":"btn_save_cancel_hover.alp","click":"btn_save_cancel_click.alp"}},
                        "load_confirm": {"stem": "Lbtn_load_confirm", "states": {"normal":"Lbtn_load_confirm_normal.alp","hover":"Lbtn_load_confirm_hover.alp","click":"Lbtn_load_confirm_click.alp"}},
                        "load_cancel": {"stem": "Lbtn_load_cancel", "states": {"normal":"Lbtn_load_cancel_normal.alp","hover":"Lbtn_load_cancel_hover.alp","click":"Lbtn_load_cancel_click.alp"}}
                    },
                    "page_digits": ["cp0.alp","cp1.alp","cp2.alp","cp3.alp","cp4.alp","cp5.alp","cp6.alp","cp7.alp","cp8.alp","cp9.alp"],
                    "file_index_digits": {
                        "save": ["fi1.alp","fi2.alp","fi3.alp","fi4.alp","fi5.alp","fi6.alp","fi7.alp","fi8.alp"],
                        "load": ["Lfi1.alp","Lfi2.alp","Lfi3.alp","Lfi4.alp","Lfi5.alp","Lfi6.alp","Lfi7.alp","Lfi8.alp"]
                    },
                    "file_page_digits": {
                        "save": ["fp0.alp","fp1.alp","fp2.alp","fp3.alp","fp4.alp","fp5.alp","fp6.alp","fp7.alp","fp8.alp","fp9.alp"],
                        "load": ["Lfp0.alp","Lfp1.alp","Lfp2.alp","Lfp3.alp","Lfp4.alp","Lfp5.alp","Lfp6.alp","Lfp7.alp","Lfp8.alp","Lfp9.alp"]
                    },
                    "file_date_digits": {
                        "save": ["fd0.alp","fd1.alp","fd2.alp","fd3.alp","fd4.alp","fd5.alp","fd6.alp","fd7.alp","fd8.alp","fd9.alp"],
                        "load": ["Lfd0.alp","Lfd1.alp","Lfd2.alp","Lfd3.alp","Lfd4.alp","Lfd5.alp","Lfd6.alp","Lfd7.alp","Lfd8.alp","Lfd9.alp"]
                    },
                    "file_time_digits": {
                        "save": ["ft0.alp","ft1.alp","ft2.alp","ft3.alp","ft4.alp","ft5.alp","ft6.alp","ft7.alp","ft8.alp","ft9.alp"],
                        "load": ["Lft0.alp","Lft1.alp","Lft2.alp","Lft3.alp","Lft4.alp","Lft5.alp","Lft6.alp","Lft7.alp","Lft8.alp","Lft9.alp"]
                    },
                    "slash": {"save": "cs.alp", "load": "Lcs.alp"},
                    "colon": {"save": "cc.alp", "load": "Lcc.alp"},
                    "quick_badge": "quick_badge.alp",
                    "auto_badge": "auto_badge.alp",
                    "message_strips": {
                        "quick_save": "msg_qsave.alp", "quick_load": "msg_qload.alp",
                        "title": "msg_title.alp", "initial_settings": "msg_init.alp",
                        "exit": "msg_exit.alp", "char_select": "msg_char.alp"
                    },
                    "delete_prompts": {
                        "page_slot": "dp_slot.alp", "page_all": "dp_page.alp",
                        "quick_all": "dp_quick.alp", "auto_all": "dp_auto.alp"
                    },
                    "small_frame": "small_frame.alp",
                    "large_frame": "large_frame.alp",
                    "yes": {"stem": "yes", "states": {"normal":"yes_normal.alp","hover":"yes_hover.alp","click":"yes_click.alp"}},
                    "no": {"stem": "no", "states": {"normal":"no_normal.alp","hover":"no_hover.alp","click":"no_click.alp"}}
                }
            },
            "display_labels": {
                "save": "Store", "load": "Restore", "normal": "Standard",
                "quick": "Fast", "auto": "Auto", "confirm": "Apply",
                "cancel": "Back", "delete": "Remove", "yes": "Yep", "no": "Nope",
                "error": "Failure", "page": "Sheet"
            }
        },
        "save_load_config": {
            "ui_state_in_slot_app": false,
            "new_flag_key": "unseen_marker",
            "reset_new_on": "never",
            "percentage_rounding": "round"
        }
    }))
    .unwrap()
}

fn click_hit_center(app: &mut InteractiveApp, hit: &kaguya_native::render::MenuHitRegion) {
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (hit.rect.x + hit.rect.width / 2) as f32,
        (hit.rect.y + hit.rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        (hit.rect.x + hit.rect.width / 2) as f32,
        (hit.rect.y + hit.rect.height / 2) as f32,
        None,
    ));
}

fn find_hit(app: &InteractiveApp, id: i32) -> kaguya_native::render::MenuHitRegion {
    app.last_save_load_hits
        .iter()
        .find(|hit| hit.index == id)
        .cloned()
        .unwrap_or_else(|| panic!("missing hit {id} in {:?}", app.last_save_load_hits))
}

fn frame_pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = ((y * frame.width + x) * 4) as usize;
    [frame.rgba[o], frame.rgba[o + 1], frame.rgba[o + 2], frame.rgba[o + 3]]
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

#[test]
fn ui_pack_parser_validation_partial_packs_warnings_and_config() {
    let minimal = UiPack::from_json_str("{}").unwrap();
    assert_eq!(minimal.schema_version, 1);
    assert_eq!(minimal.save_load.layout.page_count, 50);
    assert_eq!(minimal.save_load.layout.rows, 2);
    assert_eq!(minimal.save_load.layout.columns, 4);
    assert_eq!(minimal.save_load.layout.quick_auto_slots, 8);
    assert_eq!(minimal.save_load.layout.card_origins[0], [159, 215]);
    assert_eq!(minimal.save_load.layout.card_origins[7], [972, 418]);
    assert_eq!(minimal.save_load.layout.page_digit_positions[0], [604, 132]);
    assert_eq!(minimal.save_load.layout.timestamp_positions[12], [221, 166]);
    assert_eq!(minimal.save_load_config.new_flag_key, "is_new");
    assert_eq!(minimal.save_load_config.reset_new_on.as_str(), "load");
    assert_eq!(minimal.save_load.display_labels.save, "Save");

    assert!(UiPack::from_json_str(r#"{"schema_version": 2}"#).is_err());
    assert!(UiPack::from_json_str("[]").is_err());

    let partial = UiPack::from_json_str(
        r#"{
            "schema_version": 1,
            "engine_family": "v5.8-new",
            "gallery": {"common": {}},
            "music": {"layout": {}},
            "selection": {"assets": {}},
            "title": {"title": {}},
            "unknown_top": 1,
            "save_load": {
                "layout": {
                    "page_count": 30,
                    "rows": 3,
                    "columns": 4,
                    "card_origins": [[1,2]],
                    "card_size": [10, -5],
                    "thumbnail_rect": [1,2,3,0],
                    "timestamp_positions": [[1,2]],
                    "page_digit_positions": [[0,0],[0,0],[0,0],[0,0],[0,0],[0,0]]
                },
                "assets": {
                    "load_variant_prefix": "",
                    "state_position": "prefix",
                    "state_separator": "_",
                    "state_tokens": {"normal": "n", "click": "c"},
                    "bases": {"save": "save_base.alp"},
                    "card": {
                        "slot_digits": {"save": ["a","b"], "load": []},
                        "unknown_role": {}
                    },
                    "unknown_asset": true
                },
                "display_labels": {"save": "Custom", "unknown_label": "ignored"}
            },
            "save_load_config": {
                "ui_state_in_slot_app": false,
                "new_flag_key": "seen",
                "reset_new_on": "never",
                "percentage_rounding": "round",
                "unknown_cfg": 1
            }
        }"#,
    )
    .unwrap();
    assert_eq!(partial.engine_family.as_deref(), Some("v5.8-new"));
    assert!(partial.gallery.is_some() && partial.music.is_some());
    assert!(!partial.warnings.iter().any(|w| w.contains("gallery")));
    assert!(!partial.warnings.iter().any(|w| w.contains("music")));
    assert!(partial.warnings.iter().any(|w| w.contains("unknown_top")));
    assert!(partial.warnings.iter().any(|w| w.contains("unknown_asset")));
    assert!(partial.warnings.iter().any(|w| w.contains("rows/columns")));
    assert!(partial.warnings.iter().any(|w| w.contains("card_origins")));
    assert!(partial.warnings.iter().any(|w| w.contains("card_size")));
    assert!(partial.warnings.iter().any(|w| w.contains("thumbnail_rect")));
    assert!(partial.warnings.iter().any(|w| w.contains("timestamp_positions")));
    assert!(partial.warnings.iter().any(|w| w.contains("slot_digits")));
    assert!(partial.warnings.iter().any(|w| w.contains("unknown_role")));
    assert!(partial.warnings.iter().any(|w| w.contains("unknown_label")));
    assert_eq!(partial.save_load.layout.page_count, 30);
    // Malformed geometry fields were rejected independently -> defaults kept.
    assert_eq!(partial.save_load.layout.rows, 2);
    assert_eq!(partial.save_load.layout.columns, 4);
    assert_eq!(partial.save_load.layout.card_origins[0], [159, 215]);
    assert_eq!(partial.save_load.layout.card_size, [259, 194]);
    assert_eq!(partial.save_load.layout.thumbnail_rect, Rect::new(10, 5, 236, 133));
    assert_eq!(partial.save_load.layout.timestamp_positions[0], [52, 166]);
    assert_eq!(partial.save_load.assets.bases.save.as_deref(), Some("save_base.alp"));
    assert_eq!(partial.save_load.assets.state_position, StatePosition::Prefix);
    assert_eq!(partial.save_load.assets.state_separator, "_");
    assert_eq!(
        partial.save_load.assets.load_variant_prefix,
        PrefixOverride::Disabled
    );
    assert_eq!(partial.save_load.display_labels.save, "Custom");
    assert_eq!(partial.save_load_config.ui_state_in_slot_app, false);
    assert_eq!(partial.save_load_config.new_flag_key, "seen");
    assert_eq!(partial.save_load_config.reset_new_on.as_str(), "never");
    assert_eq!(partial.save_load_config.percentage_rounding.as_str(), "round");

    // Empty pack file path/label errors are explicit.
    assert!(UiPack::from_json_str("{not json").is_err());
}

#[test]
fn discovery_resolves_synthetic_archive_overrides_diagnostics_and_fallbacks() {
    let tmp = TempDir::new("r35_discovery");
    let fixture = write_fixture(&tmp, "full", false);
    let game = kaguya_native::game::Game::load(&fixture.dir).unwrap();
    let mut diags = Vec::new();
    let resolved = resolve_save_load_assets(&game, None, &mut diags);
    assert_eq!(resolved.load_prefix.as_deref(), Some("L"));
    assert_eq!(
        resolved.get("base.save").unwrap().label(),
        "save_base.alp"
    );
    assert_eq!(
        resolved.get("base.load_normal").unwrap().label(),
        "load_base.alp"
    );
    assert_eq!(
        resolved.get("base.load_quick").unwrap().label(),
        "quick_base.alp"
    );
    assert_eq!(
        resolved.get("base.load_auto").unwrap().label(),
        "auto_base.alp"
    );
    assert_eq!(
        resolved.get("dim.primary").unwrap().label(),
        "dim_overlay.alp"
    );
    assert_eq!(
        resolved.get("dim.fallback").unwrap().label(),
        "dim_legacy.alp"
    );
    assert_eq!(
        resolved.get("tab.normal.selected").unwrap().label(),
        "tab_normal_selected.alp"
    );
    assert_eq!(
        resolved.get("page.prev.off").unwrap().label(),
        "pg_prev_off.alp"
    );
    assert_eq!(
        resolved.get("page.display_button.normal").unwrap().label(),
        "pg_disp_normal.alp"
    );
    assert_eq!(
        resolved.get("page.popup_bar").unwrap().label(),
        "pop_bar.alp"
    );
    assert_eq!(
        resolved.get("card.save.hover").unwrap().label(),
        "card_hover.alp"
    );
    assert_eq!(
        resolved.get("card.load.normal").unwrap().label(),
        "Lcard_normal.alp"
    );
    assert_eq!(resolved.get("card.nodata.save").unwrap().label(), "nodata.alp");
    assert_eq!(resolved.get("card.nodata.load").unwrap().label(), "Lnodata.alp");
    assert_eq!(
        resolved.get("card.blank_thumbnail.save").unwrap().label(),
        "blank.bmp"
    );
    assert_eq!(
        resolved.get("card.slot_digits.load.8").unwrap().label(),
        "Lslot8.alp"
    );
    assert_eq!(
        resolved.get("card.timestamp_digits.save.9").unwrap().label(),
        "ts9.alp"
    );
    assert_eq!(
        resolved.get("card.delete_x.load.click").unwrap().label(),
        "Ldelx_click.alp"
    );
    assert_eq!(
        resolved.get("switch.to_save.off").unwrap().label(),
        "sw_to_save_off.alp"
    );
    assert_eq!(
        resolved.get("switch.to_load.normal").unwrap().label(),
        "sw_to_load_normal.alp"
    );
    assert_eq!(
        resolved.get("title.load.off").unwrap().label(),
        "Lttl_off.alp"
    );
    assert_eq!(
        resolved.get("confirm.frame.save").unwrap().label(),
        "save_frame.alp"
    );
    assert_eq!(
        resolved.get("confirm.frame.load").unwrap().label(),
        "load_frame.alp"
    );
    assert_eq!(
        resolved.get("confirm.frame.overwrite").unwrap().label(),
        "overwrite_frame.alp"
    );
    assert_eq!(
        resolved.get("confirm.button.load_confirm.normal").unwrap().label(),
        "Lbtn_load_confirm_normal.alp"
    );
    assert_eq!(
        resolved.get("confirm.quick_badge").unwrap().label(),
        "quick_badge.alp"
    );
    assert_eq!(
        resolved.get("confirm.auto_badge").unwrap().label(),
        "auto_badge.alp"
    );
    assert_eq!(
        resolved.get("confirm.message_strip.title").unwrap().label(),
        "msg_title.alp"
    );
    assert_eq!(
        resolved.get("confirm.delete_prompt.page_slot").unwrap().label(),
        "dp_slot.alp"
    );
    assert_eq!(
        resolved.get("confirm.yes.normal").unwrap().label(),
        "yes_normal.alp"
    );
    assert_eq!(
        resolved.get("page.header_digits.0").unwrap().label(),
        "ph0.alp"
    );
    // Ambiguous popup up/down families remain diagnostics rather than arbitrary order.
    assert!(resolved.unresolved_roles.iter().any(|r| r == "page.popup_up"));
    assert!(resolved.unresolved_roles.iter().any(|r| r == "page.popup_down"));
    assert!(diags.iter().any(|d| d.code == "save_load.role_unresolved"));

    // Explicit all-selector pack resolves every role; unknown/ambiguous selectors warn.
    let pack = all_selector_pack();
    let mut override_diags = Vec::new();
    let overridden = resolve_save_load_assets(&game, Some(&pack), &mut override_diags);
    assert!(overridden.get("base.save").is_some());
    assert!(overridden.get("page.popup_up.click").unwrap().label() == "pop_up_click.alp");
    assert!(overridden.get("page.popup_down.click").unwrap().label() == "pop_down_click.alp");
    assert!(overridden.override_roles.iter().any(|r| r == "base.save"));
    assert!(overridden
        .get("confirm.button.save_confirm.click")
        .is_some());
    assert!(overridden
        .get("bases_irrelevant_none")
        .is_none());

    // Bad selectors fall back to discovery; non-image selector warns.
    let partial_bad = UiPack::from_json_str(
        r#"{
            "schema_version": 1,
            "save_load": {
                "assets": {
                    "bases": {
                        "save": "missing_entry",
                        "load_normal": "main.scr"
                    },
                    "cancel_button": {"save": {"stem": "cancel", "states": {}}}
                },
                "display_labels": {"save": "Ignored label"}
            }
        }"#,
    )
    .unwrap();
    let mut bad_diags = Vec::new();
    let fallback = resolve_save_load_assets(&game, Some(&partial_bad), &mut bad_diags);
    assert_eq!(fallback.get("base.save").unwrap().label(), "save_base.alp");
    assert_eq!(fallback.get("base.load_normal").unwrap().label(), "load_base.alp");
    assert!(bad_diags
        .iter()
        .any(|d| d.code == "save_load.selector_unresolved"));
    assert!(bad_diags
        .iter()
        .any(|d| d.code == "save_load.selector_not_image"));

    // Stem + state-token synthesis with separator '_' resolves without explicit selectors.
    let synth_pack = UiPack::from_json_str(
        r#"{
            "schema_version": 1,
            "save_load": {
                "assets": {
                    "state_separator": "_",
                    "cancel_button": {
                        "save": {"stem": "cancel", "states": {}}
                    }
                }
            }
        }"#,
    )
    .unwrap();
    let mut synth_diags = Vec::new();
    let synth = resolve_save_load_assets(&game, Some(&synth_pack), &mut synth_diags);
    assert_eq!(
        synth.get("cancel.save.normal").unwrap().label(),
        "cancel_normal.alp"
    );
    assert_eq!(
        synth.get("cancel.save.hover").unwrap().label(),
        "cancel_hover.alp"
    );

    // Localized/unknown token vocabulary: geometry-only state binding fails
    // without state_tokens and resolves when the pack supplies the vocabulary.
    let localized = write_fixture(&tmp, "tokens", true);
    let localized_game = kaguya_native::game::Game::load(&localized.dir).unwrap();
    let mut no_vocab_diags = Vec::new();
    let no_vocab =
        resolve_save_load_assets(&localized_game, None, &mut no_vocab_diags);
    assert!(no_vocab
        .unresolved_roles
        .iter()
        .any(|r| r == "page.prev"));
    assert!(no_vocab_diags
        .iter()
        .any(|d| d.code == "save_load.family_unresolved"));
    let vocab_pack = UiPack::from_json_str(
        r#"{
            "schema_version": 1,
            "save_load": {
                "assets": {
                    "state_tokens": {
                        "normal": "alpha", "off": "beta",
                        "hover": "gamma", "click": "delta"
                    }
                }
            }
        }"#,
    )
    .unwrap();
    let mut vocab_diags = Vec::new();
    let with_vocab =
        resolve_save_load_assets(&localized_game, Some(&vocab_pack), &mut vocab_diags);
    assert_eq!(
        with_vocab.get("page.prev.normal").unwrap().label(),
        "pg_prev_alpha.alp"
    );
    assert_eq!(
        with_vocab.get("page.prev.click").unwrap().label(),
        "pg_prev_delta.alp"
    );
    assert_eq!(
        with_vocab.get("page.next.hover").unwrap().label(),
        "pg_next_gamma.alp"
    );

    // Empty archive/corrupt asset: clean-room fallback, diagnostics, no panic.
    let empty_dir = tmp.path.join("empty");
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![("scr.arc".into(), "DVD-ROM".into()), ("vrm.arc".into(), "DVD-ROM".into())];
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &main_script()),
        AssetSpec::new("vrm", "broken_base.vrm", b"not-an-image"),
    ];
    write_game_dir(&empty_dir, &params, &message_fixture(), &assets);
    let empty_game = kaguya_native::game::Game::load(&empty_dir).unwrap();
    let mut empty_diags = Vec::new();
    let empty_assets = resolve_save_load_assets(&empty_game, None, &mut empty_diags);
    assert!(empty_assets.assets.is_empty());
    assert!(empty_assets
        .unresolved_roles
        .iter()
        .any(|r| r == "base.save"));
    let mut screen = SaveLoadScreen::build(&empty_game, None);
    assert!(!screen.stylized);
    assert!(screen
        .drain_diagnostics()
        .iter()
        .any(|d| d.code == "save_load.cleanroom_fallback"));
    let view = SaveLoadView::default();
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [16, 20, 30, 255]).unwrap();
    let hits = screen.render(&empty_game, &mut frame, None, &view);
    assert!(hits.iter().any(|h| h.index == SAVE_LOAD_HIT_CARD_BASE));
    assert_eq!(hits.len(), 8 + 8 + 3 + 3 + 4);
}

#[test]
fn v58_storage_mapping_capacity_flags_and_timestamp_helpers() {
    let tmp = TempDir::new("r35_mapping");
    let fixture = write_fixture(&tmp, "map", false);
    let store = SaveStore::new(&fixture.dir, Some(&fixture.save_dir));
    let mut runtime = HeadlessRuntime::from_game_dir(
        &fixture.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    runtime.run(2, None).unwrap();
    assert_eq!(V58_NORMAL_MAX_SLOTS, 400);
    assert_eq!(V58_QUICK_AUTO_MAX_SLOTS, 8);
    assert_eq!(v58_max_slots_for_family(SlotFamily::Normal), 400);
    assert_eq!(v58_max_slots_for_family(SlotFamily::Quick), 8);
    assert_eq!(v58_max_slots_for_family(SlotFamily::Auto), 8);

    for (family, slot) in [
        (SlotFamily::Normal, 1u32),
        (SlotFamily::Normal, 9),
        (SlotFamily::Normal, 400),
        (SlotFamily::Quick, 1),
        (SlotFamily::Quick, 8),
        (SlotFamily::Auto, 8),
    ] {
        runtime.vm.save_metadata = json!({
            "title": format!("{} {slot}", family.as_str()),
            "point_value": null
        });
        store
            .save_runtime_slot_family_v58(family, &mut runtime, slot, None, None)
            .unwrap();
    }
    assert!(store.slot_path_for_v58(SlotFamily::Normal, 401).is_err());
    assert!(store.slot_path_for_v58(SlotFamily::Quick, 9).is_err());
    assert!(store.slot_path_for_v58(SlotFamily::Auto, 0).is_err());
    // Legacy API capacity is preserved for older builds/tests.
    assert!(store.slot_path_for(SlotFamily::Normal, 21).is_err());

    let normal = store.list_slots_for_family_v58(SlotFamily::Normal);
    assert_eq!(normal.len(), 400);
    assert!(normal[0].exists && normal[8].exists && normal[399].exists);
    assert_eq!(normal[0].slot, 1);
    assert_eq!(normal[399].slot, 400);
    let quick = store.list_slots_for_family_v58_with_new_key(SlotFamily::Quick, "is_new");
    assert_eq!(quick.len(), 8);
    let auto = store.list_slots_for_family_v58(SlotFamily::Auto);
    assert_eq!(auto.len(), 8);

    // NEW metadata flag keyed by configured name; list lookup honors key.
    store
        .set_slot_metadata_flag_v58(SlotFamily::Normal, 1, "unseen_marker", true)
        .unwrap();
    assert!(store
        .slot_metadata_flag_v58(SlotFamily::Normal, 1, "unseen_marker")
        .unwrap());
    let entries = store.list_slots_for_family_v58_with_new_key(SlotFamily::Normal, "unseen_marker");
    assert!(entries[0].is_new);
    assert!(!entries[1].is_new);

    assert_eq!(
        v58_slot_location(SlotFamily::Normal, 0, 0).slot,
        1
    );
    assert_eq!(v58_slot_location(SlotFamily::Normal, 49, 7).slot, 400);
    assert_eq!(v58_slot_location(SlotFamily::Quick, 0, 7).slot, 8);
    assert_eq!(v58_slot_page_row(SlotFamily::Normal, 20), (2, 3));
    assert_eq!(v58_slot_page_row(SlotFamily::Quick, 7), (0, 6));
    assert_eq!(v58_reference_stem(SlotFamily::Normal, 1), "save0001_01");
    assert_eq!(v58_reference_stem(SlotFamily::Normal, 400), "save0050_08");
    assert_eq!(v58_reference_stem(SlotFamily::Quick, 1), "qsave01");
    assert_eq!(v58_reference_stem(SlotFamily::Auto, 8), "asave08");

    // Page/slot deletion semantics on v58 storage.
    assert!(store.delete_slot_family_v58(SlotFamily::Normal, 9).unwrap());
    assert!(!store.slot_path_for_v58(SlotFamily::Normal, 9).unwrap().exists());
    assert!(store.slot_path_for_v58(SlotFamily::Normal, 1).unwrap().exists());

    // Timestamp helpers accept both single-space and CRLF literal forms.
    let a = parse_card_timestamp("26/12/27 22:41");
    assert_eq!(a.iter().collect::<String>(), "26/12/2722:41");
    let crlf = format_timestamp_crlf(26, 12, 27, 22, 41);
    assert!(crlf.contains("\r\n   "));
    let b = parse_card_timestamp(&crlf);
    assert_eq!(a, b);
    assert_eq!(format_display_timestamp("26/12/27 22:41"), "26/12/27 22:41");

    // CP932-aware single-line title truncation appends U+2026.
    assert_eq!(truncate_title_cp932("short", 20), "short");
    let truncated = truncate_title_cp932("A very long synthetic save caption", 12);
    assert!(truncated.ends_with('…'));
    assert!(truncated.chars().count() <= 12);
    let cjk = truncate_title_cp932("あいうえおかきくけこ", 7);
    assert!(cjk.ends_with('…'));
    assert!(!cjk.contains('\u{fffd}'));
    let multiline = truncate_title_cp932("line1\nline2", 20);
    assert!(!multiline.contains('\n'));

    // Config ui_pack key round-trips without format/version breakage.
    let config = GameConfig::from_json(&json!({
        "format": CONFIG_FORMAT,
        "config_version": 2,
        "ui_pack": "/tmp/synthetic-ui-pack.json"
    }))
    .unwrap();
    assert_eq!(
        config.ui_pack.as_deref(),
        Some("/tmp/synthetic-ui-pack.json")
    );
    assert_eq!(
        config.to_json()["ui_pack"],
        json!("/tmp/synthetic-ui-pack.json")
    );
}

#[test]
fn app_v58_stylized_save_load_navigation_prompts_and_slot_lifecycle() {
    let tmp = TempDir::new("r35_app");
    let fixture = write_fixture(&tmp, "app", false);
    let store = SaveStore::new(&fixture.dir, Some(&fixture.save_dir));
    let mut app = headless_app(&fixture, None, false);
    assert!(app.waiting_text);
    assert!(app.save_load_stylized());

    app.runtime.overlay_visible = 7;
    app.runtime.skip_flags = 1;
    app.runtime.auto_flags = 2;
    app.runtime.modal_flag_b = 1;
    app.open_system_page(SystemPage::Save, 0);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(app.save_load_modal_flags.is_some());
    assert_eq!(app.runtime.modal_flag_b, 0, "entry clears the second modal flag");
    assert!(app.save_load_screen.is_some());
    assert!(app
        .runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "save_load.screen_ready" || d.code == "save_load.role_unresolved"
            || d.code == "save_load.cleanroom_fallback"
            || d.code == "save_load.pack_warning"
            || d.message.contains("save/load")));
    app.present_frame().unwrap();
    let save_hits = app.last_save_load_hits.clone();
    assert_eq!(save_hits.len(), 23, "save mode: 8 cards + 8 delete-X + 3 page + 4 controls");
    assert!(!save_hits
        .iter()
        .any(|h| matches!(h.index, SAVE_LOAD_HIT_TAB_NORMAL | SAVE_LOAD_HIT_TAB_QUICK | SAVE_LOAD_HIT_TAB_AUTO)));
    let save_frame = app.last_frame.clone().unwrap();
    let save_base_pixel = frame_pixel(&save_frame, 10, 400);

    // 4x2 grid keyboard navigation and held-repeat timing (30 frames).
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.system_selected_index, 4);
    app.handle_event(&InputEvent::keyup(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.system_selected_index, 5);
    app.handle_event(&InputEvent::keyup(SDLK_RIGHT));
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert_eq!(app.system_selected_index, 1);
    app.handle_event(&InputEvent::keyup(SDLK_UP));
    app.handle_event(&InputEvent::keydown(SDLK_LEFT));
    assert_eq!(app.system_selected_index, 0);
    app.handle_event(&InputEvent::keyup(SDLK_LEFT));
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.system_selected_index, 1);
    for _ in 0..29 {
        app.logic_tick();
    }
    assert_eq!(app.system_selected_index, 1);
    app.logic_tick();
    assert_eq!(app.system_selected_index, 2);
    app.handle_event(&InputEvent::keyup(SDLK_RIGHT));
    app.system_selected_index = 0;

    // Page navigation with 50 pages and disabled edges.
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.save_load_page.page(), 1);
    assert_eq!(app.system_selected_index, 0);
    app.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
    assert_eq!(app.save_load_page.page(), 0);
    app.present_frame().unwrap();
    assert!(app.last_save_load_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_PAGE_PREV));
    assert_eq!(
        find_hit(&app, SAVE_LOAD_HIT_PAGE_PREV).rect,
        scaled_rect(SAVE_LOAD_PAGE_PREV_RECT, 1280, 720)
    );
    // Tab is a no-op on the Save screen (normal-save only, no tabs).
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, SaveLoadTab::Normal);

    // Page-display popup jump/clamp/cancel.
    let display_hit = find_hit(&app, SAVE_LOAD_HIT_PAGE_DISPLAY);
    click_hit_center(&mut app, &display_hit);
    assert!(app.save_load_popup.is_some());
    app.present_frame().unwrap();
    assert!(app.last_save_load_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_POPUP_UP));
    assert!(app.last_save_load_hits
        .iter()
        .any(|h| h.index == SAVE_LOAD_HIT_POPUP_ROW_BASE));
    // Escape cancels popup without changing page.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(app.save_load_popup.is_none());
    assert_eq!(app.save_load_page.page(), 0);
    assert!(app.system_active);
    app.present_frame().unwrap();
    // Reopen and jump to page 50: drag the slider to the end, then row click.
    let display_hit = find_hit(&app, SAVE_LOAD_HIT_PAGE_DISPLAY);
    click_hit_center(&mut app, &display_hit);
    for (down, y) in [(true, 220.0), (false, 700.0)] {
        app.handle_event(&InputEvent::mouse_motion(1220.0, y, 0.0, 0.0, None));
        app.handle_event(&InputEvent::mouse_button(down, SDL_BUTTON_LEFT, 1220.0, y, None));
    }
    app.present_frame().unwrap();
    let row4 = find_hit(&app, SAVE_LOAD_HIT_POPUP_ROW_BASE + 10);
    assert!(row4.label.contains("050"), "label={}", row4.label);
    click_hit_center(&mut app, &row4);
    assert!(app.save_load_popup.is_none());
    assert_eq!(app.save_load_page.page(), 49);
    assert_eq!(app.save_load_display_page(), 50);
    // The Save screen reopens on the page it showed last.
    app.open_system_page(SystemPage::Save, 0);
    assert_eq!(app.save_load_page.page(), 49);
    // Return to page 1 for slot operations.
    for _ in 0..49 {
        app.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
        app.handle_event(&InputEvent::keyup(SDLK_PAGEUP));
    }
    assert_eq!(app.save_load_page.page(), 0);

    // Save empty slot: confirm frame, cancel, then confirm writes + NEW flag.
    app.present_frame().unwrap();
    let card0 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut app, &card0);
    assert_eq!(app.system_page, SystemPage::ConfirmSave);
    app.present_frame().unwrap();
    let before_dialog_frame = app.last_frame.clone().unwrap();
    let dialog_hits = app.last_save_load_hits.clone();
    assert_eq!(dialog_hits.len(), 2);
    assert_eq!(
        dialog_hits.iter().find(|h| h.index == SAVE_LOAD_HIT_DIALOG_ACCEPT).unwrap().rect,
        scaled_rect(SAVE_LOAD_CONFIRM_ACCEPT_RECT, 1280, 720)
    );
    assert!(!fixture.save_dir.join("slot_0001.json").exists());
    // Dim layer darkens the frozen backdrop/UI.
    let dim_px = frame_pixel(&before_dialog_frame, 20, 20);
    app.present_frame().unwrap();
    let dialog_frame = app.last_frame.clone().unwrap();
    let dim_after = frame_pixel(&dialog_frame, 20, 20);
    assert!(
        dim_after[0] <= dim_px[0] && dim_after[1] <= dim_px[1] && dim_after[2] <= dim_px[2],
        "dim layer should darken source pixel {dim_px:?} -> {dim_after:?}"
    );
    // Cancel via button returns without writing.
    let cancel_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_CANCEL);
    click_hit_center(&mut app, &cancel_hit);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(!fixture.save_dir.join("slot_0001.json").exists());
    // Confirm write.
    app.present_frame().unwrap();
    let card0 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut app, &card0);
    app.present_frame().unwrap();
    let accept_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_ACCEPT);
    click_hit_center(&mut app, &accept_hit);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(fixture.save_dir.join("slot_0001.json").is_file());
    assert!(fixture.save_dir.join("slot_0001.png").is_file());
    let raw: Value = serde_json::from_str(
        &fs::read_to_string(fixture.save_dir.join("slot_0001.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(raw["metadata"]["is_new"], json!(true));
    assert_eq!(raw["metadata"]["title"], json!("Synthetic Title"));
    let saved_comment = raw["metadata"]["comment"].as_str().unwrap().to_string();
    assert!(!saved_comment.is_empty(), "active live message body is captured as comment");
    // NEW badge art appears over card 1 thumbnail top-left.
    app.present_frame().unwrap();
    let new_frame = app.last_frame.clone().unwrap();
    assert_eq!(frame_pixel(&new_frame, 180, 230), [244, 54, 118, 255]);
    assert!(find_hit(&app, SAVE_LOAD_HIT_CARD_BASE).label.contains(&saved_comment));
    // Styled card uses the synthetic save card frame colour / hover state.
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        0.0,
        0.0,
        None,
    ));

    // Thumbnail scaling/crop: direct slot write with a solid synthetic PNG.
    let mut thumb = FrameBuffer::new_with_clear(64, 36, [12, 200, 80, 255]).unwrap();
    thumb.fill_rect(0, 0, 64, 18, [12, 200, 80, 255]);
    let mut meta = SlotMetadata {
        slot: 2,
        title: "Thumb slot".into(),
        comment: None,
        date: "26/12/27 22:41".into(),
        place: None,
        script_index: None,
        script_name: None,
        pc: None,
        position: None,
        tick: 0,
        time: 0.0,
        thumbnail: None,
        save_point: None,
    };
    store
        .save_runtime_slot_family_v58(
            SlotFamily::Normal,
            &mut app.runtime,
            2,
            Some(&thumb),
            None,
        )
        .unwrap();
    meta.slot = 2;
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Save, 0);
    app.present_frame().unwrap();
    let render3 = app.last_frame.clone().unwrap();
    // Card 2 origin (430,215) + thumbnail (10,5) + centre.
    let thumb_px = frame_pixel(&render3, 558, 286);
    assert_eq!(thumb_px, [12, 200, 80, 255]);

    // Overwrite existing slot 1 -> overwrite frame, cancel then confirm; NEW preserved.
    let card0 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut app, &card0);
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    app.present_frame().unwrap();
    let cancel_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_CANCEL);
    click_hit_center(&mut app, &cancel_hit);
    assert_eq!(app.system_page, SystemPage::Save);
    app.present_frame().unwrap();
    let card0 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut app, &card0);
    app.present_frame().unwrap();
    let accept_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_ACCEPT);
    click_hit_center(&mut app, &accept_hit);
    assert_eq!(app.system_page, SystemPage::Save);
    let raw: Value = serde_json::from_str(
        &fs::read_to_string(fixture.save_dir.join("slot_0001.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(raw["metadata"]["is_new"], json!(true), "overwrite preserves NEW marker");

    // Per-slot delete confirmation (cancel then confirm).
    app.present_frame().unwrap();
    let delete_x_slot2 = find_hit(&app, SAVE_LOAD_HIT_DELETE_X_BASE + 1);
    click_hit_center(&mut app, &delete_x_slot2);
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteSlot);
    app.present_frame().unwrap();
    let delete_hits = app.last_save_load_hits.clone();
    assert!(delete_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_DIALOG_YES));
    assert!(delete_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_DIALOG_NO));
    assert_eq!(
        delete_hits.iter().find(|h| h.index == SAVE_LOAD_HIT_DIALOG_YES).unwrap().rect,
        scaled_rect(SAVE_LOAD_YES_RECT, 1280, 720)
    );
    let no_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_NO);
    click_hit_center(&mut app, &no_hit);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(fixture.save_dir.join("slot_0002.json").is_file());
    app.present_frame().unwrap();
    let delete_x_slot2 = find_hit(&app, SAVE_LOAD_HIT_DELETE_X_BASE + 1);
    click_hit_center(&mut app, &delete_x_slot2);
    app.present_frame().unwrap();
    let yes_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_YES);
    click_hit_center(&mut app, &yes_hit);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(!fixture.save_dir.join("slot_0002.json").exists());
    assert!(!fixture.save_dir.join("slot_0002.png").exists());
    assert!(fixture.save_dir.join("slot_0001.json").is_file());

    // Delete page/all prompts: normal removes only the 8 slots on the current page.
    runtime_save_slot(&store, &mut app.runtime, SlotFamily::Normal, 9, "PageTwo");
    runtime_save_slot(&store, &mut app.runtime, SlotFamily::Normal, 17, "PageThree");
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Save, 0);
    app.present_frame().unwrap();
    let bulk_hit = find_hit(&app, SAVE_LOAD_HIT_BULK_DELETE);
    click_hit_center(&mut app, &bulk_hit);
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteAll);
    app.present_frame().unwrap();
    // DeletePage prompt strip is rendered; cancel preserves data.
    let no_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_NO);
    click_hit_center(&mut app, &no_hit);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(fixture.save_dir.join("slot_0001.json").is_file());
    app.present_frame().unwrap();
    let bulk_hit = find_hit(&app, SAVE_LOAD_HIT_BULK_DELETE);
    click_hit_center(&mut app, &bulk_hit);
    app.present_frame().unwrap();
    let yes_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_YES);
    click_hit_center(&mut app, &yes_hit);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(!fixture.save_dir.join("slot_0001.json").exists());
    assert!(fixture.save_dir.join("slot_0009.json").is_file());
    assert!(fixture.save_dir.join("slot_0017.json").is_file());

    // Seed a normal save for load tests.
    runtime_save_slot(&store, &mut app.runtime, SlotFamily::Normal, 1, "LoadMe");
    runtime_save_slot(&store, &mut app.runtime, SlotFamily::Quick, 1, "QuickOne");
    runtime_save_slot(&store, &mut app.runtime, SlotFamily::Quick, 8, "QuickEight");
    runtime_save_slot(&store, &mut app.runtime, SlotFamily::Auto, 8, "AutoEight");
    app.invalidate_slot_entries_cache();

    // Save -> Load switch in-game is enabled and changes base/tabs.
    app.open_system_page(SystemPage::Save, 0);
    app.present_frame().unwrap();
    let switch_hit = find_hit(&app, SAVE_LOAD_HIT_SWITCH);
    click_hit_center(&mut app, &switch_hit);
    assert_eq!(app.system_page, SystemPage::Load);
    assert_eq!(app.save_load_state.mode, SaveLoadMode::Load);
    app.present_frame().unwrap();
    let load_hits = app.last_save_load_hits.clone();
    assert!(load_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_TAB_NORMAL));
    assert!(load_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_TAB_QUICK));
    assert!(load_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_TAB_AUTO));
    let load_frame = app.last_frame.clone().unwrap();
    let load_base_pixel = frame_pixel(&load_frame, 10, 400);
    assert_ne!(save_base_pixel, load_base_pixel, "save/load bases differ");

    // Load category tabs: Tab cycles normal->quick->auto->normal.
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, SaveLoadTab::Quick);
    assert_eq!(app.save_load_page.page(), 0);
    app.present_frame().unwrap();
    assert!(!app.last_save_load_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_PAGE_PREV));
    assert!(!app.last_save_load_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_PAGE_DISPLAY));
    assert!(app.last_save_load_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_CARD_BASE));
    assert_eq!(app.current_save_load_page_entries().len(), 8);
    // Quick tab load confirm uses quick message/badge art.
    let quick_card0 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut app, &quick_card0);
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    app.present_frame().unwrap();
    let quick_dialog_frame = app.last_frame.clone().unwrap();
    assert_eq!(
        frame_pixel(&quick_dialog_frame, 550, 205),
        [230, 130, 170, 255],
        "quick badge overlay is drawn on quick load confirmation"
    );
    let cancel_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_CANCEL);
    click_hit_center(&mut app, &cancel_hit);
    assert_eq!(app.system_page, SystemPage::Load);
    // Quick bulk delete removes the quick family only.
    app.present_frame().unwrap();
    let bulk_hit = find_hit(&app, SAVE_LOAD_HIT_BULK_DELETE);
    click_hit_center(&mut app, &bulk_hit);
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteAll);
    app.present_frame().unwrap();
    let yes_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_YES);
    click_hit_center(&mut app, &yes_hit);
    assert_eq!(app.system_page, SystemPage::Load);
    assert!(!fixture.save_dir.join("qslot_0001.json").exists());
    assert!(!fixture.save_dir.join("qslot_0008.json").exists());
    assert!(fixture.save_dir.join("slot_0001.json").is_file());
    assert!(fixture.save_dir.join("aslot_0008.json").is_file());

    // Auto tab: single page 8 slots, auto confirmation badge, then back to normal.
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, SaveLoadTab::Auto);
    app.present_frame().unwrap();
    assert_eq!(app.current_save_load_page_entries().len(), 8);
    let auto_card7 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE + 7);
    click_hit_center(&mut app, &auto_card7);
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    app.present_frame().unwrap();
    let auto_dialog_frame = app.last_frame.clone().unwrap();
    assert_eq!(
        frame_pixel(&auto_dialog_frame, 550, 205),
        [120, 150, 214, 255],
        "auto badge overlay is drawn on auto load confirmation"
    );
    let cancel_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_CANCEL);
    click_hit_center(&mut app, &cancel_hit);
    assert_eq!(app.system_page, SystemPage::Load);
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, SaveLoadTab::Normal);
    app.present_frame().unwrap();
    assert!(app.last_save_load_hits.iter().any(|h| h.index == SAVE_LOAD_HIT_PAGE_DISPLAY));

    // Load empty slot is a no-op (no confirm, no queue).
    let empty_card = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE + 1);
    click_hit_center(&mut app, &empty_card);
    assert_eq!(app.system_page, SystemPage::Load);
    assert!(!app.runtime.events().iter().any(|e| e.kind == "load_slot" && e.data.get("slot") == Some(&json!(2))));

    // Load filled normal slot: cancel leaves state, confirm queues load-after and clears NEW.
    let card0 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut app, &card0);
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    app.present_frame().unwrap();
    let cancel_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_CANCEL);
    click_hit_center(&mut app, &cancel_hit);
    assert_eq!(app.system_page, SystemPage::Load);
    assert!(!app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "load_slot" && e.data.get("slot") == Some(&json!(1))));
    app.present_frame().unwrap();
    let card0 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut app, &card0);
    app.present_frame().unwrap();
    let accept_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_ACCEPT);
    click_hit_center(&mut app, &accept_hit);
    assert!(!app.system_active);
    assert!(app.waiting_text);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "load_slot" && e.data.get("slot") == Some(&json!(1))
    }));
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "save_load_state"
            && e.data.get("action") == Some(&json!("load_queued_after"))
            && e.data.get("queued_scene") == Some(&json!("after load"))
    }));
    assert!(app.runtime.events().iter().any(|e| e.kind == "post_load_cleanup"));
    assert_eq!(
        app.runtime.last_post_load.as_ref().map(|s| s.state),
        Some(4)
    );
    let raw: Value = serde_json::from_str(
        &fs::read_to_string(fixture.save_dir.join("slot_0001.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        raw["metadata"]["is_new"],
        json!(false),
        "successful load clears NEW marker"
    );

    // Title / cancel controls: confirm returns to title; cancel restores modal flags.
    app.open_system_page(SystemPage::Save, 0);
    app.present_frame().unwrap();
    let title_hit = find_hit(&app, SAVE_LOAD_HIT_TITLE);
    click_hit_center(&mut app, &title_hit);
    assert_eq!(app.system_page, SystemPage::ConfirmTitle);
    app.present_frame().unwrap();
    let no_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_NO);
    click_hit_center(&mut app, &no_hit);
    assert_eq!(app.system_page, SystemPage::Save);
    app.present_frame().unwrap();
    let title_hit = find_hit(&app, SAVE_LOAD_HIT_TITLE);
    click_hit_center(&mut app, &title_hit);
    app.present_frame().unwrap();
    let yes_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_YES);
    click_hit_center(&mut app, &yes_hit);
    assert!(!app.system_active);
    assert!(app.title_menu_active);

    // Reopen Load from title: switch-to-save disabled; cancel restores flags.
    app.title_menu_active = true;
    app.runtime.overlay_visible = 9;
    app.runtime.skip_flags = 3;
    app.runtime.auto_flags = 2;
    app.runtime.modal_flag_b = 4;
    app.open_save_load_page_at_slot(SystemPage::Load, 1);
    assert!(app.save_load_from_title);
    assert_eq!(app.system_page, SystemPage::Load);
    assert_eq!(app.save_load_page.page(), 0);
    assert_eq!(app.system_selected_index, 0);
    app.present_frame().unwrap();
    let switch_hit = find_hit(&app, SAVE_LOAD_HIT_SWITCH);
    click_hit_center(&mut app, &switch_hit);
    assert_eq!(app.system_page, SystemPage::Load, "title-origin Load cannot switch to Save");
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "save_load_mode_switch_disabled"
            && e.data.get("reason") == Some(&json!("load_opened_from_title"))
    }));
    app.present_frame().unwrap();
    let cancel_hit = find_hit(&app, SAVE_LOAD_HIT_CANCEL);
    click_hit_center(&mut app, &cancel_hit);
    assert!(!app.system_active);
    assert_eq!(app.runtime.overlay_visible, 9);
    assert_eq!(app.runtime.skip_flags, 3);
    assert_eq!(app.runtime.auto_flags, 2);
    assert_eq!(app.runtime.modal_flag_b, 4);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "save_load_modal_flags"
            && e.data.get("action") == Some(&json!("close_cancel"))
            && e.data.get("restored") == Some(&json!(true))
    }));
    app.close();
}

fn runtime_save_slot(
    store: &SaveStore,
    runtime: &mut HeadlessRuntime,
    family: SlotFamily,
    slot: u32,
    title: &str,
) {
    runtime.vm.save_metadata = json!({"title": title, "point_value": null});
    store
        .save_runtime_slot_family_v58(family, runtime, slot, None, None)
        .unwrap();
}

#[test]
fn app_v58_overrides_state_visuals_hover_zorder_error_and_cleanroom_fallback() {
    let tmp = TempDir::new("r35_app2");
    let fixture = write_fixture(&tmp, "app2", false);
    let pack = all_selector_pack();

    // Explicit pack selectors + display labels; keyboard/mouse hover visuals.
    let mut app = headless_app(&fixture, Some(pack.clone()), false);
    app.open_system_page(SystemPage::Save, 0);
    assert_eq!(
        app.save_load_screen.as_ref().unwrap().config.new_flag_key,
        "unseen_marker"
    );
    assert!(app.save_load_screen.as_ref().unwrap().assets.get("base.save").is_some());
    app.present_frame().unwrap();
    // Hover over cancel button swaps the state family art.
    let cancel_hit = find_hit(&app, SAVE_LOAD_HIT_CANCEL);
    let normal_frame = app.last_frame.clone().unwrap();
    let normal_px = frame_pixel(&normal_frame, 840, 672);
    app.handle_event(&InputEvent::mouse_motion(
        (cancel_hit.rect.x + cancel_hit.rect.width / 2) as f32,
        (cancel_hit.rect.y + cancel_hit.rect.height / 2) as f32,
        0.0,
        0.0,
        None,
    ));
    app.present_frame().unwrap();
    assert_eq!(app.save_load_hover, Some(SAVE_LOAD_HIT_CANCEL));
    let hover_frame = app.last_frame.clone().unwrap();
    let hover_px = frame_pixel(&hover_frame, 840, 672);
    assert_ne!(normal_px, hover_px, "hover state art must change pixels");
    // Save empty with configured custom NEW key and reset_new_on=never.
    let card0 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut app, &card0);
    app.present_frame().unwrap();
    let accept_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_ACCEPT);
    click_hit_center(&mut app, &accept_hit);
    let raw: Value = serde_json::from_str(
        &fs::read_to_string(fixture.save_dir.join("slot_0001.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(raw["metadata"]["unseen_marker"], json!(true));
    assert!(raw["metadata"].get("is_new").is_none());
    // ui_state_in_slot_app=false omits the save/load tab/page from slot app state.
    assert!(raw["app"].get("save_load_tab").is_none());
    assert!(raw["app"].get("save_load_page").is_none());
    assert!(raw["app"].get("backlog").is_some());
    // Confirmation frame click uses save confirm custom label and overwrite frame.
    app.present_frame().unwrap();
    let card0 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut app, &card0);
    app.present_frame().unwrap();
    let dialog = app.last_frame.clone().unwrap();
    // The dialog body is the synthetic overwrite frame colour. The preview area
    // shows the scene capture, which is the opaque black screen here.
    assert_eq!(frame_pixel(&dialog, 400, 220), [238, 164, 196, 255]);
    assert_eq!(frame_pixel(&dialog, 656, 220), [0, 0, 0, 255]);
    // Cancel dialog; load with reset_new_on=never leaves flag set.
    let cancel_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_CANCEL);
    click_hit_center(&mut app, &cancel_hit);
    app.present_frame().unwrap();
    let switch_hit = find_hit(&app, SAVE_LOAD_HIT_SWITCH);
    click_hit_center(&mut app, &switch_hit);
    assert_eq!(app.system_page, SystemPage::Load);
    app.present_frame().unwrap();
    let card0 = find_hit(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut app, &card0);
    app.present_frame().unwrap();
    let accept_hit = find_hit(&app, SAVE_LOAD_HIT_DIALOG_ACCEPT);
    click_hit_center(&mut app, &accept_hit);
    assert!(!app.system_active);
    let raw: Value = serde_json::from_str(
        &fs::read_to_string(fixture.save_dir.join("slot_0001.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(
        raw["metadata"]["unseen_marker"],
        json!(true),
        "reset_new_on=never keeps NEW marker"
    );
    app.close();

    // Error prompt: save failure with a save directory that is actually a file.
    let blocked = tmp.path.join("blocked_save");
    fs::write(&blocked, b"not a directory").unwrap();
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
    let mut err_app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(blocked.to_string_lossy().into_owned()),
            config_enabled: false,
            ui_pack: Some(pack),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    err_app.setup_display();
    err_app.logic_tick();
    err_app.open_system_page(SystemPage::Save, 0);
    err_app.present_frame().unwrap();
    let card0 = find_hit(&err_app, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut err_app, &card0);
    err_app.present_frame().unwrap();
    let accept_hit = find_hit(&err_app, SAVE_LOAD_HIT_DIALOG_ACCEPT);
    click_hit_center(&mut err_app, &accept_hit);
    assert_eq!(err_app.system_page, SystemPage::SaveLoadError);
    assert!(err_app
        .save_load_error_prompt
        .as_deref()
        .unwrap_or("")
        .contains("could not be saved"));
    assert!(err_app.logs.iter().any(|line| line.contains("failed to save")));
    err_app.present_frame().unwrap();
    assert!(err_app
        .last_save_load_hits
        .iter()
        .any(|h| h.index == SAVE_LOAD_HIT_DIALOG_OK));
    let ok_hit = find_hit(&err_app, SAVE_LOAD_HIT_DIALOG_OK);
    click_hit_center(&mut err_app, &ok_hit);
    assert_eq!(err_app.system_page, SystemPage::Save);
    assert!(err_app.save_load_error_prompt.is_none());
    err_app.close();

    // Missing/corrupt asset clean-room fallback (no vrm image assets at all).
    let plain_dir = tmp.path.join("plain_no_assets");
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![("scr.arc".into(), "DVD-ROM".into()), ("vrm.arc".into(), "DVD-ROM".into())];
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &main_script()),
        AssetSpec::new("vrm", "corrupt.vrm", b"corrupt"),
    ];
    write_game_dir(&plain_dir, &params, &message_fixture(), &assets);
    let runtime = HeadlessRuntime::from_game_dir(
        &plain_dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut fallback = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(tmp.path.join("fallback_save").to_string_lossy().into_owned()),
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    fallback.setup_display();
    fallback.logic_tick();
    fallback.open_system_page(SystemPage::Save, 0);
    fallback.present_frame().unwrap();
    assert!(fallback.save_load_stylized());
    assert!(diag_codes(fallback.runtime.diagnostics())
        .iter()
        .any(|c| *c == "save_load.role_unresolved" || *c == "save_load.cleanroom_fallback"));
    let hits = fallback.last_save_load_hits.clone();
    assert_eq!(hits.len(), 23);
    assert!(fallback.last_frame.is_some());
    // Clean-room interaction still saves/deletes through confirmations.
    let card0 = find_hit(&fallback, SAVE_LOAD_HIT_CARD_BASE);
    click_hit_center(&mut fallback, &card0);
    assert_eq!(fallback.system_page, SystemPage::ConfirmSave);
    fallback.present_frame().unwrap();
    let accept_hit = find_hit(&fallback, SAVE_LOAD_HIT_DIALOG_ACCEPT);
    click_hit_center(&mut fallback, &accept_hit);
    assert!(tmp.path.join("fallback_save/slot_0001.json").is_file());
    fallback.close();
}

#[test]
fn cli_ui_pack_help_json_and_config_path_and_state_restore() {
    let tmp = TempDir::new("r35_cli");
    let fixture = write_fixture(&tmp, "cli", false);
    let pack_path = tmp.path.join("ui-pack.json");
    fs::write(&pack_path, all_selector_pack_json()).unwrap();

    let help = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args(["play", "--help"])
        .output()
        .unwrap();
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("--ui-pack"));

    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "play",
            fixture.dir.to_str().unwrap(),
            "--script",
            "main.scr",
            "--build-profile",
            "D",
            "--ui-pack",
            pack_path.to_str().unwrap(),
            "--save-dir",
            fixture.save_dir.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--no-audio",
            "--no-font",
            "--no-config",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(
        data["system"]["ui_pack_path"],
        json!(pack_path.to_string_lossy())
    );
    assert_eq!(data["system"]["save_load_stylized"], json!(true));

    // Invalid pack path is a clear CLI error.
    let bad_pack = tmp.path.join("bad-ui-pack.json");
    fs::write(&bad_pack, r#"{"schema_version": 2}"#).unwrap();
    let bad = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "play",
            fixture.dir.to_str().unwrap(),
            "--script",
            "main.scr",
            "--ui-pack",
            bad_pack.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
        ])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&bad.stderr);
    assert!(stderr.contains("invalid UI pack") || stderr.contains("schema_version"), "{stderr}");

    // Config ui_pack path loads when CLI flag is absent.
    let config_path = tmp.path.join("native_config.json");
    fs::write(
        &config_path,
        serde_json::to_string_pretty(&json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "ui_pack": pack_path.to_string_lossy()
        }))
        .unwrap(),
    )
    .unwrap();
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
    let app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(fixture.save_dir.to_string_lossy().into_owned()),
            config_path: Some(config_path.to_string_lossy().into_owned()),
            config_enabled: true,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    assert!(app.ui_pack.is_some());
    assert_eq!(
        app.ui_pack_path.as_deref(),
        Some(pack_path.to_string_lossy().as_ref())
    );
}

fn all_selector_pack_json() -> String {
    // Rebuild the same JSON pack through the public UiPack parser; keep the
    // test pack self-contained and synthetic.
    let pack = all_selector_pack();
    // Serialize a minimal equivalent selector object by re-reading fields.
    let mut root = serde_json::Map::new();
    root.insert("schema_version".into(), json!(pack.schema_version));
    let mut save_load = serde_json::Map::new();
    let mut assets = serde_json::Map::new();
    let mut bases = serde_json::Map::new();
    bases.insert("save".into(), json!("save_base.alp"));
    bases.insert("load_normal".into(), json!("load_base.alp"));
    bases.insert("load_quick".into(), json!("quick_base.alp"));
    bases.insert("load_auto".into(), json!("auto_base.alp"));
    assets.insert("bases".into(), Value::Object(bases));
    assets.insert("load_variant_prefix".into(), json!("L"));
    let mut cancel = serde_json::Map::new();
    let mut cancel_save = serde_json::Map::new();
    cancel_save.insert("stem".into(), json!("cancel"));
    cancel_save.insert("states".into(), json!({}));
    cancel.insert("save".into(), Value::Object(cancel_save));
    assets.insert("cancel_button".into(), Value::Object(cancel));
    save_load.insert("assets".into(), Value::Object(assets));
    root.insert("save_load".into(), Value::Object(save_load));
    root.insert(
        "save_load_config".into(),
        json!({"new_flag_key": "unseen_marker"}),
    );
    Value::Object(root).to_string()
}
