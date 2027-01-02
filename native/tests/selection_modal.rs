//! Selection modal tests: script call, grouped controls, branch pages, results,
//! saving and loading, title data fallback, screen music, menu and function
//! keys, using synthetic clean-room data only.

#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::audio::ChannelKey;
use kaguya_native::binary::Diagnostic;
use kaguya_native::game::Game;
use kaguya_native::original_save::{
    ORIGINAL_BMP_HEIGHT, ORIGINAL_BMP_WIDTH, ORIGINAL_SAVE_VARIABLE_COUNT, OriginalSaveDat,
    encode_original_save_dat, parse_original_bmp, parse_original_save_dat,
};
use kaguya_native::persistence::{EnvSettings, SlotFamily};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_A, SDLK_BACKSPACE, SDLK_DOWN,
    SDLK_ESCAPE, SDLK_F5, SDLK_F6, SDLK_F7, SDLK_F8, SDLK_F9, SDLK_F10, SDLK_LCTRL, SDLK_LEFT, SDLK_RETURN, SDLK_RIGHT, SDLK_S, SDLK_TAB, Sdl,
    SyntheticSDL3,
};
use kaguya_native::selection::*;
use kaguya_native::title::TitlePack;
use kaguya_native::ui::{FULLSCREEN_BASE, Rect};
use kaguya_native::ui_labels::command_strip_expected_geometry;
use kaguya_native::ui_pack::UiPack;
use serde_json::{Value, json};

const BASE_COLOR: [u8; 4] = [12, 24, 36, 255];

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

fn solid_ap(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    build_ap(w, h, &solid_rows(w, h, color), 24, b"")
}

fn solid_bmp(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    build_bmp(
        w as i32,
        h as i32,
        &solid_rows(w, h, color),
        24,
        false,
        None,
        0,
        b"",
    )
}

fn card_color(role: usize, state: &str) -> [u8; 4] {
    let state_offset = match state {
        "on" => 0u8,
        "lock" => 1,
        "target" => 2,
        "click" => 3,
        _ => 4,
    };
    [
        45u8.wrapping_add(role as u8 * 13).wrapping_add(state_offset * 5),
        60u8.wrapping_add(state_offset * 35),
        80u8.wrapping_add(role as u8 * 3),
        255,
    ]
}

fn branch_bg_color(page: usize) -> [u8; 4] {
    [20 + page as u8 * 40, 40 + page as u8 * 15, 70 + page as u8 * 25, 102]
}

fn branch_button_color(index: usize, state: &str) -> [u8; 4] {
    let state_offset = match state {
        "on" => 0u8,
        "target" => 1,
        "click" => 2,
        _ => 3,
    };
    [
        90u8.wrapping_add(index as u8 * 30).wrapping_add(state_offset * 8),
        100u8.wrapping_add(state_offset * 40),
        140u8.wrapping_add(index as u8 * 10),
        255,
    ]
}

fn time_color(index: usize) -> [u8; 4] {
    match index {
        0 => [200, 40, 40, 255],
        1 => [40, 200, 40, 255],
        _ => [40, 40, 200, 255],
    }
}

fn digit_color(digit: usize) -> [u8; 4] {
    [30 + digit as u8 * 20, 50 + digit as u8 * 5, 210 - digit as u8 * 12, 255]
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
        4 => &["on", "off", "target", "click", "on2", "click2"],
        5 => &["on", "off", "target", "click", "play_off"],
        _ => &["on", "off", "target", "click"],
    }
}

fn command_color(slot: usize, state: &str) -> [u8; 4] {
    let offset = match state {
        "on" => 0u8,
        "off" => 1,
        "target" => 2,
        "click" => 3,
        "on2" => 4,
        "click2" => 5,
        _ => 6,
    };
    [
        20u8.wrapping_add(slot as u8 * 17).wrapping_add(offset * 3),
        35u8.wrapping_add(offset * 25),
        60u8.wrapping_add(slot as u8 * 4),
        255,
    ]
}

fn write_fixture_game(dir: &Path, version: (u8, u8), script: &[u8]) {
    write_fixture_game_with_messages(dir, version, script, &MessageBuilder::default());
}

fn write_fixture_game_with_messages(
    dir: &Path,
    version: (u8, u8),
    script: &[u8],
    message: &MessageBuilder,
) {
    write_fixture_game_with_sounds(dir, version, script, message, &[]);
}

/// Sounds are named "stem.archive" and follow the ten script entries of the
/// Files table.
fn write_fixture_game_with_sounds(
    dir: &Path,
    version: (u8, u8),
    script: &[u8],
    message: &MessageBuilder,
    sounds: &[&str],
) {
    let mut assets: Vec<AssetSpec> = Vec::new();
    assets.push(AssetSpec::new("scr", "main.scr", script));
    assets.push(AssetSpec::new("vrm", "fam_base.bmp", &solid_bmp(1280, 720, BASE_COLOR)));
    assets.push(AssetSpec::new(
        "vrm",
        "fam_underlay.ap2",
        &solid_ap2(SELECTION_COMMAND_UNDERLAY_RECT, [40, 50, 60, 166]),
    ));
    for page in 0..4usize {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("fam_bg_{page}.ap2"),
            &solid_ap2(FULLSCREEN_BASE, branch_bg_color(page)),
        ));
    }
    let cards: [(&str, Rect, usize); 11] = [
        ("fam_c0_", SELECTION_CARD_RECTS[0], 0),
        ("fam_c1_", SELECTION_CARD_RECTS[1], 1),
        ("fam_c2_", SELECTION_CARD_RECTS[2], 2),
        ("fam_c3_", SELECTION_CARD_RECTS[3], 3),
        ("fam_c4_", SELECTION_CARD_RECTS[4], 4),
        ("fam_c5_", SELECTION_CARD_RECTS[5], 5),
        ("fam_mid_pre_", SELECTION_CARD_RECTS[6], 6),
        ("fam_mid_", SELECTION_CARD_RECTS[6], 7),
        ("fam_c8_", SELECTION_CARD_RECTS[8], 8),
        ("fam_c9_", SELECTION_CARD_RECTS[9], 9),
        ("fam_c10_", SELECTION_CARD_RECTS[10], 10),
    ];
    for (stem, rect, role) in cards {
        for state in ["on", "lock", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{stem}{state}.ap2"),
                &solid_ap2(rect, card_color(role, state)),
            ));
        }
    }
    for (index, (stem, rect)) in [
        ("fam_binfo_", SELECTION_BRANCH_BUTTON_RECTS[0]),
        ("fam_bmeet_", SELECTION_BRANCH_BUTTON_RECTS[1]),
        ("fam_bclose_", SELECTION_BRANCH_BUTTON_RECTS[2]),
    ]
    .into_iter()
    .enumerate()
    {
        for state in ["on", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{stem}{state}.ap2"),
                &solid_ap2(rect, branch_button_color(index, state)),
            ));
        }
    }
    for index in 0..3usize {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("fam_time_{index}.ap2"),
            &solid_ap2(SELECTION_TIME_RECTS[index], time_color(index)),
        ));
    }
    for digit in 0..10usize {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("fam_{digit}.ap"),
            &solid_ap(49, 55, digit_color(digit)),
        ));
    }
    for letter in ["a", "b", "c", "d"] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("fam_icon_{letter}.ap"),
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
                &format!("cmd_{role}_{state}.ap2"),
                &solid_ap2(
                    Rect::new(g.origin_x, g.origin_y, g.width, g.height),
                    command_color(slot, state),
                ),
            ));
        }
    }
    let mut params = ParamsSpec::new(version);
    params.screen = (1280, 720);
    for _ in 0..10 {
        params.file_table.push(FileSpec::Plain("main.scr".into()));
    }
    for name in sounds {
        params.file_table.push(FileSpec::Plain((*name).into()));
        let (stem, archive) = name.split_once('.').unwrap();
        assets.push(AssetSpec::new(archive, &format!("{stem}.ogg"), &ramp_wav()));
    }
    if !sounds.is_empty() {
        assets.push(AssetSpec::new("voice", "v.ogg", &ramp_wav()));
    }
    write_game_dir(dir, &params, message, &assets);
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn copy_var(dest: i32, source: i32) -> Vec<u8> {
    let mut payload = vec![0x20u8, 0u8];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(source));
    instruction(0x01, &payload)
}

fn program_call(flags: u8, id: u16) -> Vec<u8> {
    instruction(0x14, &concat(&[vec![flags], u16le(id)]))
}

fn save_title(title: &str) -> Vec<u8> {
    let raw = cp932(title);
    instruction(0x15, &concat(&[vec![raw.len() as u8], raw]))
}

