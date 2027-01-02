#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::fs;
use std::path::Path;
use std::process::Command;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::binary::Diagnostic;
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::scr::parse_script;
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_BACKSPACE, SDLK_ESCAPE, SDLK_RETURN, Sdl, SyntheticSDL3,
};
use kaguya_native::system::TitleStateAction;
use kaguya_native::title::*;
use kaguya_native::ui::{FULLSCREEN_BASE, Rect, scaled_rect};
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Synthetic clean-room fixtures (no sample art/text/stems)

const TITLE_BG_COLOR: [u8; 4] = [10, 20, 30, 255];
const OTHER_BG_COLOR: [u8; 4] = [5, 6, 7, 255];
const SEQUENCE_BG_COLOR: [u8; 4] = [250, 0, 250, 255];
const NAME_BASE_COLOR: [u8; 4] = [210, 200, 180, 255];
const LOCK_OVERLAY_COLOR: [u8; 4] = [185, 180, 194, 255];
const STRIP_COLOR: [u8; 4] = [120, 130, 150, 255];
const STRIP_ON_COLOR: [u8; 4] = [80, 180, 120, 255];

fn solid_rows(w: u32, h: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; w as usize]; h as usize]
}

fn solid_ap2(rect: Rect, color: [u8; 4]) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &solid_rows(rect.width as u32, rect.height as u32, color),
        24,
        b"",
    )
}

fn solid_bmp(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    build_bmp(
        width as i32,
        height as i32,
        &solid_rows(width, height, color),
        24,
        false,
        None,
        0,
        b"",
    )
}

fn title_button_color(role_index: usize, state: &str) -> [u8; 4] {
    let state_offset = match state {
        "off" => 0,
        "lock" => 1,
        "target" => 2,
        "click" => 3,
        _ => 4,
    };
    [
        30 + role_index as u8 * 23 + state_offset * 7,
        45 + state_offset * 35,
        70 + role_index as u8 * 11,
        255,
    ]
}

fn radio_color(role: usize, state: &str) -> [u8; 4] {
    let offset = match state {
        "on" => 0,
        "target" => 1,
        "click" => 2,
        _ => 3,
    };
    [
        90 + role as u8 * 40 + offset * 20,
        110 + offset * 30,
        140 + role as u8 * 10,
        255,
    ]
}

fn dialog_button_color(role: usize, state: &str) -> [u8; 4] {
    let offset = match state {
        "target" => 0,
        "click" => 1,
        "hitcheck" => 2,
        _ => 3,
    };
    [
        60 + role as u8 * 35 + offset * 15,
        80 + offset * 45,
        120 + role as u8 * 9,
        255,
    ]
}

fn sequence_load_payload(path: &str) -> Vec<u8> {
    let mut units = Vec::new();
    for unit in path.encode_utf16() {
        units.extend_from_slice(&unit.to_le_bytes());
    }
    let mut payload = vec![0u8, units.len() as u8];
    payload.extend_from_slice(&units);
    payload
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    // Build-D v5.8: 3 header words + character-loop channels(3) + effect-loop channels(3) + trailing + line.
    let words = [
        command_index, 0, -1, -1, -1, -1, -1, -1, -1, -1, line,
    ];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn main_script() -> Vec<u8> {
    build_script(
        &[
            set_inst(5, 123),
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

fn start_script() -> Vec<u8> {
    build_script(
        &[set_inst(6, 456), set_inst(7, 1), instruction(0x04, b"")],
        3,
        Some(vec![]),
        &[],
        b"",
    )
}

fn message_fixture() -> MessageBuilder {
    let mut message = MessageBuilder::default();
    let mut name_raw = cp932("Speaker ");
    name_raw.extend_from_slice(b"\xF0\x40");
    message.names = vec![name_raw];
    let mut choice_raw = cp932("Choose ");
    choice_raw.extend_from_slice(b"\xF0\x41");
    message.choices = vec![choice_raw, cp932("Literal {FN}")];
    let mut text_raw = cp932("Hello ");
    text_raw.extend_from_slice(b"\xF0\x40 ");
    text_raw.extend_from_slice(b"\xF0\x41");
    text_raw.extend_from_slice(b" / {FN} / {LN} / \xF0\x42");
    message.messages = vec![MessageItem::raw(&text_raw), MessageItem::text("Prompt")];
    message.commands = vec![(0, vec![0]), (-1, vec![1])];
    message
}

fn write_title_game(
    dir: &Path,
    name_edit_permissions: u8,
    player_first: &str,
    player_last: &str,
    ambiguous: bool,
) {
    let mut assets: Vec<AssetSpec> = Vec::new();
    assets.push(AssetSpec::new("scr", "main.scr", &main_script()));
    assets.push(AssetSpec::new("scr", "start.scr", &start_script()));

    // Title background and distractors: sequence logo (excluded via sequences) and an
    // unrelated full-screen BMP (lower shared-prefix priority).
    assets.push(AssetSpec::new(
        "vrm",
        "fam_title_bg.bmp",
        &solid_bmp(1280, 720, TITLE_BG_COLOR),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "other_full.bmp",
        &solid_bmp(1280, 720, OTHER_BG_COLOR),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "sequence_logo.bmp",
        &solid_bmp(1280, 720, SEQUENCE_BG_COLOR),
    ));
    // Optional explicit overlays at z=0/green and z=2/red.
    assets.push(AssetSpec::new(
        "vrm",
        "fam_title_ov0.ap2",
        &solid_ap2(Rect::new(100, 10, 20, 20), [10, 200, 10, 255]),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "fam_title_ov2.ap2",
        &solid_ap2(Rect::new(100, 10, 20, 20), [200, 10, 10, 255]),
    ));

    let add_title_family = |assets: &mut Vec<AssetSpec>, prefix: &str| {
        for (role_index, rect) in TITLE_BUTTON_RECTS.iter().enumerate() {
            for state in TITLE_BUTTON_STATES {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("{prefix}_r{role_index}_{state}.ap2"),
                    &solid_ap2(*rect, title_button_color(role_index, state)),
                ));
            }
        }
    };
    add_title_family(&mut assets, "fam_title");
    if ambiguous {
        add_title_family(&mut assets, "amb_title");
    }

    // Name-dialog asset family.
    let add_name_family = |assets: &mut Vec<AssetSpec>, prefix: &str| {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}_base.ap2"),
            &solid_ap2(FULLSCREEN_BASE, NAME_BASE_COLOR),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}_lock.ap2"),
            &solid_ap2(NAME_DIALOG_LOCK_RECT, LOCK_OVERLAY_COLOR),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}_strip.ap2"),
            &solid_ap2(NAME_DIALOG_STRIP_RECT, STRIP_COLOR),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}_stripon.ap2"),
            &solid_ap2(NAME_DIALOG_STRIP_RECT, STRIP_ON_COLOR),
        ));
        for (role, rect) in NAME_DIALOG_RADIO_ROLES
            .iter()
            .zip(NAME_DIALOG_RADIO_RECTS.iter())
        {
            for state in NAME_DIALOG_RADIO_STATES {
                let role_index = if *role == "show_next_yes" { 0 } else { 1 };
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("{prefix}_{role}_{state}.ap2"),
                    &solid_ap2(*rect, radio_color(role_index, state)),
                ));
            }
        }
        for (role, rect) in NAME_DIALOG_BUTTON_ROLES
            .iter()
            .zip(NAME_DIALOG_BUTTON_RECTS.iter())
        {
            for state in NAME_DIALOG_BUTTON_STATES {
                let role_index = match *role {
                    "reset" => 0,
                    "confirm" => 1,
                    _ => 2,
                };
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("{prefix}_{role}_{state}.ap2"),
                    &solid_ap2(*rect, dialog_button_color(role_index, state)),
                ));
            }
        }
    };
    add_name_family(&mut assets, "fam_name");
    if ambiguous {
        add_name_family(&mut assets, "amb_name");
    }

    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.name_edit_permissions = name_edit_permissions;
    params.given_name = player_first.to_string();
    params.family_name = player_last.to_string();
    params.file_table = (0..5)
        .map(|_| FileSpec::Plain("main.scr".into()))
        .collect();
    params.sequences = vec![SequenceSpec {
        name: "synthetic_logo".into(),
        commands: vec![
            (
                4,
                sequence_load_payload("vrm:\\sequence_logo.bmp"),
            ),
            (0, vec![]),
        ],
    }];
    write_game_dir(dir, &params, &message_fixture(), &assets);
}

