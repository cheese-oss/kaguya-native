#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::binary::Diagnostic;
use kaguya_native::render::{FrameBuffer, blend_straight_floor};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::selection::*;
use kaguya_native::ui_labels::command_strip_expected_geometry;
use kaguya_native::ui::{FULLSCREEN_BASE, Rect};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_ESCAPE, Sdl, SyntheticSDL3,
};
use serde_json::{Map, Value, json};

// ---------------------------------------------------------------------------
// Synthetic fixture (generic, clean-room names only)

const BASE_COLOR: [u8; 4] = [10, 20, 30, 255];
const UNDERLAY_COLOR: [u8; 4] = [40, 50, 60, 166];
const HIDE_COLOR: [u8; 4] = [250, 250, 10, 255];

fn solid_rows(w: u32, h: u32, color: [u8; 4]) -> Rows {
    let row = vec![color; w as usize];
    vec![row; h as usize]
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

fn solid_ap(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    build_ap(width, height, &solid_rows(width, height, color), 24, b"")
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

fn card_state_color(role_index: usize, state: &str) -> [u8; 4] {
    let state_offset = match state {
        "on" => 0,
        "lock" => 1,
        "target" => 2,
        "click" => 3,
        _ => 4,
    };
    [
        40 + role_index as u8 * 17 + state_offset * 11,
        60 + state_offset * 40,
        80 + role_index as u8 * 5,
        255,
    ]
}

fn branch_bg_color(page: usize) -> [u8; 4] {
    [20 + page as u8 * 45, 40 + page as u8 * 20, 80 + page as u8 * 30, 102]
}

fn branch_button_color(index: usize, state: &str) -> [u8; 4] {
    let offset = match state {
        "on" => 0,
        "target" => 1,
        "click" => 2,
        _ => 3,
    };
    [
        90 + index as u8 * 28 + offset * 10,
        110 + offset * 35,
        130 + index as u8 * 11,
        255,
    ]
}

fn command_state_color(slot: usize, state: &str) -> [u8; 4] {
    let offset = match state {
        "on" => 0,
        "off" => 1,
        "target" => 2,
        "click" => 3,
        "range" => 4,
        "play" => 5,
        "play_off" => 6,
        "on2" => 7,
        "click2" => 8,
        _ => 9,
    };
    [
        25 + slot as u8 * 13 + offset * 9,
        35 + offset * 19,
        55 + slot as u8 * 7 + offset * 5,
        255,
    ]
}

fn time_color(index: usize) -> [u8; 4] {
    match index {
        0 => [200, 30, 30, 255],
        1 => [30, 200, 30, 255],
        _ => [30, 30, 200, 255],
    }
}

fn digit_color(digit: usize) -> [u8; 4] {
    [
        12 + digit as u8 * 23,
        30 + digit as u8 * 17,
        50 + digit as u8 * 11,
        255,
    ]
}

fn icon_color(role: &str) -> [u8; 4] {
    match role {
        "a" => [240, 180, 60, 255],
        "b" => [90, 220, 120, 255],
        "c" => [220, 80, 100, 255],
        _ => [170, 120, 220, 255],
    }
}

fn command_states_for_slot(slot: usize) -> &'static [&'static str] {
    match slot {
        4 => &["on", "off", "target", "click", "range", "play", "on2", "click2"],
        5 => &["on", "off", "target", "click", "range", "play", "play_off"],
        _ => &["on", "off", "target", "click", "range"],
    }
}

fn write_selection_game(dir: &Path, script: &[u8]) {
    let mut assets: Vec<AssetSpec> = Vec::new();
    assets.push(AssetSpec::new("scr", "main.scr", script));
    assets.push(AssetSpec::new("vrm", "fam_base.bmp", &solid_bmp(1280, 720, BASE_COLOR)));
    assets.push(AssetSpec::new(
        "vrm",
        "fam_underlay.ap2",
        &solid_ap2(SELECTION_COMMAND_UNDERLAY_RECT, UNDERLAY_COLOR),
    ));
    // Hide assets are present in vrm.arc but must never be drawn/hit on status 13.
    for state in ["on", "target", "click"] {
        let g = command_strip_expected_geometry("hide", state).unwrap();
        assets.push(AssetSpec::new(
            "vrm",
            &format!("cmd_hide_{state}.ap2"),
            &solid_ap2(
                Rect::new(g.origin_x, g.origin_y, g.width, g.height),
                HIDE_COLOR,
            ),
        ));
    }
    // Branch backgrounds deliberately scrambled in archive order.
    let bg_order = [(3usize, "delta"), (1, "beta"), (0, "alpha"), (2, "gamma")];
    for (page, token) in bg_order {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("fam_bg_{token}.ap2"),
            &solid_ap2(FULLSCREEN_BASE, branch_bg_color(page)),
        ));
    }
    // Main cards/actions: 5 top, 3 bottom (middle paired x2), explore, skip.
    let card_roles: [(&str, Rect, usize); 9] = [
        ("fam_card_alpha_", SELECTION_CARD_RECTS[0], 0),
        ("fam_card_beta_", SELECTION_CARD_RECTS[1], 1),
        ("fam_card_extra_", SELECTION_CARD_RECTS[2], 2),
        ("fam_card_gamma_", SELECTION_CARD_RECTS[3], 3),
        ("fam_card_delta_", SELECTION_CARD_RECTS[4], 4),
        ("fam_card_left_", SELECTION_CARD_RECTS[5], 5),
        ("fam_card_right_", SELECTION_CARD_RECTS[8], 8),
        ("fam_action_explore_", SELECTION_CARD_RECTS[9], 9),
        ("fam_action_skip_", SELECTION_CARD_RECTS[10], 10),
    ];
    for (stem, rect, role_index) in card_roles {
        for state in ["on", "lock", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{stem}{state}.ap2"),
                &solid_ap2(rect, card_state_color(role_index, state)),
            ));
        }
    }
    for (stem, role_index) in [("fam_mid_pre_", 6usize), ("fam_mid_", 7usize)] {
        for state in ["on", "lock", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{stem}{state}.ap2"),
                &solid_ap2(
                    SELECTION_CARD_RECTS[6],
                    card_state_color(role_index, state),
                ),
            ));
        }
    }
    // Branch buttons (no lock state).
    for (index, (role, rect)) in [
        ("fam_branch_info_", SELECTION_BRANCH_BUTTON_RECTS[0]),
        ("fam_branch_meeting_", SELECTION_BRANCH_BUTTON_RECTS[1]),
        ("fam_branch_close_", SELECTION_BRANCH_BUTTON_RECTS[2]),
    ]
    .iter()
    .enumerate()
    {
        for state in ["on", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{role}{state}.ap2"),
                &solid_ap2(*rect, branch_button_color(index, state)),
            ));
        }
    }
    // Time overlays scrambled in archive order; fallback sorts by geometry.
    for index in [2usize, 0, 1] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("fam_time_{index}.ap2"),
            &solid_ap2(SELECTION_TIME_RECTS[index], time_color(index)),
        ));
    }
    // Legacy AP 49x55 digit anchor set: <prefix><digit>.
    for digit in 0..10usize {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("fam_{digit}.ap"),
            &solid_ap(49, 55, digit_color(digit)),
        ));
    }
    // Four shared legacy AP 48x48 icons in deterministic archive-index order.
    for (letter, role) in [("a", "a"), ("b", "b"), ("c", "c"), ("d", "d")] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("fam_icon_{letter}.ap"),
            &solid_ap(48, 48, icon_color(role)),
        ));
    }
    // Command strip: 10 buttons, state tokens are ASCII suffixes.
    for slot in 0..10usize {
        let role = if slot == 9 {
            "title"
        } else {
            SELECTION_COMMAND_SLOT_ROLES[slot]
        };
        for state in command_states_for_slot(slot) {
            let g = command_strip_expected_geometry(role, state).unwrap();
            assets.push(AssetSpec::new(
                "vrm",
                &format!("cmd_{role}_{state}.ap2"),
                &solid_ap2(
                    Rect::new(g.origin_x, g.origin_y, g.width, g.height),
                    command_state_color(slot, state),
                ),
            ));
        }
    }
    // Alternate title/stop state family in a non-vrm archive so vrm discovery
    // is unaffected and explicit command_strip.buttons.stop selectors can test
    // the alternate family priority.
    for (state, color) in [
        ("on", [210, 130, 40, 255]),
        ("target", [130, 210, 40, 255]),
        ("click", [40, 130, 210, 255]),
    ] {
        let g = command_strip_expected_geometry("stop", state).unwrap();
        assets.push(AssetSpec::new(
            "alt",
            &format!("altstop_{state}.ap2"),
            &solid_ap2(
                Rect::new(g.origin_x, g.origin_y, g.width, g.height),
                color,
            ),
        ));
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let message = MessageBuilder::default();
    write_game_dir(dir, &params, &message, &assets);
}

fn variables_value() -> Value {
    json!({
        "result": { "index": 400, "name": "synthetic_result" },
        "time": { "index": 401, "name": "synthetic_time" },
        "date": { "index": 402, "name": "synthetic_date" },
        "appearance_flag": 403,
        "branch_cards": [
            { "char_event_type": 404, "main_event_type": 405 },
            { "char_event_type": 406, "main_event_type": 407 },
            { "char_event_type": 408, "main_event_type": 409 },
            { "char_event_type": 410, "main_event_type": 411 }
        ],
        "extra_card_event_type": 412,
        "direct_card_event_types": {
            "bottom_left": 413,
            "bottom_middle_pair": 414,
            "bottom_right": 415
        },
        "explore_event_type": 416
    })
}