fn main_script() -> Vec<u8> {
    build_script(
        &[
            instruction(0x19, &u32le(0)),
            save_title("ABC"),
            set_inst(12, 99),
            program_call(1, 14),
            copy_var(700, 12),
            set_inst(701, 1),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[],
        b"",
    )
}

fn plain_call_script(version: (u8, u8)) -> Vec<u8> {
    let minor = if version >= (5, 8) { 3 } else { 2 };
    build_script(
        &[
            set_inst(12, 55),
            instruction(0x14, &concat(&[vec![1], u16le(14)])),
            set_inst(702, 7),
            instruction(0x04, b""),
        ],
        minor,
        None,
        &[],
        b"",
    )
}

fn explicit_pack_value() -> Value {
    json!({
        "schema_version": 1,
        "engine_family": "synthetic-clean-room",
        "variables": {
            "result": { "index": 12, "name": "call_result" },
            "time": { "index": 45, "name": "time" },
            "date": { "index": 43, "name": "date" },
            "appearance_flag": 64,
            "branch_cards": [
                { "char_event_type": 56, "main_event_type": 57 },
                { "char_event_type": 58, "main_event_type": 59 },
                { "char_event_type": 60, "main_event_type": 61 },
                { "char_event_type": 62, "main_event_type": 63 }
            ],
            "extra_card_event_type": 65,
            "direct_card_event_types": {
                "bottom_left": 66,
                "bottom_middle_pair": 67,
                "bottom_right": 68
            },
            "explore_event_type": 69
        },
        "assets": {
            "selection": {
                "family_prefix": "fam_",
                "base": "fam_base.bmp",
                "branch_backgrounds": [
                    "fam_bg_0.ap2", "fam_bg_1.ap2", "fam_bg_2.ap2", "fam_bg_3.ap2"
                ],
                "time_overlays": ["fam_time_0.ap2", "fam_time_1.ap2", "fam_time_2.ap2"],
                "date_digits": [
                    "fam_0.ap", "fam_1.ap", "fam_2.ap", "fam_3.ap", "fam_4.ap",
                    "fam_5.ap", "fam_6.ap", "fam_7.ap", "fam_8.ap", "fam_9.ap"
                ],
                "main_icons": {
                    "event_occurrence": "fam_icon_a.ap",
                    "normal_event": "fam_icon_b.ap",
                    "h_event": "fam_icon_c.ap",
                    "individual_route": "fam_icon_d.ap"
                }
            }
        }
    })
}

fn image_cache_path(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path.join(name);
    write_fixture_game(&dir, (5, 8), &main_script());
    dir
}

fn runtime_for(dir: &Path, version: (u8, u8), script_spec: &str) -> HeadlessRuntime {
    let profile = if version >= (5, 8) { Some("D") } else { Some("A") };
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some(script_spec.into()),
            build_profile: profile.map(str::to_string),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn app_for(
    dir: &Path,
    save_dir: &Path,
    pack: Option<Value>,
    banner: Option<[u8; 32]>,
    version: (u8, u8),
) -> InteractiveApp {
    let runtime = runtime_for(dir, version, "9");
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            selection_pack: pack.map(|value| SelectionPack::from_value(&value).unwrap()),
            original_save_banner: banner,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn open_modal(app: &mut InteractiveApp) {
    for _ in 0..16 {
        if app.selection_active() {
            return;
        }
        app.logic_tick();
    }
    panic!("selection modal did not open");
}

fn click_rect(app: &mut InteractiveApp, rect: Rect) {
    let x = (rect.x + rect.width / 2) as f32;
    let y = (rect.y + rect.height / 2) as f32;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        x,
        y,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        x,
        y,
        None,
    ));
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

fn diagnostic_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn set_availability_disabled(app: &mut InteractiveApp) {
    for (index, value) in [
        (56, -1),
        (57, -1),
        (58, -1),
        (59, -1),
        (60, -1),
        (61, -1),
        (62, -1),
        (63, -1),
        (64, 0),
        (65, -1),
        (66, -1),
        (67, -1),
        (68, -1),
        (69, -1),
    ] {
        app.runtime.vm.vars.set(index, value).unwrap();
    }
}

fn set_var(app: &mut InteractiveApp, index: i32, value: i32) {
    app.runtime
        .vm
        .vars
        .set(i64::from(index), i64::from(value))
        .unwrap();
}

fn click_branch_option(app: &mut InteractiveApp, role: &str) {
    let rect = match role {
        "upper" => SELECTION_BRANCH_BUTTON_RECTS[0],
        "lower" => SELECTION_BRANCH_BUTTON_RECTS[1],
        "close" => SELECTION_BRANCH_BUTTON_RECTS[2],
        _ => panic!("unknown branch role"),
    };
    click_rect(app, rect);
}

fn narrative_modal_script() -> Vec<u8> {
    // v5.8 fixture params use three first-bank and three second-bank words.
    let words = [0i32, 0, -1, -1, -1, -1, -1, -1, -1, -1, 1];
    let text_payload: Vec<u8> = words.iter().flat_map(|value| i32le(*value)).collect();
    build_script(
        &[
            instruction(0x07, &text_payload),
            set_inst(12, 99),
            program_call(1, 14),
            copy_var(700, 12),
            set_inst(701, 1),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn narrative_message() -> MessageBuilder {
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Previous narrative line")];
    message.commands = vec![(0, vec![0])];
    message
}

fn slot_json(path: &Path) -> Value {
    serde_json::from_str(&fs::read_to_string(path).unwrap()).unwrap()
}

fn write_slot_json(path: &Path, value: &Value) {
    fs::write(path, serde_json::to_string_pretty(value).unwrap()).unwrap();
}

// ---------------------------------------------------------------------------
// Script flags, older title and invalid program id

#[test]
fn program_call_flags_pause_older_fallback_and_invalid_id() {
    let tmp = TempDir::new("selection_c01");
    let dir = tmp.path.join("game");
    write_fixture_game(&dir, (5, 8), &plain_call_script((5, 8)));
    let save_dir = tmp.path.join("save");
    let mut app = app_for(&dir, &save_dir, Some(explicit_pack_value()), None, (5, 8));
    assert!(app.logic_tick());
    assert!(app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 55);
    let steps = app.runtime.steps;
    assert!(!app.logic_tick());
    assert!(!app.logic_tick());
    assert_eq!(app.runtime.steps, steps, "script must stay paused while modal open");
    app.close();

    // Flag 0x02: the id field names a variable holding program id 14.
    let var_call = build_script(
        &[
            set_inst(90, 14),
            instruction(0x14, &concat(&[vec![2], u16le(90)])),
            set_inst(702, 1),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[],
        b"",
    );
    let dir_var = tmp.path.join("game_var");
    write_fixture_game(&dir_var, (5, 8), &var_call);
    let mut app_var = app_for(
        &dir_var,
        &tmp.path.join("save_var"),
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(app_var.logic_tick());
    assert!(app_var.selection_active());
    app_var.close();

    // Invalid program id is a script error.
    let bad = build_script(
        &[program_call(1, 99), instruction(0x04, b"")],
        3,
        None,
        &[],
        b"",
    );
    let dir_bad = tmp.path.join("game_bad");
    write_fixture_game(&dir_bad, (5, 8), &bad);
    let mut runtime = runtime_for(&dir_bad, (5, 8), "9");
    let result = runtime.run(8, None).unwrap();
    assert!(result
        .error
        .as_deref()
        .unwrap_or("")
        .contains("invalid or unsupported program id"));
    assert!(runtime
        .vm
        .diagnostics
        .iter()
        .any(|d| d.code == "vm.program_invalid_id"));

    // Older title (params v05.7) calling id 14 reports and continues without a modal.
    let dir_old = tmp.path.join("game_old");
    write_fixture_game(&dir_old, (5, 7), &plain_call_script((5, 7)));
    let mut old_app = app_for(
        &dir_old,
        &tmp.path.join("save_old"),
        None,
        None,
        (5, 7),
    );
    assert!(old_app.logic_tick());
    assert!(!old_app.selection_active());
    assert_eq!(old_app.runtime.vm.vars.get(702).unwrap(), 7);
    assert!(diagnostic_codes(old_app.runtime.diagnostics())
        .contains(&"runtime.selection_older_title_unsupported"));
    old_app.close();
}

// ---------------------------------------------------------------------------
// availability, branch pages, icons, B2 art, results

#[test]
fn grouped_controls_branch_pages_icons_and_results() {
    let tmp = TempDir::new("selection_c02");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");

    let mut app = app_for(&dir, &save_dir, Some(explicit_pack_value()), None, (5, 8));
    open_modal(&mut app);
    set_availability_disabled(&mut app);

    // T1 c=-1, m=-1 locked, click does not finish/open.
    app.present_frame().unwrap();
    let frame = app.last_frame.clone().unwrap();
    assert_eq!(
        frame_pixel(&frame, SELECTION_CARD_RECTS[0].x + 30, SELECTION_CARD_RECTS[0].y + 30),
        card_color(0, "lock")
    );
    click_rect(&mut app, SELECTION_CARD_RECTS[0]);
    assert!(app.selection_active());
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), None);
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);

    // T1 c=-1, m=0 enabled; page0 upper only; normal icon at (848,208).
    set_var(&mut app, 57, 0);
    app.selection_screen.as_mut().unwrap().set_hover(None);
    app.present_frame().unwrap();
    let frame = app.last_frame.clone().unwrap();
    assert_eq!(
        frame_pixel(&frame, SELECTION_CARD_RECTS[0].x + 30, SELECTION_CARD_RECTS[0].y + 30),
        card_color(0, "on")
    );
    click_rect(&mut app, SELECTION_CARD_RECTS[0]);
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), Some(0));
    app.present_frame().unwrap();
    let frame = app.last_frame.clone().unwrap();
    assert_eq!(
        frame_pixel(&frame, 848 + 5, 208 + 5),
        icon_color("b"),
        "normal-event icon at (848,208)"
    );
    assert!(app
        .last_selection_hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_BRANCH_INFO));
    assert!(!app
        .last_selection_hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_BRANCH_MEETING));
    // close on T5 page returns to main with result unchanged.
    click_branch_option(&mut app, "close");
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), None);
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);

    // T4 c=-2,m=-2 locked; c=-2,m=0 enabled and both page buttons.
    set_var(&mut app, 60, -2);
    set_var(&mut app, 61, -2);
    click_rect(&mut app, SELECTION_CARD_RECTS[3]);
    assert!(app.selection_active());
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), None);
    set_var(&mut app, 61, 0);
    click_rect(&mut app, SELECTION_CARD_RECTS[3]);
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), Some(2));
    app.present_frame().unwrap();
    assert!(app
        .last_selection_hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_BRANCH_INFO));
    assert!(app
        .last_selection_hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_BRANCH_MEETING));
    click_branch_option(&mut app, "close");
    app.close();

    // T2 c=2,m=-1 lower only, individual-route icon at (848,369).
    let mut app2 = app_for(
        &dir,
        &tmp.path.join("save2"),
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    open_modal(&mut app2);
    set_availability_disabled(&mut app2);
    set_var(&mut app2, 58, 2);
    set_var(&mut app2, 59, -1);
    click_rect(&mut app2, SELECTION_CARD_RECTS[1]);
    assert_eq!(app2.selection_screen.as_ref().unwrap().branch_page(), Some(1));
    app2.present_frame().unwrap();
    let frame = app2.last_frame.clone().unwrap();
    assert_eq!(frame_pixel(&frame, 848 + 5, 369 + 5), icon_color("d"));
    assert!(app2
        .last_selection_hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_BRANCH_MEETING));
    assert!(!app2
        .last_selection_hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_BRANCH_INFO));
    click_branch_option(&mut app2, "close");

    // T5 page Close leaves result unchanged and modal waiting.
    set_var(&mut app2, 62, 0);
    set_var(&mut app2, 63, 0);
    click_rect(&mut app2, SELECTION_CARD_RECTS[4]);
    assert_eq!(app2.selection_screen.as_ref().unwrap().branch_page(), Some(3));
    click_branch_option(&mut app2, "close");
    assert_eq!(app2.runtime.vm.vars.get(12).unwrap(), 99);
    assert!(app2.selection_active());
    app2.close();

    // T1 lower writes 0 (real choice), then script continues.
    let mut app3 = app_for(
        &dir,
        &tmp.path.join("save3"),
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    open_modal(&mut app3);
    set_availability_disabled(&mut app3);
    set_var(&mut app3, 56, 0);
    set_var(&mut app3, 57, 0);
    set_var(&mut app3, 12, 99);
    click_rect(&mut app3, SELECTION_CARD_RECTS[0]);
    click_branch_option(&mut app3, "lower");
    assert!(!app3.selection_active());
    assert_eq!(app3.runtime.vm.vars.get(12).unwrap(), 0);
    assert_eq!(app3.runtime.vm.vars.get(700).unwrap(), 0);
    for _ in 0..8 {
        if app3.runtime.vm.vars.get(701).unwrap() == 1 {
            break;
        }
        app3.logic_tick();
    }
    assert_eq!(app3.runtime.vm.vars.get(700).unwrap(), 0);
    assert_eq!(app3.runtime.vm.vars.get(701).unwrap(), 1);
    app3.close();

    // B2 appearance flag 0 then 3 art, both give result 11.
    for (flag, expected_role, expected_result) in [(0i32, 6usize, 11i32), (3, 7, 11)] {
        let mut app_b2 = app_for(
            &dir,
            &tmp.path.join(format!("save_b2_{flag}")),
            Some(explicit_pack_value()),
            None,
            (5, 8),
        );
        open_modal(&mut app_b2);
        set_availability_disabled(&mut app_b2);
        set_var(&mut app_b2, 64, flag);
        set_var(&mut app_b2, 67, 0);
        app_b2.present_frame().unwrap();
        let frame = app_b2.last_frame.clone().unwrap();
        assert_eq!(
            frame_pixel(&frame, 568 + 40, 463 + 40),
            card_color(expected_role, "on"),
            "B2 appearance flag {flag}"
        );
        click_rect(&mut app_b2, SELECTION_CARD_RECTS[6]);
        assert!(!app_b2.selection_active());
        assert_eq!(app_b2.runtime.vm.vars.get(12).unwrap(), expected_result);
        app_b2.close();
    }

    // always-open action clicked with every variable -1 gives 13.
    let mut app_always = app_for(
        &dir,
        &tmp.path.join("save_always"),
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    open_modal(&mut app_always);
    for index in 0..=120 {
        set_var(&mut app_always, index, -1);
    }
    click_rect(&mut app_always, SELECTION_CARD_RECTS[10]);
    assert!(!app_always.selection_active());
    assert_eq!(app_always.runtime.vm.vars.get(12).unwrap(), 13);
    app_always.close();
}

// ---------------------------------------------------------------------------
// date digits and time overlays

#[test]
fn clock_date_digits_drawing_order_and_ranges() {
    let tmp = TempDir::new("selection_c11");
    let dir = image_cache_path(&tmp, "game");
    let game = Game::load_with_options(&dir, None, Some("D")).unwrap();
    let pack = SelectionPack::from_value(&explicit_pack_value()).unwrap();
    let mut screen = SelectionScreen::build(&game, pack).screen.unwrap();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();

    let mut values = SelectionValues::read(
        &{
            let mut vars = kaguya_native::variables::VariableStore::new("new_cd", None).unwrap();
            vars.set(43, 42).unwrap();
            vars.set(45, 0).unwrap();
            vars
        },
        &screen.roles,
    );
    // ones "2" at (125,42), then tens "4" at (83,49) on top.
    values.date = 42;
    values.time = 0;
    screen.render(&game, &mut frame, &values);
    assert_eq!(
        frame_pixel(&frame, SELECTION_DATE_ONES_RECT.x + 10, SELECTION_DATE_ONES_RECT.y + 10),
        digit_color(2)
    );
    assert_eq!(
        frame_pixel(&frame, SELECTION_DATE_TENS_RECT.x + 10, SELECTION_DATE_TENS_RECT.y + 10),
        digit_color(4)
    );
    assert_eq!(
        frame_pixel(&frame, 128, 60),
        digit_color(4),
        "tens digit drawn after ones and wins in overlap"
    );

    // date 7 -> 07, time of day 1 overlay at (51,98) 108x53.
    values.date = 7;
    values.time = 1;
    screen.render(&game, &mut frame, &values);
    assert_eq!(
        frame_pixel(&frame, SELECTION_DATE_ONES_RECT.x + 10, SELECTION_DATE_ONES_RECT.y + 10),
        digit_color(7)
    );
    assert_eq!(
        frame_pixel(&frame, SELECTION_DATE_TENS_RECT.x + 10, SELECTION_DATE_TENS_RECT.y + 10),
        digit_color(0)
    );
    assert_eq!(frame_pixel(&frame, 52, 99), time_color(1));
    assert_eq!(frame_pixel(&frame, 51 + 107, 98 + 52), time_color(1));

    // Out of range draws no overlay/digits and reports diagnostics.
    values.date = 130;
    values.time = 7;
    let pack_range = SelectionPack::from_value(&explicit_pack_value()).unwrap();
    let mut range_screen = SelectionScreen::build(&game, pack_range).screen.unwrap();
    range_screen.render(&game, &mut frame, &values);
    assert_eq!(frame_pixel(&frame, 10, 300), BASE_COLOR);
    assert_eq!(frame_pixel(&frame, 105, 124), BASE_COLOR);
    assert!(diagnostic_codes(&range_screen.diagnostics).contains(&"selection.time_out_of_range"));
    assert!(diagnostic_codes(&range_screen.diagnostics).contains(&"selection.date_out_of_range"));
}

// ---------------------------------------------------------------------------
// Command strip, overlays, auto mode and skip

#[test]
fn command_strip_auto_skip_overlays_and_confirmation() {
    let tmp = TempDir::new("selection_c18");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut app = app_for(&dir, &save_dir, Some(explicit_pack_value()), None, (5, 8));
    open_modal(&mut app);
    set_availability_disabled(&mut app);
    set_var(&mut app, 57, 0);
    set_var(&mut app, 66, 0); // B1 enabled
    app.present_frame().unwrap();

    // Auto toggles on command strip without choosing.
    click_rect(&mut app, SELECTION_COMMAND_BUTTON_RECTS[4]);
    assert!(app.selection_active());
    assert!(app.runtime.auto_mode_flag());
    assert_eq!(app.selection_screen.as_ref().unwrap().auto_button_state, 1);
    // 600 frames in auto mode make no choice; auto stays on after finishing.
    for _ in 0..600 {
        app.logic_tick();
    }
    assert!(app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);
    click_rect(&mut app, SELECTION_CARD_RECTS[5]);
    assert!(!app.selection_active());
    assert!(app.runtime.auto_mode_flag());
    assert!(app.auto_mode);
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 10);
    app.close();

    // skip button clicked does nothing.
    let mut app2 = app_for(
        &dir,
        &tmp.path.join("save2"),
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    open_modal(&mut app2);
    set_availability_disabled(&mut app2);
    set_var(&mut app2, 57, 0);
    app2.present_frame().unwrap();
    let before_vars = app2.runtime.vm.vars.snapshot();
    let before14 = app2.runtime.skip_flags;
    let before18 = app2.runtime.auto_flags;
    click_rect(&mut app2, SELECTION_COMMAND_BUTTON_RECTS[5]);
    assert!(app2.selection_active());
    assert_eq!(app2.runtime.vm.vars.snapshot(), before_vars);
    assert_eq!(app2.runtime.skip_flags, before14);
    assert_eq!(app2.runtime.auto_flags, before18);
    assert!(app2
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "selection_command_noop" && e.data.get("action") == Some(&json!("skip_noop"))));

    // Replay and transparency buttons are no-ops.
    for slot in [6usize, 7] {
        click_rect(&mut app2, SELECTION_COMMAND_BUTTON_RECTS[slot]);
        assert!(app2.selection_active());
        assert_eq!(app2.runtime.vm.vars.snapshot(), before_vars);
    }

    // Save/load/settings overlays return to unchanged modal.
    click_rect(&mut app2, SELECTION_COMMAND_BUTTON_RECTS[3]);
    assert!(app2.system_active);
    assert_eq!(app2.system_page, SystemPage::Save);
    assert!(app2.selection_active());
    app2.close_system_menu();
    assert!(app2.selection_active());
    assert_eq!(app2.selection_screen.as_ref().unwrap().branch_page(), None);
    app2.open_system_page(SystemPage::Config, 0);
    assert!(app2.system_active);
    assert!(app2.selection_active());
    app2.close_system_menu();
    assert!(app2.selection_active());

    // Likability overlay returns to same modal.
    click_rect(&mut app2, SELECTION_COMMAND_BUTTON_RECTS[8]);
    assert!(app2.likability_active);
    assert!(app2.selection_active());
    app2.close_likability_screen();
    assert!(app2.selection_active());

    // Quick load with no quick save reports error and leaves modal open.
    click_rect(&mut app2, SELECTION_COMMAND_BUTTON_RECTS[0]);
    assert!(app2.selection_active());
    assert_eq!(app2.system_page, SystemPage::SaveLoadError);
    app2.dismiss_message();
    assert!(!app2.system_active);
    assert!(app2.selection_active());

    // Title/stop confirmation default on: decline returns; accept writes no result.
    click_rect(&mut app2, SELECTION_COMMAND_BUTTON_RECTS[9]);
    assert!(app2.title_return_confirm_active);
    assert!(app2.selection_active());
    app2.activate_title_return_confirm(Some(1));
    assert!(!app2.title_return_confirm_active);
    assert!(app2.selection_active());
    assert_eq!(app2.runtime.vm.vars.get(12).unwrap(), 99);
    click_rect(&mut app2, SELECTION_COMMAND_BUTTON_RECTS[9]);
    assert!(app2.title_return_confirm_active);
    app2.activate_title_return_confirm(Some(0));
    assert!(!app2.selection_active());
    assert!(app2.title_menu_active);
    assert_eq!(app2.runtime.vm.vars.get(12).unwrap(), 99);
    app2.close();

    // With stored confirm_leave off, title/stop leaves directly without confirmation.
    let mut app3 = app_for(
        &dir,
        &tmp.path.join("save3"),
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    open_modal(&mut app3);
    let mut settings = kaguya_native::persistence::EnvSettings::default();
    settings.confirm_leave = false;
    app3.env_settings = Some(Box::new(settings));
    app3.present_frame().unwrap();
    click_rect(&mut app3, SELECTION_COMMAND_BUTTON_RECTS[9]);
    assert!(!app3.title_return_confirm_active);
    assert!(!app3.selection_active());
    assert!(app3.title_menu_active);
    app3.close();
}

// ---------------------------------------------------------------------------
// saving modal to original slot, byte layout, reload

fn parse_frame_bmp_size(path: &Path) -> (i32, i32) {
    let bmp = parse_original_bmp(&fs::read(path).unwrap()).unwrap();
    (bmp.width, bmp.height)
}

#[test]
fn save_modal_original_layout_and_reload() {
    let tmp = TempDir::new("selection_c13");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut header = [0u8; 32];
    for (index, byte) in header.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(9).wrapping_add(0x33);
    }
    let mut app = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    app.save_store.original_save_seed = Some(0x1234);
    open_modal(&mut app);
    set_availability_disabled(&mut app);
    set_var(&mut app, 57, 0);
    set_var(&mut app, 66, 0); // B1 enabled
    app.present_frame().unwrap();
    assert_eq!(app.runtime.vm.script_index, Some(9));
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);
    // save from modal; modal stays, result not written.
    assert!(app.save_slot(1));
    assert!(app.selection_active());
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), None);
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);

    // Original .dat layout: script 9, save point 0, result variable 99.
    let dat_path = save_dir.join("save0001_01.dat");
    let dat_bytes = fs::read(&dat_path).unwrap();
    let parsed = parse_original_save_dat(&dat_bytes, &header).unwrap();
    assert_eq!(parsed.script_index, 9);
    assert_eq!(parsed.save_point_index, 0);
    assert_eq!(parsed.variables[12], 99);
    assert_eq!(parsed.title, "ABC");
    // No message has been displayed, so the comment is the title.
    assert_eq!(parsed.comment, "ABC");
    assert_eq!(parsed.seed, 0x1234);
    assert_eq!(parsed.variables[54], 0, "text-offset variable need not match explicit point");
    // BMP thumbnail 294x166 exists and matches the captured modal frame.
    let bmp_path = save_dir.join("save0001_01.bmp");
    assert_eq!(parse_frame_bmp_size(&bmp_path), (ORIGINAL_BMP_WIDTH, ORIGINAL_BMP_HEIGHT));
    app.close();

    // exact byte layout of a seed 0x1234 slot.
    let mut vars = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
    vars[12] = 99;
    let dat = OriginalSaveDat::from_text(
        header,
        0x1234,
        "ABC",
        "",
        9,
        0,
        &vars,
        vec![7, 9],
    )
    .unwrap();
    let bytes = encode_original_save_dat(&dat).unwrap();
    assert_eq!(bytes.len(), 2121);
    assert_eq!(u32::from_le_bytes(bytes[36..40].try_into().unwrap()), 5);
    assert_eq!(u32::from_le_bytes(bytes[45..49].try_into().unwrap()), 2056);
    assert_eq!(u32::from_le_bytes(bytes[2105..2109].try_into().unwrap()), 12);
    assert_eq!(&bytes[49..53], &[0x3D, 0x34, 0x34, 0x34]);
    assert_eq!(&bytes[105..109], &[0x57, 0x34, 0x34, 0x34]);
    assert_eq!(parse_original_save_dat(&bytes, &header).unwrap(), dat);

    // restart and load own-format slot -> fresh main modal, var 99.
    let mut restarted = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    assert!(restarted.load_slot(1));
    assert!(restarted.selection_active());
    assert_eq!(
        restarted.selection_screen.as_ref().unwrap().branch_page(),
        None
    );
    assert_eq!(restarted.runtime.vm.vars.get(12).unwrap(), 99);
    restarted.present_frame().unwrap();
    click_rect(&mut restarted, SELECTION_CARD_RECTS[5]);
    assert!(!restarted.selection_active());
    assert_eq!(restarted.runtime.vm.vars.get(12).unwrap(), 10);
    restarted.close();

    // original-format only slot resumes at save point and reopens
    // a fresh main modal without inventing a branch page or result.
    fs::remove_file(save_dir.join("slot_0001.json")).unwrap();
    let mut original_only = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    assert!(original_only.load_slot(1));
    assert!(!original_only.selection_active());
    assert_eq!(original_only.runtime.vm.vars.get(12).unwrap(), 99);
    open_modal(&mut original_only);
    assert_eq!(
        original_only.selection_screen.as_ref().unwrap().branch_page(),
        None
    );
    assert_eq!(original_only.runtime.vm.vars.get(12).unwrap(), 99);
    original_only.present_frame().unwrap();
    click_rect(&mut original_only, SELECTION_CARD_RECTS[5]);
    assert_eq!(original_only.runtime.vm.vars.get(12).unwrap(), 10);
    original_only.close();
}