fn simple_no_asset_game(dir: &Path) {
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.name_edit_permissions = 1;
    params.given_name = "DefaultGivenLong".into();
    params.family_name = "DefaultFamily".into();
    params.file_table = (0..5)
        .map(|_| FileSpec::Plain("main.scr".into()))
        .collect();
    write_game_dir(
        dir,
        &params,
        &message_fixture(),
        &[AssetSpec::new("scr", "main.scr", &main_script())],
    );
}

fn load_game(dir: &Path) -> Game {
    Game::load_with_options(dir, None, Some("D")).expect("load synthetic game")
}

fn explicit_pack_value() -> Value {
    // Base key intentionally "fam" (pack resolver should match full names),
    // while every selector points at fam_title/fam_name assets.
    let mut buttons = serde_json::Map::new();
    for (index, role) in TITLE_BUTTON_ROLES.iter().enumerate() {
        let mut states = serde_json::Map::new();
        for state in TITLE_BUTTON_STATES {
            states.insert(
                state.to_string(),
                json!(format!("fam_title_r{index}_{state}.ap2")),
            );
        }
        buttons.insert(
            (*role).to_string(),
            json!({
                "id": TITLE_BUTTON_IDS[index],
                "rect": [TITLE_BUTTON_RECTS[index].x, TITLE_BUTTON_RECTS[index].y,
                         TITLE_BUTTON_RECTS[index].width, TITLE_BUTTON_RECTS[index].height],
                "states": states
            }),
        );
    }
    // Override the start row to row 1 assets to prove explicit selectors win
    // over discovery geometry/role assignment.
    buttons.insert(
        "start".to_string(),
        json!({
            "rect": [TITLE_BUTTON_RECTS[0].x, TITLE_BUTTON_RECTS[0].y,
                     TITLE_BUTTON_RECTS[0].width, TITLE_BUTTON_RECTS[0].height],
            "stem": "fam_title_r1",
            "states": {
                "off": "fam_title_r1_off.ap2",
                "target": "fam_title_r1_target.ap2",
                "click": "fam_title_r1_click.ap2",
                "lock": "fam_title_r1_lock.ap2"
            }
        }),
    );
    let mut radios = serde_json::Map::new();
    for role in NAME_DIALOG_RADIO_ROLES {
        let mut states = serde_json::Map::new();
        for state in ["on", "target", "click"] {
            states.insert(
                state.to_string(),
                json!(format!("fam_name_{role}_{state}.ap2")),
            );
        }
        radios.insert(role.to_string(), json!({ "states": states }));
    }
    let mut dialog_buttons = serde_json::Map::new();
    for role in NAME_DIALOG_BUTTON_ROLES {
        dialog_buttons.insert(
            role.to_string(),
            json!({
                "states": {
                    "target": format!("fam_name_{role}_target.ap2"),
                    "click": format!("fam_name_{role}_click.ap2")
                }
            }),
        );
    }
    json!({
        "schema_version": 1,
        "engine_family": "synthetic-clean-room",
        "title": {
            "start_script": "start.scr",
            "assets": {
                "background": "other_full.bmp",
                "overlays": [
                    {"image": "fam_title_ov2.ap2", "x": 100, "y": 10, "z": 2},
                    {"image": "fam_title_ov0.ap2", "x": 100, "y": 10, "z": 0}
                ],
                "buttons": buttons
            },
            "display_labels": {
                "start": "Pack Start",
                "exit": "Pack Exit"
            }
        },
        "name_dialog": {
            "assets": {
                "base": "other_full.bmp",
                "lock_overlay": "fam_name_lock.ap2",
                "dialog_strip": {
                    "normal": "fam_name_strip.ap2",
                    "on": "fam_name_stripon.ap2"
                },
                "radios": radios,
                "buttons": dialog_buttons
            },
            "mask": {
                "params_field": "name_edit_permissions",
                "family_bit": 2,
                "given_bit": 1,
                "default": 3
            },
            "fields": {
                "family": {"index": 0, "limit": 4},
                "given": {"index": 1, "limit": 8}
            },
            "config_keys": {
                "given": "given_name",
                "family": "family_name",
                "skip": "name_registration_skip"
            }
        }
    })
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn frame_pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let offset = ((y * frame.width + x) * 4) as usize;
    [
        frame.rgba[offset],
        frame.rgba[offset + 1],
        frame.rgba[offset + 2],
        frame.rgba[offset + 3],
    ]
}

/// The title and the galleries change with two wipes; let them finish.
fn settle(app: &mut InteractiveApp) {
    while matches!(
        app.replay_stage(),
        Some(
            kaguya_native::app::ReplayStage::CloseScreen
                | kaguya_native::app::ReplayStage::OpenScreen
        )
    ) {
        app.logic_tick();
    }
}

fn click_last_title(app: &mut InteractiveApp, id: i32) {
    let hits = app.last_title_hits.clone();
    click_hit(app, &hits, id);
    settle(app);
}

fn click_last_dialog(app: &mut InteractiveApp, id: i32) {
    let hits = app.last_name_dialog_hits.clone();
    click_hit(app, &hits, id);
}

fn click_hit(app: &mut InteractiveApp, hits: &[kaguya_native::render::MenuHitRegion], id: i32) {
    let rect = hits
        .iter()
        .find(|hit| hit.index == id)
        .unwrap_or_else(|| panic!("missing hit id {id}: {hits:?}"))
        .rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (rect.x + rect.width / 2) as f32,
        (rect.y + rect.height / 2) as f32,
        None,
    ));
}

fn app_for(
    dir: &Path,
    pack: Option<TitlePack>,
    save_dir: &Path,
    show_title_menu: bool,
) -> InteractiveApp {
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
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled: true,
            show_title_menu,
            title_pack: pack,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.present_frame().unwrap();
    app
}

// ---------------------------------------------------------------------------
// 1. Generic title-pack parser / validator

/// The start button closes the title with a wipe before the new game begins.
fn finish_title_wipe(app: &mut InteractiveApp) {
    while app.title_menu_active && app.title_closing_transition_remaining > 0 {
        app.logic_tick();
    }
}

