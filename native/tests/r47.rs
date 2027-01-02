#[path = "common/mod.rs"]
mod common;

use std::path::Path;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use kaguya_native::selection::{
    SELECTION_COMMAND_BUTTON_RECTS, SELECTION_COMMAND_SLOT_ROLES, SelectionPack,
    SelectionScreen, SelectionValues, resolve_command_strip_assets_for_game,
};
use kaguya_native::ui::Rect;
use kaguya_native::ui_labels::{
    command_strip_expected_geometry, command_strip_role_states,
};

const BASE: [u8; 4] = [10, 20, 30, 255];
const UNDERLAY: [u8; 4] = [40, 50, 60, 255];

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

fn write_game(dir: &Path, vrm: Vec<(String, Vec<u8>)>) {
    let mut assets = vec![AssetSpec::new(
        "scr",
        "main.scr",
        &build_script(&[instruction(0x04, b"")], 3, Some(vec![]), &[], b""),
    )];
    for (name, bytes) in &vrm {
        assets.push(AssetSpec::new("vrm", name, bytes));
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(dir, &params, &MessageBuilder::default(), &assets);
}

fn load_game(dir: &Path) -> Game {
    Game::load_with_options(dir, None, Some("D")).expect("load synthetic game")
}

fn diag_codes(diags: &[kaguya_native::binary::Diagnostic]) -> Vec<&str> {
    diags.iter().map(|diag| diag.code.as_str()).collect()
}

fn base_vrm() -> Vec<(String, Vec<u8>)> {
    vec![
        (
            "cmd_base.bmp".into(),
            solid_bmp(1280, 720, BASE),
        ),
        (
            "cmd_underlay.ap2".into(),
            solid_ap2(Rect::new(0, 690, 1280, 30), UNDERLAY),
        ),
    ]
}

fn role_mark(role: &str) -> &'static str {
    match role {
        "quick_load" => "一",
        "quick_save" => "二",
        "load" => "三",
        "save" => "四",
        "auto" => "五",
        "skip" => "六",
        "voice" => "七",
        "opacity" => "八",
        "likability" => "九",
        "title" => "十",
        "stop" => "丁",
        "hide" => "万",
        other => panic!("unexpected role {other}"),
    }
}

fn state_mark(state: &str) -> &'static str {
    match state {
        "on" => "明",
        "off" => "暗",
        "target" => "対",
        "click" => "押",
        "range" => "範",
        "play" => "再",
        "play_off" => "止",
        "on2" => "乙",
        "click2" => "丙",
        other => panic!("unexpected state {other}"),
    }
}

fn ambiguous_tag_for(role: &str, state: &str) -> bool {
    matches!(state, "on" | "off")
        && matches!(
            role,
            "quick_load"
                | "quick_save"
                | "auto"
                | "skip"
                | "voice"
                | "opacity"
                | "likability"
                | "title"
                | "stop"
                | "hide"
        )
}

fn localized_asset_name(role: &str, state: &str) -> String {
    let tag = if ambiguous_tag_for(role, state) {
        "切替_"
    } else {
        ""
    };
    format!(
        "共通見出し_{tag}{}{}.ap2",
        role_mark(role),
        state_mark(state)
    )
}

fn palette_for(role: &str, state: &str) -> [u8; 4] {
    match state {
        "range" => [255, 255, 255, 255],
        "on" if role == "hide" => [213, 214, 216, 255],
        "off" if role == "hide" => [118, 120, 122, 255],
        "on" => [228, 231, 232, 255],
        "off" => [120, 122, 123, 255],
        "target" => [152, 223, 255, 255],
        "click" => [255, 255, 255, 255],
        "play" | "on2" | "click2" => [200, 235, 255, 255],
        "play_off" => [112, 107, 106, 255],
        _ => [180, 180, 180, 255],
    }
}