// ---------------------------------------------------------------------------
// Save/load error handling and branch-page round trip

#[test]
fn own_branch_roundtrip_ordinary_load_and_invalid_load() {
    let tmp = TempDir::new("selection_c16");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut header = [0u8; 32];
    for (index, byte) in header.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_add(0x55);
    }

    // own-format save on branch page 2, load restores page 2.
    let mut app = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    open_modal(&mut app);
    set_availability_disabled(&mut app);
    set_var(&mut app, 61, 0); // T4 main-route enabled
    click_rect(&mut app, SELECTION_CARD_RECTS[3]);
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), Some(2));
    assert!(app.save_slot(2));
    assert!(app.selection_active());
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), Some(2));
    app.close();

    let mut branch_load = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    assert!(branch_load.load_slot(2));
    assert!(branch_load.selection_active());
    assert_eq!(
        branch_load.selection_screen.as_ref().unwrap().branch_page(),
        Some(2)
    );
    let before_result = branch_load.runtime.vm.vars.get(12).unwrap();
    branch_load.present_frame().unwrap();
    click_branch_option(&mut branch_load, "close");
    assert_eq!(
        branch_load.selection_screen.as_ref().unwrap().branch_page(),
        None
    );
    assert!(branch_load.selection_active());
    assert_eq!(branch_load.runtime.vm.vars.get(12).unwrap(), before_result);
    branch_load.close();

    // loading an ordinary save from inside the modal discards the
    // modal without writing a result and loaded flags are not changed by it.
    let ordinary_save_dir = tmp.path.join("save_ordinary");
    let mut ordinary = app_for(
        &dir,
        &ordinary_save_dir,
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    // Save without ever opening the modal; set distinctive variables/flags.
    set_var(&mut ordinary, 12, 77);
    ordinary.runtime.skip_flags = 2;
    ordinary.runtime.auto_flags = 2;
    ordinary.runtime.overlay_visible = 5;
    assert!(ordinary.save_slot(3));
    ordinary.close();

    let mut modal = app_for(
        &dir,
        &tmp.path.join("save_modal"),
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    open_modal(&mut modal);
    set_availability_disabled(&mut modal);
    set_var(&mut modal, 12, 99);
    modal.runtime.skip_flags = 0;
    modal.runtime.auto_flags = 0;
    assert!(modal.selection_active());
    // Copy ordinary slot into modal app's save dir.
    fs::create_dir_all(&modal.save_store.save_dir).unwrap();
    for name in [
        "slot_0003.json",
        "slot_0003.png",
        "save0001_03.dat",
        "save0001_03.bmp",
    ] {
        let src = ordinary_save_dir.join(name);
        if src.is_file() {
            fs::copy(&src, modal.save_store.save_dir.join(name)).unwrap();
        }
    }
    assert!(modal.load_slot(3));
    assert!(!modal.selection_active());
    assert_eq!(modal.runtime.vm.vars.get(12).unwrap(), 77);
    assert_eq!(modal.runtime.skip_flags, 2);
    assert_eq!(modal.runtime.auto_flags, 2);
    assert_eq!(modal.runtime.overlay_visible, 5);
    modal.close();

    // Invalid loads leave the current modal intact (native corrupt and bad original).
    let mut invalid = app_for(
        &dir,
        &tmp.path.join("save_invalid"),
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    open_modal(&mut invalid);
    set_availability_disabled(&mut invalid);
    set_var(&mut invalid, 61, 0);
    click_rect(&mut invalid, SELECTION_CARD_RECTS[3]);
    assert_eq!(invalid.selection_screen.as_ref().unwrap().branch_page(), Some(2));
    set_var(&mut invalid, 12, 99);
    fs::create_dir_all(&invalid.save_store.save_dir).unwrap();
    fs::write(invalid.save_store.save_dir.join("slot_0004.json"), "{broken").unwrap();
    assert!(!invalid.load_slot(4));
    assert!(invalid.selection_active());
    assert_eq!(
        invalid.selection_screen.as_ref().unwrap().branch_page(),
        Some(2)
    );
    assert_eq!(invalid.runtime.vm.vars.get(12).unwrap(), 99);
    fs::write(
        invalid.save_store.save_dir.join("save0001_05.dat"),
        b"not-an-original-slot",
    )
    .unwrap();
    assert!(!invalid.load_slot(5));
    assert!(invalid.selection_active());
    assert_eq!(
        invalid.selection_screen.as_ref().unwrap().branch_page(),
        Some(2)
    );
    assert_eq!(invalid.runtime.vm.vars.get(12).unwrap(), 99);
    invalid.close();

    // Original load error cases fail before changing runtime state.
    let mut runtime = runtime_for(&dir, (5, 8), "9");
    let before_vars = runtime.vm.vars.snapshot();
    let before_index = runtime.vm.script_index;
    let mut bad_script = OriginalSaveDat::from_text(
        header,
        1,
        "Bad",
        "",
        99,
        0,
        &before_vars,
        vec![],
    )
    .unwrap();
    assert!(runtime
        .load_original_save_dat(&bad_script, SlotFamily::Normal)
        .is_err());
    assert_eq!(runtime.vm.script_index, before_index);
    assert_eq!(runtime.vm.vars.snapshot(), before_vars);
    bad_script.script_index = 9;
    bad_script.save_point_index = 99;
    assert!(runtime
        .load_original_save_dat(&bad_script, SlotFamily::Normal)
        .is_err());
    assert_eq!(runtime.vm.vars.snapshot(), before_vars);
}

// ---------------------------------------------------------------------------
// No title data fallbacks and fallback diagnostics

#[test]
fn no_title_data_enables_all_controls_hides_icons_and_locked_b2() {
    let tmp = TempDir::new("selection_c20");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut app = app_for(&dir, &save_dir, None, None, (5, 8));
    open_modal(&mut app);
    // Every variable negative (including date/time and configured availability).
    for index in 0..=120 {
        set_var(&mut app, index, -1);
    }
    app.present_frame().unwrap();
    let frame = app.last_frame.clone().unwrap();
    // B1 (bottom-left) is enabled and shows its normal art even with all vars -1.
    assert_eq!(
        frame_pixel(&frame, SELECTION_CARD_RECTS[5].x + 30, SELECTION_CARD_RECTS[5].y + 30),
        card_color(5, "on")
    );
    // Value-dependent icon position shows the base (icons hidden with no title data).
    assert_eq!(frame_pixel(&frame, 381 + 5, 581 + 5), BASE_COLOR);
    // Locked-era B2 art is selected without an appearance flag.
    assert_eq!(
        frame_pixel(&frame, 568 + 40, 463 + 40),
        card_color(6, "on")
    );
    // Clicking B1 writes result 10.
    click_rect(&mut app, SELECTION_CARD_RECTS[5]);
    assert!(!app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 10);
    let codes = diagnostic_codes(app.runtime.diagnostics());
    assert!(codes.contains(&"selection.generic_discovery_no_pack"), "{codes:?}");
    assert!(codes.contains(&"selection.variables_partial_defaults"), "{codes:?}");
    // The unlocked B2 art is still available in assets for titles that unlock it.
    let screen = app.selection_screen.as_ref();
    assert!(screen.is_none());
    app.close();
}

#[test]
fn extra_modal_quick_save_and_quick_load_roundtrip() {
    let tmp = TempDir::new("selection_quick_modal");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut header = [0u8; 32];
    for (index, byte) in header.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(3).wrapping_add(0x21);
    }
    let mut app = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    open_modal(&mut app);
    set_availability_disabled(&mut app);
    set_var(&mut app, 66, 0);
    app.present_frame().unwrap();
    // Quick save from modal: .dat + thumbnail, modal unchanged, result untouched.
    click_rect(&mut app, SELECTION_COMMAND_BUTTON_RECTS[1]);
    assert!(app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);
    let dat_path = save_dir.join("qsave01.dat");
    assert!(dat_path.is_file());
    let parsed = parse_original_save_dat(&fs::read(&dat_path).unwrap(), &header).unwrap();
    assert_eq!(parsed.script_index, 9);
    assert_eq!(parsed.save_point_index, 0);
    assert_eq!(parsed.variables[12], 99);
    let bmp_path = save_dir.join("qsave01.bmp");
    assert!(bmp_path.is_file());
    assert_eq!(
        parse_frame_bmp_size(&bmp_path),
        (ORIGINAL_BMP_WIDTH, ORIGINAL_BMP_HEIGHT)
    );
    // A prompted quick save pictures the modal without the prompt.
    app.present_frame().unwrap();
    click_rect(&mut app, SELECTION_COMMAND_BUTTON_RECTS[1]);
    app.present_frame().unwrap();
    app.env_settings = Some(Box::new(EnvSettings {
        confirm_quick_save: true,
        ..EnvSettings::default()
    }));
    click_rect(&mut app, SELECTION_COMMAND_BUTTON_RECTS[1]);
    app.present_frame().unwrap();
    click_rect(&mut app, Rect::new(473, 360, 153, 48));
    let bmp = |name: &str| fs::read(save_dir.join(name)).unwrap();
    assert!(bmp("qsave02.bmp") == bmp("qsave03.bmp"));
    // Quick load from modal resumes at the explicit save point and reopens a fresh modal.
    click_rect(&mut app, SELECTION_COMMAND_BUTTON_RECTS[0]);
    assert!(!app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);
    open_modal(&mut app);
    assert_eq!(
        app.selection_screen.as_ref().unwrap().branch_page(),
        None
    );
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);
    app.close();
}