fn variables_only_pack_value() -> Value {
    json!({
        "schema_version": 1,
        "engine_family": "synthetic-clean-room",
        "variables": variables_value()
    })
}

fn explicit_pack_value() -> Value {
    let mut cards = Map::new();
    let mut top0_states = Map::new();
    for state in ["on", "lock", "target", "click"] {
        top0_states.insert(
            state.to_string(),
            json!(format!("fam_card_alpha_{state}.ap2")),
        );
    }
    cards.insert("top_0".into(), json!({ "states": top0_states }));
    for (role, stem) in [
        ("top_1", "fam_card_beta_"),
        ("top_2", "fam_card_extra_"),
        ("top_3", "fam_card_gamma_"),
        ("top_4", "fam_card_delta_"),
        ("bottom_left", "fam_card_left_"),
        ("bottom_middle_pre_unlock", "fam_mid_pre_"),
        ("bottom_middle_unlocked", "fam_mid_"),
        ("bottom_right", "fam_card_right_"),
        ("action_explore", "fam_action_explore_"),
        ("action_skip", "fam_action_skip_"),
    ] {
        cards.insert(role.into(), json!({ "stem": stem }));
    }
    let mut branch_buttons = Map::new();
    for (role, stem) in [
        ("info_gather", "fam_branch_info_"),
        ("meeting", "fam_branch_meeting_"),
        ("close", "fam_branch_close_"),
    ] {
        let mut states = Map::new();
        for state in ["on", "target", "click"] {
            states.insert(state.into(), json!(format!("{stem}{state}.ap2")));
        }
        branch_buttons.insert(role.into(), json!({ "states": states }));
    }
    let mut buttons = Map::new();
    for slot in 0..10usize {
        let role = if slot == 9 {
            "title"
        } else {
            SELECTION_COMMAND_SLOT_ROLES[slot]
        };
        let mut states = Map::new();
        for state in command_states_for_slot(slot) {
            states.insert(state.to_string(), json!(format!("cmd_{role}_{state}.ap2")));
        }
        buttons.insert(role.to_string(), Value::Object(states));
    }
    let mut card_labels = Map::new();
    card_labels.insert("top_0".into(), json!("Synthetic Top 0"));
    card_labels.insert("bottom_middle".into(), json!("Synthetic Mid"));
    let mut action_labels = Map::new();
    action_labels.insert("explore".into(), json!("Synthetic Explore"));
    action_labels.insert("skip".into(), json!("Synthetic Skip"));
    let mut branch_labels = Map::new();
    branch_labels.insert("info_gather".into(), json!("Synthetic Info"));
    branch_labels.insert("meeting".into(), json!("Synthetic Meet"));
    branch_labels.insert("close".into(), json!("Synthetic Close"));

    json!({
        "schema_version": 1,
        "engine_family": "synthetic-clean-room",
        "variables": variables_value(),
        "assets": {
            "selection": {
                "family_prefix": "fam_",
                "base": "fam_base.bmp",
                "underlay": "fam_underlay.ap2",
                "branch_backgrounds": [
                    "fam_bg_alpha.ap2", "fam_bg_beta.ap2",
                    "fam_bg_gamma.ap2", "fam_bg_delta.ap2"
                ],
                "state_position": "suffix",
                "state_tokens": {
                    "on": "on", "lock": "lock", "target": "target", "click": "click"
                },
                "cards": cards,
                "branch_buttons": branch_buttons,
                "main_icons": {
                    "event_occurrence": "fam_icon_d.ap",
                    "normal_event": "fam_icon_c.ap",
                    "h_event": "fam_icon_b.ap",
                    "individual_route": "fam_icon_a.ap"
                },
                "branch_icons": {
                    "info_normal": "fam_icon_a.ap",
                    "info_h": "fam_icon_b.ap",
                    "meeting_normal": "fam_icon_c.ap",
                    "meeting_h": "fam_icon_d.ap",
                    "meeting_individual_route": "fam_icon_a.ap"
                },
                "time_overlays": [
                    "fam_time_1.ap2", "fam_time_2.ap2", "fam_time_0.ap2"
                ],
                "date_digits": [
                    "fam_0.ap", "fam_1.ap", "fam_2.ap", "fam_3.ap", "fam_4.ap",
                    "fam_5.ap", "fam_6.ap", "fam_7.ap", "fam_8.ap", "fam_9.ap"
                ]
            },
            "command_strip": {
                "underlay": "fam_underlay.ap2",
                "buttons": buttons
            }
        },
        "display_labels": {
            "screen_title": "Synthetic Selection",
            "card_roles": card_labels,
            "action_roles": action_labels,
            "branch_buttons": branch_labels
        }
    })
}

fn stop_only_pack_value() -> Value {
    json!({
        "schema_version": 1,
        "variables": variables_value(),
        "assets": {
            "selection": {
                "family_prefix": "fam_",
                "base": "fam_base.bmp"
            },
            "command_strip": {
                "buttons": {
                    "stop": {
                        "on": "altstop_on.ap2",
                        "target": "altstop_target.ap2",
                        "click": "altstop_click.ap2"
                    }
                }
            }
        }
    })
}

fn simple_script() -> Vec<u8> {
    build_script(&[set_inst(7, 1), instruction(0x04, b"")], 3, Some(vec![]), &[], b"")
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn copy_var_instruction(dest: i32, source: i32) -> Vec<u8> {
    // flags=0x20 => second value is GetVar(b=source); op=0 assigns second.
    let mut payload = vec![0x20u8, 0u8];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(source));
    instruction(0x01, &payload)
}

fn result_script() -> Vec<u8> {
    let mut instructions = vec![
        set_inst(400, 55),            // result var sentinel
        set_inst(720, 99),            // untouched marker
        instruction(0x14, &concat(&[vec![1], u16le(14)])), // program call 14
        copy_var_instruction(721, 400), // copy configured result visible to script
        instruction(0x0F, &concat(&[vec![2], u16le(400), u32le(0)])), // branch if result == 0
        set_inst(722, 1),             // nonzero path
        set_inst(723, 2),             // common marker
        set_inst(7, 1),
        instruction(0x04, b""),
    ];
    let mut offsets = Vec::new();
    let mut pos = 0x10usize;
    for raw in &instructions {
        offsets.push(pos as u32);
        let length = u16::from_le_bytes([raw[2], raw[3]]) as usize;
        pos += length;
    }
    let zero_target = offsets[6];
    instructions[4] = instruction(
        0x0F,
        &concat(&[vec![2], u16le(400), u32le(zero_target)]),
    );
    build_script(&instructions, 3, Some(vec![]), &[], b"")
}

fn game_for(tmp: &TempDir, name: &str, script: &[u8]) -> PathBuf {
    let dir = tmp.path.join(name);
    write_selection_game(&dir, script);
    dir
}

fn no_asset_game_for(tmp: &TempDir, name: &str, script: &[u8]) -> PathBuf {
    let dir = tmp.path.join(name);
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(
        &dir,
        &params,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", script)],
    );
    dir
}

fn headless_runtime(dir: &Path) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn screen_for(dir: &Path, pack_value: Value) -> SelectionBuild {
    let game = kaguya_native::game::Game::load_with_options(dir, None, Some("D"))
        .expect("failed to load synthetic game");
    let pack = SelectionPack::from_value(&pack_value).unwrap();
    SelectionScreen::build(&game, pack)
}

