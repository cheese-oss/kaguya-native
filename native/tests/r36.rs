#[path = "common/mod.rs"]
mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use kaguya_native::player_messages::MessageId;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::binary::Diagnostic;
use kaguya_native::render::{FrameBuffer, blend_straight_floor};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_ESCAPE, Sdl, SyntheticSDL3,
};
use kaguya_native::selection::*;
use kaguya_native::ui_labels::command_strip_expected_geometry;
use kaguya_native::ui::{FULLSCREEN_BASE, Rect};
use kaguya_native::variables::VariableStore;
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Synthetic clean-room fixture (generic names only)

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
        "a" => [230, 170, 50, 255],
        "b" => [80, 210, 110, 255],
        "c" => [210, 70, 90, 255],
        _ => [160, 110, 210, 255],
    }
}

fn command_states_for_slot(slot: usize) -> &'static [&'static str] {
    match slot {
        4 => &["on", "off", "target", "click", "range", "play", "on2", "click2"],
        5 => &["on", "off", "target", "click", "range", "play", "play_off"],
        _ => &["on", "off", "target", "click", "range"],
    }
}

fn write_selection_fixture_game(dir: &Path, script: &[u8]) {
    let mut assets: Vec<AssetSpec> = Vec::new();
    assets.push(AssetSpec::new("scr", "main.scr", script));
    assets.push(AssetSpec::new(
        "vrm",
        "syn_base.bmp",
        &solid_bmp(1280, 720, BASE_COLOR),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "syn_underlay.ap2",
        &solid_ap2(SELECTION_COMMAND_UNDERLAY_RECT, UNDERLAY_COLOR),
    ));
    for state in ["on", "target", "click"] {
        let g = command_strip_expected_geometry("hide", state).unwrap();
        assets.push(AssetSpec::new(
            "vrm",
            &format!("extra_hide_{state}.ap2"),
            &solid_ap2(
                Rect::new(g.origin_x, g.origin_y, g.width, g.height),
                HIDE_COLOR,
            ),
        ));
    }
    // Branch backgrounds deliberately scrambled relative to page order.
    let bg_order = [(3usize, "fourth"), (1, "second"), (0, "first"), (2, "third")];
    for (page, token) in bg_order {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_bg_{token}.ap2"),
            &solid_ap2(FULLSCREEN_BASE, branch_bg_color(page)),
        ));
    }
    let card_roles: [(&str, Rect, usize); 9] = [
        ("syn_card_first_", SELECTION_CARD_RECTS[0], 0),
        ("syn_card_second_", SELECTION_CARD_RECTS[1], 1),
        ("syn_card_extra_", SELECTION_CARD_RECTS[2], 2),
        ("syn_card_third_", SELECTION_CARD_RECTS[3], 3),
        ("syn_card_fourth_", SELECTION_CARD_RECTS[4], 4),
        ("syn_card_left_", SELECTION_CARD_RECTS[5], 5),
        ("syn_card_right_", SELECTION_CARD_RECTS[8], 8),
        ("syn_action_explore_", SELECTION_CARD_RECTS[9], 9),
        ("syn_action_skip_", SELECTION_CARD_RECTS[10], 10),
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
    for (stem, role_index) in [("syn_mid_pre_", 6usize), ("syn_mid_", 7usize)] {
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
    for (index, (role, rect)) in [
        ("syn_branch_info_", SELECTION_BRANCH_BUTTON_RECTS[0]),
        ("syn_branch_meeting_", SELECTION_BRANCH_BUTTON_RECTS[1]),
        ("syn_branch_close_", SELECTION_BRANCH_BUTTON_RECTS[2]),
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
    for index in [2usize, 0, 1] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_time_{index}.ap2"),
            &solid_ap2(SELECTION_TIME_RECTS[index], time_color(index)),
        ));
    }
    for digit in 0..10usize {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_{digit}.ap"),
            &solid_ap(49, 55, digit_color(digit)),
        ));
    }
    for letter in ["a", "b", "c", "d"] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_icon_{letter}.ap"),
            &solid_ap(48, 48, icon_color(letter)),
        ));
    }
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
                &format!("syn_cmd_{role}_{state}.ap2"),
                &solid_ap2(
                    Rect::new(g.origin_x, g.origin_y, g.width, g.height),
                    command_state_color(slot, state),
                ),
            ));
        }
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(dir, &params, &MessageBuilder::default(), &assets);
}

fn write_no_asset_game(dir: &Path, script: &[u8]) {
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(
        dir,
        &params,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", script)],
    );
}

fn game_for(tmp: &TempDir, name: &str, script: &[u8]) -> PathBuf {
    let dir = tmp.path.join(name);
    write_selection_fixture_game(&dir, script);
    dir
}

fn no_asset_game_for(tmp: &TempDir, name: &str, script: &[u8]) -> PathBuf {
    let dir = tmp.path.join(name);
    write_no_asset_game(&dir, script);
    dir
}