#[test]
fn title_pack_parser_validates_schema_partial_packs_and_warnings() {
    let minimal = TitlePack::from_json_str("{}").unwrap();
    assert_eq!(minimal.schema_version, 1);
    assert_eq!(minimal.name_dialog.mask.family_bit, 2);
    assert_eq!(minimal.name_dialog.mask.given_bit, 1);
    assert_eq!(minimal.name_dialog.fields.family.limit, 4);
    assert_eq!(minimal.name_dialog.fields.given.limit, 8);
    assert_eq!(minimal.name_dialog.config_keys.given, "given_name");
    assert_eq!(minimal.name_dialog.config_keys.family, "family_name");
    assert_eq!(
        minimal.name_dialog.config_keys.skip,
        "name_registration_skip"
    );

    let partial = TitlePack::from_json_str(
        r#"{
            "schema_version": 1,
            "unknown_top": 1,
            "variables": {"replay": 300},
            "title": {
                "start_script": "start.scr",
                "assets": {"background": "fam_title_bg.bmp", "buttons": {"start": {"stem": "fam_title_r0"}, "mystery": {}}}
            },
            "name_dialog": {
                "mask": {"params_field": "name_edit_permissions", "family_bit": 2, "given_bit": 1, "default": 3},
                "fields": {"family": {"limit": 6}, "given": {"limit": 9}}
            }
        }"#,
    )
    .unwrap();
    assert_eq!(partial.replay_variable, Some(300));
    assert_eq!(partial.title.start_script.as_deref(), Some("start.scr"));
    assert_eq!(
        partial.title.assets.background.as_deref(),
        Some("fam_title_bg.bmp")
    );
    assert_eq!(
        partial.title.assets.buttons["start"].stem.as_deref(),
        Some("fam_title_r0")
    );
    assert_eq!(partial.name_dialog.fields.family.limit, 6);
    assert_eq!(partial.name_dialog.fields.given.limit, 9);
    assert!(partial.warnings.iter().any(|w| w.contains("unknown_top")));
    assert!(partial.warnings.iter().any(|w| w.contains("mystery")));

    for (bad, needle) in [
        (r#"{"schema_version": 2}"#, "schema_version"),
        (r#"{"schema_version": "1"}"#, "schema_version"),
        (r#"{"variables": {"replay": -1}}"#, "variables.replay"),
        (r#"{"variables": {"replay": 1.5}}"#, "variables.replay"),
        (
            r#"{"title": {"assets": {"state_position": "middle"}}}"#,
            "state_position",
        ),
        (
            r#"{"title": {"assets": {"overlays": {}}}}"#,
            "overlays",
        ),
        (
            r#"{"title": {"assets": {"state_tokens": {"off": ""}}}}"#,
            "state_tokens",
        ),
        (
            r#"{"name_dialog": {"mask": {"family_bit": 0}}}"#,
            "family_bit",
        ),
        (
            r#"{"name_dialog": {"mask": {"family_bit": 1, "given_bit": 1}}}"#,
            "differ",
        ),
        (
            r#"{"name_dialog": {"fields": {"family": {"index": 1}}}}"#,
            "index",
        ),
        (
            r#"{"name_dialog": {"radio_semantics": {"yes_skip_value": 1, "no_skip_value": 1}}}"#,
            "differ",
        ),
        (
            r#"{"name_dialog": {"radio_semantics": {"unselected": "skip"}}}"#,
            "unchanged",
        ),
        (
            r#"{"name_dialog": {"config_keys": {"given": "same", "family": "same", "skip": "other"}}}"#,
            "unique",
        ),
        (
            r#"{"name_dialog": {"config_keys": {"given": ""}}}"#,
            "empty",
        ),
    ] {
        let error = TitlePack::from_json_str(bad).unwrap_err();
        assert!(
            error.contains(needle),
            "expected {needle:?} in error {error:?} for {bad}"
        );
    }
    // Shared malformed-rectangle/limit rules warn and fall back instead of
    // rejecting the whole pack.
    for bad in [
        r#"{"title": {"assets": {"buttons": {"start": {"rect": [0, 1, 2]}}}}}"#,
        r#"{"title": {"assets": {"buttons": {"start": {"rect": [0, 1, 0, 4]}}}}}"#,
    ] {
        let parsed = TitlePack::from_json_str(bad).unwrap();
        assert!(parsed
            .warnings
            .iter()
            .any(|w| w.contains("start.rect")));
    }
    let bad_limit = TitlePack::from_json_str(
        r#"{"name_dialog": {"fields": {"family": {"limit": 0}}}}"#,
    )
    .unwrap();
    assert!(bad_limit
        .warnings
        .iter()
        .any(|w| w.starts_with("title.name_limit_invalid:")));
}

// ---------------------------------------------------------------------------
// 2. Discovery, pack override, ambiguity diagnostics and clean-room fallback

#[test]
fn title_discovery_installed_assets_and_override_priority() {
    let tmp = TempDir::new("r33_discovery");
    let dir = tmp.path.join("game");
    write_title_game(&dir, 1, "DefaultGivenLong", "DefaultFamily", false);
    let game = load_game(&dir);

    let build = TitleScreen::build(&game, None);
    assert_eq!(build.mode, TitleScreenMode::Stylized);
    let screen = build.screen.unwrap();
    assert_eq!(
        screen.assets.background.as_ref().unwrap().label(),
        "fam_title_bg.bmp"
    );
    assert_eq!(screen.assets.buttons.len(), 6);
    for (index, role) in TITLE_BUTTON_ROLES.iter().enumerate() {
        let button = screen.assets.buttons.get(*role).unwrap();
        assert_eq!(button.id, TITLE_BUTTON_IDS[index]);
        assert_eq!(button.rect, TITLE_BUTTON_RECTS[index]);
        for state in TITLE_BUTTON_STATES {
            assert_eq!(
                button.states.get(state).unwrap().label(),
                format!("fam_title_r{index}_{state}.ap2")
            );
        }
    }
    assert_eq!(
        screen.name_assets.base.as_ref().unwrap().label(),
        "fam_name_base.ap2"
    );
    assert_eq!(
        screen.name_assets.lock_overlay.as_ref().unwrap().label(),
        "fam_name_lock.ap2"
    );
    assert_eq!(
        screen.name_assets.strip_normal.as_ref().unwrap().label(),
        "fam_name_strip.ap2"
    );
    assert_eq!(
        screen.name_assets.strip_on.as_ref().unwrap().label(),
        "fam_name_stripon.ap2"
    );
    for role in NAME_DIALOG_RADIO_ROLES {
        let states = screen.name_assets.radios.get(role).unwrap();
        for state in NAME_DIALOG_RADIO_STATES {
            assert!(states.get(state).is_some(), "{role}.{state}");
        }
    }
    for role in NAME_DIALOG_BUTTON_ROLES {
        let states = screen.name_assets.buttons.get(role).unwrap();
        for state in ["target", "click"] {
            assert!(states.get(state).is_some(), "{role}.{state}");
        }
    }

    // Explicit pack selectors win, including overlays z-order and start row
    // override; unresolved selector falls back to discovery with diagnostic.
    let explicit = TitlePack::from_value(&explicit_pack_value()).unwrap();
    let build = TitleScreen::build(&game, Some(explicit));
    let screen = build.screen.unwrap();
    assert_eq!(
        screen.assets.background.as_ref().unwrap().label(),
        "other_full.bmp"
    );
    assert_eq!(screen.assets.overlays.len(), 2);
    assert_eq!(screen.assets.overlays[0].z, 0);
    assert_eq!(screen.assets.overlays[1].z, 2);
    assert_eq!(
        screen.assets.buttons["start"].states.off.as_ref().unwrap().label(),
        "fam_title_r1_off.ap2"
    );
    assert_eq!(
        screen.name_assets.base.as_ref().unwrap().label(),
        "other_full.bmp"
    );
    assert_eq!(screen.display_label("start"), "Pack Start");
    assert_eq!(screen.display_label("exit"), "Pack Exit");

    let unresolved = TitlePack::from_json_str(
        r#"{
            "title": {"assets": {"background": "missing_bg.bmp",
                                 "buttons": {"start": {"states": {"off": "missing_off.ap2"}}}}},
            "name_dialog": {"assets": {"base": "missing_name_base.ap2"}}
        }"#,
    )
    .unwrap();
    let build = TitleScreen::build(&game, Some(unresolved));
    let screen = build.screen.unwrap();
    let codes = diag_codes(&build.diagnostics);
    assert!(codes.contains(&"title.asset_selector_unresolved"));
    // Background and start row fall back to deterministic discovery.
    assert_eq!(
        screen.assets.background.as_ref().unwrap().label(),
        "fam_title_bg.bmp"
    );
    assert_eq!(
        screen.assets.buttons["start"].states.off.as_ref().unwrap().label(),
        "fam_title_r0_off.ap2"
    );
    // Name base unresolved explicit selector falls back to discovery family.
    assert_eq!(
        screen.name_assets.base.as_ref().unwrap().label(),
        "fam_name_base.ap2"
    );
}

#[test]
fn title_ambiguity_diagnostics_and_cleanroom_fallback_survive_missing_art() {
    let tmp = TempDir::new("r33_ambiguous");
    let ambiguous_dir = tmp.path.join("ambiguous");
    write_title_game(&ambiguous_dir, 3, "Given", "Family", true);
    let game = load_game(&ambiguous_dir);
    // Pack present => stylized mode retains ambiguity diagnostics and uses
    // clean-room fallback shapes/behavior.
    let build = TitleScreen::build(&game, Some(TitlePack::default()));
    assert_eq!(build.mode, TitleScreenMode::Stylized);
    let codes = diag_codes(&build.diagnostics);
    assert!(codes.contains(&"title.buttons_ambiguous"), "{codes:?}");
    assert!(codes.contains(&"title.name_dialog_ambiguous"), "{codes:?}");
    // Pack absent with title-like archive rows also keeps diagnostics instead
    // of silently selecting arbitrary art or dropping into legacy placeholder.
    let no_pack = TitleScreen::build(&game, None);
    assert_eq!(no_pack.mode, TitleScreenMode::Stylized);
    assert!(diag_codes(&no_pack.diagnostics).contains(&"title.buttons_ambiguous"));
    let mut screen = build.screen.unwrap();
    assert!(screen.assets.background.is_none());
    assert_eq!(screen.assets.buttons.len(), 6);
    for (index, role) in TITLE_BUTTON_ROLES.iter().enumerate() {
        let button = screen.assets.buttons.get(*role).unwrap();
        assert_eq!(button.rect, TITLE_BUTTON_RECTS[index]);
        assert!(button.states.is_empty());
    }
    assert!(screen.name_assets.base.is_none());
    // Fallback render + actions still functional.
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame);
    assert_eq!(hits.len(), 6);
    assert_eq!(hits[0].index, 3);
    let action = screen.activate_hit(3, false);
    assert_eq!(action, TitleAction::OpenNameDialog);

    let dialog_build = NameDialog::build(&game, &TitlePack::default(), &PlayerProfile::from_params(&game.params));
    let mut dialog = dialog_build.dialog.unwrap();
    assert_eq!(dialog.mask, 3);
    assert!(dialog.family_enabled && dialog.given_enabled);
    assert!(dialog.assets.base.is_none());
    assert!(dialog.focus_field(1));
    for _ in 0..dialog.given_text.chars().count() {
        dialog.backspace();
    }
    assert!(dialog.insert_text("abc"));
    assert_eq!(dialog.given_text, "abc");
    assert!(dialog.confirm());
    assert_eq!(dialog.result, Some(6));
    let mut profile = PlayerProfile::from_params(&game.params);
    let outcome = dialog.finalize(&mut profile);
    assert!(outcome.names_written);
    assert!(outcome.controls_destroyed);
    assert!(!dialog.context_flag);
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = dialog.render(&game, &mut frame);
    // Family disabled palette when mask bit is clear in another instance.
    let mut dialog = NameDialog::build(&game, &TitlePack::default(), &profile).dialog.unwrap();
    dialog.family_enabled = false;
    dialog.cycle_focus(0);
    let (bg, fg) = dialog.field_palette(0);
    assert_eq!(bg, NAME_DIALOG_DISABLED_BG);
    assert_eq!(fg, NAME_DIALOG_DISABLED_FG);

    // Pack absent + no vrm assets => legacy clean-room placeholder.
    let empty_dir = tmp.path.join("empty");
    simple_no_asset_game(&empty_dir);
    let game = load_game(&empty_dir);
    let build = TitleScreen::build(&game, None);
    assert_eq!(build.mode, TitleScreenMode::LegacyPlaceholder);
    let codes = diag_codes(&build.diagnostics);
    assert!(codes.contains(&"title.placeholder_fallback"));
}

// ---------------------------------------------------------------------------
// 3. Title rendering, hit regions and build-D action dispatch

#[test]
fn title_render_z_order_states_hit_regions_and_actions() {
    let tmp = TempDir::new("r33_title");
    let dir = tmp.path.join("game");
    write_title_game(&dir, 1, "DefaultGivenLong", "DefaultFamily", false);
    let game = load_game(&dir);
    let pack = TitlePack::from_value(&explicit_pack_value()).unwrap();
    let build = TitleScreen::build(&game, Some(pack));
    let mut screen = build.screen.unwrap();
    assert_eq!(screen.mode, TitleScreenMode::Stylized);

    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let hits = screen.render(&game, &mut frame);
    assert_eq!(hits.len(), 6);
    assert_eq!(hits[0].index, 3);
    assert_eq!(hits[0].rect, TITLE_BUTTON_RECTS[0]);
    assert_eq!(hits[5].index, 8);
    assert_eq!(hits[5].rect, TITLE_BUTTON_RECTS[5]);
    assert_eq!(frame_pixel(&frame, 640, 360), OTHER_BG_COLOR);
    // Overlay z-order: z=2 red covers z=0 green at the same coordinates.
    assert_eq!(frame_pixel(&frame, 105, 15), [200, 10, 10, 255]);
    // Start row was explicitly redirected to row 1 off art; the art draws at
    // its stored AP-2 rectangle (row 1), not stretched into start's hit rect.
    assert_eq!(
        frame_pixel(
            &frame,
            TITLE_BUTTON_RECTS[0].x + TITLE_BUTTON_RECTS[0].width / 2,
            TITLE_BUTTON_RECTS[0].y + TITLE_BUTTON_RECTS[0].height / 2
        ),
        OTHER_BG_COLOR
    );
    assert_eq!(
        frame_pixel(
            &frame,
            TITLE_BUTTON_RECTS[1].x + TITLE_BUTTON_RECTS[1].width / 2,
            TITLE_BUTTON_RECTS[1].y + TITLE_BUTTON_RECTS[1].height / 2
        ),
        title_button_color(1, "off")
    );

    // Hover/target, pressed/click, disabled/lock states.
    screen.set_hover(Some(4));
    assert_eq!(screen.button_state_name(4), "target");
    let _ = screen.render(&game, &mut frame);
    assert_eq!(
        frame_pixel(&frame, 100, TITLE_BUTTON_RECTS[1].y + 20),
        title_button_color(1, "target")
    );
    screen.set_pressed(Some(4));
    assert_eq!(screen.button_state_name(4), "click");
    let _ = screen.render(&game, &mut frame);
    assert_eq!(
        frame_pixel(&frame, 100, TITLE_BUTTON_RECTS[1].y + 20),
        title_button_color(1, "click")
    );
    screen.clear_pressed();
    screen.set_button_disabled_by_id(4, true);
    assert_eq!(screen.button_state_name(4), "lock");
    let _ = screen.render(&game, &mut frame);
    assert_eq!(
        frame_pixel(&frame, 100, TITLE_BUTTON_RECTS[1].y + 20),
        title_button_color(1, "lock")
    );
    assert_eq!(screen.activate_hit(4, false), TitleAction::Disabled);
    assert!(screen.pending_action.is_none());
    screen.set_button_disabled_by_id(4, false);

    // Scaled hit region at half resolution.
    let scaled = screen.hit_regions(640, 360);
    assert_eq!(scaled[0].rect, scaled_rect(TITLE_BUTTON_RECTS[0], 640, 360));
    let rect = scaled[1].rect;
    assert_eq!(
        screen.hit_at(
            (rect.x + rect.width / 2) as f32,
            (rect.y + rect.height / 2) as f32,
            640,
            360
        ),
        Some(4)
    );

    // Action dispatch and one-shot pending codes.
    let mut screen = TitleScreen::build(&game, Some(TitlePack::from_value(&explicit_pack_value()).unwrap()))
        .screen
        .unwrap();
    assert_eq!(screen.activate_hit(3, false), TitleAction::OpenNameDialog);
    assert_eq!(screen.poll_pending_action(), None);
    assert_eq!(screen.complete_name_dialog(false), None);
    assert_eq!(screen.complete_name_dialog(true), Some(0));
    assert_eq!(screen.poll_pending_action(), Some(0));
    assert_eq!(screen.poll_pending_action(), None);
    assert_eq!(screen.activate_hit(3, true), TitleAction::NewGame);
    assert_eq!(screen.poll_pending_action(), Some(0));
    assert_eq!(screen.activate_hit(4, false), TitleAction::Continue);
    assert_eq!(screen.poll_pending_action(), Some(1));
    assert_eq!(screen.activate_hit(5, false), TitleAction::CgGallery);
    assert_eq!(screen.poll_pending_action(), Some(2));
    assert_eq!(screen.activate_hit(6, false), TitleAction::SceneReplay);
    assert_eq!(screen.poll_pending_action(), Some(3));
    assert_eq!(screen.activate_hit(7, false), TitleAction::MusicGallery);
    assert_eq!(screen.poll_pending_action(), Some(4));
    assert_eq!(screen.activate_hit(8, false), TitleAction::Exit);
    assert_eq!(screen.dialog_state, 5);
    assert_eq!(screen.poll_pending_action(), None);
    // Busy/transitioning suppresses polling and input.
    assert_eq!(screen.activate_hit(5, false), TitleAction::CgGallery);
    screen.set_busy(true);
    assert_eq!(screen.poll_pending_action(), None);
    assert_eq!(screen.activate_hit(6, false), TitleAction::None);
    screen.set_busy(false);
    assert_eq!(screen.poll_pending_action(), Some(2));
    // Values >4 ignored.
    screen.pending_action = Some(9);
    assert_eq!(screen.poll_pending_action(), None);

    // Fallback (pack present but no art) renders six role rectangles with labels.
    let empty_dir = tmp.path.join("empty");
    simple_no_asset_game(&empty_dir);
    let empty_game = load_game(&empty_dir);
    let build = TitleScreen::build(&empty_game, Some(TitlePack::default()));
    let build_codes = diag_codes(&build.diagnostics);
    assert!(build_codes.contains(&"title.asset_unresolved"));
    assert!(build_codes.contains(&"title.name_base_unresolved"));
    let mut fallback = build.screen.unwrap();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = fallback.render(&empty_game, &mut frame);
    assert_eq!(hits.len(), 6);
    assert_eq!(hits[0].rect, TITLE_BUTTON_RECTS[0]);
    assert_eq!(hits[0].label, "Start");
    assert_eq!(hits[5].label, "Exit");
    assert_eq!(fallback.activate_hit(3, false), TitleAction::OpenNameDialog);
}

// ---------------------------------------------------------------------------
// 4. Character-name dialog lock masks, editing, focus, limits, actions

#[test]
fn name_dialog_masks_focus_limits_editing_and_commit_semantics() {
    let tmp = TempDir::new("r33_name");
    for mask in [3u8, 1, 2, 0] {
        let dir = tmp.path.join(format!("game_mask_{mask}"));
        write_title_game(&dir, mask, "DefaultGivenLong", "DefaultFamily", false);
        let game = load_game(&dir);
        let profile = PlayerProfile::from_params(&game.params);
        let pack = TitlePack::default();
        let build = NameDialog::build(&game, &pack, &profile);
        let dialog = build.dialog.unwrap();
        assert_eq!(dialog.mask, mask);
        assert_eq!(dialog.family_enabled, mask & 2 != 0, "mask {mask} family");
        assert_eq!(dialog.given_enabled, mask & 1 != 0, "mask {mask} given");
        let expected_focus = if mask & 2 != 0 {
            Some(0)
        } else if mask & 1 != 0 {
            Some(1)
        } else {
            None
        };
        assert_eq!(dialog.active_field, expected_focus, "mask {mask}");
        assert_eq!(dialog.lock_overlay_visible(), mask & 2 == 0);
        assert_eq!(dialog.limits, [4, 8]);
        assert_eq!(dialog.rects, [NAME_DIALOG_FAMILY_RECT, NAME_DIALOG_GIVEN_RECT]);
        // Defaults longer than limits display truncated.
        assert_eq!(dialog.family_text, "Defa");
        assert_eq!(dialog.given_text, "DefaultG");
        assert_eq!(dialog.field_palette(0).0, if mask & 2 != 0 { NAME_DIALOG_ENABLED_BG } else { NAME_DIALOG_DISABLED_BG });
        assert_eq!(dialog.field_palette(1).1, if mask & 1 != 0 { NAME_DIALOG_ENABLED_FG } else { NAME_DIALOG_DISABLED_FG });
    }

    let dir = tmp.path.join("game_edit");
    write_title_game(&dir, 3, "DefaultGivenLong", "DefaultFamily", false);
    let game = load_game(&dir);
    let mut profile = PlayerProfile::from_params(&game.params);
    let mut dialog = NameDialog::build(&game, &TitlePack::default(), &profile)
        .dialog
        .unwrap();
    assert_eq!(dialog.active_field, Some(0));

    // CP932 character limits (lead-byte pairs count as one), Backspace/Delete.
    for _ in 0..4 {
        assert!(dialog.backspace());
    }
    assert!(dialog.family_text.is_empty());
    assert!(dialog.insert_text("山田太郎次郎"));
    assert_eq!(dialog.family_text, "山田太郎");
    assert_eq!(cp932_character_count(&dialog.family_text), 4);
    assert!(!dialog.insert_text("x"));
    assert_eq!(dialog.family_text, "山田太郎");
    assert!(dialog.press_tab() == Some(1));
    for _ in 0..8 {
        assert!(dialog.backspace());
    }
    assert!(dialog.given_text.is_empty());
    assert!(dialog.insert_text("あいうえおかきくけこ"));
    assert_eq!(dialog.given_text, "あいうえおかきく");
    assert_eq!(dialog.given_text.chars().count(), 8);
    assert!(dialog.backspace());
    assert_eq!(dialog.given_text, "あいうえおかき");
    assert!(dialog.delete());
    assert_eq!(dialog.given_text, "あいうえおか");
    // Tab/arrow/mouse focus only between enabled fields.
    dialog.set_radio_yes();
    assert_eq!(dialog.radio_value(), 0);
    dialog.set_radio_no();
    assert_eq!(dialog.radio_value(), 1);
    // Enter/Escape latches do not accept/cancel.
    dialog.latch_key(1);
    assert_eq!(dialog.consume_key_latch(), None);
    dialog.latch_key(2);
    assert_eq!(dialog.consume_key_latch(), None);
    assert_eq!(dialog.result, None);
    assert!(dialog.focus_field(0));
    assert_eq!(dialog.activate_hit(9), NameDialogAction::RadioChanged);
    assert_eq!(dialog.radio_value(), 0);
    assert_eq!(dialog.selected_skip_value(), Some(0));

    // Reset restores only enabled defaults (truncated) and leaves locked fields.
    dialog.cycle_focus(1);
    assert_eq!(dialog.active_field, Some(1));
    assert!(dialog.insert_text("X"));
    dialog.set_radio_no();
    let outcome_reset = dialog.activate_hit(6);
    assert_eq!(outcome_reset, NameDialogAction::Reset);
    assert_eq!(dialog.family_text, "Defa");
    assert_eq!(dialog.given_text, "DefaultG");
    assert_eq!(dialog.result, None);

    // Accept commits both displayed texts + radio skip flag, destroys controls.
    assert_eq!(dialog.activate_hit(8), NameDialogAction::Closed);
    let mut unchanged = profile.clone();
    let outcome = dialog.finalize(&mut unchanged);
    assert_eq!(outcome.result, Some(7));
    assert!(!outcome.names_written);
    assert!(!outcome.skip_written);
    assert!(outcome.controls_destroyed);
    assert!(outcome.context_flag_cleared);
    assert_eq!(unchanged, profile);
    assert!(!dialog.context_flag);

    let mut accepted = NameDialog::build(&game, &TitlePack::default(), &profile)
        .dialog
        .unwrap();
    // Locked/empty validation: clear given field; confirm must stay open.
    accepted.focus_field(1);
    for _ in 0..accepted.given_text.chars().count() {
        accepted.backspace();
    }
    assert_eq!(accepted.activate_hit(7), NameDialogAction::ConfirmRejected);
    assert_eq!(accepted.result, None);
    accepted.insert_text("NewGivenNameTooLong");
    assert_eq!(accepted.given_text, "NewGiven"); // limit 8 chars
    accepted.focus_field(0);
    accepted.insert_text("Z");
    assert_eq!(accepted.family_text, "Defa");
    accepted.set_radio_no();
    assert_eq!(accepted.selected_skip_value(), Some(1));
    assert_eq!(accepted.activate_hit(7), NameDialogAction::ConfirmAccepted);
    assert_eq!(accepted.result, Some(6));
    let outcome = accepted.finalize(&mut profile);
    assert!(outcome.names_written);
    assert!(outcome.skip_written);
    assert_eq!(profile.given_name, "NewGiven");
    assert_eq!(profile.family_name, "Defa");
    assert!(profile.name_registration_skip);
    assert!(outcome.controls_destroyed);
    assert!(!accepted.context_flag);
}

#[test]
fn name_dialog_render_assets_palette_lock_radio_buttons() {
    let tmp = TempDir::new("r33_name_render");
    let dir = tmp.path.join("game");
    write_title_game(&dir, 1, "DefaultGivenLong", "DefaultFamily", false);
    let game = load_game(&dir);
    let profile = PlayerProfile::from_params(&game.params);
    let mut dialog = NameDialog::build(&game, &TitlePack::default(), &profile)
        .dialog
        .unwrap();
    assert!(dialog.assets.base.is_some());
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = dialog.render(&game, &mut frame);
    assert_eq!(hits.len(), 5);
    assert_eq!(frame_pixel(&frame, 20, 20), NAME_BASE_COLOR);
    // Lock overlay visible because family bit is clear; field interior uses
    // the disabled palette.
    assert_eq!(frame_pixel(&frame, 417, 318), LOCK_OVERLAY_COLOR);
    assert_eq!(frame_pixel(&frame, 423, 323), NAME_DIALOG_DISABLED_BG);
    assert_eq!(frame_pixel(&frame, 656, 323), NAME_DIALOG_ENABLED_BG);
    // Unselected strip is normal; selecting radio draws on art + strip on.
    let yes_rect = NAME_DIALOG_RADIO_RECTS[0];
    assert_eq!(
        frame_pixel(&frame, 710, 400),
        STRIP_COLOR
    );
    dialog.set_radio_yes();
    dialog.set_hover(Some(9));
    dialog.set_pressed(Some(9));
    let _ = dialog.render(&game, &mut frame);
    assert_eq!(
        frame_pixel(&frame, 710, 400),
        STRIP_ON_COLOR
    );
    assert_eq!(
        frame_pixel(
            &frame,
            yes_rect.x + yes_rect.width / 2,
            yes_rect.y + yes_rect.height / 2
        ),
        radio_color(0, "click")
    );
    // Button click/target art overlay.
    let confirm_rect = NAME_DIALOG_BUTTON_RECTS[1];
    dialog.set_hover(Some(7));
    dialog.clear_pressed();
    let _ = dialog.render(&game, &mut frame);
    assert_eq!(
        frame_pixel(
            &frame,
            confirm_rect.x + confirm_rect.width / 2,
            confirm_rect.y + confirm_rect.height / 2
        ),
        dialog_button_color(1, "target")
    );
    dialog.set_pressed(Some(7));
    let _ = dialog.render(&game, &mut frame);
    assert_eq!(
        frame_pixel(
            &frame,
            confirm_rect.x + confirm_rect.width / 2,
            confirm_rect.y + confirm_rect.height / 2
        ),
        dialog_button_color(1, "click")
    );
    // Clicking an enabled field focuses it; disabled field rejects focus.
    dialog.set_pressed(None);
    assert!(dialog.focus_field(1));
    assert_eq!(dialog.active_field, Some(1));
    dialog.family_enabled = false;
    assert!(!dialog.focus_field(0));
    assert_eq!(dialog.active_field, Some(1));
}

// ---------------------------------------------------------------------------
// 5. App integration: gating, dialog editing, persistence, tokens, CLI

#[test]
fn app_title_new_game_gating_dialog_persistence_tokens_and_skip_flag() {
    let tmp = TempDir::new("r33_app");
    let dir = tmp.path.join("game");
    write_title_game(&dir, 1, "DefaultGivenLong", "DefaultFamily", false);
    let save_dir = tmp.path.join("save");
    fs::create_dir_all(&save_dir).unwrap();

    let mut app = app_for(&dir, None, &save_dir, true);
    assert!(app.title_menu_active);
    assert!(app.title_screen.is_some());
    assert_eq!(app.last_title_hits.len(), 6);
    assert_eq!(app.player_profile.given_name, "DefaultGivenLong");
    // Start with skip flag 0 opens name dialog; no new game yet.
    click_last_title(&mut app, 3);
    assert!(app.title_menu_active);
    assert!(app.name_dialog.is_some());
    assert_eq!(app.runtime.steps, 0);
    assert!(!app.runtime.events().iter().any(|e| {
        e.kind == "title_action" && e.data.get("action") == Some(&json!("new_game"))
    }));
    app.present_frame().unwrap();
    assert_eq!(app.last_name_dialog_hits.len(), 5);
    // Enter/Escape do not accept/cancel.
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(app.name_dialog.is_some());
    assert_eq!(app.name_dialog.as_ref().unwrap().result, None);
    // Mask=1: family locked, given focused. Replace given text via key input.
    assert_eq!(app.name_dialog.as_ref().unwrap().active_field, Some(1));
    for _ in 0..8 {
        app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    }
    app.handle_event(&InputEvent::text_input("NewGiven"));
    assert_eq!(app.name_dialog.as_ref().unwrap().given_text, "NewGiven");
    // Radio no -> skip flag 1; click confirm.
    click_last_dialog(&mut app, 10);
    assert_eq!(app.name_dialog.as_ref().unwrap().radio_value(), 1);
    click_last_dialog(&mut app, 7);
    assert!(app.name_dialog.is_none());
    finish_title_wipe(&mut app);
    assert!(!app.title_menu_active);
    assert_eq!(app.player_profile.given_name, "NewGiven");
    assert_eq!(app.player_profile.family_name, "Defa");
    assert!(app.player_profile.name_registration_skip);
    // New game starts once and text expansion uses profile names; literal
    // braces stay literal and unknown F0 42 is not a name token.
    assert!(app.logic_tick());
    assert!(app.waiting_text);
    let text = app.runtime.vm.current_text.as_ref().unwrap();
    assert_eq!(text.get("speaker"), Some(&json!("Speaker NewGiven")));
    assert_eq!(
        text.get("text").and_then(Value::as_str),
        Some("Hello NewGiven Defa / {FN} / {LN} / \u{e002}")
    );
    assert_eq!(
        app.runtime
            .events()
            .iter()
            .filter(|e| e.kind == "title_action" && e.data.get("action") == Some(&json!("new_game")))
            .count(),
        1
    );
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "name_dialog_finalize"));
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "title_menu_action" && e.data.get("action_code") == Some(&json!(0))));
    app.close();

    // Persisted native config carries names/skip and reloads on restart.
    let config_path = save_dir.join("native_config.json");
    let raw: Value = serde_json::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
    assert_eq!(raw["given_name"], json!("NewGiven"));
    assert_eq!(raw["family_name"], json!("Defa"));
    assert_eq!(raw["name_registration_skip"], json!(true));
    let mut restarted = app_for(&dir, None, &save_dir, true);
    assert_eq!(restarted.player_profile.given_name, "NewGiven");
    assert_eq!(restarted.player_profile.family_name, "Defa");
    assert!(restarted.player_profile.name_registration_skip);
    click_last_title(&mut restarted, 3);
    assert!(restarted.name_dialog.is_none());
    finish_title_wipe(&mut restarted);
    assert!(!restarted.title_menu_active);
    restarted.close();

    // Config reload + close/cancel path leaves profile unchanged and no start.
    let save2 = tmp.path.join("save2");
    fs::create_dir_all(&save2).unwrap();
    let mut close_app = app_for(&dir, None, &save2, true);
    click_last_title(&mut close_app, 3);
    assert!(close_app.name_dialog.is_some());
    close_app.present_frame().unwrap();
    click_last_dialog(&mut close_app, 8);
    assert!(close_app.name_dialog.is_none());
    assert!(close_app.title_menu_active);
    assert_eq!(close_app.player_profile.given_name, "DefaultGivenLong");
    assert!(!close_app.player_profile.name_registration_skip);
    assert_eq!(close_app.runtime.steps, 0);
    close_app.close();
}

