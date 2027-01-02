#[path = "common/mod.rs"]
mod common;

use common::*;
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::selection::*;
use kaguya_native::ui::{FULLSCREEN_BASE, Rect};
use kaguya_native::ui_labels::{
    command_strip_expected_geometry, command_strip_role_states,
};
use kaguya_native::variables::VariableStore;
use serde_json::json;
use std::path::Path;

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

fn simple_end() -> Vec<u8> {
    instruction(0x04, b"")
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn copy_from(dest: i32, source: i32) -> Vec<u8> {
    let mut payload = vec![0x20u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(source));
    instruction(0x01, &payload)
}

fn compare_var_with_const(dest: i32, var: i32, constant: i32) -> Vec<u8> {
    let mut payload = vec![0x02u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(var));
    payload.extend_from_slice(&i32le(constant));
    instruction(0x0D, &payload)
}

fn program14() -> Vec<u8> {
    instruction(0x14, &concat(&[vec![1], u16le(14)]))
}

fn write_game(dir: &Path, scripts: &[(&str, Vec<u8>)], vrm: Vec<(String, Vec<u8>)>) {
    let mut assets = Vec::new();
    for (name, bytes) in scripts {
        assets.push(AssetSpec::new("scr", name, bytes));
    }
    for (name, bytes) in &vrm {
        assets.push(AssetSpec::new("vrm", name, bytes));
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = scripts
        .iter()
        .map(|(name, _)| FileSpec::Plain((*name).to_string()))
        .collect();
    write_game_dir(dir, &params, &MessageBuilder::default(), &assets);
}

fn add_digits(vrm: &mut Vec<(String, Vec<u8>)>, prefix: &str, width: u32, height: u32) {
    for digit in 0..10usize {
        vrm.push((
            format!("{prefix}{digit}.ap"),
            solid_ap(width, height, [20 + digit as u8, 40, 80, 255]),
        ));
    }
}

fn load_game(dir: &Path) -> Game {
    Game::load_with_options(dir, None, Some("D")).expect("load synthetic game")
}

fn build_default(dir: &Path) -> SelectionBuild {
    let game = load_game(dir);
    SelectionScreen::build(&game, SelectionPack::default())
}

fn diag_codes(diags: &[kaguya_native::binary::Diagnostic]) -> Vec<&str> {
    diags.iter().map(|diag| diag.code.as_str()).collect()
}

fn simple_selection_assets(prefix: &str, width: u32, height: u32) -> Vec<(String, Vec<u8>)> {
    let mut vrm = Vec::new();
    add_digits(&mut vrm, prefix, width, height);
    vrm.push((
        format!("{prefix}base.bmp"),
        solid_bmp(1280, 720, [12, 24, 36, 255]),
    ));
    vrm
}

// ---------------------------------------------------------------------------
// 1. Script-pattern advisory candidates: informative, deterministic, unbound

#[test]
fn r46_script_candidates_advisory_deterministic_and_not_applied_to_roles() {
    let tmp = TempDir::new("r46_advisory");
    let dir = tmp.path.join("game");
    let mut main_insts = Vec::new();
    for index in [610, 612, 614] {
        main_insts.push(set_inst(index, -1));
        main_insts.push(set_inst(index, 0));
    }
    main_insts.push(set_inst(613, 0)); // written once: not a candidate
    main_insts.push(set_inst(611, -1));
    main_insts.push(set_inst(611, 1)); // read by the second script: excluded
    main_insts.push(program14());
    for constant in [0, 1, 4] {
        main_insts.push(compare_var_with_const(650, 12, constant));
    }
    main_insts.push(simple_end());
    let main_script = build_script(&main_insts, 3, Some(vec![]), &[], b"");
    let other_script = build_script(
        &[copy_from(700, 611), simple_end()],
        3,
        Some(vec![]),
        &[],
        b"",
    );
    write_game(
        &dir,
        &[("main.scr", main_script), ("other.scr", other_script)],
        simple_selection_assets("fam_", 49, 55),
    );

    let build = build_default(&dir);
    assert!(build.screen.is_some(), "{:?}", diag_codes(&build.diagnostics));
    assert_eq!(
        build.advisory.program_driver_scripts,
        vec!["main.scr".to_string()]
    );
    assert_eq!(build.advisory.candidate_variable_indices, vec![610, 612, 614]);
    assert_eq!(build.advisory.result_branch_constants, vec![0, 1, 4]);
    assert!(!build.advisory.role_binding_applied);
    assert!(!build.advisory.last_n_suffix_heuristic_applied);

    let advisory_diags: Vec<_> = build
        .diagnostics
        .iter()
        .filter(|diag| diag.code == "selection.script_candidates_advisory")
        .collect();
    assert_eq!(advisory_diags.len(), 1, "{:?}", diag_codes(&build.diagnostics));
    let message = &advisory_diags[0].message;
    assert!(message.contains("advisory"), "{message}");
    assert!(message.contains("610") && message.contains("612") && message.contains("614"));
    assert!(message.contains("no last-N/suffix"), "{message}");

    // Advisory candidates must never populate resolved roles or locks.
    assert!(build.roles.appearance_flag.is_none());
    assert!(build.roles.extra_card_event_type.is_none());
    assert!(build.roles.direct_bottom_left.is_none());
    assert!(build.roles.direct_bottom_middle_pair.is_none());
    assert!(build.roles.direct_bottom_right.is_none());
    assert!(build.roles.explore_event_type.is_none());
    assert!(build.roles.branch_cards.iter().all(|card| {
        card.char_event_type.is_none() && card.main_event_type.is_none()
    }));
    assert!(build.advisory.to_json()["candidate_variable_indices"] == json!([610, 612, 614]));
    assert_eq!(build.advisory.to_json()["role_binding_applied"], json!(false));

    // Repeated builds are deterministic and the advisory diagnostic is deduped.
    let second = build_default(&dir);
    assert_eq!(build.advisory, second.advisory);
    assert_eq!(
        build
            .diagnostics
            .iter()
            .filter(|diag| diag.code == "selection.script_candidates_advisory")
            .count(),
        1
    );

    // Rendering frames must not re-emit the build-time advisory diagnostic.
    let game = load_game(&dir);
    let mut screen = build.screen.unwrap();
    let initial = screen.drain_diagnostics();
    assert_eq!(
        initial
            .iter()
            .filter(|diag| diag.code == "selection.script_candidates_advisory")
            .count(),
        1
    );
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let values = SelectionValues::default();
    let _ = screen.render(&game, &mut frame, &values);
    let _ = screen.render(&game, &mut frame, &values);
    let later = screen.drain_diagnostics();
    assert!(!later
        .iter()
        .any(|diag| diag.code == "selection.script_candidates_advisory"));
}

// ---------------------------------------------------------------------------
// 2. v5.8-E-style layout and non-suffix candidates stay permissive

#[test]
fn r46_e_style_layout_and_non_suffix_candidates_permissive_no_wrong_bindings() {
    let tmp = TempDir::new("r46_e_style");
    let dir = tmp.path.join("game");
    let mut main_insts = Vec::new();
    for index in 69..=73 {
        main_insts.push(set_inst(index, -1));
        main_insts.push(set_inst(index, 0));
    }
    main_insts.push(set_inst(74, 1)); // noise written once
    main_insts.push(program14());
    for constant in 0..=4 {
        main_insts.push(compare_var_with_const(650, 12, constant));
    }
    main_insts.push(simple_end());
    let script = build_script(&main_insts, 3, Some(vec![]), &[], b"");
    let mut vrm = simple_selection_assets("alt_", 26, 30);
    // Five-card layout at made-up rectangles, not the build-D geometry.
    for (card_index, stem) in ["alt_e_card_a", "alt_e_card_b", "alt_e_card_c", "alt_e_card_d", "alt_e_card_e"]
        .iter()
        .enumerate()
    {
        let rect = Rect::new(90 + card_index as i32 * 210, 150, 170, 190);
        for state in ["on", "lock", "target", "click"] {
            vrm.push((
                format!("{stem}_{state}.ap2"),
                solid_ap2(rect, [40 + card_index as u8 * 25, 70, 110, 255]),
            ));
        }
    }
    // Backgrounds do not share any distinctive token with the five-card stems.
    for (bg_index, stem) in ["alt_e_bg_1", "alt_e_bg_2", "alt_e_bg_3", "alt_e_bg_4"]
        .iter()
        .enumerate()
    {
        vrm.push((
            format!("{stem}.ap2"),
            solid_ap2(FULLSCREEN_BASE, [20 + bg_index as u8 * 30, 30, 60, 102]),
        ));
    }
    // Two time overlays at non-D rectangles and four 70x73 icons.
    for (index, rect) in [
        Rect::new(64, 30, 88, 44),
        Rect::new(170, 30, 88, 44),
    ]
    .iter()
    .enumerate()
    {
        vrm.push((
            format!("alt_e_time_{index}.ap2"),
            solid_ap2(*rect, [180, 120 + index as u8 * 40, 40, 255]),
        ));
    }
    for (letter, index) in ["a", "b", "c", "d"].iter().zip(0..4u8) {
        vrm.push((
            format!("alt_e_icon_{letter}.ap"),
            solid_ap(70, 73, [200, 90 + index * 30, 120, 255]),
        ));
    }
    write_game(&dir, &[("main.scr", script)], vrm);

    let build = build_default(&dir);
    let screen = build.screen.clone().expect("screen usable with E-style base");
    let codes = diag_codes(&build.diagnostics);
    assert_eq!(build.family_prefix.as_deref(), Some("alt_"));
    assert_eq!(build.advisory.candidate_variable_indices, vec![69, 70, 71, 72, 73]);
    assert_eq!(build.advisory.result_branch_constants, vec![0, 1, 2, 3, 4]);
    for digit in 0..10usize {
        assert_eq!(
            build.assets.date_digits[digit].as_ref().map(|a| a.label()),
            Some(format!("alt_{digit}.ap").as_str()),
            "26x30 digit {digit} should use suffix anchor discovery"
        );
    }
    assert!(codes.contains(&"selection.icons_size_unknown"), "{codes:?}");
    assert!(codes.contains(&"selection.branch_backgrounds_unresolved"), "{codes:?}");
    assert!(codes.contains(&"selection.time_overlay_unresolved"), "{codes:?}");
    assert!(codes.contains(&"selection.time_overlay_geometry_unknown"), "{codes:?}");
    assert!(codes.contains(&"selection.script_candidates_advisory"), "{codes:?}");

    // No E-style art was forced into build-D card/time/icon roles.
    for role in SELECTION_CARD_ROLE_KEYS {
        if let Some(states) = build.assets.cards.get(role) {
            for state in [&states.on, &states.lock, &states.target, &states.click] {
                assert!(state.is_none(), "card role {role} unexpectedly resolved");
            }
        }
    }
    assert!(build.assets.branch_backgrounds.iter().all(Option::is_none));
    assert!(build.assets.time_overlays.iter().all(Option::is_none));
    assert!(build.assets.main_icons.is_empty());
    assert!(build.assets.branch_icons.is_empty());
    assert!(build.roles.appearance_flag.is_none());
    assert!(build
        .roles
        .branch_cards
        .iter()
        .all(|card| card.char_event_type.is_none() && card.main_event_type.is_none()));

    // Even negative candidate variables must not lock/hide permissive cards.
    let mut vars = VariableStore::new("new_cd", None).unwrap();
    for index in 69..=86 {
        vars.set(index, -5).unwrap();
    }
    let values = screen.values_at(&vars);
    assert!(build.roles.missing_roles.len() >= 13);
    assert!(!values.appearance_flag_provided);
    assert!(!values.branch_char_event_provided.contains(&true));
    assert!(!values.branch_main_event_provided.contains(&true));
    let vis = SelectionVisibility::compute(&values, Some(0));
    assert_eq!(vis.branch_card_enabled, [true; 4]);
    assert_eq!(
        vis.top_cards.iter().map(|card| card.enabled).collect::<Vec<_>>(),
        vec![true; 5]
    );
    assert!(vis.bottom_left.enabled && vis.bottom_middle_pre_unlock.enabled);
    assert!(vis.bottom_middle_pre_unlock.visible);
    assert!(!vis.bottom_middle_unlocked.visible);
    assert!(vis.bottom_right.enabled && vis.explore.enabled && vis.skip.enabled);
    assert!(vis.branch_buttons.info_gather_enabled && vis.branch_buttons.meeting_enabled);
    assert_eq!(vis.main_icons.event_occurrence, [false; 4]);
    assert!(!vis.main_icons.bottom_left_normal && !vis.main_icons.explore_h);
}

// ---------------------------------------------------------------------------
// 3. Pack variable precedence over script candidates and discovery

#[test]
fn r46_pack_roles_override_script_candidates_and_permissive_discovery() {
    let tmp = TempDir::new("r46_pack_precedence");
    let dir = tmp.path.join("game");
    let mut main_insts = Vec::new();
    for index in 73..=86 {
        main_insts.push(set_inst(index, -1));
        main_insts.push(set_inst(index, 0));
    }
    main_insts.push(program14());
    main_insts.push(simple_end());
    let script = build_script(&main_insts, 3, Some(vec![]), &[], b"");
    write_game(
        &dir,
        &[("main.scr", script)],
        simple_selection_assets("fam_", 49, 55),
    );
    let pack = SelectionPack::from_value(&json!({
        "schema_version": 1,
        "variables": {
            "result": { "index": 400, "name": "syn_result" },
            "time": { "index": 401 },
            "date": { "index": 402 },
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
    }))
    .unwrap();
    let game = load_game(&dir);
    let build = SelectionScreen::build(&game, pack);
    assert!(build.screen.is_some(), "{:?}", diag_codes(&build.diagnostics));
    assert_eq!(build.roles.result, 400);
    assert_eq!(build.roles.time, 401);
    assert_eq!(build.roles.date, 402);
    assert_eq!(build.roles.appearance_flag, Some(403));
    assert_eq!(build.roles.branch_cards[0].char_event_type, Some(404));
    assert_eq!(build.roles.branch_cards[0].main_event_type, Some(405));
    assert_eq!(build.roles.branch_cards[3].char_event_type, Some(410));
    assert_eq!(build.roles.branch_cards[3].main_event_type, Some(411));
    assert_eq!(build.roles.extra_card_event_type, Some(412));
    assert_eq!(build.roles.direct_bottom_left, Some(413));
    assert_eq!(build.roles.direct_bottom_middle_pair, Some(414));
    assert_eq!(build.roles.direct_bottom_right, Some(415));
    assert_eq!(build.roles.explore_event_type, Some(416));
    assert!(build.roles.visibility_roles_complete());
    // Script candidates remain advisory and are not promoted into roles.
    assert_eq!(
        build.advisory.candidate_variable_indices,
        (73..=86).collect::<Vec<i32>>()
    );
    assert!(!build.advisory.role_binding_applied);

    let screen = build.screen.unwrap();
    let mut vars = VariableStore::new("new_cd", None).unwrap();
    for index in 73..=86 {
        vars.set(index, 0).unwrap(); // tempting positive values in candidates
    }
    vars.set(403, 1).unwrap(); // appearance flag -> unlocked
    vars.set(404, -1).unwrap();
    vars.set(405, -1).unwrap(); // page 0 locked
    vars.set(406, 0).unwrap();
    vars.set(407, -1).unwrap(); // page 1 enabled
    vars.set(408, 3).unwrap();
    vars.set(409, 2).unwrap(); // page 2 enabled via char, info enabled (main != -1)
    vars.set(410, -1).unwrap();
    vars.set(411, -1).unwrap(); // page 3 locked
    vars.set(412, -1).unwrap(); // extra locked
    vars.set(413, 0).unwrap(); // bottom-left normal
    vars.set(414, 1).unwrap(); // paired enabled
    vars.set(415, -1).unwrap(); // bottom-right locked
    vars.set(416, 0).unwrap(); // explore normal
    let values = screen.values_at(&vars);
    let vis = SelectionVisibility::compute(&values, None);
    assert_eq!(vis.branch_card_enabled, [false, true, true, false]);
    assert!(!vis.top_cards[2].enabled);
    assert!(vis.bottom_left.enabled && vis.main_icons.bottom_left_normal);
    assert!(vis.bottom_middle_pre_unlock.enabled);
    assert!(!vis.bottom_middle_pre_unlock.visible && vis.bottom_middle_unlocked.visible);
    assert!(!vis.bottom_right.enabled);
    assert!(vis.explore.enabled && vis.skip.enabled);
    let page2 = SelectionVisibility::compute(&values, Some(2));
    assert!(page2.branch_buttons.info_gather_enabled);
    assert!(page2.branch_buttons.meeting_enabled);
    assert!(!page2.branch_icons.info_normal && !page2.branch_icons.meeting_normal);
}

// ---------------------------------------------------------------------------
// 4. Arbitrary-size/fullwidth digit anchors and missing-suffix pack requirement

#[test]
fn r46_digit_anchor_sizes_fullwidth_and_family_disambiguation() {
    let tmp = TempDir::new("r46_digits");

    // Both 49x55 and 26x30 sets present; family signature picks main_ (base+digits).
    let dir_both = tmp.path.join("both");
    let mut vrm = simple_selection_assets("main_", 49, 55);
    add_digits(&mut vrm, "alt_", 26, 30);
    write_game(
        &dir_both,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
    let both = build_default(&dir_both);
    assert_eq!(both.family_prefix.as_deref(), Some("main_"));
    for digit in 0..10usize {
        assert_eq!(
            both.assets.date_digits[digit].as_ref().map(|a| a.label()),
            Some(format!("main_{digit}.ap").as_str())
        );
    }

    // 26x30 digit set alone.
    let dir_small = tmp.path.join("small");
    write_game(
        &dir_small,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        simple_selection_assets("small_", 26, 30),
    );
    let small = build_default(&dir_small);
    assert_eq!(small.family_prefix.as_deref(), Some("small_"));
    for digit in 0..10usize {
        assert_eq!(
            small.assets.date_digits[digit].as_ref().map(|a| a.label()),
            Some(format!("small_{digit}.ap").as_str())
        );
    }

    // Fullwidth trailing digits normalize to ASCII 0..9.
    let dir_wide = tmp.path.join("fullwidth");
    let mut vrm = Vec::new();
    for digit in 0..10usize {
        let ch = char::from_u32(0xFF10 + digit as u32).unwrap();
        vrm.push((
            format!("wide_{ch}.ap"),
            solid_ap(26, 30, [20 + digit as u8, 40, 80, 255]),
        ));
    }
    vrm.push((
        "wide_base.bmp".into(),
        solid_bmp(1280, 720, [12, 24, 36, 255]),
    ));
    write_game(
        &dir_wide,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
    let wide = build_default(&dir_wide);
    assert_eq!(wide.family_prefix.as_deref(), Some("wide_"));
    for digit in 0..10usize {
        let ch = char::from_u32(0xFF10 + digit as u32).unwrap();
        assert_eq!(
            wide.assets.date_digits[digit].as_ref().map(|a| a.label()),
            Some(format!("wide_{ch}.ap").as_str())
        );
    }
}

#[test]
fn r46_digit_suffix_absent_requires_pack() {
    let tmp = TempDir::new("r46_no_digit_suffix");
    let dir = tmp.path.join("game");
    let mut vrm = Vec::new();
    for (index, letter) in ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]
        .iter()
        .enumerate()
    {
        vrm.push((
            format!("nodigit_{letter}.ap"),
            solid_ap(26, 30, [20 + index as u8, 40, 80 + index as u8, 255]),
        ));
    }
    vrm.push((
        "nodigit_base.bmp".into(),
        solid_bmp(1280, 720, [12, 24, 36, 255]),
    ));
    write_game(
        &dir,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );

    let build = build_default(&dir);
    let codes = diag_codes(&build.diagnostics);
    assert!(codes.contains(&"selection.family_digit_anchor_missing"), "{codes:?}");
    assert_eq!(
        build
            .diagnostics
            .iter()
            .filter(|diag| diag.code == "selection.date_digit_unresolved")
            .count(),
        10
    );
    assert!(build.assets.date_digits.iter().all(Option::is_none));

    let names: Vec<String> = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"]
        .iter()
        .map(|letter| format!("nodigit_{letter}.ap"))
        .collect();
    let pack = SelectionPack::from_value(&json!({
        "schema_version": 1,
        "assets": {
            "selection": {
                "base": "nodigit_base.bmp",
                "date_digits": names
            }
        }
    }))
    .unwrap();
    let game = load_game(&dir);
    let resolved = SelectionScreen::build(&game, pack);
    assert!(resolved.screen.is_some(), "{:?}", diag_codes(&resolved.diagnostics));
    for digit in 0..10usize {
        assert_eq!(
            resolved.assets.date_digits[digit].as_ref().map(|a| a.label()),
            Some(names[digit].as_str())
        );
    }
    assert!(!resolved
        .diagnostics
        .iter()
        .any(|diag| diag.code == "selection.date_digit_unresolved"));
}

// ---------------------------------------------------------------------------
// 5. Cross-slot localized command-strip token grouping and safe fallbacks

fn localized_token_for_state(state: &str) -> String {
    match state {
        "on" => "共通_通常明_状態".into(),
        "off" => "共通_通常暗_状態".into(),
        "target" => "共通_対象_状態".into(),
        "click" => "共通_押下_状態".into(),
        "range" => "共通_範囲_状態".into(),
        "play" => "共通_再生_状態".into(),
        "play_off" => "共通_再生止_状態".into(),
        "on2" => "共通_追加甲_状態".into(),
        "click2" => "共通_追加乙_状態".into(),
        other => format!("共通_{other}_状態"),
    }
}

fn localized_state_color(state: &str) -> [u8; 4] {
    match state {
        "on" => [235, 235, 235, 255],
        "off" => [25, 25, 25, 255],
        "target" => [70, 90, 200, 255],
        "click" => [190, 80, 80, 255],
        "range" => [80, 180, 90, 255],
        _ => [140, 140, 60, 255],
    }
}

#[test]
fn r46_localized_command_strip_cross_slot_token_grouping() {
    let tmp = TempDir::new("r46_command_tokens");
    let dir = tmp.path.join("game");
    let mut vrm = vec![(
        "cmd_base.bmp".into(),
        solid_bmp(1280, 720, [10, 20, 30, 255]),
    )];
    let slots = [
        ("quick_load", "枠甲"),
        ("quick_save", "枠乙"),
        ("load", "枠丙"),
        ("save", "枠丁"),
        ("voice", "枠戊"),
        ("opacity", "枠己"),
        ("likability", "枠庚"),
    ];
    for (role, slot_label) in slots {
        for state in command_strip_role_states(role).unwrap() {
            let g = command_strip_expected_geometry(role, state).unwrap();
            let rect = Rect::new(g.origin_x, g.origin_y, g.width, g.height);
            let token = localized_token_for_state(state);
            vrm.push((
                format!("{token}_{slot_label}.ap2"),
                solid_ap2(rect, localized_state_color(state)),
            ));
        }
    }
    // Auto adds shared states plus duplicate-geometry extra states that only
    // occur in this slot (ambiguous/unmapped without sample vocabulary).
    for state in command_strip_role_states("auto").unwrap() {
        let g = command_strip_expected_geometry("auto", state).unwrap();
        let rect = Rect::new(g.origin_x, g.origin_y, g.width, g.height);
        let token = localized_token_for_state(state);
        vrm.push((
            format!("{token}_枠辛.ap2"),
            solid_ap2(rect, localized_state_color(state)),
        ));
    }
    // Title click geometry is identical to stop click; without a role token
    // this must remain ambiguous rather than guessing a state family.
    let title_click = command_strip_expected_geometry("title", "click").unwrap();
    vrm.push((
        format!(
            "{}_枠壬.ap2",
            localized_token_for_state("click")
        ),
        solid_ap2(
            Rect::new(
                title_click.origin_x,
                title_click.origin_y,
                title_click.width,
                title_click.height,
            ),
            localized_state_color("click"),
        ),
    ));
    write_game(
        &dir,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
    let game = load_game(&dir);
    let (resolved, diagnostics) =
        resolve_command_strip_assets_for_game(&game, &SelectionPack::default());
    let codes = diag_codes(&diagnostics);
    assert!(
        codes.contains(&"selection.command_strip_tokens_discovered"),
        "{codes:?}"
    );
    assert!(
        !codes.contains(&"selection.command_strip_state_token_unmapped"),
        "{codes:?}"
    );
    let labels = |role: &str, state: &str| -> String {
        resolved
            .buttons
            .get(role)
            .and_then(|button| button.get(state))
            .map(|asset| asset.label().to_string())
            .unwrap_or_default()
    };
    for role in ["quick_load", "quick_save", "load", "save", "voice", "opacity", "likability"] {
        assert!(labels(role, "click").contains("押下"), "{role} click");
        assert!(labels(role, "range").contains("範囲"), "{role} range");
        assert!(labels(role, "target").contains("対象"), "{role} target");
        assert!(labels(role, "on").contains("通常明"), "{role} on");
        assert!(labels(role, "off").contains("通常暗"), "{role} off");
    }
    assert!(labels("auto", "click").contains("押下"));
    assert!(labels("auto", "on").contains("通常明"));
    assert!(labels("auto", "off").contains("通常暗"));
    // Duplicate-geometry auto extras and the single title/stop-family asset
    // resolve deterministically via geometry/palette instead of staying
    // unresolved.
    assert!(labels("auto", "on2").contains("追加甲"));
    assert!(labels("auto", "click2").contains("追加乙"));
    assert!(labels("title", "click").contains("押下"));
    assert!(labels("stop", "click").is_empty());
}

#[test]
fn r46_localized_command_strip_custom_geometry_classes_grouped_across_slots() {
    let tmp = TempDir::new("r46_command_custom_geom");
    let dir = tmp.path.join("game");
    let mut vrm = vec![(
        "custom_base.bmp".into(),
        solid_bmp(1280, 720, [10, 20, 30, 255]),
    )];
    let slots = [
        (0usize, "quick_load", "枠一"),
        (1, "quick_save", "枠二"),
        (2, "load", "枠三"),
        (3, "save", "枠四"),
        (6, "voice", "枠五"),
        (7, "opacity", "枠六"),
        (8, "likability", "枠七"),
    ];
    for (slot, _role, slot_label) in slots {
        let base = SELECTION_COMMAND_BUTTON_RECTS[slot];
        let click_w = base.width - 27;
        let states: [(&str, i32, i32, i32); 5] = [
            ("click", base.x + 7, 690, click_w),
            ("range", base.x + 9, 691, click_w - 6),
            ("target", base.x + 12, 694, click_w - 14),
            ("on", base.x + 16, 696, click_w - 30),
            ("off", base.x + 18, 697, click_w - 31),
        ];
        for (state, x, y, width) in states {
            let height = match state {
                "click" => 30,
                "range" => 29,
                "target" => 24,
                _ => 20,
            };
            let rect = Rect::new(x, y, width, height);
            vrm.push((
                format!("{}_{slot_label}.ap2", localized_token_for_state(state)),
                solid_ap2(rect, localized_state_color(state)),
            ));
        }
    }
    write_game(
        &dir,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
    let game = load_game(&dir);
    let (resolved, diagnostics) =
        resolve_command_strip_assets_for_game(&game, &SelectionPack::default());
    let labels = |role: &str, state: &str| -> String {
        resolved
            .buttons
            .get(role)
            .and_then(|button| button.get(state))
            .map(|asset| asset.label().to_string())
            .unwrap_or_default()
    };
    for (_slot, role, _) in slots {
        assert!(labels(role, "click").contains("押下"), "{role} click");
        assert!(labels(role, "range").contains("範囲"), "{role} range");
        assert!(labels(role, "target").contains("対象"), "{role} target");
        assert!(labels(role, "on").contains("通常明"), "{role} on");
        assert!(labels(role, "off").contains("通常暗"), "{role} off");
    }
    assert!(
        diag_codes(&diagnostics).contains(&"selection.command_strip_tokens_discovered"),
        "{:?}",
        diag_codes(&diagnostics)
    );
}

#[test]
fn r46_localized_command_strip_geometry_failure_uses_cleanroom_fallback() {
    let tmp = TempDir::new("r46_command_geometry_fail");
    let dir = tmp.path.join("game");
    let mut vrm = vec![(
        "commandfail_base.bmp".into(),
        solid_bmp(1280, 720, [10, 20, 30, 255]),
    )];
    let slot_labels = ["乙", "丙", "丁", "戊", "己", "庚", "辛", "壬", "癸", "子"];
    for (slot, role) in SELECTION_COMMAND_SLOT_ROLES.iter().enumerate() {
        let states = if *role == "title_stop" {
            &["on", "target", "click"][..]
        } else {
            command_strip_role_states(role).unwrap_or(&["on", "target", "click"])
        };
        for (state_index, state) in states.iter().enumerate() {
            // Localized tokens at non-D geometries (not the rects),
            // with no cross-slot shared token vocabulary (every token fragment
            // is slot-specific), so geometry grouping must fail.
            let rect = Rect::new(
                50 + slot as i32 * 110 + state_index as i32 * 4,
                691 + state_index as i32,
                60 + state_index as i32 * 6,
                22 + state_index as i32 * 2,
            );
            let slot_label = slot_labels[slot];
            let state_label = ["一", "二", "三", "四", "五", "六", "七", "八"][state_index];
            vrm.push((
                format!("{slot_label}{state_label}{slot_label}{slot_label}固有.ap2"),
                solid_ap2(rect, localized_state_color(state)),
            ));
        }
    }
    write_game(
        &dir,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
    let game = load_game(&dir);
    let (resolved, diagnostics) =
        resolve_command_strip_assets_for_game(&game, &SelectionPack::default());
    assert!(
        diagnostics
            .iter()
            .any(|diag| diag.code == "selection.command_strip_button_unresolved"),
        "{:?}",
        diag_codes(&diagnostics)
    );
    for role in SELECTION_COMMAND_BUTTON_ROLES {
        let button = resolved.buttons.get(role).unwrap();
        assert!(
            button.on.is_none()
                && button.off.is_none()
                && button.target.is_none()
                && button.click.is_none()
                && button.range.is_none()
                && button.play.is_none()
                && button.play_off.is_none()
                && button.on2.is_none()
                && button.click2.is_none(),
            "role {role} should stay unresolved on geometry failure: {:?}",
            resolved.buttons.get(role)
        );
    }

    // Screen still opens with clean-room command-strip fallback art/labels.
    let build = SelectionScreen::build(&game, SelectionPack::default());
    assert!(build.screen.is_some(), "{:?}", diag_codes(&build.diagnostics));
    let mut screen = build.screen.unwrap();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, &SelectionValues::default());
    let command_hits: Vec<_> = hits.iter().filter(|hit| hit.index >= 100).collect();
    assert_eq!(command_hits.len(), 10);
    assert!(command_hits.iter().all(|hit| hit.rect.x < 1241));
    let quick_load = SELECTION_COMMAND_BUTTON_RECTS[0];
    let pixel = {
        let offset = (((quick_load.y + 15) * frame.width + quick_load.x + 20) * 4) as usize;
        [
            frame.rgba[offset],
            frame.rgba[offset + 1],
            frame.rgba[offset + 2],
            frame.rgba[offset + 3],
        ]
    };
    assert_ne!(pixel, [10, 20, 30, 255], "fallback strip art should be visible");
}

// ---------------------------------------------------------------------------
// 6. Safer branch-background, paired-slot and time-overlay fallbacks

fn write_branch_bg_fixture(dir: &Path, bg_names: [&str; 4]) {
    let mut vrm = simple_selection_assets("sub_", 49, 55);
    for (slot, token) in [(0usize, "alpha"), (1, "beta"), (3, "gamma"), (4, "delta")] {
        for state in ["on", "lock", "target", "click"] {
            vrm.push((
                format!("sub_card{token}_{state}.ap2"),
                solid_ap2(SELECTION_CARD_RECTS[slot], [40, 80, 120, 255]),
            ));
        }
    }
    for (index, name) in bg_names.iter().enumerate() {
        vrm.push((
            name.to_string(),
            solid_ap2(FULLSCREEN_BASE, [20 + index as u8 * 25, 40, 70, 102]),
        ));
    }
    write_game(
        dir,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
}

#[test]
fn r46_branch_background_substring_affinity_and_unrelated_unresolved() {
    let tmp = TempDir::new("r46_bg");
    // Normalized substring affinity works when card/bg names lack separator-
    // delimited shared tokens ("cardalpha" vs "bgalpha" share "alpha").
    let dir_affinity = tmp.path.join("affinity");
    write_branch_bg_fixture(
        &dir_affinity,
        ["sub_bgdelta.ap2", "sub_bgbeta.ap2", "sub_bgalpha.ap2", "sub_bggamma.ap2"],
    );
    let build = build_default(&dir_affinity);
    for (page, token) in ["alpha", "beta", "gamma", "delta"].iter().enumerate() {
        assert_eq!(
            build.assets.branch_backgrounds[page]
                .as_ref()
                .map(|asset| asset.label()),
            Some(format!("sub_bg{token}.ap2").as_str())
        );
    }
    let codes = diag_codes(&build.diagnostics);
    assert!(codes.contains(&"selection.branch_background_order_unknown"));
    assert!(!codes.contains(&"selection.branch_backgrounds_unresolved"));

    // No distinctive shared token/substring -> unresolved, never arbitrary art.
    let dir_unrelated = tmp.path.join("unrelated");
    write_branch_bg_fixture(
        &dir_unrelated,
        ["sub_bg_x1.ap2", "sub_bg_x2.ap2", "sub_bg_x3.ap2", "sub_bg_x4.ap2"],
    );
    let unrelated = build_default(&dir_unrelated);
    assert!(unrelated.assets.branch_backgrounds.iter().all(Option::is_none));
    let codes = diag_codes(&unrelated.diagnostics);
    assert!(codes.contains(&"selection.branch_backgrounds_unresolved"), "{codes:?}");
    assert!(!codes.contains(&"selection.branch_background_order_unknown"));
}

fn write_paired_fixture(dir: &Path, first_stem: &str, second_stem: &str) {
    let mut vrm = simple_selection_assets("pair_", 49, 55);
    for (stem, color) in [(first_stem, [60, 90, 120, 255]), (second_stem, [90, 120, 60, 255])] {
        for state in ["on", "lock", "target", "click"] {
            vrm.push((
                format!("{stem}{state}.ap2"),
                solid_ap2(SELECTION_CARD_RECTS[6], color),
            ));
        }
    }
    write_game(
        dir,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
}

#[test]
fn r46_paired_slot_strict_prefix_versus_unrelated_and_reversed_modifier() {
    let tmp = TempDir::new("r46_paired");

    // Strict prefix extension still resolves, with the documented warning.
    let strict_dir = tmp.path.join("strict");
    write_paired_fixture(&strict_dir, "pair_mid_pre_", "pair_mid_");
    let strict = build_default(&strict_dir);
    assert_eq!(
        strict.assets.cards["bottom_middle_pre_unlock"].on.as_ref().map(|a| a.label()),
        Some("pair_mid_pre_on.ap2")
    );
    assert_eq!(
        strict.assets.cards["bottom_middle_unlocked"].on.as_ref().map(|a| a.label()),
        Some("pair_mid_on.ap2")
    );
    assert!(diag_codes(&strict.diagnostics).contains(&"selection.paired_slot_order_unknown"));

    // Unrelated stems and reversed modifier placement are both unresolved.
    for (name, first, second) in [
        ("unrelated", "pair_pairleft_", "pair_pairright_"),
        ("reversed", "pair_pre_mid_", "pair_mid_"),
    ] {
        let dir = tmp.path.join(name);
        write_paired_fixture(&dir, first, second);
        let build = build_default(&dir);
        for role in ["bottom_middle_pre_unlock", "bottom_middle_unlocked"] {
            let states = &build.assets.cards[role];
            assert!(states.on.is_none() && states.lock.is_none(), "{name}/{role}");
            assert!(states.target.is_none() && states.click.is_none(), "{name}/{role}");
        }
        let codes = diag_codes(&build.diagnostics);
        assert!(
            codes.contains(&"selection.paired_slot_order_unresolved"),
            "{name}: {codes:?}"
        );
        assert!(!codes.contains(&"selection.paired_slot_order_unknown"), "{name}: {codes:?}");
    }
}

fn write_time_fixture(dir: &Path, rects: &[Rect]) {
    let mut vrm = simple_selection_assets("tm_", 49, 55);
    for (index, rect) in rects.iter().enumerate() {
        vrm.push((
            format!("tm_time_{index}.ap2"),
            solid_ap2(*rect, [100 + index as u8 * 40, 80, 120, 255]),
        ));
    }
    write_game(
        dir,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
}

#[test]
fn r46_time_overlay_shape_mismatch_no_bogus_assignment() {
    let tmp = TempDir::new("r46_time");

    let three_dir = tmp.path.join("three");
    write_time_fixture(
        &three_dir,
        &[
            SELECTION_TIME_RECTS[2],
            SELECTION_TIME_RECTS[0],
            SELECTION_TIME_RECTS[1],
        ],
    );
    let three = build_default(&three_dir);
    // Fallback maps geometry-sorted rect order; fixture names are rect indices.
    for (role, asset_index) in [(0usize, 1usize), (1, 2), (2, 0)] {
        assert_eq!(
            three.assets.time_overlays[role].as_ref().map(|a| a.label()),
            Some(format!("tm_time_{asset_index}.ap2").as_str())
        );
    }
    assert!(diag_codes(&three.diagnostics).contains(&"selection.time_overlay_order_unknown"));

    for (name, rects) in [
        (
            "two_known",
            vec![SELECTION_TIME_RECTS[0], SELECTION_TIME_RECTS[1]],
        ),
        (
            "two_custom",
            vec![Rect::new(70, 20, 90, 40), Rect::new(180, 20, 90, 40)],
        ),
    ] {
        let dir = tmp.path.join(name);
        write_time_fixture(&dir, &rects);
        let build = build_default(&dir);
        assert!(
            build.assets.time_overlays.iter().all(Option::is_none),
            "{name} should not assign a bogus overlay"
        );
        let codes = diag_codes(&build.diagnostics);
        assert!(
            codes.contains(&"selection.time_overlay_geometry_unknown"),
            "{name}: {codes:?}"
        );
        assert_eq!(
            build
                .diagnostics
                .iter()
                .filter(|diag| diag.code == "selection.time_overlay_unresolved")
                .count(),
            3,
            "{name}"
        );
    }
}

// ---------------------------------------------------------------------------
// 6b. Alternate card state vocabulary and extra hit-check image stay unresolved

#[test]
fn r46_card_alternate_state_tokens_unresolved_without_pack_tokens() {
    let tmp = TempDir::new("r46_card_tokens");
    let dir = tmp.path.join("game");
    let mut vrm = simple_selection_assets("fam_", 49, 55);
    let rect = SELECTION_CARD_RECTS[0];
    for token in ["normal", "lockstate", "select", "pressed"] {
        vrm.push((
            format!("fam_alt_{token}.ap2"),
            solid_ap2(rect, [60, 90, 120, 255]),
        ));
    }
    // Extra hit-check image with an alternate token must not become a state.
    vrm.push((
        "fam_alt_normal_hitcheck.ap2".into(),
        solid_ap2(rect, [90, 60, 120, 255]),
    ));
    write_game(
        &dir,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
    let build = build_default(&dir);
    let top0 = &build.assets.cards["top_0"];
    assert!(
        top0.on.is_none() && top0.lock.is_none() && top0.target.is_none() && top0.click.is_none(),
        "alternate vocabulary must not be mapped as sample tokens (including 'normal' -> 'on')"
    );
    let codes = diag_codes(&build.diagnostics);
    assert!(codes.contains(&"selection.state_token_unmapped"), "{codes:?}");

    // Explicit pack state-token vocabulary maps the same generic stems.
    let pack = SelectionPack::from_value(&json!({
        "schema_version": 1,
        "assets": {
            "selection": {
                "family_prefix": "fam_",
                "base": "fam_base.bmp",
                "state_tokens": {
                    "on": "normal",
                    "lock": "lockstate",
                    "target": "select",
                    "click": "pressed"
                },
                "cards": {
                    "top_0": { "stem": "fam_alt_" }
                }
            }
        }
    }))
    .unwrap();
    let game = load_game(&dir);
    let resolved = SelectionScreen::build(&game, pack);
    assert!(resolved.screen.is_some(), "{:?}", diag_codes(&resolved.diagnostics));
    let top0 = &resolved.assets.cards["top_0"];
    assert_eq!(top0.on.as_ref().map(|a| a.label()), Some("fam_alt_normal.ap2"));
    assert_eq!(top0.lock.as_ref().map(|a| a.label()), Some("fam_alt_lockstate.ap2"));
    assert_eq!(top0.target.as_ref().map(|a| a.label()), Some("fam_alt_select.ap2"));
    assert_eq!(top0.click.as_ref().map(|a| a.label()), Some("fam_alt_pressed.ap2"));
}

// ---------------------------------------------------------------------------
// 7. Pack-less icons stay hidden/neutral; arbitrary-size icons stay unresolved

#[test]
fn r46_icons_hidden_without_pack_roles_and_arbitrary_sizes_unassigned() {
    let tmp = TempDir::new("r46_icons");
    let dir = tmp.path.join("game");
    let mut vrm = simple_selection_assets("ico_", 49, 55);
    for (letter, index) in ["a", "b", "c", "d"].iter().zip(0..4u8) {
        vrm.push((
            format!("ico_icon_{letter}.ap"),
            solid_ap(48, 48, [200, 80 + index * 40, 120, 255]),
        ));
    }
    write_game(
        &dir,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
    let build = build_default(&dir);
    assert!(build.screen.is_some(), "{:?}", diag_codes(&build.diagnostics));
    assert!(!build.assets.icon_roles_explicit);
    let game = load_game(&dir);
    let mut screen = build.screen.unwrap();
    let mut values = SelectionValues::default();
    values.branch_main_event = [0; 4];
    values.branch_char_event = [0; 4];
    values.bottom_left = 0;
    values.bottom_right = 1;
    values.explore = 0;
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&game, &mut frame, &values);
    let pixel = |x: i32, y: i32| -> [u8; 4] {
        let offset = ((y * frame.width + x) * 4) as usize;
        [
            frame.rgba[offset],
            frame.rgba[offset + 1],
            frame.rgba[offset + 2],
            frame.rgba[offset + 3],
        ]
    };
    // Pack-less archive-order fallback roles must not be drawn as semantic art.
    assert_eq!(pixel(202, 421), [12, 24, 36, 255]);
    assert_eq!(pixel(389, 589), [12, 24, 36, 255]);

    // Arbitrary-size legacy AP icon set is not assigned to 48x48 roles.
    let alt_dir = tmp.path.join("arbitrary_size");
    let mut vrm = simple_selection_assets("big_", 49, 55);
    for (letter, index) in ["a", "b", "c", "d"].iter().zip(0..4u8) {
        vrm.push((
            format!("big_icon_{letter}.ap"),
            solid_ap(70, 73, [200, 80 + index * 40, 120, 255]),
        ));
    }
    write_game(
        &alt_dir,
        &[("main.scr", build_script(&[simple_end()], 3, Some(vec![]), &[], b""))],
        vrm,
    );
    let alt = build_default(&alt_dir);
    assert!(alt.assets.main_icons.is_empty());
    assert!(alt.assets.branch_icons.is_empty());
    let codes = diag_codes(&alt.diagnostics);
    assert!(codes.contains(&"selection.icons_size_unknown"), "{codes:?}");
    assert!(codes.contains(&"selection.main_icon_unresolved"), "{codes:?}");
    assert!(!codes.contains(&"selection.icons_order_unknown"), "{codes:?}");
}

// ---------------------------------------------------------------------------
// 8. Runtime/CLI advisory exposure remains serializable and bound to pack rules

#[test]
fn r46_advisory_json_shape_exposes_candidates_separately_from_roles() {
    let advisory = SelectionAdvisory {
        program_driver_scripts: vec!["main.scr".into()],
        candidate_variable_indices: vec![69, 70],
        result_branch_constants: vec![0, 1],
        role_binding_applied: false,
        last_n_suffix_heuristic_applied: false,
        notes: vec!["advisory only".into()],
    };
    let json = advisory.to_json();
    assert_eq!(json["program_driver_scripts"], json!(["main.scr"]));
    assert_eq!(json["candidate_variable_indices"], json!([69, 70]));
    assert_eq!(json["result_branch_constants"], json!([0, 1]));
    assert_eq!(json["role_binding_applied"], json!(false));
    assert_eq!(json["last_n_suffix_heuristic_applied"], json!(false));
    assert_eq!(json["notes"], json!(["advisory only"]));
}