#[test]
fn extra_skip_option_entry_exit_and_auto_preservation() {
    let tmp = TempDir::new("selection_skipopt");
    let dir = image_cache_path(&tmp, "game");
    // Option off (default): skip cleared on entry, off after exit; auto preserved.
    let mut app = app_for(
        &dir,
        &tmp.path.join("save_off"),
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    app.runtime.skip_flags = 2;
    app.runtime.auto_flags = 2;
    open_modal(&mut app);
    assert_eq!(app.runtime.skip_flags & 2, 0);
    assert_eq!(app.runtime.auto_flags & 2, 2);
    app.present_frame().unwrap();
    click_rect(&mut app, SELECTION_CARD_RECTS[10]);
    assert!(!app.selection_active());
    assert_eq!(app.runtime.skip_flags & 2, 0);
    assert_eq!(app.runtime.auto_flags & 2, 2);
    app.close();

    // Option on (settings mask bit 0x08): skip kept while open and restored.
    let mut app_on = app_for(
        &dir,
        &tmp.path.join("save_on"),
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    app_on.runtime.set_options_bitmask(
        kaguya_native::audio::DEFAULT_OPTIONS_BITMASK
            | kaguya_native::audio::OPTION_CONTINUE_SKIP_AFTER_CHOICE,
    );
    app_on.runtime.skip_flags = 3;
    app_on.runtime.auto_flags = 2;
    open_modal(&mut app_on);
    assert_eq!(app_on.runtime.skip_flags & 2, 2);
    assert_eq!(app_on.runtime.auto_flags & 2, 2);
    app_on.present_frame().unwrap();
    click_rect(&mut app_on, SELECTION_CARD_RECTS[10]);
    assert!(!app_on.selection_active());
    assert_eq!(app_on.runtime.skip_flags, 3);
    assert_eq!(app_on.runtime.auto_flags & 2, 2);
    assert!(app_on.runtime.auto_mode_flag());
    app_on.close();
}

#[test]
fn extra_own_pending_selection_call_missing_and_bad_branch_page() {
    let tmp = TempDir::new("selection_pending_err");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut app = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    open_modal(&mut app);
    set_availability_disabled(&mut app);
    set_var(&mut app, 61, 0);
    app.present_frame().unwrap();
    // Save main screen slot 1 and branch-page slot 2.
    assert!(app.save_slot(1));
    click_rect(&mut app, SELECTION_CARD_RECTS[3]);
    assert_eq!(app.selection_screen.as_ref().unwrap().branch_page(), Some(2));
    assert!(app.save_slot(2));
    app.close();

    // Saved pending selection whose call instruction is no longer program call 14.
    let slot1 = save_dir.join("slot_0001.json");
    let mut value: Value = serde_json::from_str(&fs::read_to_string(&slot1).unwrap()).unwrap();
    value["app"]["selection"]["call_position"] = json!(0x10);
    fs::write(&slot1, serde_json::to_string_pretty(&value).unwrap()).unwrap();
    let mut app_bad_call = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(app_bad_call.load_slot(1));
    assert!(!app_bad_call.selection_active());
    assert!(diagnostic_codes(app_bad_call.runtime.diagnostics())
        .contains(&"selection.pending_call_missing"));
    assert_eq!(app_bad_call.runtime.vm.vars.get(12).unwrap(), 99);
    app_bad_call.close();

    // Saved branch page outside 0..3 reopens on the main screen with a report.
    let slot2 = save_dir.join("slot_0002.json");
    let mut value2: Value = serde_json::from_str(&fs::read_to_string(&slot2).unwrap()).unwrap();
    value2["app"]["selection"]["view"] = json!({"kind": "branch", "page": 9});
    fs::write(&slot2, serde_json::to_string_pretty(&value2).unwrap()).unwrap();
    let mut app_bad_page = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(app_bad_page.load_slot(2));
    assert!(app_bad_page.selection_active());
    assert_eq!(
        app_bad_page.selection_screen.as_ref().unwrap().branch_page(),
        None
    );
    assert!(diagnostic_codes(app_bad_page.runtime.diagnostics())
        .contains(&"selection.branch_restore_fallback"));
    app_bad_page.close();
}

#[test]
fn extra_own_modal_restore_with_missing_images_uses_plain_fallback() {
    let tmp = TempDir::new("selection_plain_fallback");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut app = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    open_modal(&mut app);
    set_availability_disabled(&mut app);
    set_var(&mut app, 66, 0);
    app.present_frame().unwrap();
    assert!(app.save_slot(1));
    app.close();
    // Remove the art archive; loading the own-format slot must still draw
    // plain fallback controls instead of dropping or hanging the modal.
    fs::remove_file(dir.join("vrm.arc")).unwrap();
    let mut fallback = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(fallback.load_slot(1));
    assert!(fallback.selection_active());
    assert_eq!(fallback.runtime.vm.vars.get(12).unwrap(), 99);
    fallback.present_frame().unwrap();
    click_rect(&mut fallback, SELECTION_CARD_RECTS[5]);
    assert!(!fallback.selection_active());
    assert_eq!(fallback.runtime.vm.vars.get(12).unwrap(), 10);
    assert!(diagnostic_codes(fallback.runtime.diagnostics())
        .contains(&"selection.plain_fallback"));
    fallback.close();
}

#[test]
fn extra_five_card_layout_detection_availability_icons_and_results() {
    let tmp = TempDir::new("selection_five");
    let dir = tmp.path.join("game");
    let script = build_script(
        &[
            set_inst(12, 9),
            program_call(1, 14),
            copy_var(700, 12),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[],
        b"",
    );
    let mut assets = vec![
        AssetSpec::new("scr", "main.scr", &script),
        AssetSpec::new("vrm", "five_base.bmp", &solid_bmp(1280, 720, BASE_COLOR)),
    ];
    for digit in 0..10usize {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("five_{digit}.ap"),
            &solid_ap(26, 30, digit_color(digit)),
        ));
    }
    let card_rects = SELECTION_FIVE_CARD_FALLBACK_RECTS;
    for (index, rect) in card_rects.iter().enumerate() {
        for state in ["on", "lock", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("five_card{index}_{state}.ap2"),
                &solid_ap2(*rect, card_color(index, state)),
            ));
        }
    }
    let icon_rects = [
        Rect::new(110, 490, 70, 73),
        Rect::new(330, 490, 70, 73),
        Rect::new(550, 490, 70, 73),
        Rect::new(770, 490, 70, 73),
    ];
    for (index, rect) in icon_rects.iter().enumerate() {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("five_icon{index}.ap2"),
            &solid_ap2(*rect, icon_color(["a", "b", "c", "d"][index])),
        ));
    }
    let mut params = ParamsSpec::new((5, 8));
    params.file_table.push(FileSpec::Plain("main.scr".into()));
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);

    let pack_value = json!({
        "schema_version": 1,
        "five_card": {
            "date_ones": [150, 40],
            "date_tens": [110, 40],
            "cards": [
                { "variable": {"index": 80}, "result": 3, "stem": "five_card0_", "icon_variable": {"index": 90},
                  "icons": ["five_icon0.ap2","five_icon1.ap2","five_icon2.ap2","five_icon3.ap2"],
                  "icon_rect": [110, 490, 70, 73] },
                { "variable": {"index": 81}, "result": 1, "stem": "five_card1_", "icon_variable": {"index": 91},
                  "icons": ["five_icon0.ap2","five_icon1.ap2","five_icon2.ap2","five_icon3.ap2"],
                  "icon_rect": [330, 490, 70, 73] },
                { "variable": {"index": 82}, "result": 4, "stem": "five_card2_" },
                { "variable": {"index": 83}, "result": 0, "stem": "five_card3_" },
                { "variable": {"index": 84}, "result": 2, "stem": "five_card4_" }
            ]
        }
    });
    let game = Game::load_with_options(&dir, None, Some("D")).unwrap();
    let pack = SelectionPack::from_value(&pack_value).unwrap();
    let build = SelectionScreen::build(&game, pack);
    assert_eq!(build.layout, SelectionLayoutKind::FiveCard);
    let mut screen = build.screen.expect("five-card screen");
    let mut vars = kaguya_native::variables::VariableStore::new("new_cd", None).unwrap();
    for index in 80..=91 {
        vars.set(index, -1).unwrap();
    }
    vars.set(80, 0).unwrap();
    vars.set(81, 0).unwrap();
    vars.set(82, 0).unwrap();
    vars.set(83, 0).unwrap();
    vars.set(84, -1).unwrap();
    vars.set(90, 2).unwrap();
    vars.set(91, 1).unwrap();
    vars.set(43, 42).unwrap();
    let values = screen.values_at(&vars);
    assert!(screen.five_card_enabled(0, &values));
    assert!(!screen.five_card_enabled(4, &values));
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, &values);
    assert!(hits.iter().any(|h| h.index == SELECTION_HIT_FIVE_CARD_BASE));
    assert!(hits
        .iter()
        .any(|h| h.index == SELECTION_HIT_FIVE_CARD_BASE + 4));
    // Icons selected by value 0..3 for the first four cards.
    assert_eq!(frame_pixel(&frame, 110 + 5, 490 + 5), icon_color("c"));
    assert_eq!(frame_pixel(&frame, 330 + 5, 490 + 9), icon_color("b"));
    // Date digits at title-data anchors.
    assert_eq!(frame_pixel(&frame, 150 + 5, 40 + 5), digit_color(2));
    assert_eq!(frame_pixel(&frame, 110 + 5, 40 + 5), digit_color(4));
    // Disabled card is locked; first card result mapping comes from title data (3).
    assert_eq!(
        screen.five_card_state_name(4, &values),
        "lock"
    );
    let action = screen.activate_hit(SELECTION_HIT_FIVE_CARD_BASE + 1, &values);
    match action {
        SelectionAction::Finish { result } => assert_eq!(result, 1),
        other => panic!("unexpected action {other:?}"),
    }
    let action = screen.activate_hit(SELECTION_HIT_FIVE_CARD_BASE + 4, &values);
    assert_eq!(action, SelectionAction::Disabled);
}

#[test]
fn extra_press_release_and_missing_pending_call_error() {
    let tmp = TempDir::new("selection_press");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut app = app_for(&dir, &save_dir, Some(explicit_pack_value()), None, (5, 8));
    open_modal(&mut app);
    set_availability_disabled(&mut app);
    app.present_frame().unwrap();
    // Press inside B1, release outside -> no activation; modal unchanged.
    let rect = SELECTION_CARD_RECTS[5];
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (rect.x + 10) as f32,
        (rect.y + 10) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        (rect.x - 40) as f32,
        (rect.y + 10) as f32,
        None,
    ));
    assert!(app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);
    // Right-click/Esc do nothing on the main screen.
    app.handle_event(&InputEvent::mouse_button(
        true,
        kaguya_native::sdl3::SDL_BUTTON_RIGHT,
        (rect.x + 10) as f32,
        (rect.y + 10) as f32,
        None,
    ));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(app.selection_active());
    app.close();
}