#[test]
fn app_title_actions_queue_keys_start_script_and_continue() {
    let tmp = TempDir::new("r33_actions");
    let dir = tmp.path.join("game");
    write_title_game(&dir, 1, "DefaultGivenLong", "DefaultFamily", false);
    let save_dir = tmp.path.join("save");
    fs::create_dir_all(&save_dir).unwrap();
    let pack = TitlePack::from_value(&explicit_pack_value()).unwrap();

    // Configured start script resolves through runtime script loader.
    let mut app = app_for(&dir, Some(pack.clone()), &save_dir, true);
    app.player_profile.name_registration_skip = true;
    app.sync_profile_to_runtime();
    app.present_frame().unwrap();
    click_last_title(&mut app, 3);
    settle(&mut app);
    finish_title_wipe(&mut app);
    assert!(!app.title_menu_active);
    assert!(app.runtime.queued_scenes.iter().any(|k| k == "story"));
    assert_eq!(app.runtime.vm.script_name.as_deref(), Some("start.scr"));
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "title_menu_action" && e.data.get("action_code") == Some(&json!(0))));
    app.close();

    // CG/scene/music/continue/exit actions emit action codes/queues/close.
    let mut app = app_for(&dir, Some(pack.clone()), &save_dir, true);
    app.present_frame().unwrap();
    click_last_title(&mut app, 5);
    settle(&mut app);
    assert_eq!(app.runtime.title_screen.state, 9);
    assert!(app.runtime.queued_scenes.iter().any(|k| k == "picture gallery"));
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "title_menu_action" && e.data.get("action_code") == Some(&json!(2))));
    click_last_title(&mut app, 6);
    settle(&mut app);
    assert_eq!(app.runtime.title_screen.state, 12);
    assert!(app.runtime.queued_scenes.iter().any(|k| k == "scene gallery"));
    click_last_title(&mut app, 7);
    settle(&mut app);
    assert_eq!(app.runtime.title_screen.state, 15);
    assert!(app.runtime.queued_scenes.iter().any(|k| k == "music gallery"));
    assert!(app.music_mode_active);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    settle(&mut app);
    assert!(!app.music_mode_active);
    click_last_title(&mut app, 4);
    settle(&mut app);
    assert_eq!(app.runtime.title_screen.state, 16);
    assert!(app.runtime.queued_scenes.iter().any(|k| k == "load screen"));
    // Continue also queues the action-1 post-load screen key.
    assert!(app
        .runtime
        .queued_scenes
        .iter()
        .any(|k| k == "after load"));
    assert!(app.title_menu_active);
    app.close();

    let mut exit_app = app_for(&dir, Some(pack), &save_dir, true);
    exit_app.present_frame().unwrap();
    click_last_title(&mut exit_app, 8);
    assert!(exit_app.quit_requested);
    assert_eq!(exit_app.finish_reason.as_deref(), Some("quit"));
    assert!(exit_app
        .runtime
        .host_commands
        .iter()
        .any(|c| *c == kaguya_native::system::HostCommand::Quit));
    assert_eq!(exit_app.runtime.steps, 0);
    exit_app.close();
}