fn localized_command_vrm() -> Vec<(String, Vec<u8>)> {
    let mut vrm = base_vrm();
    for role in [
        "quick_load",
        "quick_save",
        "load",
        "save",
        "auto",
        "skip",
        "voice",
        "opacity",
        "likability",
        "title",
        "stop",
        "hide",
    ] {
        for state in command_strip_role_states(role).unwrap() {
            let g = command_strip_expected_geometry(role, state).unwrap();
            let rect = Rect::new(g.origin_x, g.origin_y, g.width, g.height);
            vrm.push((
                localized_asset_name(role, state),
                solid_ap2(rect, palette_for(role, state)),
            ));
        }
    }
    vrm
}

fn app_for(dir: &Path, save_dir: &Path) -> InteractiveApp {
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
            config_enabled: false,
            ui_pack: None,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.command_strip_active = true;
    app.waiting_text = true;
    app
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
fn r47_localized_ambiguous_tokens_exact_geometry_palette_and_app_draw() {
    let tmp = TempDir::new("r47_command_localized");
    let dir = tmp.path.join("game");
    write_game(&dir, localized_command_vrm());
    let game = load_game(&dir);

    let (resolved, diagnostics) =
        resolve_command_strip_assets_for_game(&game, &SelectionPack::default());
    let codes = diag_codes(&diagnostics);
    assert!(
        codes.contains(&"selection.command_strip_token_ambiguous"),
        "expected ambiguous localized token grouping diagnostic: {codes:?}"
    );
    assert!(
        !codes.contains(&"selection.command_strip_button_unresolved"),
        "exact geometry/palette must not leave roles unresolved: {codes:?}"
    );
    assert!(
        !codes.contains(&"selection.command_strip_state_token_unmapped"),
        "resolved exact geometry must not emit unmapped warnings: {codes:?}"
    );

    let label = |role: &str, state: &str| -> String {
        resolved
            .buttons
            .get(role)
            .and_then(|button| button.get(state))
            .map(|asset| asset.label().to_string())
            .unwrap_or_default()
    };
    for role in [
        "quick_load",
        "quick_save",
        "load",
        "save",
        "auto",
        "skip",
        "voice",
        "opacity",
        "likability",
        "title",
        "stop",
        "hide",
    ] {
        for state in command_strip_role_states(role).unwrap() {
            let expected = localized_asset_name(role, state);
            assert_eq!(
                label(role, state),
                expected,
                "{role}/{state} should resolve deterministically via geometry/palette"
            );
        }
    }
    // Explicitly cover hide, on/target/click/range and extra variants.
    assert_eq!(label("hide", "on"), localized_asset_name("hide", "on"));
    assert_eq!(label("hide", "target"), localized_asset_name("hide", "target"));
    assert_eq!(label("hide", "click"), localized_asset_name("hide", "click"));
    assert_eq!(label("hide", "range"), localized_asset_name("hide", "range"));
    assert_eq!(label("auto", "play"), localized_asset_name("auto", "play"));
    assert_eq!(label("auto", "on2"), localized_asset_name("auto", "on2"));
    assert_eq!(label("auto", "click2"), localized_asset_name("auto", "click2"));
    assert_eq!(label("skip", "play"), localized_asset_name("skip", "play"));
    assert_eq!(
        label("skip", "play_off"),
        localized_asset_name("skip", "play_off")
    );
    assert_eq!(label("title", "click"), localized_asset_name("title", "click"));
    assert_eq!(label("stop", "click"), localized_asset_name("stop", "click"));
    assert_ne!(label("title", "click"), label("stop", "click"));

    // Status-13 selection strip stays 10 command slots with no hide art.
    let build = SelectionScreen::build(&game, SelectionPack::default());
    assert!(build.screen.is_some(), "{:?}", diag_codes(&build.diagnostics));
    let mut screen = build.screen.unwrap();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, &SelectionValues::default());
    let command_hits: Vec<_> = hits.iter().filter(|hit| hit.index >= 100).collect();
    assert_eq!(command_hits.len(), 10);
    assert!(command_hits.iter().all(|hit| hit.rect.x < 1241));
    assert_eq!(
        SELECTION_COMMAND_SLOT_ROLES.len(),
        10,
        "selection strip slot roles exclude hide"
    );
    let hide_on = command_strip_expected_geometry("hide", "on").unwrap();
    let hide_pixel = frame_pixel(
        &frame,
        hide_on.origin_x + hide_on.width / 2,
        hide_on.origin_y + hide_on.height / 2,
    );
    assert_ne!(hide_pixel, palette_for("hide", "on"));
    assert_ne!(hide_pixel, palette_for("hide", "target"));

    // In-game app draws original AP-2 art (not fallback boxes), including hide.
    let mut app = app_for(&dir, &tmp.path.join("saves"));
    let frame = app.render_frame().unwrap().0;
    assert_eq!(app.last_command_strip_hits.len(), 11);
    let quick_on = command_strip_expected_geometry("quick_load", "on").unwrap();
    assert_eq!(
        frame_pixel(
            &frame,
            quick_on.origin_x + quick_on.width / 2,
            quick_on.origin_y + quick_on.height / 2,
        ),
        palette_for("quick_load", "on")
    );
    let skip_off = command_strip_expected_geometry("skip", "off").unwrap();
    assert_eq!(
        frame_pixel(
            &frame,
            skip_off.origin_x + skip_off.width / 2,
            skip_off.origin_y + skip_off.height / 2,
        ),
        palette_for("skip", "off")
    );
    assert_eq!(
        frame_pixel(
            &frame,
            hide_on.origin_x + hide_on.width / 2,
            hide_on.origin_y + hide_on.height / 2,
        ),
        palette_for("hide", "on")
    );
    let placeholder = [16, 20, 28, 205];
    assert_ne!(
        frame_pixel(&frame, quick_on.origin_x + 1, quick_on.origin_y + 1),
        placeholder
    );
    // Hover draws the resolved target asset.
    app.command_strip.hover(Some(0));
    let frame_hover = app.render_frame().unwrap().0;
    let quick_target = command_strip_expected_geometry("quick_load", "target").unwrap();
    assert_eq!(
        frame_pixel(
            &frame_hover,
            quick_target.origin_x + quick_target.width / 2,
            quick_target.origin_y + quick_target.height / 2,
        ),
        palette_for("quick_load", "target")
    );
    app.close();
}