#[test]
fn old_own_modal_save_without_selection_metadata_reopens_main_modal() {
    let tmp = TempDir::new("selection_old_modal_save");
    let dir = tmp.path.join("game");
    write_fixture_game_with_messages(
        &dir,
        (5, 8),
        &narrative_modal_script(),
        &narrative_message(),
    );
    let save_dir = tmp.path.join("save");
    let mut app = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(app.logic_tick());
    assert!(app.waiting_text);
    assert!(app
        .runtime
        .vm
        .current_text
        .as_ref()
        .and_then(|text| text.get("text"))
        .and_then(Value::as_str)
        .is_some_and(|text| text.contains("Previous narrative")));
    assert!(app.advance_text());
    open_modal(&mut app);
    set_availability_disabled(&mut app);
    set_var(&mut app, 66, 0); // B1 enabled for later completion check
    // Distinctive saved engine flags must survive implicit modal recovery.
    app.runtime.skip_flags = 2;
    app.runtime.overlay_visible = 5;
    app.runtime.auto_flags = 2;
    let saved_flags = (
        app.runtime.skip_flags,
        app.runtime.overlay_visible,
        app.runtime.auto_flags,
    );
    assert!(app.save_slot(1));
    app.close();

    let slot_path = save_dir.join("slot_0001.json");
    let original_slot = slot_json(&slot_path);
    assert_eq!(
        original_slot.pointer("/app/selection/active"),
        Some(&json!(true))
    );

    for variant in ["remove_app_selection", "remove_selection_menu_too"] {
        let mut old_slot = original_slot.clone();
        old_slot
            .get_mut("app")
            .and_then(Value::as_object_mut)
            .expect("app state present")
            .remove("selection");
        if variant == "remove_selection_menu_too" {
            old_slot
                .pointer_mut("/state/runtime")
                .and_then(Value::as_object_mut)
                .expect("runtime snapshot present")
                .remove("selection_menu");
        }
        write_slot_json(&slot_path, &old_slot);

        let mut loaded = app_for(
            &dir,
            &save_dir,
            Some(explicit_pack_value()),
            None,
            (5, 8),
        );
        assert!(loaded.load_slot(1), "{variant}");
        assert!(loaded.selection_active(), "{variant}: modal reopens");
        assert_eq!(
            loaded.selection_screen.as_ref().unwrap().branch_page(),
            None,
            "{variant}: main screen, no invented branch page"
        );
        assert!(!loaded.waiting_text, "{variant}: no stale narrative wait");
        assert_eq!(loaded.runtime.vm.vars.get(12).unwrap(), 99, "{variant}");
        assert_eq!(loaded.runtime.vm.vars.get(700).unwrap(), 0, "{variant}");
        assert_eq!(loaded.runtime.vm.vars.get(701).unwrap(), 0, "{variant}");
        assert_eq!(
            (
                loaded.runtime.skip_flags,
                loaded.runtime.overlay_visible,
                loaded.runtime.auto_flags,
            ),
            saved_flags,
            "{variant}: load must not rerun entry/leak flags"
        );
        let steps = loaded.runtime.steps;
        assert!(!loaded.logic_tick(), "{variant}: script stays paused");
        assert_eq!(loaded.runtime.steps, steps, "{variant}: script waiting");
        assert!(diagnostic_codes(loaded.runtime.diagnostics())
            .contains(&"selection.implicit_pending_restored"));

        // Re-saving after load writes explicit main-screen metadata.
        assert!(loaded.save_slot(2));
        let repaired = slot_json(&save_dir.join("slot_0002.json"));
        assert_eq!(repaired.pointer("/app/selection/active"), Some(&json!(true)));
        assert_eq!(repaired.pointer("/app/selection/view/kind"), Some(&json!("main")));

        // Choosing now writes the result and resumes after the call.
        loaded.present_frame().unwrap();
        click_rect(&mut loaded, SELECTION_CARD_RECTS[5]);
        assert!(!loaded.selection_active());
        assert_eq!(loaded.runtime.vm.vars.get(12).unwrap(), 10);
        loaded.logic_tick();
        assert_eq!(loaded.runtime.vm.vars.get(700).unwrap(), 10);
        assert_eq!(loaded.runtime.vm.vars.get(701).unwrap(), 1);
        loaded.close();
    }
}