fn load_game(dir: &Path) -> kaguya_native::game::Game {
    kaguya_native::game::Game::load_with_options(dir, None, Some("D"))
        .expect("load synthetic game")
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

fn screen_for_value(dir: &Path, pack_value: Value) -> SelectionBuild {
    let game = load_game(dir);
    let pack = SelectionPack::from_value(&pack_value).unwrap();
    SelectionScreen::build(&game, pack)
}

fn screen_for_pack(dir: &Path, pack: SelectionPack) -> SelectionBuild {
    let game = load_game(dir);
    SelectionScreen::build(&game, pack)
}

fn app_without_pack(dir: &Path, save_dir: &Path) -> InteractiveApp {
    let runtime = headless_runtime(dir);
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
            config_enabled: false,
            selection_pack: None,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn copy_var_instruction(dest: i32, source: i32) -> Vec<u8> {
    let mut payload = vec![0x20u8, 0u8];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(source));
    instruction(0x01, &payload)
}

fn generic_result_script() -> Vec<u8> {
    // Uses the default engine call_result variable index (12) and copies it
    // to an ordinary script-visible marker after program call 14.
    let mut instructions = vec![
        set_inst(12, 55),
        set_inst(720, 99),
        instruction(0x14, &concat(&[vec![1], u16le(14)])),
        copy_var_instruction(721, 12),
        instruction(0x0F, &concat(&[vec![2], u16le(12), u32le(0)])),
        set_inst(722, 1),
        set_inst(723, 2),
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
        &concat(&[vec![2], u16le(12), u32le(zero_target)]),
    );
    build_script(&instructions, 3, Some(vec![]), &[], b"")
}

fn full_variables_pack_value() -> Value {
    json!({
        "schema_version": 1,
        "engine_family": "synthetic-clean-room",
        "variables": {
            "result": { "index": 400, "name": "syn_result" },
            "time": { "index": 401, "name": "syn_time" },
            "date": { "index": 402, "name": "syn_date" },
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
        }
    })
}

fn partial_variables_pack_value() -> Value {
    json!({
        "schema_version": 1,
        "engine_family": "synthetic-clean-room",
        "variables": {
            "result": { "index": 420, "name": "syn_result" },
            "branch_cards": [
                { "char_event_type": 404 },
                {},
                { "main_event_type": 406 },
                { "char_event_type": 407, "main_event_type": 408 }
            ],
            "extra_card_event_type": 412,
            "direct_card_event_types": {
                "bottom_left": 413
            }
        }
    })
}

fn partial_with_appearance_pack_value() -> Value {
    let mut value = partial_variables_pack_value();
    value["variables"]["appearance_flag"] = json!(403);
    value
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn entry_label(asset: &Option<SelectionAssetRef>) -> String {
    asset
        .as_ref()
        .map(|a| a.label().to_string())
        .unwrap_or_default()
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

fn generic_values(screen: &SelectionScreen, vars: &VariableStore) -> SelectionValues {
    screen.values_at(vars)
}

// ---------------------------------------------------------------------------
// No-pack build/discovery, permissive missing-role fallback, result matrix

#[test]
fn r36_no_pack_discovery_permissive_fallback_and_result_matrix() {
    let tmp = TempDir::new("r36_no_pack");
    let dir = game_for(&tmp, "game", &generic_result_script());
    let game = load_game(&dir);

    for pack in [
        SelectionPack::default(),
        SelectionPack::from_json_str("{}").unwrap(),
        SelectionPack::from_json_str(r#"{"schema_version":1}"#).unwrap(),
    ] {
        let build = SelectionScreen::build(&game, pack);
        assert!(
            build.screen.is_some(),
            "expected generic screen: {:?}",
            diag_codes(&build.diagnostics)
        );
        let codes = diag_codes(&build.diagnostics);
        assert!(codes.contains(&"selection.generic_discovery_no_pack"));
        assert!(codes.contains(&"selection.variables_partial_defaults"));
        assert!(!codes.contains(&"selection.role_unresolved"));
        assert!(!codes.contains(&"selection.command_strip_button_unresolved"));
        assert_eq!(build.family_prefix.as_deref(), Some("syn_"));
        assert_eq!(build.roles.result, 12);
        assert_eq!(build.roles.time, 45);
        assert_eq!(build.roles.date, 43);
        assert_eq!(build.roles.appearance_flag, None);
        assert!(build.roles.extra_card_event_type.is_none());
        assert!(build.roles.direct_bottom_left.is_none());
        assert!(build.roles.direct_bottom_middle_pair.is_none());
        assert!(build.roles.direct_bottom_right.is_none());
        assert!(build.roles.explore_event_type.is_none());
        assert!(!build.roles.visibility_roles_complete());
        assert!(build
            .roles
            .missing_roles
            .iter()
            .any(|r| r == "variables.appearance_flag"));
        assert!(build
            .roles
            .missing_roles
            .iter()
            .any(|r| r == "variables.explore_event_type"));
        let assets = &build.assets;
        assert_eq!(entry_label(&assets.base), "syn_base.bmp");
        assert_eq!(entry_label(&assets.underlay), "syn_underlay.ap2");
        assert_eq!(
            entry_label(&assets.cards["top_0"].on),
            "syn_card_first_on.ap2"
        );
        assert_eq!(
            entry_label(&assets.cards["bottom_middle_pre_unlock"].on),
            "syn_mid_pre_on.ap2"
        );
        assert_eq!(
            entry_label(&assets.cards["bottom_middle_unlocked"].on),
            "syn_mid_on.ap2"
        );
        for (page, token) in ["first", "second", "third", "fourth"].iter().enumerate() {
            assert_eq!(
                entry_label(&assets.branch_backgrounds[page]),
                format!("syn_bg_{token}.ap2")
            );
        }
        for index in 0..3usize {
            assert_eq!(
                entry_label(&assets.time_overlays[index]),
                format!("syn_time_{index}.ap2")
            );
        }
        for digit in 0..10usize {
            assert_eq!(
                entry_label(&assets.date_digits[digit]),
                format!("syn_{digit}.ap")
            );
        }
        assert_eq!(assets.main_icons["event_occurrence"].label(), "syn_icon_a.ap");
        assert_eq!(assets.main_icons["normal_event"].label(), "syn_icon_b.ap");
        assert_eq!(assets.main_icons["h_event"].label(), "syn_icon_c.ap");
        assert_eq!(
            assets.main_icons["individual_route"].label(),
            "syn_icon_d.ap"
        );
        assert_eq!(assets.branch_icons["info_normal"].label(), "syn_icon_b.ap");
        assert_eq!(
            assets.branch_icons["meeting_individual_route"].label(),
            "syn_icon_d.ap"
        );
        let buttons = &assets.command_strip.buttons;
        assert_eq!(entry_label(&buttons["quick_load"].on), "syn_cmd_quick_load_on.ap2");
        assert_eq!(entry_label(&buttons["auto"].on2), "syn_cmd_auto_on2.ap2");
        assert_eq!(entry_label(&buttons["title"].on), "syn_cmd_title_on.ap2");
        assert_eq!(entry_label(&buttons["hide"].on), "extra_hide_on.ap2");
        assert_eq!(entry_label(&buttons["hide"].target), "extra_hide_target.ap2");
    }

    let build = screen_for_pack(&dir, SelectionPack::default());
    let mut screen = build.screen.clone().expect("generic screen");
    let roles = build.roles.clone();

    // Missing visibility roles are independent of unrelated VM variable values.
    let mut vars_a = VariableStore::new("new_cd", None).unwrap();
    let mut vars_b = VariableStore::new("new_cd", None).unwrap();
    for idx in 400..=620usize {
        vars_a.set(idx as i64, -5).unwrap();
        vars_b.set(idx as i64, 777).unwrap();
    }
    let values_a = generic_values(&screen, &vars_a);
    let values_b = generic_values(&screen, &vars_b);
    assert!(!values_a.appearance_flag_provided);
    assert!(!values_a.extra_card_provided);
    assert!(!values_a.bottom_left_provided);
    assert!(!values_a.bottom_middle_provided);
    assert!(!values_a.bottom_right_provided);
    assert!(!values_a.explore_provided);
    assert_eq!(values_a.branch_main_event_provided, [false; 4]);
    assert_eq!(values_a.branch_char_event_provided, [false; 4]);

    let vis_a = SelectionVisibility::compute(&values_a, None);
    let vis_b = SelectionVisibility::compute(&values_b, None);
    assert_eq!(vis_a, vis_b);
    assert_eq!(vis_a.branch_card_enabled, [true; 4]);
    assert_eq!(vis_a.top_cards.iter().map(|c| c.enabled).collect::<Vec<_>>(), vec![true; 5]);
    assert!(vis_a.bottom_left.enabled && vis_a.bottom_left.visible);
    assert!(vis_a.bottom_middle_pre_unlock.enabled);
    assert!(vis_a.bottom_middle_pre_unlock.visible);
    assert!(vis_a.bottom_middle_unlocked.enabled);
    assert!(!vis_a.bottom_middle_unlocked.visible);
    assert!(vis_a.bottom_right.enabled);
    assert!(vis_a.explore.enabled);
    assert!(vis_a.skip.enabled && vis_a.skip.visible);
    // Missing equality/occurrence variables hide all event icons by default.
    assert_eq!(vis_a.main_icons.event_occurrence, [false; 4]);
    assert!(!vis_a.main_icons.bottom_left_normal && !vis_a.main_icons.bottom_left_h);
    assert!(!vis_a.main_icons.bottom_middle_normal && !vis_a.main_icons.bottom_middle_h);
    assert!(!vis_a.main_icons.bottom_right_normal && !vis_a.main_icons.bottom_right_h);
    assert!(!vis_a.main_icons.explore_normal && !vis_a.main_icons.explore_h);
    for page in 0..4usize {
        let branch_vis = SelectionVisibility::compute(&values_a, Some(page));
        assert!(branch_vis.branch_buttons.info_gather_enabled, "page {page}");
        assert!(branch_vis.branch_buttons.meeting_enabled, "page {page}");
        assert!(branch_vis.branch_buttons.close_enabled, "page {page}");
        assert!(!branch_vis.branch_icons.info_normal && !branch_vis.branch_icons.info_h);
        assert!(!branch_vis.branch_icons.meeting_normal);
        assert!(!branch_vis.branch_icons.meeting_h);
        assert!(!branch_vis.branch_icons.meeting_individual_route);
    }

    // Time/date still use the default engine layout indices when pack omits them.
    vars_a.set(45, 2).unwrap();
    vars_a.set(43, 42).unwrap();
    let values_with_time = generic_values(&screen, &vars_a);
    let vis = SelectionVisibility::compute(&values_with_time, None);
    assert_eq!(vis.time_overlay, Some(2));
    let digits: Vec<usize> = vis.date_digits.iter().map(|p| p.digit).collect();
    assert_eq!(digits, vec![2, 4]);
    assert_eq!(roles.time, 45);
    assert_eq!(roles.date, 43);

    // All direct and branch result outcomes 0..13 remain reachable generically.
    let mut seen = BTreeMap::new();
    for (slot, expected) in [(2usize, 4u8), (5, 10), (6, 11), (7, 12), (8, 5), (9, 13)] {
        let action = screen.activate_hit(SELECTION_HIT_MAIN_BASE + slot as i32, &values_with_time);
        match action {
            SelectionAction::Finish { result } => {
                assert_eq!(result, expected, "direct slot {slot}");
                seen.insert(result, format!("direct_{slot}"));
            }
            other => panic!("direct slot {slot} expected finish, got {other:?}"),
        }
    }
    for page in 0..4usize {
        screen.last_result = None;
        let slot = SELECTION_BRANCH_CARD_SLOTS[page];
        let action = screen.activate_hit(SELECTION_HIT_MAIN_BASE + slot as i32, &values_with_time);
        assert_eq!(action, SelectionAction::BranchOpened { page });
        let action = screen.activate_hit(SELECTION_HIT_BRANCH_CLOSE, &values_with_time);
        assert_eq!(action, SelectionAction::BranchClosed);
        assert_eq!(screen.view, SelectionView::Main);
        assert_eq!(screen.last_result, None);

        let action = screen.activate_hit(SELECTION_HIT_MAIN_BASE + slot as i32, &values_with_time);
        assert_eq!(action, SelectionAction::BranchOpened { page });
        let action = screen.activate_hit(SELECTION_HIT_BRANCH_MEETING, &values_with_time);
        match action {
            SelectionAction::Finish { result } => {
                assert_eq!(result, page as u8, "page {page} meeting");
                seen.insert(result, format!("page_{page}_meeting"));
            }
            other => panic!("page {page} meeting expected finish, got {other:?}"),
        }
        let action = screen.activate_hit(SELECTION_HIT_MAIN_BASE + slot as i32, &values_with_time);
        assert_eq!(action, SelectionAction::BranchOpened { page });
        let action = screen.activate_hit(SELECTION_HIT_BRANCH_INFO, &values_with_time);
        match action {
            SelectionAction::Finish { result } => {
                assert_eq!(result, 6 + page as u8, "page {page} info");
                seen.insert(result, format!("page_{page}_info"));
            }
            other => panic!("page {page} info expected finish, got {other:?}"),
        }
    }
    for result in 0..=13u8 {
        assert!(seen.contains_key(&result), "result {result} not reachable");
    }
}

// ---------------------------------------------------------------------------
// Full pack exact predicates (negative/zero/positive/sentinel) + lock art

#[test]
fn r36_full_pack_exact_predicates_locks_and_icons() {
    let tmp = TempDir::new("r36_full_pack");
    let dir = game_for(&tmp, "game", &generic_result_script());
    let game = load_game(&dir);
    let build = screen_for_value(&dir, full_variables_pack_value());
    assert!(
        build.screen.is_some(),
        "{:?}",
        diag_codes(&build.diagnostics)
    );
    assert!(build.roles.visibility_roles_complete());
    assert!(build.roles.missing_roles.is_empty());
    assert!(!diag_codes(&build.diagnostics).contains(&"selection.generic_discovery_no_pack"));
    let screen = build.screen.clone().unwrap();

    let mut vars = VariableStore::new("new_cd", None).unwrap();
    // Branch page 0: char -2, main -1 -> card disabled; main exact -1 disables
    // info while meeting is enabled because char != -1 (no equality icon).
    vars.set(404, -2).unwrap();
    vars.set(405, -1).unwrap();
    // Page 1: char -1, main 0 -> card enabled, info enabled, meeting disabled.
    vars.set(406, -1).unwrap();
    vars.set(407, 0).unwrap();
    // Page 2: char 3, main -2 -> card enabled via char; both buttons enabled
    // (main -2 != -1) but no equality icon.
    vars.set(408, 3).unwrap();
    vars.set(409, -2).unwrap();
    // Page 3: both -1 -> card disabled and both buttons disabled.
    vars.set(410, -1).unwrap();
    vars.set(411, -1).unwrap();
    vars.set(412, -1).unwrap(); // extra card negative -> lock
    vars.set(413, 0).unwrap(); // bottom left 0 -> normal + normal icon
    vars.set(414, 0).unwrap(); // paired middle 0 -> enabled pre-unlock
    vars.set(415, 7).unwrap(); // bottom right >=2 -> enabled, no icon
    vars.set(416, 1).unwrap(); // explore 1 -> enabled + H icon
    vars.set(403, 0).unwrap(); // appearance flag 0 -> pre-unlock visible
    vars.set(401, 1).unwrap(); // time role 1
    vars.set(402, 42).unwrap(); // date 42

    let values = generic_values(&screen, &vars);
    let vis = SelectionVisibility::compute(&values, None);
    assert!(!vis.branch_card_enabled[0]);
    assert!(vis.branch_card_enabled[1]);
    assert!(vis.branch_card_enabled[2]);
    assert!(!vis.branch_card_enabled[3]);
    assert_eq!(vis.main_icons.event_occurrence, [false, true, true, false]);
    let p0 = SelectionVisibility::compute(&values, Some(0));
    assert!(!p0.branch_buttons.info_gather_enabled); // main == -1
    assert!(p0.branch_buttons.meeting_enabled); // char == -2 != -1
    assert!(p0.branch_buttons.close_enabled);
    assert!(!p0.branch_icons.info_normal && !p0.branch_icons.info_h);
    assert!(!p0.branch_icons.meeting_normal && !p0.branch_icons.meeting_h);
    assert!(!p0.branch_icons.meeting_individual_route);
    let p1 = SelectionVisibility::compute(&values, Some(1));
    assert!(p1.branch_buttons.info_gather_enabled); // main == 0
    assert!(!p1.branch_buttons.meeting_enabled); // char == -1
    assert!(p1.branch_icons.info_normal && !p1.branch_icons.info_h);
    let p2 = SelectionVisibility::compute(&values, Some(2));
    assert!(p2.branch_buttons.info_gather_enabled); // main == -2 != -1
    assert!(p2.branch_buttons.meeting_enabled); // char == 3 != -1
    assert!(!p2.branch_icons.info_normal && !p2.branch_icons.meeting_h);
    let p3 = SelectionVisibility::compute(&values, Some(3));
    assert!(!p3.branch_buttons.info_gather_enabled);
    assert!(!p3.branch_buttons.meeting_enabled);

    assert!(!vis.top_cards[2].enabled);
    assert!(vis.bottom_left.enabled);
    assert!(vis.main_icons.bottom_left_normal && !vis.main_icons.bottom_left_h);
    assert!(vis.bottom_middle_pre_unlock.enabled && vis.bottom_middle_pre_unlock.visible);
    assert!(!vis.bottom_middle_unlocked.visible);
    assert!(vis.main_icons.bottom_middle_normal && !vis.main_icons.bottom_middle_h);
    assert!(vis.bottom_right.enabled);
    assert!(!vis.main_icons.bottom_right_normal && !vis.main_icons.bottom_right_h);
    assert!(vis.explore.enabled);
    assert!(!vis.main_icons.explore_normal && vis.main_icons.explore_h);
    assert!(vis.skip.enabled);

    // Zero/positive/negative/sentinel sweeps for direct/paired/extra roles.
    for (index, value, expected_enabled, expected_icon_pair) in [
        (412, -5, false, (false, false)),
        (412, 0, true, (false, false)),
        (412, 1, true, (false, false)),
        (413, -1, false, (false, false)),
        (413, 0, true, (true, false)),
        (413, 1, true, (false, true)),
        (413, 2, true, (false, false)),
        (415, -2, false, (false, false)),
        (415, 0, true, (true, false)),
        (415, 1, true, (false, true)),
        (416, -1, false, (false, false)),
        (416, 0, true, (true, false)),
        (416, 1, true, (false, true)),
        (416, 2, true, (false, false)),
    ] {
        let mut v = VariableStore::new("new_cd", None).unwrap();
        v.set(index, value).unwrap();
        let vals = generic_values(&screen, &v);
        let visibility = SelectionVisibility::compute(&vals, None);
        match index {
            412 => assert_eq!(visibility.top_cards[2].enabled, expected_enabled),
            413 => {
                assert_eq!(visibility.bottom_left.enabled, expected_enabled);
                assert_eq!(
                    (visibility.main_icons.bottom_left_normal, visibility.main_icons.bottom_left_h),
                    expected_icon_pair
                );
            }
            415 => {
                assert_eq!(visibility.bottom_right.enabled, expected_enabled);
                assert_eq!(
                    (visibility.main_icons.bottom_right_normal, visibility.main_icons.bottom_right_h),
                    expected_icon_pair
                );
            }
            416 => {
                assert_eq!(visibility.explore.enabled, expected_enabled);
                assert_eq!(
                    (visibility.main_icons.explore_normal, visibility.main_icons.explore_h),
                    expected_icon_pair
                );
            }
            _ => unreachable!(),
        }
    }
    // Paired slot shared variable and exact appearance flag visibility.
    for (value, flag, enabled, pre_visible, unlocked_visible) in [
        (-1, 0, false, true, false),
        (0, 0, true, true, false),
        (0, 1, true, false, true),
        (0, 2, true, false, true),
    ] {
        vars.set(414, value).unwrap();
        vars.set(403, flag).unwrap();
        let vals = generic_values(&screen, &vars);
        let v = SelectionVisibility::compute(&vals, None);
        assert_eq!(v.bottom_middle_pre_unlock.enabled, enabled);
        assert_eq!(v.bottom_middle_unlocked.enabled, enabled);
        assert_eq!(v.bottom_middle_pre_unlock.visible, pre_visible);
        assert_eq!(v.bottom_middle_unlocked.visible, unlocked_visible);
    }
    // Time/date use supplied indices.
    let vals = generic_values(&screen, &vars);
    let v = SelectionVisibility::compute(&vals, None);
    assert_eq!(v.time_overlay, Some(1));
    assert_eq!(
        v.date_digits.iter().map(|p| p.digit).collect::<Vec<_>>(),
        vec![2, 4]
    );

    // Render verification: negative extra draws lock art; bottom-left equality
    // icon appears for 0 and disappears when locked.
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let mut render_screen = screen.clone();
    let mut render_vars = VariableStore::new("new_cd", None).unwrap();
    render_vars.set(412, -1).unwrap();
    render_vars.set(413, -1).unwrap();
    let lock_values = generic_values(&render_screen, &render_vars);
    render_screen.render(&game, &mut frame, &lock_values);
    assert_eq!(
        frame_pixel(&frame, 553 + 50, 215 + 50),
        card_state_color(2, "lock")
    );
    assert_eq!(
        frame_pixel(&frame, 385, 585),
        BASE_COLOR,
        "locked bottom-left card must hide its equality icon"
    );
    render_vars.set(412, 0).unwrap();
    render_vars.set(413, 0).unwrap();
    let on_values = generic_values(&render_screen, &render_vars);
    render_screen.render(&game, &mut frame, &on_values);
    assert_eq!(
        frame_pixel(&frame, 553 + 50, 215 + 50),
        card_state_color(2, "on")
    );
    // A variables-only pack supplies no icon-role mapping; value-dependent
    // icons stay hidden rather than assigning archive order.
    assert_eq!(frame_pixel(&frame, 385, 585), BASE_COLOR);
}

// ---------------------------------------------------------------------------
// Partial pack: supplied roles exact, omitted roles permissive/defaulted

#[test]
fn r36_partial_pack_exact_supplied_and_permissive_omitted_roles() {
    let tmp = TempDir::new("r36_partial");
    let dir = game_for(&tmp, "game", &generic_result_script());
    let game = load_game(&dir);
    let build = screen_for_value(&dir, partial_variables_pack_value());
    assert!(
        build.screen.is_some(),
        "{:?}",
        diag_codes(&build.diagnostics)
    );
    let codes = diag_codes(&build.diagnostics);
    assert!(codes.contains(&"selection.variables_partial_defaults"));
    assert!(!codes.contains(&"selection.generic_discovery_no_pack"));
    let roles = &build.roles;
    assert_eq!(roles.result, 420);
    assert_eq!(roles.time, 45);
    assert_eq!(roles.date, 43);
    assert_eq!(roles.appearance_flag, None);
    assert_eq!(roles.branch_cards[0].char_event_type, Some(404));
    assert_eq!(roles.branch_cards[0].main_event_type, None);
    assert_eq!(roles.branch_cards[1].char_event_type, None);
    assert_eq!(roles.branch_cards[1].main_event_type, None);
    assert_eq!(roles.branch_cards[2].char_event_type, None);
    assert_eq!(roles.branch_cards[2].main_event_type, Some(406));
    assert_eq!(roles.branch_cards[3].char_event_type, Some(407));
    assert_eq!(roles.branch_cards[3].main_event_type, Some(408));
    assert_eq!(roles.extra_card_event_type, Some(412));
    assert_eq!(roles.direct_bottom_left, Some(413));
    assert_eq!(roles.direct_bottom_middle_pair, None);
    assert_eq!(roles.direct_bottom_right, None);
    assert_eq!(roles.explore_event_type, None);
    assert!(!roles.visibility_roles_complete());
    for expected_missing in [
        "variables.appearance_flag",
        "variables.time",
        "variables.date",
        "variables.branch_cards[0].main_event_type",
        "variables.branch_cards[1].char_event_type",
        "variables.branch_cards[1].main_event_type",
        "variables.branch_cards[2].char_event_type",
        "variables.direct_card_event_types.bottom_middle_pair",
        "variables.direct_card_event_types.bottom_right",
        "variables.explore_event_type",
    ] {
        assert!(
            roles.missing_roles.iter().any(|r| r == expected_missing),
            "missing {expected_missing} in {:?}",
            roles.missing_roles
        );
    }
    for supplied in [
        "variables.result",
        "variables.extra_card_event_type",
        "variables.direct_card_event_types.bottom_left",
        "variables.branch_cards[0].char_event_type",
        "variables.branch_cards[2].main_event_type",
        "variables.branch_cards[3].char_event_type",
    ] {
        assert!(!roles.missing_roles.iter().any(|r| r == supplied));
    }

    let screen = build.screen.clone().unwrap();
    let mut vars = VariableStore::new("new_cd", None).unwrap();
    vars.set(420, 9).unwrap(); // configured result role is read
    vars.set(412, -1).unwrap(); // supplied extra card is exact: locked
    vars.set(413, 0).unwrap(); // supplied bottom-left exact: normal + icon
    vars.set(404, -1).unwrap(); // branch page 0 supplied char negative; main omitted ignored
    vars.set(406, 0).unwrap(); // branch page 2 supplied main 0; char omitted
    vars.set(407, -1).unwrap(); // branch page 3 both supplied negative
    vars.set(408, -2).unwrap(); // sentinel != -1 enables info, disables card
    vars.set(45, 1).unwrap(); // default time index
    vars.set(43, 7).unwrap(); // default date index
    let values = generic_values(&screen, &vars);
    assert!(values.appearance_flag_provided == false);
    assert_eq!(values.effective_appearance_flag(), 0);
    assert_eq!(values.result, 9);
    assert_eq!(values.time, 1);
    assert_eq!(values.date, 7);
    // Supplied direct role exact; omitted direct roles permissive.
    assert!(values.bottom_left_provided);
    assert!(!values.bottom_middle_provided);
    assert!(!values.bottom_right_provided);
    assert!(!values.explore_provided);
    let vis = SelectionVisibility::compute(&values, None);
    assert!(!vis.top_cards[2].enabled); // extra_card 412 == -1 exact lock
    assert!(vis.bottom_left.enabled && vis.main_icons.bottom_left_normal);
    assert!(vis.bottom_middle_pre_unlock.enabled && vis.bottom_middle_pre_unlock.visible);
    assert!(!vis.bottom_middle_unlocked.visible);
    assert!(!vis.main_icons.bottom_middle_normal && !vis.main_icons.bottom_middle_h);
    assert!(vis.bottom_right.enabled);
    assert!(!vis.main_icons.bottom_right_normal && !vis.main_icons.bottom_right_h);
    assert!(vis.explore.enabled);
    assert!(!vis.main_icons.explore_normal && !vis.main_icons.explore_h);
    assert_eq!(vis.time_overlay, Some(1));
    assert_eq!(
        vis.date_digits.iter().map(|p| p.digit).collect::<Vec<_>>(),
        vec![7, 0]
    );

    // Branch page 0: one supplied side exact, omitted side ignored; buttons
    // generic where their role is missing; equality icons hidden if missing.
    assert!(!vis.branch_card_enabled[0]); // supplied char -1 => disabled
    let p0 = SelectionVisibility::compute(&values, Some(0));
    assert!(p0.branch_buttons.info_gather_enabled); // main role missing -> enabled
    assert!(!p0.branch_buttons.meeting_enabled); // char -1 supplied exact
    assert!(!p0.branch_icons.info_normal && !p0.branch_icons.info_h);
    assert!(!p0.branch_icons.meeting_normal && !p0.branch_icons.meeting_h);
    // Page 1: both roles omitted -> card permissive enabled, both buttons on,
    // all branch equality icons hidden.
    assert!(vis.branch_card_enabled[1]);
    let p1 = SelectionVisibility::compute(&values, Some(1));
    assert!(p1.branch_buttons.info_gather_enabled);
    assert!(p1.branch_buttons.meeting_enabled);
    assert!(!p1.branch_icons.info_normal
        && !p1.branch_icons.info_h
        && !p1.branch_icons.meeting_normal
        && !p1.branch_icons.meeting_h
        && !p1.branch_icons.meeting_individual_route);
    // Page 2: supplied main 0 exact enables card/icon; omitted char permissive.
    assert!(vis.branch_card_enabled[2]);
    let p2 = SelectionVisibility::compute(&values, Some(2));
    assert!(p2.branch_buttons.info_gather_enabled);
    assert!(p2.branch_buttons.meeting_enabled);
    assert!(p2.branch_icons.info_normal && !p2.branch_icons.info_h);
    assert!(!p2.branch_icons.meeting_normal && !p2.branch_icons.meeting_h);
    // Page 3: both supplied char -1/main -2 -> card disabled; info enabled by
    // sentinel -2 != -1, meeting disabled by -1; exact icons hidden.
    assert!(!vis.branch_card_enabled[3]);
    let p3 = SelectionVisibility::compute(&values, Some(3));
    assert!(p3.branch_buttons.info_gather_enabled);
    assert!(!p3.branch_buttons.meeting_enabled);
    assert!(!p3.branch_icons.info_normal && !p3.branch_icons.meeting_normal);

    // Supplied bottom-left exact value sweep and supplied branch paired-icon hiding.
    for (value, enabled, normal, h) in [
        (-1i64, false, false, false),
        (0, true, true, false),
        (1, true, false, true),
    ] {
        vars.set(413, value).unwrap();
        let vals = generic_values(&screen, &vars);
        let v = SelectionVisibility::compute(&vals, None);
        assert_eq!(v.bottom_left.enabled, enabled);
        assert_eq!((v.main_icons.bottom_left_normal, v.main_icons.bottom_left_h), (normal, h));
    }

    // Appearance flag omitted -> default pre-unlock visible independent of any
    // stale VM index; configured appearance flag keeps exact 0/!=0 behavior.
    let had_default = generic_values(&screen, &vars);
    assert_eq!(
        SelectionVisibility::compute(&had_default, None).bottom_middle_pre_unlock.visible,
        true
    );
    assert_eq!(
        SelectionVisibility::compute(&had_default, None).bottom_middle_unlocked.visible,
        false
    );
    let with_appearance = screen_for_value(&dir, partial_with_appearance_pack_value());
    assert!(with_appearance.screen.is_some());
    assert_eq!(with_appearance.roles.appearance_flag, Some(403));
    let appearance_screen = with_appearance.screen.clone().unwrap();
    let mut appearance_vars = VariableStore::new("new_cd", None).unwrap();
    for (flag, pre_visible, unlocked_visible) in [
        (0i64, true, false),
        (1, false, true),
        (2, false, true),
        (-5, false, true),
    ] {
        appearance_vars.set(403, flag).unwrap();
        let vals = generic_values(&appearance_screen, &appearance_vars);
        let v = SelectionVisibility::compute(&vals, None);
        assert_eq!(v.bottom_middle_pre_unlock.visible, pre_visible, "flag {flag}");
        assert_eq!(v.bottom_middle_unlocked.visible, unlocked_visible, "flag {flag}");
    }
    // Render uses exact paired variant selection (pre vs unlocked art).
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();
    let mut render_screen = appearance_screen.clone();
    appearance_vars.set(403, 0).unwrap();
    let flag0 = generic_values(&render_screen, &appearance_vars);
    render_screen.render(&game, &mut frame, &flag0);
    assert_eq!(
        frame_pixel(&frame, 568 + 50, 463 + 50),
        card_state_color(6, "on")
    );
    appearance_vars.set(403, 2).unwrap();
    let flag2 = generic_values(&render_screen, &appearance_vars);
    render_screen.render(&game, &mut frame, &flag2);
    assert_eq!(
        frame_pixel(&frame, 568 + 50, 463 + 50),
        card_state_color(7, "on")
    );
}

// ---------------------------------------------------------------------------
// Generic rendering: icons hidden, branch controls usable, command strip/no hide

#[test]
fn r36_generic_render_hides_icons_and_keeps_branch_and_command_strip_usable() {
    let tmp = TempDir::new("r36_generic_render");
    let dir = game_for(&tmp, "game", &generic_result_script());
    let game = load_game(&dir);
    let build = screen_for_pack(&dir, SelectionPack::default());
    let screen = build.screen.clone().unwrap();
    let mut render_screen = screen.clone();
    let vars = VariableStore::new("new_cd", None).unwrap();
    let values = generic_values(&render_screen, &vars);
    let mut frame = FrameBuffer::new_with_clear(1280, 720, [0, 0, 0, 255]).unwrap();

    let hits = render_screen.render(&game, &mut frame, &values);
    assert_eq!(hits.len(), 20);
    assert!(hits.iter().all(|h| h.rect.x < 1241));
    assert!(hits.iter().any(|h| h.index == SELECTION_HIT_BRANCH_CLOSE) == false);
    // No hide button drawn at far right; underlay transparency over base remains.
    let underlay_expected = blurred_over(UNDERLAY_COLOR, BASE_COLOR);
    assert_eq!(frame_pixel(&frame, 1250, 705), underlay_expected);
    assert_ne!(frame_pixel(&frame, 1250, 705), HIDE_COLOR);
    // Command strip uses discovered art; slot 0 normal/on.
    assert_eq!(
        frame_pixel(&frame, 37 + 50, 690 + 15),
        command_state_color(0, "on")
    );
    // Generic missing equality/occurrence variables hide all main icons.
    assert_eq!(frame_pixel(&frame, 385, 585), BASE_COLOR); // bottom-left icon slot
    assert_eq!(frame_pixel(&frame, 472, 160), BASE_COLOR); // explore icon slot
    assert_eq!(frame_pixel(&frame, 196, 415), BASE_COLOR); // top occurrence icon slot

    // Branch page opens generically; info/meeting/close are all usable and the
    // missing branch equality icons stay hidden above the branch background.
    let action = render_screen.activate_hit(SELECTION_HIT_MAIN_TOP_0, &values);
    assert_eq!(action, SelectionAction::BranchOpened { page: 0 });
    let branch_hits = render_screen.render(&game, &mut frame, &values);
    assert_eq!(branch_hits.len(), 3);
    assert!(branch_hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_BRANCH_INFO));
    assert!(branch_hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_BRANCH_MEETING));
    assert!(branch_hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_BRANCH_CLOSE));
    let branch_bg_expected = blurred_over(branch_bg_color(0), BASE_COLOR);
    assert_eq!(frame_pixel(&frame, 852, 208), branch_bg_expected);
    assert_ne!(frame_pixel(&frame, 852, 208), icon_color("b"));
    let action = render_screen.activate_hit(SELECTION_HIT_BRANCH_CLOSE, &values);
    assert_eq!(action, SelectionAction::BranchClosed);
    assert_eq!(render_screen.view, SelectionView::Main);

    // Command strip actions: auto toggles record bit/state; no-ops stay no-op;
    // no result is written by command actions.
    let mut auto_flags = 0i32;
    render_screen.sync_auto_state(auto_flags);
    let action = render_screen.activate_command(4, &mut auto_flags);
    assert_eq!(action, SelectionCommandAction::Auto);
    assert_eq!(auto_flags, 2);
    assert_eq!(render_screen.auto_button_state, 1);
    assert_eq!(render_screen.last_result, None);
    for (slot, expected) in [
        (5u8, SelectionCommandAction::SkipNoop),
        (6, SelectionCommandAction::VoiceNoop),
        (7, SelectionCommandAction::OpacityNoop),
    ] {
        let mut auto_flags = 0i32;
        assert_eq!(render_screen.activate_command(slot, &mut auto_flags), expected);
        assert_eq!(auto_flags, 0);
        assert_eq!(render_screen.last_result, None);
    }
}

// ---------------------------------------------------------------------------
// App integration without pack: modal/result/VM resume/preview; no-asset fallback

#[test]
fn r36_app_no_pack_status13_result_resume_and_preview() {
    let tmp = TempDir::new("r36_app");
    let dir = game_for(&tmp, "game", &generic_result_script());
    let save_dir = tmp.path.join("save");
    let mut app = app_without_pack(&dir, &save_dir);
    app.runtime.skip_flags = 3;
    app.runtime.overlay_visible = 8;
    app.runtime.selection_options = 0x08;
    app.runtime.auto_flags = 0;
    app.runtime.confirm_leave_setting = 1;

    assert!(app.logic_tick());
    assert!(app.selection_active());
    assert!(!app.controller_screen_active);
    let screen = app.selection_screen.as_ref().unwrap();
    assert_eq!(screen.roles.result, 12);
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 55);
    assert_eq!(app.runtime.vm.vars.get(720).unwrap(), 99);
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"selection.generic_discovery_no_pack"));
    assert!(app
        .runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "selection.screen_ready"
            && d.message.contains("generic vrm.arc discovery without a title pack")));
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "selection_screen_open"
            && e.data.get("preview") == Some(&json!(false))
            && e.data.get("generic_no_pack") == Some(&json!(true))
            && e.data.get("variable_fallback") == Some(&json!("generic_discovery_no_pack"))
    }));
    assert_eq!(app.runtime.skip_flags, 2);
    assert_eq!(app.runtime.overlay_visible, 0);
    assert_eq!(app.runtime.selection_input_flag, 0);
    let steps_paused = app.runtime.steps;
    assert!(!app.logic_tick());
    assert_eq!(app.runtime.steps, steps_paused, "VM must pause in generic modal");

    app.present_frame().unwrap();
    assert!(!app.last_selection_hits.is_empty());
    assert!(app.last_command_strip_hits.is_empty());

    // Generic command strip auto toggle remains functional without result write.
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
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 55);

    // Branch page 0 meeting -> final result 0 write to default call_result (12),
    // record flags restored, and VM resumes to see call_result through script.
    let top0 = SELECTION_CARD_RECTS[0];
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (top0.x + top0.width / 2) as f32,
        (top0.y + top0.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (top0.x + top0.width / 2) as f32,
                (top0.y + top0.height / 2) as f32,
        None,
        ));
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), Some(0));
    let vars_before = app.runtime.vm.vars.snapshot();
    let meeting = SELECTION_BRANCH_BUTTON_RECTS[1];
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (meeting.x + meeting.width / 2) as f32,
        (meeting.y + meeting.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (meeting.x + meeting.width / 2) as f32,
                (meeting.y + meeting.height / 2) as f32,
        None,
        ));
    assert!(!app.selection_active());
    let vars_after = app.runtime.vm.vars.snapshot();
    for (index, (before, after)) in vars_before.iter().zip(vars_after.iter()).enumerate() {
        if index == 12 {
            assert_eq!(*before, 55);
            assert_eq!(*after, 0);
        } else {
            assert_eq!(before, after, "variable {index} must not be written");
        }
    }
    assert_eq!(app.runtime.skip_flags, 3);
    assert_eq!(app.runtime.selection_input_flag, 1);
    assert_eq!(app.runtime.overlay_visible, 1);
    assert_eq!(app.runtime.auto_flags & 1, 1);
    assert_eq!(app.runtime.auto_flags & 2, 2);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "selection_finish"
            && e.data.get("result") == Some(&json!(0))
            && e.data.get("result_variable_index") == Some(&json!(12))
            && e.data.get("result_written") == Some(&json!(true))
    }));
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "selection_menu_exit"
            && e.data.get("result") == Some(&json!(0))
            && e.data.get("result_variable_index") == Some(&json!(12))
    }));
    let mut guard = 0;
    while app.waiting_text || app.menu_waiting || app.title_menu_active {
        if guard > 32 {
            break;
        }
        guard += 1;
        app.logic_tick();
    }
    for _ in 0..16 {
        if app.title_menu_active || app.runtime.ended {
            break;
        }
        app.logic_tick();
    }
    // Script copied call_result (12) to 721 and took the zero-value branch.
    assert_eq!(app.runtime.vm.vars.get(721).unwrap(), 0);
    assert_eq!(app.runtime.vm.vars.get(722).unwrap(), 0);
    assert_eq!(app.runtime.vm.vars.get(723).unwrap(), 2);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "branch"
            && e.data.get("variable") == Some(&json!(12))
            && e.data.get("taken") == Some(&json!(true))
    }));
    app.close();

    // Direct nonzero result (bottom-left direct card -> 10) also resumes script.
    let mut direct = app_without_pack(&dir, &save_dir);
    assert!(direct.logic_tick());
    assert!(direct.selection_active());
    let left = SELECTION_CARD_RECTS[5];
    direct.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (left.x + left.width / 2) as f32,
        (left.y + left.height / 2) as f32,
        None,
    ));
    direct.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
                (left.x + left.width / 2) as f32,
                (left.y + left.height / 2) as f32,
        None,
        ));
    assert!(!direct.selection_active());
    assert_eq!(direct.runtime.vm.vars.get(12).unwrap(), 10);
    for _ in 0..24 {
        if direct.title_menu_active || direct.runtime.ended {
            break;
        }
        direct.logic_tick();
    }
    assert_eq!(direct.runtime.vm.vars.get(721).unwrap(), 10);
    assert_eq!(direct.runtime.vm.vars.get(722).unwrap(), 1);
    assert_eq!(direct.runtime.vm.vars.get(723).unwrap(), 2);
    direct.close();

    // Preview 13 without a pack opens the real selection screen on asset game.
    let mut preview = app_without_pack(&dir, &save_dir);
    preview.runtime.vm.add_diagnostic_simple("dummy", "x", "info");
    preview.preview_controller_status(13).unwrap();
    assert!(preview.selection_active());
    assert!(!preview.controller_screen_active);
    assert!(preview.selection_preview);
    assert_eq!(preview.runtime.last_controller_status, Some(13));
    assert!(preview
        .runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "selection.generic_discovery_no_pack"));
    assert!(preview.runtime.events().iter().any(|e| {
        e.kind == "selection_screen_open"
            && e.data.get("preview") == Some(&json!(true))
            && e.data.get("generic_no_pack") == Some(&json!(true))
    }));
    preview.present_frame().unwrap();
    assert!(!preview.last_selection_hits.is_empty());
    preview.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!preview.selection_active());
    assert_eq!(preview.runtime.vm.vars.get(12).unwrap(), 0);
    preview.close();

    // CLI preview 13 without --selection-pack also opens the real screen.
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
}