#[test]
fn title_runtime_entry_resets_and_script_token_expansion_save_title() {
    let tmp = TempDir::new("r33_runtime");
    let dir = tmp.path.join("game");
    write_title_game(&dir, 1, "DefaultGivenLong", "DefaultFamily", false);
    let mut runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    runtime.overlay_visible = 7;
    runtime.title_value_a = 7;
    runtime.title_value_b = 0;
    runtime.selection_input_flag = 7;
    runtime.skip_flags = 7;
    runtime.auto_flags = 7;
    runtime.title_value_c = 0;
    runtime.title_flag_a = 0;
    runtime.title_flag_b = 0;
    runtime.title_flag_c = 0;
    runtime.title_flag_d = 1;
    runtime.title_flag_e = 3;
    runtime.title_flag_f = 3;
    runtime.overlay_flag_a = 9;
    runtime.overlay_flag_b = 0;
    runtime.modal_flag_a = 9;
    runtime.modal_flag_b = 0;
    runtime.vm.set_variable(ScriptVariable::Replay, 5).unwrap();
    let enter = runtime.enter_title_scene();
    assert_eq!(enter["replay"], json!(0));
    assert_eq!(runtime.vm.variable(ScriptVariable::Replay).unwrap(), 0);
    assert_eq!(runtime.overlay_visible, 0);
    assert_eq!(runtime.title_value_a, 0);
    assert_eq!(runtime.title_value_b, 1);
    assert_eq!(runtime.selection_input_flag, 0);
    assert_eq!(runtime.skip_flags, 1);
    assert_eq!(runtime.auto_flags, 0);
    assert_eq!(runtime.title_value_c, 1);
    assert_eq!(
        (
            runtime.title_flag_a,
            runtime.title_flag_b,
            runtime.title_flag_c,
            runtime.title_flag_d
        ),
        (1, 1, 1, 0)
    );
    assert_eq!(runtime.title_flag_e, 0);
    assert_eq!(runtime.title_flag_f, 0);
    assert_eq!(runtime.overlay_flag_a, 0);
    assert_eq!(runtime.overlay_flag_b, 1);
    assert_eq!(runtime.modal_flag_a, 0);
    assert_eq!(runtime.modal_flag_b, 1);
    // Optional replay variable index override.
    runtime.vm.vars.set(750, 9).unwrap();
    runtime.enter_title_scene_with_replay_variable(Some(750));
    assert_eq!(runtime.vm.vars.get(750).unwrap(), 0);
    // Title action queue helpers.
    runtime.queued_scenes.clear();
    assert_eq!(
        runtime.apply_title_action(TitleStateAction::ContinueLoad).as_deref(),
        Some("load screen")
    );
    assert!(runtime.queued_scenes.iter().any(|k| k == "load screen"));
    assert!(runtime.queued_scenes.iter().any(|k| k == "after load"));
    runtime.queued_scenes.clear();
    runtime.apply_title_action(TitleStateAction::NewGame);
    assert!(runtime.queued_scenes.iter().any(|k| k == "story"));
    // Configured start script helper loads archive entry reference.
    runtime
        .start_new_game_with_script_spec(Some("start.scr"))
        .unwrap();
    assert_eq!(runtime.vm.script_name.as_deref(), Some("start.scr"));
    assert!(runtime
        .events()
        .iter()
        .any(|e| e.kind == "startup" && e.data.get("script_ref") == Some(&json!("start.scr"))));

    // Script save-title opcode 0x15 raw F0 40 expands with profile names.
    let token_script = build_script(
        &[
            instruction(0x15, &{
                let mut raw = cp932("Save ");
                raw.extend_from_slice(b"\xF0\x40");
                let mut payload = vec![raw.len() as u8];
                payload.extend_from_slice(&raw);
                payload
            }),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        3,
        Some(vec![]),
        &[],
        b"",
    );
    let token_dir = tmp.path.join("token_script");
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = (0..5)
        .map(|_| FileSpec::Plain("token.scr".into()))
        .collect();
    write_game_dir(
        &token_dir,
        &params,
        &message_fixture(),
        &[AssetSpec::new("scr", "token.scr", &token_script)],
    );
    let mut vm = kaguya_native::vm::VM::new_default(load_game(&token_dir)).unwrap();
    vm.set_player_names(Some("AliasGiven".into()), Some("AliasFamily".into()));
    vm.load_script(
        parse_script(&token_script).unwrap(),
        Some(0),
        Some("token.scr".into()),
        None,
        None,
        true,
    )
    .unwrap();
    vm.step();
    let title_event = vm
        .events
        .iter()
        .find(|e| e.kind == "save_title")
        .unwrap();
    assert_eq!(title_event.data.get("title"), Some(&json!("Save AliasGiven")));
    assert_eq!(
        vm.save_metadata.get("title"),
        Some(&json!("Save AliasGiven"))
    );
}

#[test]
fn title_pack_custom_profile_config_keys_persist_and_reload() {
    let tmp = TempDir::new("r33_custom_keys");
    let dir = tmp.path.join("game");
    write_title_game(&dir, 3, "DefaultGivenLong", "DefaultFamily", false);
    let save_dir = tmp.path.join("save");
    fs::create_dir_all(&save_dir).unwrap();
    let pack = TitlePack::from_json_str(
        r#"{
            "schema_version": 1,
            "name_dialog": {
                "config_keys": {
                    "given": "custom_profile_given",
                    "family": "custom_profile_family",
                    "skip": "custom_profile_skip"
                }
            }
        }"#,
    )
    .unwrap();
    let mut app = app_for(&dir, Some(pack.clone()), &save_dir, true);
    click_last_title(&mut app, 3);
    assert!(app.name_dialog.is_some());
    {
        let dialog = app.name_dialog.as_mut().unwrap();
        assert!(dialog.focus_field(1));
        for _ in 0..dialog.given_text.chars().count() {
            dialog.backspace();
        }
        assert!(dialog.insert_text("Custom"));
    }
    app.present_frame().unwrap();
    click_last_dialog(&mut app, 7);
    finish_title_wipe(&mut app);
    assert!(!app.title_menu_active);
    let raw: Value =
        serde_json::from_str(&fs::read_to_string(save_dir.join("native_config.json")).unwrap())
            .unwrap();
    assert_eq!(raw["custom_profile_given"], json!("Custom"));
    assert_eq!(raw["custom_profile_family"], json!("Defa"));
    assert_eq!(raw["custom_profile_skip"], json!(false));
    assert!(raw.get("given_name").is_none());
    app.close();

    let mut restarted = app_for(&dir, Some(pack), &save_dir, true);
    assert_eq!(restarted.player_profile.given_name, "Custom");
    assert_eq!(restarted.player_profile.family_name, "Defa");
    assert!(!restarted.player_profile.name_registration_skip);
    restarted.close();
}