#[test]
fn r47_general_geometry_class_fallback_without_tokens() {
    let tmp = TempDir::new("r47_command_geometry_classes");
    let dir = tmp.path.join("game");
    let mut vrm = base_vrm();
    let slots = [
        (0usize, "quick_load"),
        (1, "quick_save"),
        (2, "load"),
        (3, "save"),
        (6, "voice"),
        (7, "opacity"),
        (8, "likability"),
    ];
    for (slot, role) in slots {
        let base = SELECTION_COMMAND_BUTTON_RECTS[slot];
        let click_w = base.width - 27;
        let states: [(&str, Rect); 5] = [
            ("click", Rect::new(base.x + 7, 690, click_w, 30)),
            ("range", Rect::new(base.x + 9, 691, click_w - 6, 29)),
            ("target", Rect::new(base.x + 12, 694, click_w - 14, 24)),
            ("on", Rect::new(base.x + 16, 696, click_w - 30, 20)),
            ("off", Rect::new(base.x + 18, 697, click_w - 31, 20)),
        ];
        for (state, rect) in states {
            // No cross-slot shared token, only local geometry classes + palette.
            vrm.push((
                format!("固有{}{}.ap2", role_mark(role), state_mark(state)),
                solid_ap2(rect, palette_for(role, state)),
            ));
        }
    }
    write_game(&dir, vrm);
    let game = load_game(&dir);
    let (resolved, diagnostics) =
        resolve_command_strip_assets_for_game(&game, &SelectionPack::default());
    let codes = diag_codes(&diagnostics);
    assert!(
        !codes.contains(&"selection.command_strip_state_token_unmapped"),
        "{codes:?}"
    );
    for (slot, role) in slots {
        for state in ["on", "off", "target", "click", "range"] {
            let expected = format!("固有{}{}.ap2", role_mark(role), state_mark(state));
            let actual = resolved
                .buttons
                .get(role)
                .and_then(|button| button.get(state))
                .map(|asset| asset.label().to_string())
                .unwrap_or_default();
            assert_eq!(actual, expected, "slot {slot} {role}/{state}");
        }
    }
}