#[test]
fn r36_no_asset_game_says_the_selection_cannot_be_shown() {
    let tmp = TempDir::new("r36_no_assets");
    let dir = no_asset_game_for(&tmp, "game", &generic_result_script());
    let save_dir = tmp.path.join("save");

    let mut app = app_without_pack(&dir, &save_dir);
    assert!(app.logic_tick());
    assert!(!app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 55);
    let codes = diag_codes(app.runtime.diagnostics());
    assert!(codes.contains(&"selection.generic_discovery_no_pack"));
    assert!(!codes.contains(&"runtime.controller_status13_passthrough"));
    assert_eq!(
        app.open_message().map(|(id, _)| id),
        Some(MessageId::SelectionUnshown)
    );
    assert!(!app.logic_tick(), "the script waits");
    app.close();

    let mut preview = app_without_pack(&dir, &save_dir);
    preview.preview_controller_status(13).unwrap();
    assert!(preview.controller_screen_active);
    assert!(!preview.selection_active());
    assert!(diag_codes(preview.runtime.diagnostics())
        .contains(&"app.selection_preview_fallback"));
    assert!(diag_codes(preview.runtime.diagnostics())
        .contains(&"selection.generic_discovery_no_pack"));
    preview.present_frame().unwrap();
    assert!(!preview.last_controller_hits.is_empty());
    preview.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!preview.controller_screen_active);
    preview.close();
}