#[test]
fn normal_text_and_completed_selection_saves_do_not_reopen_modal() {
    let tmp = TempDir::new("selection_no_modal_reopen");
    let dir = tmp.path.join("game");
    write_fixture_game_with_messages(
        &dir,
        (5, 8),
        &narrative_modal_script(),
        &narrative_message(),
    );

    // Ordinary narrative text save before the selection call must not reopen.
    let text_save_dir = tmp.path.join("text_save");
    let mut text_app = app_for(
        &dir,
        &text_save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(text_app.logic_tick());
    assert!(text_app.waiting_text);
    set_var(&mut text_app, 12, 42);
    assert!(text_app.save_slot(1));
    text_app.close();
    // Even with the metadata field removed entirely, a text save stays text.
    let text_slot_path = text_save_dir.join("slot_0001.json");
    let mut old_text_slot = slot_json(&text_slot_path);
    old_text_slot
        .get_mut("app")
        .and_then(Value::as_object_mut)
        .unwrap()
        .remove("selection");
    write_slot_json(&text_slot_path, &old_text_slot);
    let mut text_loaded = app_for(
        &dir,
        &text_save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(text_loaded.load_slot(1));
    assert!(!text_loaded.selection_active());
    assert!(text_loaded.waiting_text);
    assert_eq!(text_loaded.runtime.vm.vars.get(12).unwrap(), 42);
    text_loaded.close();

    // Save immediately after a selection result was written (before the VM
    // steps past the call) must also not reopen the completed modal.
    let done_save_dir = tmp.path.join("done_save");
    let mut done_app = app_for(
        &dir,
        &done_save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(done_app.logic_tick());
    assert!(done_app.waiting_text);
    assert!(done_app.advance_text());
    open_modal(&mut done_app);
    done_app.present_frame().unwrap();
    click_rect(&mut done_app, SELECTION_CARD_RECTS[5]);
    assert!(!done_app.selection_active());
    assert_eq!(done_app.runtime.vm.vars.get(12).unwrap(), 10);
    assert!(done_app.save_slot(1));
    done_app.close();
    let done_slot_path = done_save_dir.join("slot_0001.json");
    let mut old_done_slot = slot_json(&done_slot_path);
    old_done_slot
        .get_mut("app")
        .and_then(Value::as_object_mut)
        .unwrap()
        .remove("selection");
    write_slot_json(&done_slot_path, &old_done_slot);

    let mut done_loaded = app_for(
        &dir,
        &done_save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(done_loaded.load_slot(1));
    assert!(!done_loaded.selection_active());
    assert_eq!(done_loaded.runtime.vm.vars.get(12).unwrap(), 10);
    done_loaded.close();
}

#[test]
fn explicit_branch_selection_metadata_still_restores_branch_page() {
    let tmp = TempDir::new("selection_explicit_branch_restore");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut app = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    open_modal(&mut app);
    set_availability_disabled(&mut app);
    set_var(&mut app, 61, 0); // T4 main-route enabled
    click_rect(&mut app, SELECTION_CARD_RECTS[3]);
    assert_eq!(
        app.selection_screen.as_ref().unwrap().branch_page(),
        Some(2)
    );
    assert!(app.save_slot(1));
    app.close();

    let mut loaded = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(loaded.load_slot(1));
    assert!(loaded.selection_active());
    assert_eq!(
        loaded.selection_screen.as_ref().unwrap().branch_page(),
        Some(2),
        "explicit branch metadata must still restore the branch page"
    );
    assert_eq!(loaded.runtime.vm.vars.get(12).unwrap(), 99);
    loaded.present_frame().unwrap();
    click_branch_option(&mut loaded, "close");
    assert_eq!(
        loaded.selection_screen.as_ref().unwrap().branch_page(),
        None
    );
    assert!(loaded.selection_active());
    assert_eq!(loaded.runtime.vm.vars.get(12).unwrap(), 99);
    loaded.close();
}


#[test]
fn selection_title_stop_confirm_defaults_on_and_explicit_env_zero_suppresses() {
    let tmp = TempDir::new("selection_title_confirm_default");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut app = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    open_modal(&mut app);
    // Simulate a loaded older save whose transient confirm setting is 0.
    app.runtime.confirm_leave_setting = 0;
    assert!(app.save_slot(1));
    app.close();

    // Fresh save directory/modal load has no env.ini; default confirm is ON.
    let mut loaded = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    assert!(loaded.load_slot(1));
    assert!(loaded.selection_active());
    assert!(loaded.env_settings.is_none());
    loaded.present_frame().unwrap();
    let result_before = loaded.runtime.vm.vars.get(12).unwrap();
    let vars_before = loaded.runtime.vm.vars.snapshot();
    click_rect(&mut loaded, SELECTION_COMMAND_BUTTON_RECTS[9]);
    assert!(
        loaded.title_return_confirm_active,
        "default confirm-leave must be ON without env.ini"
    );
    assert!(loaded.selection_active());
    // Cancel returns to the unchanged modal without writing a result.
    loaded.activate_title_return_confirm(Some(1));
    assert!(!loaded.title_return_confirm_active);
    assert!(loaded.selection_active());
    assert_eq!(loaded.selection_screen.as_ref().unwrap().branch_page(), None);
    assert_eq!(loaded.runtime.vm.vars.get(12).unwrap(), result_before);
    assert_eq!(loaded.runtime.vm.vars.snapshot(), vars_before);
    // Accepting returns to title and still writes no result.
    click_rect(&mut loaded, SELECTION_COMMAND_BUTTON_RECTS[9]);
    assert!(loaded.title_return_confirm_active);
    loaded.activate_title_return_confirm(Some(0));
    assert!(!loaded.title_return_confirm_active);
    assert!(!loaded.selection_active());
    assert!(loaded.title_menu_active);
    assert_eq!(loaded.runtime.vm.vars.get(12).unwrap(), result_before);
    assert_eq!(loaded.runtime.vm.vars.snapshot(), vars_before);
    loaded.close();

    // An explicit stored confirm_leave=0 suppresses the prompt.
    let mut direct = app_for(
        &dir,
        &tmp.path.join("save_direct"),
        Some(explicit_pack_value()),
        None,
        (5, 8),
    );
    open_modal(&mut direct);
    let mut settings = kaguya_native::persistence::EnvSettings::default();
    settings.confirm_leave = false;
    direct.env_settings = Some(Box::new(settings));
    direct.present_frame().unwrap();
    click_rect(&mut direct, SELECTION_COMMAND_BUTTON_RECTS[9]);
    assert!(!direct.title_return_confirm_active);
    assert!(!direct.selection_active());
    assert!(direct.title_menu_active);
    assert_eq!(direct.runtime.vm.vars.get(12).unwrap(), 99);
    direct.close();
}

#[test]
fn modal_quick_and_normal_save_work_with_mismatched_last_text_offset() {
    let tmp = TempDir::new("selection_modal_saves_mismatch");
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut header = [0u8; 32];
    for (index, byte) in header.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(7).wrapping_add(0x21);
    }
    let mut app = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    open_modal(&mut app);
    // Calling script has exactly one explicit save point before the call, but
    // the stale last-text offset variable does not match that [SAVE] entry.
    set_var(&mut app, 54, 3295);
    let _ = app.runtime.vm.set_variable(ScriptVariable::ResumePosition, 3295);
    assert!(app.save_slot(1));
    app.close();

    // Simulate an older loaded own-format modal save: no explicit selection
    // metadata and no saved last_save_point_position field.
    let slot_path = save_dir.join("slot_0001.json");
    let mut old_slot = slot_json(&slot_path);
    old_slot
        .get_mut("app")
        .and_then(Value::as_object_mut)
        .expect("app state present")
        .remove("selection");
    let state_obj = old_slot
        .get_mut("state")
        .and_then(Value::as_object_mut)
        .expect("state object present");
    assert!(
        state_obj.remove("last_save_point_position").is_some(),
        "fixture save should contain last_save_point_position before removal"
    );
    write_slot_json(&slot_path, &old_slot);

    let mut loaded = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        Some(header),
        (5, 8),
    );
    assert!(loaded.load_slot(1));
    assert!(loaded.selection_active());
    assert_eq!(loaded.selection_screen.as_ref().unwrap().branch_page(), None);
    assert_eq!(loaded.runtime.vm.vars.get(12).unwrap(), 99);
    assert_eq!(loaded.runtime.vm.vars.get(54).unwrap(), 3295);
    assert_eq!(loaded.runtime.vm.last_save_point_position, None);
    let vars_before = loaded.runtime.vm.vars.snapshot();

    // Quick Save button while the modal is open succeeds and keeps the modal
    // and result unchanged, recording script 9 and save-point index 0.
    loaded.present_frame().unwrap();
    click_rect(&mut loaded, SELECTION_COMMAND_BUTTON_RECTS[1]);
    assert!(loaded.selection_active());
    assert_eq!(loaded.selection_screen.as_ref().unwrap().branch_page(), None);
    assert_eq!(loaded.runtime.vm.vars.get(12).unwrap(), 99);
    assert_eq!(loaded.runtime.vm.vars.snapshot(), vars_before);
    let qsave_path = save_dir.join("qsave01.dat");
    assert!(qsave_path.is_file(), "quick save file should be written");
    let qdat = parse_original_save_dat(&fs::read(&qsave_path).unwrap(), &header).unwrap();
    assert_eq!(qdat.script_index, 9);
    assert_eq!(qdat.save_point_index, 0);
    assert_eq!(qdat.variables[12], 99);
    assert_eq!(qdat.variables[54], 3295);
    assert!(loaded.runtime.events().iter().any(|event| {
        event.kind == "quick_save" && event.data.get("action") == Some(&json!("saved"))
    }));

    // Normal Save while the modal is open also succeeds with the same calling
    // script/save-point metadata and unchanged modal/result state.
    assert!(loaded.save_slot(2));
    assert!(loaded.selection_active());
    assert_eq!(loaded.selection_screen.as_ref().unwrap().branch_page(), None);
    assert_eq!(loaded.runtime.vm.vars.get(12).unwrap(), 99);
    assert_eq!(loaded.runtime.vm.vars.snapshot(), vars_before);
    let save_path = save_dir.join("save0001_02.dat");
    assert!(save_path.is_file(), "normal save sidecar should be written");
    let sdat = parse_original_save_dat(&fs::read(&save_path).unwrap(), &header).unwrap();
    assert_eq!(sdat.script_index, 9);
    assert_eq!(sdat.save_point_index, 0);
    assert_eq!(sdat.variables[12], 99);
    assert_eq!(sdat.variables[54], 3295);
    let native_slot = slot_json(&save_dir.join("slot_0002.json"));
    assert_eq!(native_slot.pointer("/app/selection/active"), Some(&json!(true)));
    assert_eq!(
        native_slot.pointer("/app/selection/view/kind"),
        Some(&json!("main"))
    );
    loaded.close();
}

// ---------------------------------------------------------------------------
// music of the selection screen. Made-up tracks: k, k1 and k2
// (the screen's), m (the story's), t (the title's); effect loop e, voice v.

const SOUNDS: [&str; 6] = ["k.bgm", "m.bgm", "t.bgm", "e.sed", "k1.bgm", "k2.bgm"];
const K_FILE: i32 = 10;
const M_FILE: i32 = 11;
const E_FILE: i32 = 13;

/// Twenty seconds that rise steadily, so the level tells the position.
fn ramp_wav() -> Vec<u8> {
    let raw: Vec<u8> = (0..160_000)
        .flat_map(|i| (500 + (i / 8) as i16).to_le_bytes())
        .collect();
    concat(&[
        b"RIFF".to_vec(),
        u32le(36 + raw.len() as u32),
        b"WAVEfmt ".to_vec(),
        u32le(16),
        u16le(1),
        u16le(1),
        u32le(8_000),
        u32le(16_000),
        u16le(2),
        u16le(16),
        b"data".to_vec(),
        u32le(raw.len() as u32),
        raw,
    ])
}

fn music(file: i32) -> Vec<u8> {
    instruction(0x0A, &i32le(file))
}

/// Restoring a line applies its music, so it names the one that plays there.
fn line(command: i32, music: i32) -> Vec<u8> {
    let words = [command, 0, music, -1, -1, -1, -1, -1, -1, -1, 1];
    let payload: Vec<u8> = words.iter().flat_map(|value| i32le(*value)).collect();
    instruction(0x07, &payload)
}

/// `before`, m, loop e, a voiced line, save point, the call, a line, k, a
/// line, m, a line.
fn music_script(before: Vec<Vec<u8>>) -> Vec<u8> {
    let mut code = vec![
        music(M_FILE),
        instruction(0x09, &concat(&[vec![1], i32le(E_FILE)])),
        line(0, M_FILE),
    ];
    code.extend(before);
    code.extend([
        instruction(0x19, &u32le(0)),
        set_inst(12, 99),
        program_call(1, 14),
        // Ordinary play starts nothing from a line's fields.
        line(1, M_FILE),
        music(K_FILE),
        line(2, K_FILE),
        music(M_FILE),
        line(3, M_FILE),
        instruction(0x04, b""),
    ]);
    build_script(
        &code,
        3,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

struct MusicGame {
    _tmp: TempDir,
    dir: PathBuf,
    saves: PathBuf,
}

fn music_game_with(before: Vec<Vec<u8>>) -> MusicGame {
    let tmp = TempDir::new("selection_music");
    let dir = tmp.path.join("game");
    let mut message = MessageBuilder::default();
    let mut voiced = MessageItem::text("zero");
    voiced.voices = vec!["v".into()];
    message.messages = vec![
        voiced,
        MessageItem::text("one"),
        MessageItem::text("two"),
        MessageItem::text("three"),
    ];
    message.commands = (0..4).map(|i| (-1, vec![i])).collect();
    write_fixture_game_with_sounds(&dir, (5, 8), &music_script(before), &message, &SOUNDS);
    let saves = tmp.path.join("save");
    MusicGame {
        _tmp: tmp,
        dir,
        saves,
    }
}

fn music_game() -> MusicGame {
    music_game_with(Vec::new())
}

fn with_tracks(tracks: Value) -> Value {
    let mut pack = explicit_pack_value();
    pack["bgm_ref"] = tracks;
    pack
}

fn music_options(game: &MusicGame, pack: Value) -> PlayOptions {
    PlayOptions {
        audio: true,
        font: false,
        window_size: Some((1280, 720)),
        save_dir: Some(game.saves.to_string_lossy().into_owned()),
        config_enabled: false,
        selection_pack: Some(SelectionPack::from_value(&pack).unwrap()),
        title_pack: Some(
            TitlePack::from_value(&json!({"title": {"bgm_ref": "t"}})).unwrap(),
        ),
        original_save_banner: Some([0x41; 32]),
        ..PlayOptions::default()
    }
}

fn music_app_with(game: &MusicGame, options: PlayOptions) -> InteractiveApp {
    let runtime = runtime_for(&game.dir, (5, 8), "9");
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut app = InteractiveApp::new(runtime, sdl, options).unwrap();
    app.setup_display();
    app
}

fn music_app(game: &MusicGame) -> InteractiveApp {
    music_app_with(game, music_options(game, with_tracks(json!("k"))))
}

fn playing(app: &InteractiveApp) -> Option<String> {
    app.audio_player.as_ref().unwrap().bgm_stored_filename()
}

/// Whether (voice, any effect) sound.
fn others(app: &InteractiveApp) -> (bool, bool) {
    let keys = app.audio_player.as_ref().unwrap().active_keys();
    (
        keys.iter()
            .any(|k| matches!(k, ChannelKey::Voice | ChannelKey::VoiceSlot(_))),
        keys.iter().any(|k| matches!(k, ChannelKey::Se(_, _))),
    )
}

/// Play for `seconds`; the last sample rises with the position of what sounds.
fn listen(app: &mut InteractiveApp, seconds: f64) -> i16 {
    let pcm = app.update_audio(Some((seconds * 44_100.0) as usize));
    let tail = &pcm[pcm.len() - 2..];
    i16::from_le_bytes([tail[0], tail[1]])
}

/// Only the track sounds, and from its start.
#[track_caller]
fn assert_starts(app: &mut InteractiveApp, track: &str) {
    assert_eq!(playing(app).as_deref(), Some(track));
    let level = listen(app, 0.01);
    assert!(level <= 520, "{track} did not start over: {level}");
}

#[track_caller]
fn assert_goes_on(app: &mut InteractiveApp, track: &str, level: i16) -> i16 {
    assert_eq!(playing(app).as_deref(), Some(track));
    let now = listen(app, 0.01);
    assert!(now >= level, "{track} restarted: {now} < {level}");
    now
}

fn press(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown(key));
    app.handle_event(&InputEvent::keyup(key));
}

fn current_line(app: &InteractiveApp) -> Option<String> {
    let text = app.runtime.vm.current_text.as_ref()?;
    text.get("text")?.as_str().map(str::to_string)
}

fn wait_for_line(app: &mut InteractiveApp, wanted: &str) {
    for _ in 0..600 {
        if app.waiting_text && !app.text_revealing() && current_line(app).as_deref() == Some(wanted)
        {
            return;
        }
        app.logic_tick();
    }
    panic!("line {wanted} not reached");
}

/// Leave the voiced first line, which opens the screen.
fn open_from_story(app: &mut InteractiveApp) {
    wait_for_line(app, "zero");
    press(app, SDLK_RETURN);
    open_modal(app);
}

/// Take the always-enabled action.
fn choose(app: &mut InteractiveApp) {
    set_availability_disabled(app);
    set_var(app, 66, 0);
    app.present_frame().unwrap();
    click_rect(app, SELECTION_CARD_RECTS[5]);
    assert!(!app.selection_active());
}

#[test]
fn the_screen_starts_its_track_and_keeps_it() {
    let game = music_game();
    let mut app = music_app(&game);
    wait_for_line(&mut app, "zero");
    listen(&mut app, 0.1);
    assert_eq!(playing(&app).as_deref(), Some("m.ogg"));
    assert_eq!(others(&app), (true, true));

    open_from_story(&mut app);
    assert_eq!(others(&app), (false, false));
    assert_starts(&mut app, "k.ogg");
    let level = listen(&mut app, 20.5);
    assert!(level > 0, "the track does not loop");
    assert_eq!(playing(&app).as_deref(), Some("k.ogg"));

    // A branch page and the load screen, left without loading.
    let mut level = listen(&mut app, 0.5);
    set_availability_disabled(&mut app);
    set_var(&mut app, 61, 0);
    app.present_frame().unwrap();
    click_rect(&mut app, SELECTION_CARD_RECTS[3]);
    assert!(app.selection_screen.as_ref().unwrap().branch_page().is_some());
    level = assert_goes_on(&mut app, "k.ogg", level);
    click_branch_option(&mut app, "close");
    app.present_frame().unwrap();
    click_rect(&mut app, SELECTION_COMMAND_BUTTON_RECTS[2]);
    assert!(app.system_active);
    level = assert_goes_on(&mut app, "k.ogg", level);
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.system_active);
    assert_goes_on(&mut app, "k.ogg", level);
}

#[test]
fn the_track_stays_until_the_next_music_instruction() {
    let game = music_game();
    let mut app = music_app(&game);
    open_from_story(&mut app);
    let mut level = listen(&mut app, 2.0);
    choose(&mut app);
    wait_for_line(&mut app, "one");
    assert_eq!(others(&app), (false, false));
    level = assert_goes_on(&mut app, "k.ogg", level);
    // The script names the same track.
    press(&mut app, SDLK_RETURN);
    wait_for_line(&mut app, "two");
    assert_goes_on(&mut app, "k.ogg", level);
    press(&mut app, SDLK_RETURN);
    wait_for_line(&mut app, "three");
    assert_eq!(others(&app), (false, false));
    assert_starts(&mut app, "m.ogg");
}

#[test]
fn from_silence_and_with_the_track_already_playing() {
    let silent = music_game_with(vec![music(-1)]);
    let mut app = music_app(&silent);
    open_from_story(&mut app);
    assert_starts(&mut app, "k.ogg");

    let game = music_game_with(vec![music(K_FILE), line(1, K_FILE)]);
    for reference in ["k", "k.bgm", "bgm:k.ogg"] {
        let mut app = music_app_with(&game, music_options(&game, with_tracks(json!(reference))));
        wait_for_line(&mut app, "zero");
        press(&mut app, SDLK_RETURN);
        wait_for_line(&mut app, "one");
        listen(&mut app, 2.0);
        press(&mut app, SDLK_RETURN);
        open_modal(&mut app);
        // Two seconds in, not back at the start.
        assert!(listen(&mut app, 0.01) > 1_500);
    }
}

#[test]
fn a_muted_track_starts_when_settings_close() {
    let game = music_game();
    // The Audio switch of the settings screen.
    let mut options = music_options(&game, with_tracks(json!("k")));
    options.audio = false;
    let mut app = music_app_with(&game, options);
    open_from_story(&mut app);
    app.open_system_page(SystemPage::Config, 0);
    press(&mut app, SDLK_RIGHT);
    app.close_system_menu();
    assert!(app.selection_active());
    assert_starts(&mut app, "k.ogg");

    // The music mute of the sound settings.
    let mut app = music_app(&game);
    wait_for_line(&mut app, "zero");
    let set_muted = |app: &mut InteractiveApp, muted: bool| {
        app.runtime.audio_settings.bgm_muted = Some(muted);
        let settings = app.runtime.audio_settings.clone();
        app.audio_player.as_mut().unwrap().set_audio_settings(settings);
    };
    set_muted(&mut app, true);
    press(&mut app, SDLK_RETURN);
    open_modal(&mut app);
    assert_eq!(playing(&app), None);
    app.open_system_page(SystemPage::Config, 0);
    set_muted(&mut app, false);
    app.close_system_menu();
    assert_starts(&mut app, "k.ogg");

    // Closing settings again does not restart it.
    let level = listen(&mut app, 2.0);
    app.open_system_page(SystemPage::Config, 0);
    app.close_system_menu();
    assert_goes_on(&mut app, "k.ogg", level);
}

/// Loads `slot` after the track has run a while and checks it starts over.
fn assert_load_starts_the_track(app: &mut InteractiveApp, load: impl Fn(&mut InteractiveApp)) {
    listen(app, 1.0);
    load(app);
    open_modal(app);
    assert_eq!(others(app), (false, false));
    assert_starts(app, "k.ogg");
}

#[test]
fn every_load_of_the_screen_starts_the_track_over() {
    let game = music_game();
    let mut app = music_app(&game);
    open_from_story(&mut app);
    assert!(app.save_slot(1));
    assert!(app.quick_save());
    // A branch page save.
    set_availability_disabled(&mut app);
    set_var(&mut app, 61, 0);
    app.present_frame().unwrap();
    click_rect(&mut app, SELECTION_CARD_RECTS[3]);
    assert!(app.save_slot(2));

    let own = |slot| move |app: &mut InteractiveApp| assert!(app.load_slot(slot));
    assert_load_starts_the_track(&mut app, own(1));
    assert_load_starts_the_track(&mut app, own(2));
    assert!(app.selection_screen.as_ref().unwrap().branch_page().is_some());
    assert_load_starts_the_track(&mut app, |app| assert!(app.quick_load_now()));

    // From the story, with another track and a voice.
    choose(&mut app);
    press(&mut app, SDLK_RETURN);
    assert_load_starts_the_track(&mut app, own(1));
    // From the title.
    app.handle_menu_command(kaguya_native::system::MenuCommand::Title);
    assert_starts(&mut app, "t.ogg");
    assert_load_starts_the_track(&mut app, own(1));

    // A save without the newer entries, recording other music.
    let path = game.saves.join("slot_0001.json");
    let mut json = slot_json(&path);
    json["app"].as_object_mut().unwrap().remove("selection");
    let bgm = &mut json["state"]["audio_state"]["bgm"];
    assert_eq!(bgm["name"], "k.ogg");
    *bgm = json!({"name": "m.ogg", "filename": "m.ogg"});
    write_slot_json(&path, &json);
    assert_load_starts_the_track(&mut app, own(1));

    // The original format alone.
    fs::remove_file(&path).unwrap();
    assert_load_starts_the_track(&mut app, own(1));
    app.handle_menu_command(kaguya_native::system::MenuCommand::Title);
    assert_load_starts_the_track(&mut app, own(1));
}

#[test]
fn loading_elsewhere_stops_the_track_and_a_failed_load_changes_nothing() {
    let game = music_game();
    let mut app = music_app(&game);
    wait_for_line(&mut app, "zero");
    assert!(app.save_slot(1));
    listen(&mut app, 0.5);

    // A failed load leaves voice, effect and music where they were.
    let before = app.runtime.vm.audio_state.to_json();
    let level = listen(&mut app, 0.01);
    fs::write(game.saves.join("slot_0002.json"), "not a save").unwrap();
    assert!(!app.load_slot(2));
    app.dismiss_message();
    app.system_active = false;
    assert_eq!(app.runtime.vm.audio_state.to_json(), before);
    assert_eq!(others(&app), (true, true));
    assert!(listen(&mut app, 0.01) >= level);

    open_from_story(&mut app);
    let level = listen(&mut app, 2.0);
    assert!(!app.load_slot(2));
    app.dismiss_message();
    app.system_active = false;
    assert_goes_on(&mut app, "k.ogg", level);

    // A save made before the screen: its own music, not the screen's track.
    assert!(app.load_slot(1));
    assert!(!app.selection_active());
    listen(&mut app, 0.01);
    assert_eq!(playing(&app).as_deref(), Some("m.ogg"));
}

#[test]
fn one_track_per_time_of_day() {
    let game = music_game();
    for (time, track) in [(0, "k.ogg"), (1, "k1.ogg"), (2, "k2.ogg"), (7, "k.ogg"), (-1, "k.ogg")] {
        let mut app = music_app_with(
            &game,
            music_options(&game, with_tracks(json!(["k", "k1", "k2"]))),
        );
        wait_for_line(&mut app, "zero");
        set_var(&mut app, 45, time);
        press(&mut app, SDLK_RETURN);
        open_modal(&mut app);
        assert_starts(&mut app, track);
    }
}

#[test]
fn five_card_screen_uses_the_first_track_for_times_without_a_clock() {
    let game = music_game();
    for (time, track) in [(0, "k.ogg"), (1, "k1.ogg"), (2, "k.ogg")] {
        let mut pack = with_tracks(json!(["k", "k1", "k2"]));
        pack["five_card"] = json!({});
        let mut app = music_app_with(&game, music_options(&game, pack));
        wait_for_line(&mut app, "zero");
        set_var(&mut app, 45, time);
        press(&mut app, SDLK_RETURN);
        open_modal(&mut app);
        assert_starts(&mut app, track);
    }
}

#[test]
fn ui_pack_without_a_selection_section_leaves_the_music() {
    let game = music_game();
    let mut ui = explicit_pack_value();
    ui["five_card"] = json!({});
    let mut options = music_options(&game, explicit_pack_value());
    options.selection_pack = None;
    options.ui_pack = Some(UiPack::from_value(&ui).unwrap());
    let mut app = music_app_with(&game, options);
    open_from_story(&mut app);
    let screen = app.selection_screen.as_ref().unwrap();
    assert_eq!(screen.layout, SelectionLayoutKind::FiveCard);
    listen(&mut app, 0.1);
    assert_eq!(playing(&app).as_deref(), Some("m.ogg"));
}

#[test]
fn quitting_to_the_title_starts_the_title_track() {
    let game = music_game();
    let mut app = music_app(&game);
    open_from_story(&mut app);
    listen(&mut app, 2.0);
    app.handle_menu_command(kaguya_native::system::MenuCommand::Title);
    assert!(app.title_menu_active);
    assert_starts(&mut app, "t.ogg");
}

#[test]
fn the_track_change_is_logged_like_the_music_instruction() {
    let game = music_game();
    let mut app = music_app(&game);
    open_from_story(&mut app);
    let event = app
        .runtime
        .events()
        .iter()
        .find(|e| e.data.get("source") == Some(&json!("selection_screen")))
        .expect("selection music event");
    assert_eq!(event.kind, "audio");
    for (key, value) in [("command", "bgm"), ("action", "play"), ("name", "k.ogg")] {
        assert_eq!(event.data.get(key), Some(&json!(value)), "{key}");
    }
}

#[test]
fn the_track_may_come_from_the_ui_pack_and_its_absence_changes_nothing() {
    let game = music_game();
    // With no selection pack the UI pack supplies the selection data.
    let mut ui = explicit_pack_value();
    ui["selection"] = json!({"bgm_ref": "k1"});
    let mut options = music_options(&game, explicit_pack_value());
    options.selection_pack = None;
    options.ui_pack = Some(UiPack::from_value(&ui).unwrap());
    let mut app = music_app_with(&game, options);
    open_from_story(&mut app);
    assert_starts(&mut app, "k1.ogg");

    // An explicit selection pack supplies all of it, a missing track included.
    let mut options = music_options(&game, explicit_pack_value());
    options.ui_pack = Some(UiPack::from_value(&ui).unwrap());
    let mut app = music_app_with(&game, options);
    open_from_story(&mut app);
    assert_eq!(playing(&app).as_deref(), Some("m.ogg"));

    // The selection pack's entry comes first.
    let mut options = music_options(&game, with_tracks(json!("k2")));
    options.ui_pack =
        Some(UiPack::from_value(&json!({"selection": {"bgm_ref": "k1"}})).unwrap());
    let mut app = music_app_with(&game, options);
    open_from_story(&mut app);
    assert_starts(&mut app, "k2.ogg");

    let mut app = music_app_with(&game, music_options(&game, explicit_pack_value()));
    wait_for_line(&mut app, "zero");
    let level = listen(&mut app, 0.5);
    press(&mut app, SDLK_RETURN);
    open_modal(&mut app);
    assert_eq!(others(&app), (false, false));
    assert_eq!(playing(&app).as_deref(), Some("m.ogg"));
    assert!(level > 0);
}

#[test]
fn selection_track_entry_is_validated() {
    let pack = SelectionPack::from_value(&with_tracks(json!(" bgm:k.ogg "))).unwrap();
    assert_eq!(pack.bgm_ref, [Some("bgm:k.ogg".to_string())]);
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
    for (bad, kept) in [
        (json!(""), 0),
        (json!(3), 0),
        (json!([]), 0),
        (json!(["a", "b", "c", "d"]), 0),
        (json!(["a", 5]), 2),
    ] {
        let pack = SelectionPack::from_value(&with_tracks(bad.clone())).unwrap();
        assert_eq!(pack.bgm_ref.len(), kept, "{bad}");
        assert_eq!(pack.warnings.len(), 1, "{bad}: {:?}", pack.warnings);
        let ui = UiPack::from_value(&json!({"selection": {"bgm_ref": bad}})).unwrap();
        assert_eq!(ui.selection_bgm_ref.len(), kept);
        assert_eq!(ui.warnings.len(), 1, "{:?}", ui.warnings);
    }
    let pack = SelectionPack::from_value(&explicit_pack_value()).unwrap();
    assert!(pack.bgm_ref.is_empty() && pack.warnings.is_empty());
    let ui = UiPack::from_value(&json!({"selection": {}})).unwrap();
    assert!(ui.selection_bgm_ref.is_empty() && ui.warnings.is_empty());
}

// ---------------------------------------------------------------------------
// The menu over the selection screen

fn menu_app(tmp: &TempDir) -> InteractiveApp {
    let dir = tmp.path.join("game");
    write_fixture_game(&dir, (5, 8), &plain_call_script((5, 8)));
    let pack = Some(explicit_pack_value());
    let mut app = app_for(&dir, &tmp.path.join("save"), pack, Some([0x41; 32]), (5, 8));
    open_modal(&mut app);
    set_availability_disabled(&mut app);
    set_var(&mut app, 66, 0);
    set_var(&mut app, 61, 0);
    app.present_frame().unwrap();
    app
}

fn labels(app: &InteractiveApp) -> Vec<String> {
    app.system_menu_options()
}

/// Press Enter on the named entry of the menu's main page.
fn choose_entry(app: &mut InteractiveApp, label: &str) {
    assert!(app.system_active);
    let index = labels(app).iter().position(|l| l == label).unwrap();
    app.system_selected_index = index;
    press(app, SDLK_RETURN);
}

fn held(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown(key));
    for _ in 0..3 {
        app.handle_event(&InputEvent::keydown_full(key, 0, true, 0));
    }
    app.handle_event(&InputEvent::keyup(key));
}

#[track_caller]
fn assert_waiting(app: &mut InteractiveApp) {
    assert!(app.selection_active() && !app.system_active);
    assert!(!app.title_return_confirm_active);
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 55);
    assert_eq!(app.runtime.vm.vars.get(700).unwrap(), 0);
}