fn app_for(dir: &Path, pack_value: Value, save_dir: &Path) -> InteractiveApp {
    let runtime = headless_runtime(dir);
    let synthetic = SyntheticSDL3::new((1280, 720));
    let sdl = Sdl::new(synthetic);
    let pack = SelectionPack::from_value(&pack_value).unwrap();
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            selection_pack: Some(pack),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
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

fn blurred_over(src: [u8; 4], dst: [u8; 4]) -> [u8; 4] {
    blend_straight_floor(src, dst, 255)
}

fn enabled_values() -> SelectionValues {
    let mut values = SelectionValues::default();
    values.time = 0;
    values.date = 42;
    values.appearance_flag = 0;
    values.branch_main_event = [0, 0, 1, 1];
    values.branch_char_event = [0, 1, 2, 0];
    values.extra_card = 0;
    values.bottom_left = 0;
    values.bottom_middle = 0;
    values.bottom_right = 1;
    values.explore = 0;
    values
}

// ---------------------------------------------------------------------------
// Pack parser/validator

#[test]
fn selection_pack_parser_validation_and_partial_packs() {
    let minimal = SelectionPack::from_json_str("{}").unwrap();
    assert_eq!(minimal.schema_version, 1);
    assert!(minimal.variables.result.is_none());

    let partial = SelectionPack::from_json_str(
        r#"{"schema_version":1,"variables":{"result":{"index":300,"name":"x"}}}"#,
    )
    .unwrap();
    assert_eq!(partial.variables.result, Some(300));

    let assets_only = SelectionPack::from_json_str(
        r#"{"assets":{"selection":{"base":"fam_base.bmp","date_digits":["0","1","2","3","4","5","6","7","8","9"]}}}"#,
    )
    .unwrap();
    assert_eq!(assets_only.assets.selection.base.as_deref(), Some("fam_base.bmp"));
    assert_eq!(assets_only.assets.selection.date_digits[9].as_deref(), Some("9"));

    for (bad, needle) in [
        (r#"{"schema_version":2}"#, "schema_version"),
        (r#"{"schema_version":"1"}"#, "schema_version"),
        (r#"{"variables":{"result":{"index":-1}}}"#, "variables.result.index"),
        (r#"{"variables":{"result":{"index":1.5}}}"#, "variables.result.index"),
        (r#"{"variables":{"result":{"index":"3"}}}"#, "variables.result.index"),
        (r#"{"variables":{"appearance_flag":-2}}"#, "appearance_flag"),
        (r#"{"variables":{"branch_cards":[{"char_event_type":1}]}}"#, "branch_cards"),
        (r#"{"variables":{"direct_card_event_types":{"bottom_left":-1}}}"#, "bottom_left"),
        (r#"{"assets":{"selection":{"branch_backgrounds":["a"]}}}"#, "branch_backgrounds"),
        (r#"{"assets":{"selection":{"time_overlays":["a","b"]}}}"#, "time_overlays"),
        (r#"{"assets":{"selection":{"date_digits":["0"]}}}"#, "date_digits"),
        (r#"{"assets":{"selection":{"state_position":"middle"}}}"#, "state_position"),
        (r#"{"assets":{"selection":{"cards":{"top_0":{"stem":"x","states":{"on":1}}}}}}"#, "must be a string"),
        (r#"{"assets":{"selection":{"cards":{"unknown":{"stem":"x"}}}}}"#, "recognized card"),
        (r#"{"assets":{"selection":{"main_icons":{"unknown":"x"}}}}"#, "recognized role"),
        (r#"{"assets":{"command_strip":{"state_tokens":{"bogus":"x"}}}}"#, "recognized state token"),
        (r#"{"assets":{"command_strip":{"buttons":{"bogus":{"on":"x"}}}}}"#, "recognized command role"),
        (r#"{"display_labels":{"action_roles":{"bogus":"x"}}}"#, "recognized action role"),
        ("not json", "JSON"),
    ] {
        let err = SelectionPack::from_json_str(bad).unwrap_err();
        assert!(
            err.contains(needle),
            "expected error for {bad:?} to contain {needle:?}, got {err:?}"
        );
    }
    let out_of_range = SelectionPack::from_json_str(
        &format!(r#"{{"variables":{{"result":{{"index":{}}}}}}}"#, 70_000),
    )
    .unwrap_err();
    assert!(out_of_range.contains("exceeds maximum"), "{out_of_range}");

    // Assets-only pack builds with default engine variables (result 12,
    // date 43, time 45 for the newer variable layout) and reports partials.
    let tmp = TempDir::new("r32_assets_only");
    let dir = game_for(&tmp, "game", &simple_script());
    let mut pack_value = explicit_pack_value();
    pack_value.as_object_mut().unwrap().remove("variables");
    let build = screen_for(&dir, pack_value);
    assert!(build.screen.is_some());
    assert_eq!(build.roles.result, 12);
    assert_eq!(build.roles.date, 43);
    assert_eq!(build.roles.time, 45);
    assert!(!build.roles.missing_roles.is_empty());
    let codes = diag_codes(&build.diagnostics);
    assert!(codes.contains(&"selection.result_variable_defaulted"));
    assert!(codes.contains(&"selection.variables_partial_defaults"));
}

// ---------------------------------------------------------------------------
// Asset discovery, explicit overrides, diagnostics

#[test]
fn selection_asset_discovery_overrides_and_diagnostics() {
    let tmp = TempDir::new("r32_discovery");
    let dir = game_for(&tmp, "game", &simple_script());

    // Discovery-only pack (variables, no assets): deterministic rules resolve
    // every role and flag the documented unknown fallbacks.
    let build = screen_for(&dir, variables_only_pack_value());
    assert!(build.screen.is_some(), "{:?}", diag_codes(&build.diagnostics));
    assert_eq!(build.family_prefix.as_deref(), Some("fam_"));
    let assets = &build.assets;
    let entry_label = |asset: &Option<SelectionAssetRef>| -> String {
        asset
            .as_ref()
            .map(|a| a.label().to_string())
            .unwrap_or_default()
    };
    let label_of = |asset: &SelectionAssetRef| asset.label().to_string();
    assert_eq!(entry_label(&assets.base), "fam_base.bmp");
    assert_eq!(entry_label(&assets.underlay), "fam_underlay.ap2");
    assert_eq!(
        entry_label(&assets.cards["top_0"].on),
        "fam_card_alpha_on.ap2"
    );
    assert_eq!(
        entry_label(&assets.cards["top_0"].lock),
        "fam_card_alpha_lock.ap2"
    );
    assert_eq!(entry_label(&assets.cards["top_1"].on), "fam_card_beta_on.ap2");
    assert_eq!(entry_label(&assets.cards["top_2"].on), "fam_card_extra_on.ap2");
    assert_eq!(entry_label(&assets.cards["top_3"].on), "fam_card_gamma_on.ap2");
    assert_eq!(entry_label(&assets.cards["top_4"].on), "fam_card_delta_on.ap2");
    assert_eq!(entry_label(&assets.cards["bottom_left"].on), "fam_card_left_on.ap2");
    // Paired slot heuristic: longer stem (prefix extension) is pre-unlock.
    assert_eq!(
        entry_label(&assets.cards["bottom_middle_pre_unlock"].on),
        "fam_mid_pre_on.ap2"
    );
    assert_eq!(
        entry_label(&assets.cards["bottom_middle_unlocked"].on),
        "fam_mid_on.ap2"
    );
    assert_eq!(entry_label(&assets.cards["action_explore"].on), "fam_action_explore_on.ap2");
    assert_eq!(entry_label(&assets.cards["action_skip"].on), "fam_action_skip_on.ap2");
    assert_eq!(entry_label(&assets.branch_buttons["info_gather"].on), "fam_branch_info_on.ap2");
    assert_eq!(entry_label(&assets.branch_buttons["meeting"].on), "fam_branch_meeting_on.ap2");
    assert_eq!(entry_label(&assets.branch_buttons["close"].on), "fam_branch_close_on.ap2");
    // Branch background page order inferred from shared stem tokens, not archive order.
    for (page, token) in ["alpha", "beta", "gamma", "delta"].iter().enumerate() {
        assert_eq!(
            entry_label(&assets.branch_backgrounds[page]),
            format!("fam_bg_{token}.ap2")
        );
    }
    // Time overlays deterministic geometry order.
    for index in 0..3usize {
        assert_eq!(
            entry_label(&assets.time_overlays[index]),
            format!("fam_time_{index}.ap2")
        );
    }
    // Date digits digit-suffix anchor.
    for digit in 0..10usize {
        assert_eq!(
            entry_label(&assets.date_digits[digit]),
            format!("fam_{digit}.ap")
        );
    }
    // Icons archive-index order unknown fallback.
    assert_eq!(label_of(&assets.main_icons["event_occurrence"]), "fam_icon_a.ap");
    assert_eq!(label_of(&assets.main_icons["normal_event"]), "fam_icon_b.ap");
    assert_eq!(label_of(&assets.main_icons["h_event"]), "fam_icon_c.ap");
    assert_eq!(label_of(&assets.main_icons["individual_route"]), "fam_icon_d.ap");
    assert_eq!(label_of(&assets.branch_icons["info_normal"]), "fam_icon_b.ap");
    assert_eq!(label_of(&assets.branch_icons["meeting_individual_route"]), "fam_icon_d.ap");
    // Command strip discovery (ASCII token suffixes in synthetic fixture).
    let command_buttons = &assets.command_strip.buttons;
    assert_eq!(entry_label(&command_buttons["quick_load"].on), "cmd_quick_load_on.ap2");
    assert_eq!(command_buttons["quick_save"].off.as_ref().unwrap().label(), "cmd_quick_save_off.ap2");
    assert_eq!(entry_label(&command_buttons["auto"].on2), "cmd_auto_on2.ap2");
    assert_eq!(entry_label(&command_buttons["auto"].play), "cmd_auto_play.ap2");
    assert_eq!(entry_label(&command_buttons["auto"].click2), "cmd_auto_click2.ap2");
    assert_eq!(entry_label(&command_buttons["skip"].play_off), "cmd_skip_play_off.ap2");
    assert_eq!(entry_label(&command_buttons["title"].on), "cmd_title_on.ap2");
    assert!(!command_buttons.contains_key("title_stop"));
    assert_eq!(entry_label(&command_buttons["hide"].on), "cmd_hide_on.ap2");
    assert_eq!(
        entry_label(&command_buttons["hide"].target),
        "cmd_hide_target.ap2"
    );

    let codes = diag_codes(&build.diagnostics);
    for expected in [
        "selection.paired_slot_order_unknown",
        "selection.branch_background_order_unknown",
        "selection.time_overlay_order_unknown",
        "selection.icons_order_unknown",
    ] {
        assert!(codes.contains(&expected), "missing {expected}: {codes:?}");
    }
    assert!(!codes.contains(&"selection.role_unresolved"));
    assert!(!codes.contains(&"selection.command_strip_button_unresolved"));

    // Explicit pack selectors override discovery priority and silence heuristic diags.
    let explicit_build = screen_for(&dir, explicit_pack_value());
    assert!(explicit_build.screen.is_some(), "{:?}", diag_codes(&explicit_build.diagnostics));
    let explicit = &explicit_build.assets;
    assert_eq!(entry_label(&explicit.cards["top_0"].on), "fam_card_alpha_on.ap2");
    assert_eq!(entry_label(&explicit.cards["top_1"].on), "fam_card_beta_on.ap2");
    assert_eq!(entry_label(&explicit.cards["bottom_middle_pre_unlock"].target), "fam_mid_pre_target.ap2");
    assert_eq!(entry_label(&explicit.cards["bottom_middle_unlocked"].click), "fam_mid_click.ap2");
    assert_eq!(entry_label(&explicit.branch_backgrounds[2]), "fam_bg_gamma.ap2");
    // Explicit time order override: role 0 selects the geometry-1 asset.
    assert_eq!(entry_label(&explicit.time_overlays[0]), "fam_time_1.ap2");
    assert_eq!(entry_label(&explicit.time_overlays[1]), "fam_time_2.ap2");
    assert_eq!(entry_label(&explicit.time_overlays[2]), "fam_time_0.ap2");
    assert_eq!(label_of(&explicit.main_icons["event_occurrence"]), "fam_icon_d.ap");
    assert_eq!(label_of(&explicit.main_icons["normal_event"]), "fam_icon_c.ap");
    assert_eq!(label_of(&explicit.branch_icons["info_normal"]), "fam_icon_a.ap");
    assert_eq!(label_of(&explicit.branch_icons["meeting_h"]), "fam_icon_d.ap");
    assert_eq!(entry_label(&explicit.date_digits[7]), "fam_7.ap");
    assert_eq!(entry_label(&explicit.command_strip.buttons["title"].click), "cmd_title_click.ap2");
    let explicit_codes = diag_codes(&explicit_build.diagnostics);
    for unexpected in [
        "selection.paired_slot_order_unknown",
        "selection.branch_background_order_unknown",
        "selection.time_overlay_order_unknown",
        "selection.icons_order_unknown",
        "selection.role_unresolved",
        "selection.command_strip_button_unresolved",
        "selection.asset_selector_unresolved",
    ] {
        assert!(
            !explicit_codes.contains(&unexpected),
            "unexpected {unexpected}: {explicit_codes:?}"
        );
    }

    // Stop-only explicit selector picks the alternate title/stop state family.
    let stop_build = screen_for(&dir, stop_only_pack_value());
    let stop_screen = stop_build.screen.as_ref().unwrap();
    let stop_buttons = &stop_screen.assets.command_strip.buttons;
    assert_eq!(entry_label(&stop_buttons["stop"].on), "altstop_on.ap2");
    assert_eq!(
        stop_build
            .screen
            .as_ref()
            .unwrap()
            .command_state_name(9, 0),
        "on"
    );
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let mut stop_screen = stop_build.screen.unwrap();
    stop_screen.render(
        &kaguya_native::game::Game::load_with_options(&dir, None, Some("D")).unwrap(),
        &mut frame,
        &enabled_values(),
    );
    let center = frame_pixel(&frame, 1125 + 43, 690 + 15);
    assert_eq!(center, [210, 130, 40, 255]);

    // Unresolved explicit selector diagnostic and unusable base fallback.
    let bad_selector = json!({
        "schema_version": 1,
        "variables": variables_value(),
        "assets": {
            "selection": {
                "base": "fam_base.bmp",
                "cards": { "top_0": { "states": { "on": "does_not_exist.ap2" } } }
            }
        }
    });
    let bad_build = screen_for(&dir, bad_selector);
    assert!(bad_build.screen.is_some());
    assert!(diag_codes(&bad_build.diagnostics).contains(&"selection.asset_selector_unresolved"));
    let missing_base = json!({
        "schema_version": 1,
        "variables": variables_value(),
        "assets": { "selection": { "base": "missing_base.bmp" } }
    });
    let missing_build = screen_for(&dir, missing_base);
    assert!(missing_build.screen.is_none());
    assert!(missing_build
        .unavailability_reason
        .as_deref()
        .unwrap_or("")
        .contains("selection base"));
}

// ---------------------------------------------------------------------------
// Predicates, sentinel differences, time/date composition, result matrix

#[test]
fn selection_predicates_time_date_and_result_matrix() {
    let mut values = SelectionValues::default();
    values.time = 0;
    values.date = 0;
    values.appearance_flag = 0;
    values.branch_char_event = [0, -2, -1, -1];
    values.branch_main_event = [-1, -1, -2, 0];
    values.extra_card = 0;
    values.bottom_left = 0;
    values.bottom_middle = 0;
    values.bottom_right = 1;
    values.explore = 2;
    let vis = SelectionVisibility::compute(&values, Some(2));
    // Branch card OR predicate and branch button exact != -1 sentinel rule.
    assert_eq!(vis.branch_card_enabled, [true, false, false, true]);
    assert_eq!(vis.main_icons.event_occurrence, [true, false, false, true]);
    assert!(vis.branch_buttons.info_gather_enabled); // main == -2 != -1
    assert!(!vis.branch_buttons.meeting_enabled); // char == -1
    assert!(vis.branch_buttons.close_enabled);
    let vis_page1 = SelectionVisibility::compute(&values, Some(1));
    assert!(!vis_page1.branch_buttons.info_gather_enabled); // main == -1
    assert!(vis_page1.branch_buttons.meeting_enabled); // char == -2 != -1
    let vis_page0 = SelectionVisibility::compute(&values, Some(0));
    assert!(!vis_page0.branch_buttons.info_gather_enabled); // main == -1
    assert!(vis_page0.branch_buttons.meeting_enabled); // char == 0
    assert!(vis_page0.branch_icons.meeting_normal);
    assert!(!vis_page0.branch_icons.meeting_h);
    assert!(!vis_page0.branch_icons.info_normal);
    assert!(!vis_page0.branch_icons.info_h);
    // Page2 main=-2 produces no equality icons; page3 main=0 -> info normal.
    assert!(!vis.branch_icons.info_normal);
    let vis_page3 = SelectionVisibility::compute(&values, Some(3));
    assert!(vis_page3.branch_icons.info_normal);
    assert!(!vis_page3.branch_icons.meeting_normal);

    // Extra / direct / explore cards and equality icons.
    assert!(vis.top_cards[2].enabled);
    assert!(vis.bottom_left.enabled && vis.main_icons.bottom_left_normal);
    assert!(!vis.main_icons.bottom_left_h);
    assert!(vis.bottom_right.enabled && vis.main_icons.bottom_right_h);
    assert!(!vis.main_icons.bottom_right_normal);
    assert!(vis.explore.enabled);
    assert!(!vis.main_icons.explore_normal && !vis.main_icons.explore_h); // >= 2
    assert!(vis.skip.enabled);
    let mut negative = values.clone();
    negative.extra_card = -1;
    negative.bottom_left = -1;
    negative.bottom_middle = -1;
    negative.explore = -1;
    let neg = SelectionVisibility::compute(&negative, None);
    assert!(!neg.top_cards[2].enabled);
    assert!(!neg.bottom_left.enabled);
    assert!(!neg.bottom_middle_pre_unlock.enabled);
    assert!(!neg.explore.enabled);
    assert!(neg.skip.enabled);
    assert!(!neg.main_icons.bottom_left_normal && !neg.main_icons.bottom_left_h);

    // Paired slot visibility toggles by appearance_flag; icons independent.
    let mut paired = SelectionValues::default();
    paired.bottom_middle = 0;
    paired.appearance_flag = 0;
    let p0 = SelectionVisibility::compute(&paired, None);
    assert!(p0.bottom_middle_pre_unlock.enabled && p0.bottom_middle_pre_unlock.visible);
    assert!(p0.bottom_middle_unlocked.enabled && !p0.bottom_middle_unlocked.visible);
    assert!(p0.main_icons.bottom_middle_normal && !p0.main_icons.bottom_middle_h);
    paired.appearance_flag = 2;
    let p2 = SelectionVisibility::compute(&paired, None);
    assert!(!p2.bottom_middle_pre_unlock.visible);
    assert!(p2.bottom_middle_unlocked.visible);
    assert!(p2.main_icons.bottom_middle_normal); // independent of flag
    paired.bottom_middle = 1;
    paired.appearance_flag = 0;
    let p1 = SelectionVisibility::compute(&paired, None);
    assert!(!p1.main_icons.bottom_middle_normal && p1.main_icons.bottom_middle_h);
    paired.bottom_middle = -5;
    let pneg = SelectionVisibility::compute(&paired, None);
    assert!(!pneg.bottom_middle_pre_unlock.enabled && !pneg.bottom_middle_unlocked.enabled);

    // Branch page icons equality on char values 0/1/2.
    for (char_value, expected_normal, expected_h, expected_route) in [
        (0, true, false, false),
        (1, false, true, false),
        (2, false, false, true),
        (3, false, false, false),
        (-1, false, false, false),
    ] {
        let mut v = SelectionValues::default();
        v.branch_main_event[0] = 1;
        v.branch_char_event[0] = char_value;
        let vis = SelectionVisibility::compute(&v, Some(0));
        assert!(vis.branch_icons.info_h);
        assert!(!vis.branch_icons.info_normal);
        assert_eq!(vis.branch_icons.meeting_normal, expected_normal);
        assert_eq!(vis.branch_icons.meeting_h, expected_h);
        assert_eq!(vis.branch_icons.meeting_individual_route, expected_route);
    }

    // Time overlays 0/1/2 and defensive out-of-range.
    for t in 0..=2 {
        let mut v = SelectionValues::default();
        v.time = t;
        let vis = SelectionVisibility::compute(&v, None);
        assert_eq!(vis.time_overlay, Some(t as usize));
        assert!(!vis.time_out_of_range);
    }
    for t in [-1, 3, 99] {
        let mut v = SelectionValues::default();
        v.time = t;
        let vis = SelectionVisibility::compute(&v, None);
        assert_eq!(vis.time_overlay, None);
        assert!(vis.time_out_of_range);
    }

    // Date decomposition / coordinates / draw order.
    for (date, tens, ones) in [(0, 0, 0), (7, 0, 7), (42, 4, 2), (99, 9, 9)] {
        assert_eq!(decompose_selection_date(date), (tens, ones));
        let mut v = SelectionValues::default();
        v.date = date;
        let vis = SelectionVisibility::compute(&v, None);
        assert!(!vis.date_out_of_range);
        assert_eq!(vis.date_digits.len(), 2);
        assert_eq!(vis.date_digits[0].draw_order, 0); // ones first
        assert_eq!(vis.date_digits[0].digit, ones as usize);
        assert_eq!(vis.date_digits[0].rect, SELECTION_DATE_ONES_RECT);
        assert_eq!(vis.date_digits[0].rect, Rect::new(125, 42, 49, 55));
        assert_eq!(vis.date_digits[1].draw_order, 1); // tens second/on top
        assert_eq!(vis.date_digits[1].digit, tens as usize);
        assert_eq!(vis.date_digits[1].rect, SELECTION_DATE_TENS_RECT);
        assert_eq!(vis.date_digits[1].rect, Rect::new(83, 49, 49, 55));
    }
    for bad_date in [-1, 100, 250] {
        let mut v = SelectionValues::default();
        v.date = bad_date;
        let vis = SelectionVisibility::compute(&v, None);
        assert!(vis.date_out_of_range);
        assert!(vis.date_digits.is_empty());
    }

    // Full 0..13 result matrix plus branch close local no-op and disabled cards.
    let tmp = TempDir::new("r32_matrix");
    let dir = game_for(&tmp, "game", &simple_script());
    let build = screen_for(&dir, explicit_pack_value());
    let base_screen = build.screen.clone().expect("usable selection screen");
    let mut screen = base_screen.clone();
    let mut enabled = SelectionValues::default();
    enabled.branch_char_event = [0, 0, 0, 0];
    enabled.branch_main_event = [0, 0, 0, 0];
    enabled.extra_card = 0;
    enabled.bottom_left = 0;
    enabled.bottom_middle = 0;
    enabled.bottom_right = 0;
    enabled.explore = 0;

    let mut seen = BTreeMap::new();
    for (slot, expected) in [(2usize, 4u8), (5, 10), (6, 11), (7, 12), (8, 5), (9, 13)] {
        let action = screen.activate_hit(SELECTION_HIT_MAIN_BASE + slot as i32, &enabled);
        match action {
            SelectionAction::Finish { result } => {
                assert_eq!(result, expected, "direct slot {slot}");
                seen.insert(result, format!("direct_slot_{slot}"));
            }
            other => panic!("direct slot {slot} expected finish, got {other:?}"),
        }
    }
    for page in 0..4usize {
        let slot = SELECTION_BRANCH_CARD_SLOTS[page];
        // Meeting first (page0 -> final result 0).
        let action = screen.activate_hit(SELECTION_HIT_MAIN_BASE + slot as i32, &enabled);
        assert_eq!(action, SelectionAction::BranchOpened { page });
        assert_eq!(screen.branch_page(), Some(page));
        let action = screen.activate_hit(SELECTION_HIT_BRANCH_MEETING, &enabled);
        match action {
            SelectionAction::Finish { result } => {
                assert_eq!(result, page as u8, "page {page} meeting");
                seen.insert(result, format!("page_{page}_meeting"));
            }
            other => panic!("page {page} meeting expected finish, got {other:?}"),
        }
        // Info-gather (page -> 6..9).
        let action = screen.activate_hit(SELECTION_HIT_MAIN_BASE + slot as i32, &enabled);
        assert_eq!(action, SelectionAction::BranchOpened { page });
        let action = screen.activate_hit(SELECTION_HIT_BRANCH_INFO, &enabled);
        match action {
            SelectionAction::Finish { result } => {
                assert_eq!(result, 6 + page as u8, "page {page} info");
                seen.insert(result, format!("page_{page}_info"));
            }
            other => panic!("page {page} info expected finish, got {other:?}"),
        }
    }
    for result in 0..=13u8 {
        assert!(seen.contains_key(&result), "result {result} not produced");
    }
    assert_eq!(seen.get(&0).map(String::as_str), Some("page_0_meeting"));
    assert_eq!(seen.get(&4).map(String::as_str), Some("direct_slot_2"));
    assert_eq!(seen.get(&5).map(String::as_str), Some("direct_slot_8"));
    assert_eq!(seen.get(&13).map(String::as_str), Some("direct_slot_9"));

    // Branch close: local result 0/no finish/no staged result, stays on main.
    let mut close_screen = base_screen.clone();
    let action = close_screen.activate_hit(SELECTION_HIT_MAIN_TOP_0, &enabled);
    assert_eq!(action, SelectionAction::BranchOpened { page: 0 });
    let action = close_screen.activate_hit(SELECTION_HIT_BRANCH_CLOSE, &enabled);
    assert_eq!(action, SelectionAction::BranchClosed);
    assert_eq!(close_screen.view, SelectionView::Main);
    assert_eq!(close_screen.last_result, None);
    // Then a direct selection still finishes normally.
    let action = close_screen.activate_hit(SELECTION_HIT_MAIN_TOP_2, &enabled);
    assert_eq!(action, SelectionAction::Finish { result: 4 });

    // Disabled cards must not finalize/open.
    let mut disabled_values = enabled.clone();
    disabled_values.extra_card = -1;
    disabled_values.bottom_left = -1;
    disabled_values.branch_char_event[0] = -1;
    disabled_values.branch_main_event[0] = -1;
    disabled_values.explore = -1;
    let mut disabled_screen = base_screen.clone();
    for hit in [
        SELECTION_HIT_MAIN_TOP_0,
        SELECTION_HIT_MAIN_TOP_2,
        SELECTION_HIT_MAIN_BOTTOM_LEFT,
        SELECTION_HIT_MAIN_EXPLORE,
    ] {
        let action = disabled_screen.activate_hit(hit, &disabled_values);
        assert_eq!(action, SelectionAction::Disabled, "hit {hit}");
        assert_eq!(disabled_screen.last_result, None);
        assert_eq!(disabled_screen.view, SelectionView::Main);
    }
    // Skip is always enabled even with every event variable negative.
    let all_negative = SelectionValues {
        branch_char_event: [-1; 4],
        branch_main_event: [-1; 4],
        extra_card: -1,
        bottom_left: -1,
        bottom_middle: -1,
        bottom_right: -1,
        explore: -1,
        ..SelectionValues::default()
    };
    let action = disabled_screen.activate_hit(SELECTION_HIT_MAIN_SKIP, &all_negative);
    assert_eq!(action, SelectionAction::Finish { result: 13 });
}

// ---------------------------------------------------------------------------
// Rendering z-order, alpha, state swaps, hit regions

#[test]
fn selection_rendering_zorder_states_hits_and_command_strip() {
    let tmp = TempDir::new("r32_render");
    let dir = game_for(&tmp, "game", &simple_script());
    let game = kaguya_native::game::Game::load_with_options(&dir, None, Some("D")).unwrap();
    let build = screen_for(&dir, variables_only_pack_value());
    let base_screen = build.screen.clone().unwrap();
    let mut screen = base_screen.clone();
    let values = enabled_values();

    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 0]).unwrap();
    let hits = screen.render(&game, &mut frame, &values);
    // Main + command strip hit regions: 10 main slots + 10 command buttons, no hide.
    assert_eq!(hits.len(), 20);
    assert!(hits.iter().any(|h| h.index == SELECTION_HIT_MAIN_BASE));
    assert!(hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_COMMAND_BASE + 9));
    assert!(hits.iter().all(|h| h.rect.x < 1241));
    assert_eq!(hits[0].rect, SELECTION_CARD_RECTS[0]);
    assert_eq!(
        hits.iter()
            .find(|h| h.index == SELECTION_HIT_COMMAND_BASE)
            .unwrap()
            .rect,
        SELECTION_COMMAND_BUTTON_RECTS[0]
    );

    // Base composite -> time overlay -> date ones then tens (tens on top).
    assert_eq!(frame_pixel(&frame, 10, 300), BASE_COLOR);
    assert_eq!(frame_pixel(&frame, 105, 124), time_color(0));
    assert_eq!(frame_pixel(&frame, 149, 69), digit_color(2)); // ones of 42
    assert_eq!(frame_pixel(&frame, 107, 76), digit_color(4)); // tens of 42
    // Overlap region x=128,y=60 lies in both digits; tens drawn second wins.
    assert_eq!(frame_pixel(&frame, 128, 60), digit_color(4));
    // Cards and icons above base composite.
    let top0_center = (262, 270);
    assert_eq!(
        frame_pixel(&frame, top0_center.0, top0_center.1),
        card_state_color(0, "on")
    );
    // A variables-only pack supplies no icon-role mapping; value-dependent
    // icons stay hidden instead of trusting archive order.
    assert_eq!(frame_pixel(&frame, 192 + 10, 411 + 10), BASE_COLOR);
    assert_eq!(frame_pixel(&frame, 381 + 8, 581 + 8), BASE_COLOR);
    assert_eq!(frame_pixel(&frame, 726 + 8, 581 + 8), BASE_COLOR);
    // (469+8,156+8) falls on the explore action itself, not on an icon.
    assert_eq!(
        frame_pixel(&frame, 469 + 8, 156 + 8),
        card_state_color(9, "on")
    );

    // Command strip underlay transparency over base at uncovered x=10.
    let underlay_expected = blurred_over(UNDERLAY_COLOR, BASE_COLOR);
    assert_eq!(frame_pixel(&frame, 10, 700), underlay_expected);
    // Hide slot not drawn: far-right area shows only blended underlay/base.
    assert_eq!(frame_pixel(&frame, 1250, 705), underlay_expected);
    assert_ne!(frame_pixel(&frame, 1250, 705), HIDE_COLOR);
    // Command button above underlay.
    let quick_load_center = (37 + 50, 690 + 15);
    assert_eq!(
        frame_pixel(&frame, quick_load_center.0, quick_load_center.1),
        command_state_color(0, "on")
    );
    // Disabled/no-op buttons draw off state.
    let skip_center = (614 + 60, 690 + 15);
    assert_eq!(
        frame_pixel(&frame, skip_center.0, skip_center.1),
        command_state_color(5, "off")
    );

    // Hover/target and pressed/click state swaps on main control.
    screen.set_hover(Some(SELECTION_HIT_MAIN_TOP_0));
    screen.render(&game, &mut frame, &values);
    assert_eq!(
        frame_pixel(&frame, top0_center.0, top0_center.1),
        card_state_color(0, "target")
    );
    screen.set_pressed(Some(SELECTION_HIT_MAIN_TOP_0));
    screen.render(&game, &mut frame, &values);
    assert_eq!(
        frame_pixel(&frame, top0_center.0, top0_center.1),
        card_state_color(0, "click")
    );
    assert_eq!(screen.main_state_name(0, &values), "click");
    screen.set_hover(None);
    screen.set_pressed(None);

    // Disabled card draws lock art and ignores hover; clean-room no finalize already tested.
    let mut lock_values = values.clone();
    lock_values.extra_card = -1;
    let extra_center = (553 + 30, 215 + 40);
    screen.set_hover(Some(SELECTION_HIT_MAIN_TOP_2));
    screen.render(&game, &mut frame, &lock_values);
    assert_eq!(
        frame_pixel(&frame, extra_center.0, extra_center.1),
        card_state_color(2, "lock")
    );
    assert_eq!(screen.main_state_name(2, &lock_values), "lock");
    screen.set_hover(None);

    // Paired slot visibility by appearance flag.
    let mut flag0 = values.clone();
    flag0.appearance_flag = 0;
    screen.render(&game, &mut frame, &flag0);
    let mid_center = (568 + 50, 463 + 50);
    assert_eq!(
        frame_pixel(&frame, mid_center.0, mid_center.1),
        card_state_color(6, "on")
    );
    let mut flag1 = values.clone();
    flag1.appearance_flag = 1;
    screen.render(&game, &mut frame, &flag1);
    assert_eq!(
        frame_pixel(&frame, mid_center.0, mid_center.1),
        card_state_color(7, "on")
    );

    // Auto state swap on2/click2 and no-op command actions.
    let mut auto_flags = 0i32;
    screen.sync_auto_state(auto_flags);
    assert_eq!(screen.command_state_name(4, auto_flags), "on");
    let action = screen.activate_command(4, &mut auto_flags);
    assert_eq!(action, SelectionCommandAction::Auto);
    assert_eq!(auto_flags, 2);
    assert_eq!(screen.auto_button_state, 1);
    screen.render(&game, &mut frame, &values);
    let auto_center = (491 + 60, 690 + 15);
    assert_eq!(
        frame_pixel(&frame, auto_center.0, auto_center.1),
        command_state_color(4, "on2")
    );
    screen.set_hover(Some(SELECTION_HIT_COMMAND_BASE + 4));
    assert_eq!(screen.command_state_name(4, auto_flags), "target");
    screen.set_pressed(Some(SELECTION_HIT_COMMAND_BASE + 4));
    assert_eq!(screen.command_state_name(4, auto_flags), "click2");
    screen.set_hover(None);
    screen.set_pressed(None);
    for (slot, expected) in [
        (0u8, SelectionCommandAction::QuickLoad),
        (1, SelectionCommandAction::QuickSave),
        (2, SelectionCommandAction::Load),
        (3, SelectionCommandAction::Save),
        (5, SelectionCommandAction::SkipNoop),
        (6, SelectionCommandAction::VoiceNoop),
        (7, SelectionCommandAction::OpacityNoop),
        (8, SelectionCommandAction::Likability),
        (9, SelectionCommandAction::TitleStop),
    ] {
        let mut auto_flags = 0i32;
        let action = screen.activate_command(slot, &mut auto_flags);
        assert_eq!(action, expected, "slot {slot}");
        assert_eq!(auto_flags, 0, "no-op/non-auto slot {slot} must not change the auto flags");
    }
    assert!(SelectionCommandAction::SkipNoop.is_noop());
    assert!(SelectionCommandAction::VoiceNoop.is_noop());
    assert!(SelectionCommandAction::OpacityNoop.is_noop());
    assert!(!SelectionCommandAction::Auto.is_noop());

    // Branch overlay above main + command strip, branch buttons/icons above it.
    let mut branch_values = values.clone();
    branch_values.branch_main_event[0] = 0;
    branch_values.branch_char_event[0] = 0;
    screen.sync_auto_state(0);
    let action = screen.activate_hit(SELECTION_HIT_MAIN_TOP_0, &branch_values);
    assert_eq!(action, SelectionAction::BranchOpened { page: 0 });
    let branch_hits = screen.render(&game, &mut frame, &branch_values);
    assert_eq!(branch_hits.len(), 3);
    assert!(branch_hits.iter().any(|h| h.index == SELECTION_HIT_BRANCH_INFO));
    assert!(branch_hits.iter().any(|h| h.index == SELECTION_HIT_BRANCH_MEETING));
    assert!(branch_hits.iter().any(|h| h.index == SELECTION_HIT_BRANCH_CLOSE));
    // Branch background alpha overlay over base and over command strip button.
    let base_under_branch = blurred_over(branch_bg_color(0), BASE_COLOR);
    assert_eq!(frame_pixel(&frame, 10, 300), base_under_branch);
    let button_under_branch = blurred_over(
        branch_bg_color(0),
        command_state_color(0, "on"),
    );
    assert_eq!(
        frame_pixel(&frame, quick_load_center.0, quick_load_center.1),
        button_under_branch
    );
    assert_ne!(
        frame_pixel(&frame, quick_load_center.0, quick_load_center.1),
        command_state_color(0, "on")
    );
    // Branch info button and info-side normal icon (main_event=0).
    let info_center = (695 + 20, 210 + 80);
    assert_eq!(
        frame_pixel(&frame, info_center.0, info_center.1),
        branch_button_color(0, "on")
    );
    // Without explicit icon roles, no branch icon overlays the button.
    assert_eq!(
        frame_pixel(&frame, 848 + 10, 208 + 10),
        branch_button_color(0, "on")
    );
    // Branch button target/click state swaps and disabled hidden behavior.
    screen.set_hover(Some(SELECTION_HIT_BRANCH_INFO));
    screen.render(&game, &mut frame, &branch_values);
    assert_eq!(
        frame_pixel(&frame, info_center.0, info_center.1),
        branch_button_color(0, "target")
    );
    screen.set_pressed(Some(SELECTION_HIT_BRANCH_INFO));
    screen.render(&game, &mut frame, &branch_values);
    assert_eq!(
        frame_pixel(&frame, info_center.0, info_center.1),
        branch_button_color(0, "click")
    );
    screen.set_hover(None);
    screen.set_pressed(None);
    let mut disabled_branch = branch_values.clone();
    disabled_branch.branch_main_event[0] = -1;
    disabled_branch.branch_char_event[0] = -1;
    screen.view = SelectionView::Branch { page: 0 };
    let disabled_hits = screen.render(&game, &mut frame, &disabled_branch);
    assert!(disabled_hits
        .iter()
        .all(|h| h.index == SELECTION_HIT_BRANCH_CLOSE));
    assert_eq!(screen.branch_state_name("info_gather", &disabled_branch), "hidden");
    assert_eq!(
        screen.activate_hit(SELECTION_HIT_BRANCH_INFO, &disabled_branch),
        SelectionAction::Disabled // not present as a hit; direct activation guarded
    );
    // Close returns to main and removes overlay.
    let action = screen.activate_hit(SELECTION_HIT_BRANCH_CLOSE, &branch_values);
    assert_eq!(action, SelectionAction::BranchClosed);
    assert!(matches!(screen.view, SelectionView::Main));
    screen.render(&game, &mut frame, &branch_values);
    assert_eq!(
        frame_pixel(&frame, quick_load_center.0, quick_load_center.1),
        command_state_color(0, "on")
    );

    // Out-of-range time/date draw no overlay/digits; clean-room fallback when
    // a role asset is unresolved still draws something visible.
    let mut out_of_range = values.clone();
    out_of_range.time = 7;
    out_of_range.date = 130;
    let mut range_screen = base_screen.clone();
    range_screen.render(&game, &mut frame, &out_of_range);
    assert_eq!(frame_pixel(&frame, 10, 300), BASE_COLOR);
    // time overlay rect0 area now base (not time color).
    assert_eq!(frame_pixel(&frame, 105, 124), BASE_COLOR);
    assert!(diag_codes(&range_screen.diagnostics).contains(&"selection.time_out_of_range"));
    assert!(diag_codes(&range_screen.diagnostics).contains(&"selection.date_out_of_range"));
}

// ---------------------------------------------------------------------------
// Interactive app integration, VM resume, record flags, command flows, preview/fallback

#[test]
fn selection_interactive_app_resume_flags_commands_preview_and_fallback() {
    let tmp = TempDir::new("r32_app");
    let dir = game_for(&tmp, "game", &result_script());
    let save_dir = tmp.path.join("save");
    let mut app = app_for(&dir, explicit_pack_value(), &save_dir);
    app.runtime.skip_flags = 3;
    app.runtime.overlay_visible = 8;
    app.runtime.selection_options = 0x08;
    app.runtime.auto_flags = 0;
    app.runtime.confirm_leave_setting = 1;

    // First tick steps VM into program call 14 status 13; modal pauses VM.
    assert!(app.logic_tick());
    assert!(app.selection_active());
    assert!(!app.controller_screen_active);
    assert_eq!(app.runtime.vm.vars.get(400).unwrap(), 55);
    assert_eq!(app.runtime.vm.vars.get(720).unwrap(), 99);
    // Flag normalization on entry.
    assert_eq!(app.runtime.skip_flags, 2);
    assert_eq!(app.runtime.overlay_visible, 0);
    assert_eq!(app.runtime.selection_input_flag, 0);
    let steps_paused = app.runtime.steps;
    assert!(!app.logic_tick());
    assert!(!app.logic_tick());
    assert_eq!(app.runtime.steps, steps_paused, "VM must stay paused while modal open");
    // Script has not run the copy/branch instructions yet.
    assert_eq!(app.runtime.vm.vars.get(721).unwrap(), 0);
    assert_eq!(app.runtime.vm.vars.get(723).unwrap(), 0);

    // Render real selection screen; hit regions available.
    app.present_frame().unwrap();
    assert!(!app.last_selection_hits.is_empty());
    assert!(app.last_command_strip_hits.is_empty());

    // Command strip auto toggles the auto flag + button state without result/exit.
    let auto_rect = SELECTION_COMMAND_BUTTON_RECTS[4];
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (auto_rect.x + auto_rect.width / 2) as f32,
        (auto_rect.y + auto_rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (auto_rect.x + auto_rect.width / 2) as f32,
                (auto_rect.y + auto_rect.height / 2) as f32,
        None,
        ));
    assert!(app.selection_active());
    assert_eq!(app.runtime.auto_flags & 0x02, 0x02);
    assert_eq!(
        app.selection_screen.as_ref().unwrap().auto_button_state,
        1
    );
    assert_eq!(app.runtime.vm.vars.get(400).unwrap(), 55);
    assert!(app.runtime.selection_menu.entered);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        0.0,
        0.0,
        None,
    ));

    // Skip/voice/opacity are explicit no-ops: modal stays, no flags/result change.
    let skip_flags_before = app.runtime.skip_flags;
    let auto_flags_before = app.runtime.auto_flags;
    for slot in [5usize, 6, 7] {
        let rect = SELECTION_COMMAND_BUTTON_RECTS[slot];
        app.handle_event(&InputEvent::mouse_button(
            true,
            SDL_BUTTON_LEFT,
            (rect.x + rect.width / 2) as f32,
            (rect.y + rect.height / 2) as f32,
            None,
        ));
        app.handle_event(&InputEvent::mouse_button(
            false,
            SDL_BUTTON_LEFT,
                        (rect.x + rect.width / 2) as f32,
                        (rect.y + rect.height / 2) as f32,
            None,
            ));
        assert!(app.selection_active());
        assert_eq!(app.runtime.skip_flags, skip_flags_before);
        assert_eq!(app.runtime.auto_flags, auto_flags_before);
        assert_eq!(app.runtime.vm.vars.get(400).unwrap(), 55);
    }
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "selection_command_noop" && e.data.get("action") == Some(&json!("skip_noop"))
    }));

    // External save/load/likability/title routes keep selection modal pending.
    let save_rect = SELECTION_COMMAND_BUTTON_RECTS[3];
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (save_rect.x + save_rect.width / 2) as f32,
        (save_rect.y + save_rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (save_rect.x + save_rect.width / 2) as f32,
                (save_rect.y + save_rect.height / 2) as f32,
        None,
        ));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(400).unwrap(), 55);
    app.close_system_menu();
    assert!(!app.system_active);
    assert!(app.selection_active());

    let like_rect = SELECTION_COMMAND_BUTTON_RECTS[8];
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (like_rect.x + like_rect.width / 2) as f32,
        (like_rect.y + like_rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (like_rect.x + like_rect.width / 2) as f32,
                (like_rect.y + like_rect.height / 2) as f32,
        None,
        ));
    assert!(app.likability_active);
    assert!(app.selection_active());
    app.close_likability_screen();
    assert!(app.selection_active());

    let title_rect = SELECTION_COMMAND_BUTTON_RECTS[9];
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (title_rect.x + title_rect.width / 2) as f32,
        (title_rect.y + title_rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (title_rect.x + title_rect.width / 2) as f32,
                (title_rect.y + title_rect.height / 2) as f32,
        None,
        ));
    assert!(app.title_return_confirm_active);
    assert!(app.selection_active());
    assert!(app
        .runtime
        .queued_scenes
        .iter()
        .any(|key| key == "return to title"));
    // Cancel the title prompt: selection remains open, no result written.
    app.activate_title_return_confirm(Some(1));
    assert!(!app.title_return_confirm_active);
    assert!(app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(400).unwrap(), 55);

    // Quick save routes through program-select queue and succeeds without result.
    let qsave_rect = SELECTION_COMMAND_BUTTON_RECTS[1];
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (qsave_rect.x + qsave_rect.width / 2) as f32,
        (qsave_rect.y + qsave_rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (qsave_rect.x + qsave_rect.width / 2) as f32,
                (qsave_rect.y + qsave_rect.height / 2) as f32,
        None,
        ));
    assert!(app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(400).unwrap(), 55);
    assert!(app
        .runtime
        .queued_scenes
        .iter()
        .any(|key| key == "quick save"));
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "quick_save"));

    // This made-up script has no save point, so the save fails and says so.
    assert_eq!(app.open_message().map(|(id, _)| id.id()), Some("quick-save"));
    app.dismiss_message();

    // Branch card opens modal branch subdialog and close is non-finishing.
    let top0_rect = SELECTION_CARD_RECTS[0];
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (top0_rect.x + top0_rect.width / 2) as f32,
        (top0_rect.y + top0_rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (top0_rect.x + top0_rect.width / 2) as f32,
                (top0_rect.y + top0_rect.height / 2) as f32,
        None,
        ));
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), Some(0));
    assert!(app.runtime.events().iter().any(|e| e.kind == "selection_branch_open"));
    let close_rect = SELECTION_BRANCH_BUTTON_RECTS[2];
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (close_rect.x + close_rect.width / 2) as f32,
        (close_rect.y + close_rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (close_rect.x + close_rect.width / 2) as f32,
                (close_rect.y + close_rect.height / 2) as f32,
        None,
        ));
    assert!(matches!(
        app.selection_screen.as_ref().unwrap().view,
        SelectionView::Main
    ));
    assert_eq!(app.runtime.vm.vars.get(400).unwrap(), 55);
    assert!(app.runtime.selection_menu.entered);
    assert!(app.runtime.events().iter().any(|e| e.kind == "selection_branch_close"));

    // Reopen branch page 0 and choose meeting -> final result 0 is a real outcome.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (top0_rect.x + top0_rect.width / 2) as f32,
        (top0_rect.y + top0_rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (top0_rect.x + top0_rect.width / 2) as f32,
                (top0_rect.y + top0_rect.height / 2) as f32,
        None,
        ));
    let meeting_rect = SELECTION_BRANCH_BUTTON_RECTS[1];
    let vars_before_finish = app.runtime.vm.vars.snapshot();
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (meeting_rect.x + meeting_rect.width / 2) as f32,
        (meeting_rect.y + meeting_rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (meeting_rect.x + meeting_rect.width / 2) as f32,
                (meeting_rect.y + meeting_rect.height / 2) as f32,
        None,
        ));
    assert!(!app.selection_active());
    // Only configured result variable (400) changed; all other variables preserved.
    let vars_after_finish = app.runtime.vm.vars.snapshot();
    for (index, (before, after)) in vars_before_finish
        .iter()
        .zip(vars_after_finish.iter())
        .enumerate()
    {
        if index == 400 {
            assert_eq!(*before, 55);
            assert_eq!(*after, 0);
        } else {
            assert_eq!(before, after, "variable {index} must not be written by selection");
        }
    }
    assert_eq!(app.runtime.vm.vars.get(400).unwrap(), 0);
    assert_eq!(app.runtime.vm.vars.get(720).unwrap(), 99);
    assert_eq!(app.runtime.vm.vars.get(721).unwrap(), 0);
    // Flag exit mutations + result visible to script on next tick.
    assert_eq!(app.runtime.skip_flags, 3); // restored saved value (keep-skip option)
    assert_eq!(app.runtime.selection_input_flag, 1);
    assert_eq!(app.runtime.overlay_visible, 1);
    assert_eq!(app.runtime.auto_flags & 1, 1);
    assert_eq!(app.runtime.auto_flags & 2, 2); // auto bit preserved + |=1
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "selection_menu_exit"
            && e.data.get("result") == Some(&json!(0))
            && e.data.get("result_variable_index") == Some(&json!(400))
    }));
    let mut guard = 0;
    while app.waiting_text || app.menu_waiting || app.title_menu_active {
        if guard > 32 {
            break;
        }
        guard += 1;
        app.logic_tick();
    }
    // Step to end: script copies result to 721, takes zero branch (722 stays 0),
    // common marker 723=2, then normal scene end returns to title menu.
    for _ in 0..16 {
        if app.title_menu_active || app.runtime.ended {
            break;
        }
        app.logic_tick();
    }
    assert_eq!(app.runtime.vm.vars.get(721).unwrap(), 0);
    assert_eq!(app.runtime.vm.vars.get(722).unwrap(), 0);
    assert_eq!(app.runtime.vm.vars.get(723).unwrap(), 2);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "branch"
            && e.data.get("variable") == Some(&json!(400))
            && e.data.get("taken") == Some(&json!(true))
    }));
    assert_eq!(app.runtime.vm.vars.get(400).unwrap(), 0);
    app.close();

    // Non-zero direct result path (top extra card -> result 4) and branch nonzero marker.
    for (hit, expected_result, expected_zero_marker) in [
        (SELECTION_HIT_MAIN_TOP_2, 4i32, 1i32),
        (SELECTION_HIT_MAIN_BOTTOM_LEFT, 10, 1),
    ] {
        let mut app = app_for(&dir, explicit_pack_value(), &save_dir);
        assert!(app.logic_tick());
        assert!(app.selection_active());
        // Click via hit center from design coords.
        let rect = if hit == SELECTION_HIT_MAIN_TOP_2 {
            SELECTION_CARD_RECTS[2]
        } else {
            SELECTION_CARD_RECTS[5]
        };
        app.handle_event(&InputEvent::mouse_button(
            true,
            SDL_BUTTON_LEFT,
            (rect.x + rect.width / 2) as f32,
            (rect.y + rect.height / 2) as f32,
            None,
        ));
        app.handle_event(&InputEvent::mouse_button(
            false,
            SDL_BUTTON_LEFT,
                        (rect.x + rect.width / 2) as f32,
                        (rect.y + rect.height / 2) as f32,
            None,
            ));
        assert!(!app.selection_active());
        assert_eq!(app.runtime.vm.vars.get(400).unwrap(), expected_result);
        for _ in 0..24 {
            if app.title_menu_active || app.runtime.ended {
                break;
            }
            app.logic_tick();
        }
        assert_eq!(app.runtime.vm.vars.get(721).unwrap(), expected_result);
        assert_eq!(app.runtime.vm.vars.get(722).unwrap(), expected_zero_marker);
        assert_eq!(app.runtime.vm.vars.get(723).unwrap(), 2);
        app.close();
    }

    // Without the keep-skip option, exit sets the skip flags to 1.
    let mut app_flag0 = app_for(&dir, explicit_pack_value(), &save_dir);
    app_flag0.runtime.skip_flags = 3;
    app_flag0.runtime.selection_options = 0;
    assert!(app_flag0.logic_tick());
    assert_eq!(app_flag0.runtime.skip_flags, 0);
    // Use a real click to run the app finish path.
    let skip_rect = SELECTION_CARD_RECTS[10];
    app_flag0.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (skip_rect.x + skip_rect.width / 2) as f32,
        (skip_rect.y + skip_rect.height / 2) as f32,
        None,
    ));
    app_flag0.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (skip_rect.x + skip_rect.width / 2) as f32,
                (skip_rect.y + skip_rect.height / 2) as f32,
        None,
        ));
    assert_eq!(app_flag0.runtime.skip_flags, 1);
    assert_eq!(app_flag0.runtime.vm.vars.get(400).unwrap(), 13);
    app_flag0.close();

    // Preview uses the real selection screen when pack/assets are available.
    let mut preview = app_for(&dir, explicit_pack_value(), &save_dir);
    preview.runtime.vm.add_diagnostic_simple("dummy", "x", "info");
    preview.preview_controller_status(13).unwrap();
    assert!(preview.selection_active());
    assert!(!preview.controller_screen_active);
    assert!(preview.selection_preview);
    assert_eq!(preview.runtime.last_controller_status, Some(13));
    preview.present_frame().unwrap();
    assert!(!preview.last_selection_hits.is_empty());
    assert!(preview
        .runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "app.controller_preview_debug"));
    // Preview Escape closes without writing a result.
    preview.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!preview.selection_active());
    preview.close();

    // Preview without a pack on a no-asset game falls back to the existing
    // placeholder screen (a game with usable vrm assets opens the real screen).
    let preview_fallback_dir = no_asset_game_for(&tmp, "preview_no_assets", &result_script());
    let runtime = headless_runtime(&preview_fallback_dir);
    let synthetic = SyntheticSDL3::new((1280, 720));
    let sdl = Sdl::new(synthetic);
    let mut placeholder = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    placeholder.setup_display();
    placeholder.preview_controller_status(13).unwrap();
    assert!(placeholder.controller_screen_active);
    assert!(!placeholder.selection_active());
    placeholder.present_frame().unwrap();
    assert!(!placeholder.last_controller_hits.is_empty());
    placeholder.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!placeholder.controller_screen_active);
    placeholder.close();

    // Title confirm YES asks the host to return to title, aborting the modal without writing
    // result, and returns to the title menu.
    let mut title_yes = app_for(&dir, explicit_pack_value(), &save_dir);
    title_yes.runtime.confirm_leave_setting = 1;
    title_yes.runtime.skip_flags = 3;
    title_yes.runtime.selection_options = 0x08;
    assert!(title_yes.logic_tick());
    title_yes.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (title_rect.x + title_rect.width / 2) as f32,
        (title_rect.y + title_rect.height / 2) as f32,
        None,
    ));
    title_yes.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (title_rect.x + title_rect.width / 2) as f32,
                (title_rect.y + title_rect.height / 2) as f32,
        None,
        ));
    assert!(title_yes.title_return_confirm_active);
    title_yes.activate_title_return_confirm(Some(0));
    assert!(!title_yes.selection_active());
    assert!(!title_yes.title_return_confirm_active);
    assert!(title_yes.title_menu_active);
    assert_eq!(title_yes.runtime.vm.vars.get(400).unwrap(), 55);
    assert!(title_yes
        .runtime
        .host_commands
        .iter()
        .any(|c| *c == kaguya_native::system::HostCommand::ReturnToTitle));
    // Selection abort restored skip flags = 3 before title scene entry
    // normalized title flags again.
    assert!(title_yes.runtime.events().iter().any(|e| {
        e.kind == "selection_menu_exit"
            && e.data.get("result") == Some(&Value::Null)
            && e.data.get("skip_flags") == Some(&json!(3))
            && e.data.get("aborted") == Some(&json!(true))
    }));
    title_yes.close();

    // Explicit stored confirm_leave == 0 takes the direct window-close
    // return-to-title path; the loaded saved confirm setting does not suppress it.
    let mut title_direct = app_for(&dir, explicit_pack_value(), &save_dir);
    let mut direct_settings = kaguya_native::persistence::EnvSettings::default();
    direct_settings.confirm_leave = false;
    title_direct.env_settings = Some(Box::new(direct_settings));
    title_direct.runtime.confirm_leave_setting = 0;
    assert!(title_direct.logic_tick());
    title_direct.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (title_rect.x + title_rect.width / 2) as f32,
        (title_rect.y + title_rect.height / 2) as f32,
        None,
    ));
    title_direct.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (title_rect.x + title_rect.width / 2) as f32,
                (title_rect.y + title_rect.height / 2) as f32,
        None,
        ));
    assert!(!title_direct.selection_active());
    assert!(title_direct.title_menu_active);
    assert!(!title_direct.title_return_confirm_active);
    assert!(title_direct
        .runtime
        .host_commands
        .iter()
        .any(|c| *c == kaguya_native::system::HostCommand::ReturnToTitle));
    assert!(title_direct
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "selection_title_exit_direct"));
    assert_eq!(title_direct.runtime.vm.vars.get(400).unwrap(), 55);
    title_direct.close();

    // A missing base still gives the screen, with plain controls.
    let missing_base_pack = json!({
        "schema_version": 1,
        "variables": variables_value(),
        "assets": { "selection": { "base": "missing_base.bmp" } }
    });
    let mut missing_app = app_for(&dir, missing_base_pack, &save_dir);
    assert!(missing_app.logic_tick());
    assert!(missing_app.selection_active());
    // The script set 55 before the call and has not gone past it.
    assert_eq!(missing_app.runtime.vm.vars.get(400).unwrap(), 55);
    assert_eq!(missing_app.runtime.vm.vars.get(721).unwrap(), 0);
    assert!(missing_app
        .runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "selection.screen_unavailable"
            && d.message.contains("selection base")));
    assert!(diag_codes(missing_app.runtime.diagnostics())
        .contains(&"selection.plain_fallback"));
    missing_app.close();

    // CLI --selection-pack wiring: real preview screen and clear invalid pack error.
    let pack_path = tmp.path.join("pack.json");
    std::fs::write(&pack_path, explicit_pack_value().to_string()).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "play",
            dir.to_str().unwrap(),
            "--script",
            "main.scr",
            "--build-profile",
            "D",
            "--preview-controller-status",
            "13",
            "--selection-pack",
            pack_path.to_str().unwrap(),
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
    let cli_json: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(cli_json["system"]["selection_active"], json!(true));
    assert_eq!(cli_json["system"]["selection_preview"], json!(true));
    assert!(cli_json["system"]["selection_hits"].as_u64().unwrap() >= 20);
    assert_eq!(cli_json["system"]["controller_screen_active"], json!(false));
    let bad_pack = tmp.path.join("bad_pack.json");
    std::fs::write(&bad_pack, r#"{"variables":{"result":{"index":-1}}}"#).unwrap();
    let bad_output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "play",
            dir.to_str().unwrap(),
            "--script",
            "main.scr",
            "--selection-pack",
            bad_pack.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
        ])
        .output()
        .unwrap();
    assert_eq!(bad_output.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&bad_output.stderr);
    assert!(stderr.contains("invalid selection pack"), "{stderr}");

    // A no-asset build C/D game without a pack says so and waits.
    let fallback_dir = no_asset_game_for(&tmp, "fallback", &result_script());
    let runtime = headless_runtime(&fallback_dir);
    let synthetic = SyntheticSDL3::new((1280, 720));
    let sdl = Sdl::new(synthetic);
    let mut fallback_app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    fallback_app.setup_display();
    assert!(fallback_app.logic_tick());
    assert!(!fallback_app.selection_active());
    // The script set 55 before the call and has not gone past it.
    assert_eq!(fallback_app.runtime.vm.vars.get(400).unwrap(), 55);
    assert_eq!(fallback_app.runtime.vm.vars.get(721).unwrap(), 0);
    assert!(!diag_codes(fallback_app.runtime.diagnostics())
        .contains(&"runtime.controller_status13_passthrough"));
    assert_eq!(
        fallback_app.open_message().map(|(id, _)| id),
        Some(kaguya_native::player_messages::MessageId::SelectionUnshown)
    );
    fallback_app.close();
}