// ---------------------------------------------------------------------------
// Deterministic discovery heuristics and partial asset-pack overrides

#[test]
fn r36_discovery_heuristics_deterministic_and_pack_overrides_win() {
    let tmp = TempDir::new("r36_overrides");
    let dir = game_for(&tmp, "game", &generic_result_script());

    // Repeated no-pack discovery is byte-for-byte deterministic.
    let first = screen_for_pack(&dir, SelectionPack::default());
    let second = screen_for_pack(&dir, SelectionPack::default());
    assert!(first.screen.is_some() && second.screen.is_some());
    assert_eq!(first.family_prefix, second.family_prefix);
    assert_eq!(first.assets, second.assets);
    assert_eq!(
        entry_label(&first.assets.cards["bottom_middle_pre_unlock"].on),
        "syn_mid_pre_on.ap2"
    );
    assert_eq!(
        entry_label(&first.assets.cards["bottom_middle_unlocked"].on),
        "syn_mid_on.ap2"
    );
    for (page, token) in ["first", "second", "third", "fourth"].iter().enumerate() {
        assert_eq!(
            entry_label(&first.assets.branch_backgrounds[page]),
            format!("syn_bg_{token}.ap2")
        );
    }
    for index in 0..3usize {
        assert_eq!(
            entry_label(&first.assets.time_overlays[index]),
            format!("syn_time_{index}.ap2")
        );
    }
    assert_eq!(
        first.assets.main_icons["event_occurrence"].label(),
        "syn_icon_a.ap"
    );

    // Partial explicit selectors win over discovery; missing roles still use
    // deterministic remaining-candidate fallback without duplicating assets.
    let partial_assets = json!({
        "schema_version": 1,
        "assets": {
            "selection": {
                "branch_backgrounds": ["syn_bg_fourth.ap2", "", "", ""],
                "time_overlays": ["syn_time_2.ap2", "", ""],
                "cards": {
                    "bottom_middle_pre_unlock": { "stem": "syn_mid_" },
                    "bottom_middle_unlocked": { "stem": "syn_mid_pre_" }
                },
                "main_icons": {
                    "event_occurrence": "syn_icon_d.ap"
                }
            }
        }
    });
    let build = screen_for_value(&dir, partial_assets);
    assert!(
        build.screen.is_some(),
        "{:?}",
        diag_codes(&build.diagnostics)
    );
    let assets = &build.assets;
    let bg_labels: Vec<String> = assets
        .branch_backgrounds
        .iter()
        .map(entry_label)
        .collect();
    assert_eq!(
        bg_labels,
        vec![
            "syn_bg_fourth.ap2",
            "syn_bg_second.ap2",
            "syn_bg_third.ap2",
            "syn_bg_first.ap2",
        ]
    );
    assert_eq!(
        bg_labels.iter().collect::<BTreeSet<_>>().len(),
        4,
        "explicit background must not be reused by a heuristically filled page"
    );
    assert_eq!(
        entry_label(&assets.time_overlays[0]),
        "syn_time_2.ap2"
    );
    assert_eq!(
        entry_label(&assets.time_overlays[1]),
        "syn_time_0.ap2"
    );
    assert_eq!(
        entry_label(&assets.time_overlays[2]),
        "syn_time_1.ap2"
    );
    assert_eq!(
        entry_label(&assets.cards["bottom_middle_pre_unlock"].on),
        "syn_mid_on.ap2"
    );
    assert_eq!(
        entry_label(&assets.cards["bottom_middle_unlocked"].on),
        "syn_mid_pre_on.ap2"
    );
    assert_eq!(
        assets.main_icons["event_occurrence"].label(),
        "syn_icon_d.ap"
    );
    assert_eq!(assets.main_icons["normal_event"].label(), "syn_icon_a.ap");
    assert_eq!(assets.main_icons["h_event"].label(), "syn_icon_b.ap");
    assert_eq!(
        assets.main_icons["individual_route"].label(),
        "syn_icon_c.ap"
    );
    let icon_labels: BTreeSet<&str> = assets.main_icons.values().map(|a| a.label()).collect();
    assert_eq!(icon_labels.len(), 4);
    let codes = diag_codes(&build.diagnostics);
    assert!(codes.contains(&"selection.branch_background_order_unknown"));
    assert!(codes.contains(&"selection.time_overlay_order_unknown"));
    assert!(codes.contains(&"selection.icons_order_unknown"));
    assert!(!codes.contains(&"selection.paired_slot_order_unknown"));
    assert!(!codes.contains(&"selection.role_unresolved"));
    assert!(!codes.contains(&"selection.time_overlay_unresolved"));
    assert!(!codes.contains(&"selection.branch_backgrounds_unresolved"));
}