fn center(rect: Rect) -> (f32, f32) {
    (
        (rect.x + rect.width / 2) as f32,
        (rect.y + rect.height / 2) as f32,
    )
}

fn button(app: &mut InteractiveApp, down: bool, button: u32, (x, y): (f32, f32)) {
    app.handle_event(&InputEvent::mouse_button(down, button, x, y, None));
}

#[test]
fn menu_keys_open_the_menu_and_it_leaves_the_screen_as_it_was() {
    let tmp = TempDir::new("selection_menu_keys");
    let mut app = menu_app(&tmp);
    for auto in [false, true] {
        if auto {
            app.present_frame().unwrap();
            click_rect(&mut app, SELECTION_COMMAND_BUTTON_RECTS[4]);
        }
        let modes = (app.auto_mode, app.skip_mode, app.runtime.auto_flags);
        assert_eq!(app.auto_mode, auto);
        for key in [SDLK_ESCAPE, SDLK_TAB, SDLK_F10] {
            press(&mut app, key);
            assert!(app.system_active);
            assert_eq!(
                labels(&app),
                ["Save", "Load", "Config", "Return to title", "Resume", "Quit"]
            );
            app.present_frame().unwrap();
            for ignored in [SDLK_A, SDLK_S, SDLK_BACKSPACE] {
                press(&mut app, ignored);
                if !app.system_active {
                    press(&mut app, SDLK_ESCAPE);
                }
            }
            press(&mut app, SDLK_ESCAPE);
            assert_waiting(&mut app);
        }
        press(&mut app, SDLK_ESCAPE);
        press(&mut app, SDLK_F10);
        assert_waiting(&mut app);
        press(&mut app, SDLK_TAB);
        choose_entry(&mut app, "Resume");
        assert_waiting(&mut app);
        for _ in 0..600 {
            app.logic_tick();
        }
        assert_waiting(&mut app);
        assert_eq!(
            (app.auto_mode, app.skip_mode, app.runtime.auto_flags),
            modes
        );
    }
}

#[test]
fn a_held_menu_key_acts_once() {
    let tmp = TempDir::new("selection_menu_held");
    let mut app = menu_app(&tmp);
    for key in [SDLK_ESCAPE, SDLK_F10, SDLK_TAB] {
        held(&mut app, key);
        assert!(app.system_active, "key {key}");
        app.close_system_menu();
    }
    for key in [SDLK_ESCAPE, SDLK_F10] {
        press(&mut app, SDLK_ESCAPE);
        held(&mut app, key);
        assert_waiting(&mut app);
    }
    // A held Enter does not answer the prompt it has just opened.
    press(&mut app, SDLK_ESCAPE);
    app.system_selected_index = 3;
    held(&mut app, SDLK_RETURN);
    assert!(app.title_return_confirm_active);
    held(&mut app, SDLK_ESCAPE);
    assert_waiting(&mut app);
}

#[test]
fn escape_on_a_branch_page_then_escape_again() {
    let tmp = TempDir::new("selection_c46");
    let mut app = menu_app(&tmp);
    click_rect(&mut app, SELECTION_CARD_RECTS[3]);
    let page = |app: &InteractiveApp| app.selection_screen.as_ref().unwrap().branch_page();
    assert!(page(&app).is_some());
    for key in [SDLK_TAB, SDLK_F10] {
        press(&mut app, key);
        assert!(!app.system_active);
        assert!(page(&app).is_some());
    }
    held(&mut app, SDLK_ESCAPE);
    assert!(page(&app).is_none());
    assert_waiting(&mut app);
    press(&mut app, SDLK_ESCAPE);
    assert!(app.system_active);
}

#[test]
fn the_menu_keeps_clicks_and_keys_from_the_screen() {
    let tmp = TempDir::new("selection_menu_input");
    let mut app = menu_app(&tmp);
    let card = center(SELECTION_CARD_RECTS[5]);
    let hover = InputEvent::mouse_motion(card.0, card.1, 0.0, 0.0, None);

    // A card held down when the menu opens is not chosen on release.
    app.handle_event(&hover);
    button(&mut app, true, SDL_BUTTON_LEFT, card);
    press(&mut app, SDLK_ESCAPE);
    press(&mut app, SDLK_ESCAPE);
    button(&mut app, false, SDL_BUTTON_LEFT, card);
    assert_waiting(&mut app);

    // Nor is a hovered card by the Enter that closes the menu, or a later one.
    app.handle_event(&hover);
    press(&mut app, SDLK_ESCAPE);
    choose_entry(&mut app, "Resume");
    assert_waiting(&mut app);
    press(&mut app, SDLK_RETURN);
    assert_waiting(&mut app);

    // Right-click closes; a click behind the menu reaches nothing.
    press(&mut app, SDLK_ESCAPE);
    app.present_frame().unwrap();
    app.handle_event(&hover);
    button(&mut app, true, SDL_BUTTON_RIGHT, card);
    button(&mut app, false, SDL_BUTTON_RIGHT, card);
    assert_waiting(&mut app);
    press(&mut app, SDLK_ESCAPE);
    app.present_frame().unwrap();
    let corner = (5.0, 5.0);
    for point in [corner, center(SELECTION_COMMAND_BUTTON_RECTS[0])] {
        button(&mut app, true, SDL_BUTTON_LEFT, point);
        button(&mut app, false, SDL_BUTTON_LEFT, point);
        if !app.system_active {
            press(&mut app, SDLK_ESCAPE);
        }
    }
    assert!(app.selection_active());
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 55);
}