#[test]
fn title_pack_cli_wiring_and_invalid_pack_error() {
    let tmp = TempDir::new("r33_cli");
    let dir = tmp.path.join("game");
    write_title_game(&dir, 1, "DefaultGivenLong", "DefaultFamily", false);
    let pack_path = tmp.path.join("title-pack.json");
    fs::write(
        &pack_path,
        serde_json::to_string_pretty(&explicit_pack_value()).unwrap(),
    )
    .unwrap();
    let save_dir = tmp.path.join("save");
    fs::create_dir_all(&save_dir).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "play",
            dir.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--title-pack",
            pack_path.to_str().unwrap(),
            "--save-dir",
            save_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["system"]["title_menu_active"], true);
    assert_eq!(data["system"]["title_screen_mode"], "stylized");
    assert_eq!(
        data["system"]["title_screen"]["background"],
        json!("other_full.bmp")
    );
    assert_eq!(data["system"]["title_screen"]["buttons"].as_array().unwrap().len(), 6);
    assert_eq!(
        data["system"]["title_pack_path"],
        json!(pack_path.to_string_lossy())
    );
    assert_eq!(data["system"]["name_dialog_active"], false);
    assert_eq!(data["state"]["steps"], 0);

    let bad_path = tmp.path.join("bad-pack.json");
    fs::write(&bad_path, r#"{"schema_version":2}"#).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "play",
            dir.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--title-pack",
            bad_path.to_str().unwrap(),
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("schema_version"), "stderr={stderr}");
}