#[test]
fn menu_return_to_title_asks_and_quit_quits() {
    let tmp = TempDir::new("selection_menu_title");
    let mut app = menu_app(&tmp);
    press(&mut app, SDLK_ESCAPE);
    choose_entry(&mut app, "Return to title");
    assert!(app.title_return_confirm_active && !app.system_active);
    press(&mut app, SDLK_ESCAPE);
    assert_waiting(&mut app);
    press(&mut app, SDLK_ESCAPE);
    choose_entry(&mut app, "Return to title");
    press(&mut app, SDLK_RETURN);
    assert!(app.title_menu_active && !app.selection_active());
    assert_ne!(app.runtime.vm.vars.get(700).unwrap(), 55);

    let tmp = TempDir::new("selection_menu_quit");
    let mut app = menu_app(&tmp);
    press(&mut app, SDLK_ESCAPE);
    choose_entry(&mut app, "Quit");
    assert!(app.quit_requested);
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 55);
}

#[test]
fn menu_save_and_load_equal_the_command_strip() {
    let tmp = TempDir::new("selection_menu_save");
    let mut saved = Vec::new();
    for (name, through_menu) in [("strip", false), ("menu", true)] {
        let tmp = TempDir::new(&format!("selection_menu_save_{name}"));
        let mut app = menu_app(&tmp);
        if through_menu {
            press(&mut app, SDLK_ESCAPE);
            choose_entry(&mut app, "Save");
        } else {
            click_rect(&mut app, SELECTION_COMMAND_BUTTON_RECTS[3]);
            // The pointer's highlight on that button would be in the thumbnail.
            app.selection_screen.as_mut().unwrap().set_hover(None);
        }
        assert_eq!(app.system_page, SystemPage::Save);
        app.present_frame().unwrap();
        press(&mut app, SDLK_RETURN);
        app.present_frame().unwrap();
        press(&mut app, SDLK_RETURN);
        let save = tmp.path.join("save");
        let mut json = slot_json(&save.join("slot_0001.json"));
        // Only the time of saving and the directory may differ.
        let text = {
            for key in ["date", "timestamp", "saved_at"] {
                remove_key(&mut json, key);
            }
            json.to_string()
                .replace(&tmp.path.to_string_lossy().into_owned(), "")
        };
        let thumbnail = fs::read_dir(&save)
            .unwrap()
            .map(|entry| entry.unwrap().path())
            .find(|path| path.extension().is_some_and(|ext| ext == "png"))
            .map(|path| fs::read(path).unwrap());
        assert!(thumbnail.is_some());
        saved.push((text, thumbnail));
    }
    assert_eq!(saved[0], saved[1]);

    // Load: cancelling returns to the screen, confirming reopens it.
    let mut app = menu_app(&tmp);
    assert!(app.save_slot(1));
    press(&mut app, SDLK_ESCAPE);
    choose_entry(&mut app, "Load");
    assert_eq!(app.system_page, SystemPage::Load);
    press(&mut app, SDLK_ESCAPE);
    assert_waiting(&mut app);
    press(&mut app, SDLK_ESCAPE);
    choose_entry(&mut app, "Load");
    app.present_frame().unwrap();
    press(&mut app, SDLK_RETURN);
    app.present_frame().unwrap();
    press(&mut app, SDLK_RETURN);
    assert_waiting(&mut app);
}

fn remove_key(value: &mut Value, key: &str) {
    match value {
        Value::Object(map) => {
            map.remove(key);
            map.values_mut().for_each(|v| remove_key(v, key));
        }
        Value::Array(list) => list.iter_mut().for_each(|v| remove_key(v, key)),
        _ => {}
    }
}

/// Open the menu's settings and move to the given row.
fn open_settings(app: &mut InteractiveApp, row: usize) {
    press(app, SDLK_ESCAPE);
    choose_entry(app, "Config");
    assert_eq!(app.system_page, SystemPage::Config);
    for _ in 0..row {
        press(app, SDLK_DOWN);
    }
}

#[test]
fn volume_raised_from_zero_is_heard_on_the_loaded_screen() {
    let game = music_game();
    let mut app = music_app(&game);
    open_from_story(&mut app);
    assert!(app.save_slot(1));
    // BGM volume down to 0, then the save is loaded.
    open_settings(&mut app, 2);
    for _ in 0..20 {
        press(&mut app, SDLK_LEFT);
    }
    press(&mut app, SDLK_F10);
    assert!(app.load_slot(1));
    open_modal(&mut app);
    assert_eq!(playing(&app).as_deref(), Some("k.ogg"));
    assert_eq!(listen(&mut app, 10.0), 0);
    let result = app.runtime.vm.vars.get(12).unwrap();

    open_settings(&mut app, 2);
    for _ in 0..20 {
        press(&mut app, SDLK_RIGHT);
    }
    // Heard with the menu still open, ten seconds into the ramp.
    let level = listen(&mut app, 0.01);
    assert!(level > 5_000, "restarted or silent: {level}");
    press(&mut app, SDLK_ESCAPE);
    press(&mut app, SDLK_ESCAPE);
    assert!(app.selection_active() && !app.system_active);
    assert_goes_on(&mut app, "k.ogg", level);
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), result);
}

#[test]
fn audio_switched_on_from_the_menu_is_heard_at_once() {
    let game = music_game();
    let mut options = music_options(&game, with_tracks(json!("k")));
    options.audio = false;
    let mut app = music_app_with(&game, options);
    open_from_story(&mut app);
    open_settings(&mut app, 0);
    press(&mut app, SDLK_RIGHT);
    assert_starts(&mut app, "k.ogg");
    let level = listen(&mut app, 2.0);
    // Choosing ON again and closing do not restart it.
    press(&mut app, SDLK_RIGHT);
    let level = assert_goes_on(&mut app, "k.ogg", level);
    press(&mut app, SDLK_F10);
    assert_goes_on(&mut app, "k.ogg", level);
}

#[test]
fn the_preview_keeps_its_escape_behaviour() {
    let tmp = TempDir::new("selection_menu_preview");
    let dir = tmp.path.join("game");
    write_fixture_game(&dir, (5, 8), &plain_call_script((5, 8)));
    let pack = Some(explicit_pack_value());
    let mut app = app_for(&dir, &tmp.path.join("save"), pack, None, (5, 8));
    open_modal(&mut app);
    app.selection_preview = true;
    app.selection_screen.as_mut().unwrap().preview = true;
    for key in [SDLK_TAB, SDLK_F10] {
        press(&mut app, key);
        assert!(app.selection_active() && !app.system_active);
    }
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.selection_active() && !app.system_active);
}

// ---- function keys on the selection screen --------------------------------

const FUNCTION_KEYS: [u32; 5] = [SDLK_F5, SDLK_F6, SDLK_F7, SDLK_F8, SDLK_F9];

fn key_down(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown(key));
}

fn key_up(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keyup(key));
}

fn tap(app: &mut InteractiveApp, key: u32) {
    key_down(app, key);
    key_up(app, key);
}

fn repeat(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown_full(key, 0, true, 0x300));
}

/// A grouped-route app on the main view with the likability screen enabled.
fn keys_app(name: &str) -> (TempDir, PathBuf, InteractiveApp) {
    let tmp = TempDir::new(name);
    let dir = image_cache_path(&tmp, "game");
    let save_dir = tmp.path.join("save");
    let mut app = app_for(
        &dir,
        &save_dir,
        Some(explicit_pack_value()),
        Some([0x41; 32]),
        (5, 8),
    );
    let ui = json!({
        "schema_version": 1,
        "display_labels": {"likability": {"overview_heading": "Status"}}
    });
    app.ui_pack = Some(UiPack::from_value(&ui).unwrap());
    (tmp, save_dir, app)
}

fn quick_saves(save_dir: &Path) -> usize {
    (1..=8)
        .filter(|slot| save_dir.join(format!("qsave{slot:02}.dat")).is_file())
        .count()
}

#[track_caller]
fn assert_idle(app: &InteractiveApp, save_dir: &Path) {
    assert!(app.selection_active());
    assert!(!app.system_active, "a save or load screen opened");
    assert!(!app.likability_active);
    assert_eq!(quick_saves(save_dir), 0);
}

#[test]
fn f5_and_f6_open_the_screens_and_come_back() {
    let (_tmp, _save, mut app) = keys_app("keys_47");
    open_modal(&mut app);
    for (key, page) in [(SDLK_F5, SystemPage::Save), (SDLK_F6, SystemPage::Load)] {
        tap(&mut app, key);
        assert!(app.system_active, "{page:?}");
        assert_eq!(app.system_page, page);
        tap(&mut app, SDLK_ESCAPE);
        assert!(!app.system_active);
        assert!(app.selection_active());
        assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);
    }
    app.close();
}

#[test]
fn f7_saves_silently_and_f8_loads_it() {
    let (_tmp, save_dir, mut app) = keys_app("keys_48");
    open_modal(&mut app);
    set_var(&mut app, 56, 3);
    tap(&mut app, SDLK_F7);
    assert_eq!(quick_saves(&save_dir), 1);
    assert!(!app.system_active);
    assert!(app.open_message().is_none());
    assert!(app.selection_active());
    set_var(&mut app, 56, -1);
    tap(&mut app, SDLK_F8);
    open_modal(&mut app);
    assert_eq!(app.runtime.vm.vars.get(12).unwrap(), 99);
    assert!(
        app.runtime
            .events()
            .iter()
            .any(|e| e.kind == "selection_screen_discard"),
        "nothing was loaded"
    );
    app.close();
}

#[test]
fn f9_opens_likability_only_when_enabled() {
    let (_tmp, _save, mut app) = keys_app("keys_49");
    open_modal(&mut app);
    tap(&mut app, SDLK_F9);
    assert!(app.likability_active);
    app.close_likability_screen();
    assert!(app.selection_active());
    app.ui_pack = None;
    let (_tmp, save_dir, mut off) = keys_app("keys_49_off");
    off.ui_pack = None;
    open_modal(&mut off);
    tap(&mut off, SDLK_F9);
    assert_idle(&off, &save_dir);
    app.close();
    off.close();
}

#[test]
fn a_held_key_acts_once() {
    let (_tmp, save_dir, mut app) = keys_app("keys_50");
    open_modal(&mut app);
    key_down(&mut app, SDLK_F7);
    for _ in 0..120 {
        app.logic_tick();
        repeat(&mut app, SDLK_F7);
        key_down(&mut app, SDLK_F7);
    }
    assert_eq!(quick_saves(&save_dir), 1);
    key_up(&mut app, SDLK_F7);
    tap(&mut app, SDLK_F7);
    assert_eq!(quick_saves(&save_dir), 2);
    app.close();

    // Already held when the screen opens.
    let (_tmp, save_dir, mut app) = keys_app("keys_50_open");
    key_down(&mut app, SDLK_F7);
    open_modal(&mut app);
    repeat(&mut app, SDLK_F7);
    key_down(&mut app, SDLK_F7);
    assert_idle(&app, &save_dir);
    key_up(&mut app, SDLK_F7);
    tap(&mut app, SDLK_F7);
    assert_eq!(quick_saves(&save_dir), 1);
    app.close();
}

#[test]
fn ctrl_blocks_the_function_keys() {
    let (_tmp, save_dir, mut app) = keys_app("keys_51");
    open_modal(&mut app);
    key_down(&mut app, SDLK_LCTRL);
    for key in FUNCTION_KEYS {
        tap(&mut app, key);
        assert_idle(&app, &save_dir);
    }
    key_up(&mut app, SDLK_LCTRL);
    tap(&mut app, SDLK_F5);
    assert!(app.system_active);
    app.close();
}

#[test]
fn a_branch_page_takes_no_function_key() {
    let (_tmp, save_dir, mut app) = keys_app("keys_52");
    open_modal(&mut app);
    app.present_frame().unwrap();
    click_rect(&mut app, SELECTION_CARD_RECTS[0]);
    assert!(app.selection_screen.as_ref().unwrap().is_branch_open());
    for key in FUNCTION_KEYS {
        tap(&mut app, key);
        assert_idle(&app, &save_dir);
    }
    // A press made on the page is not carried over to the main view.
    for key in FUNCTION_KEYS {
        key_down(&mut app, key);
    }
    click_branch_option(&mut app, "close");
    assert!(!app.selection_screen.as_ref().unwrap().is_branch_open());
    for key in FUNCTION_KEYS {
        repeat(&mut app, key);
        key_down(&mut app, key);
        assert_idle(&app, &save_dir);
        key_up(&mut app, key);
    }
    // The main view takes them again.
    tap(&mut app, SDLK_F5);
    assert!(app.system_active);
    app.close();
}

#[test]
fn a_screen_or_box_on_top_takes_no_function_key() {
    let (_tmp, save_dir, mut app) = keys_app("keys_53");
    open_modal(&mut app);
    tap(&mut app, SDLK_F6);
    assert_eq!(app.system_page, SystemPage::Load);
    tap(&mut app, SDLK_F7);
    assert_eq!(app.system_page, SystemPage::Load);
    assert_eq!(quick_saves(&save_dir), 0);
    tap(&mut app, SDLK_ESCAPE);
    // The program's menu, then the settings screen.
    tap(&mut app, SDLK_ESCAPE);
    assert!(app.system_active);
    tap(&mut app, SDLK_F7);
    app.open_system_page(SystemPage::Config, 0);
    tap(&mut app, SDLK_F7);
    assert_eq!(quick_saves(&save_dir), 0);
    app.close_system_menu();
    // Likability, then the return-to-title question.
    tap(&mut app, SDLK_F9);
    tap(&mut app, SDLK_F7);
    assert_eq!(quick_saves(&save_dir), 0);
    app.close_likability_screen();
    app.present_frame().unwrap();
    click_rect(&mut app, SELECTION_COMMAND_BUTTON_RECTS[9]);
    assert!(app.title_return_confirm_active);
    tap(&mut app, SDLK_F7);
    assert_eq!(quick_saves(&save_dir), 0);
    app.close();
}

#[test]
fn function_keys_do_nothing_during_a_scene_replay() {
    let (_tmp, save_dir, mut app) = keys_app("keys_replay");
    open_modal(&mut app);
    set_var(&mut app, 5, 1);
    for key in FUNCTION_KEYS {
        tap(&mut app, key);
        assert_idle(&app, &save_dir);
    }
    app.close();
}
