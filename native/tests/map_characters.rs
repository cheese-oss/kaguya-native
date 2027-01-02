//! Character map screen tests: opening, tabs, previews, buttons, results,
//! gauges, sounds, saving/loading and fallback lists, using synthetic
//! clean-room data only (a made-up character pack).

#[path = "common/mod.rs"]
mod common;

use std::fs;

use common::*;
use kaguya_native::audio::ChannelKey;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::map_screen::{MapHit, MapPhase, MapView};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_ESCAPE, SDLK_F5, SDLK_F6, SDLK_F7,
    SDLK_F8, SDLK_F9, SDLK_LCTRL, SDLK_RETURN, Sdl, SyntheticSDL3,
};
use kaguya_native::ui::{COMMAND_BUTTONS, Rect};
use kaguya_native::ui_pack::UiPack;
use serde_json::{Value, json};

const BG_A_COLOR: [u8; 4] = [190, 40, 50, 255];
const BG_B_COLOR: [u8; 4] = [40, 70, 190, 255];
const TAB_A_NORMAL: [u8; 4] = [120, 120, 120, 255];
const TAB_A_SELECTED: [u8; 4] = [255, 210, 60, 255];
const TAB_A_HOVER: [u8; 4] = [245, 160, 70, 255];
const TAB_A_PRESSED: [u8; 4] = [210, 110, 40, 255];
const TAB_B_NORMAL: [u8; 4] = [100, 110, 120, 255];
const TAB_B_SELECTED: [u8; 4] = [90, 240, 250, 255];
const TAB_B_HOVER: [u8; 4] = [110, 190, 240, 255];
const TAB_B_PRESSED: [u8; 4] = [60, 130, 190, 255];
const TAB_B_LOCKED: [u8; 4] = [70, 72, 78, 255];
const PREVIEW_A1: [u8; 4] = [220, 120, 220, 255];
const PREVIEW_A2: [u8; 4] = [240, 80, 160, 255];
const PREVIEW_B1: [u8; 4] = [120, 220, 120, 255];
const CONFIRM_NORMAL: [u8; 4] = [80, 190, 90, 255];
const CONFIRM_HOVER: [u8; 4] = [120, 240, 130, 255];
const CONFIRM_PRESSED: [u8; 4] = [50, 140, 60, 255];
const ONE_NORMAL: [u8; 4] = [200, 150, 50, 255];
const ONE_HOVER: [u8; 4] = [250, 200, 90, 255];
const ONE_PRESSED: [u8; 4] = [150, 100, 20, 255];
const TWO_NORMAL: [u8; 4] = [60, 140, 210, 255];
const TWO_HOVER: [u8; 4] = [100, 190, 250, 255];
const TWO_PRESSED: [u8; 4] = [30, 90, 150, 255];
const PANEL_COLOR: [u8; 4] = [75, 68, 80, 255];
const PORTRAIT_COLOR: [u8; 4] = [40, 210, 200, 255];
const MARK_COLOR: [u8; 4] = [250, 50, 220, 255];
const PLAIN_BACKDROP: [u8; 4] = [18, 26, 36, 255];

const TAB_A_RECT: Rect = Rect::new(40, 580, 160, 72);
const TAB_B_RECT: Rect = Rect::new(220, 580, 160, 72);
const PREVIEW_RECT: Rect = Rect::new(760, 80, 460, 220);
const CONFIRM_RECT: Rect = Rect::new(520, 400, 240, 90);
const OPTION_ONE_RECT: Rect = Rect::new(300, 400, 200, 90);
const OPTION_TWO_RECT: Rect = Rect::new(760, 400, 200, 90);
const PORTRAIT_RECT: Rect = Rect::new(80, 100, 220, 260);
const GAUGE_AREA: Rect = Rect::new(50, 60, 700, 300);
const GAUGE_PANEL_AT: [i32; 2] = [400, 70];
const GAUGE_PANEL_SIZE: (u32, u32) = (300, 260);
const MARK_SIZE: (u32, u32) = (20, 20);

const MARK_POSITIONS: [[[i32; 2]; 10]; 2] = [
    [
        [430, 120],
        [470, 120],
        [510, 120],
        [550, 120],
        [590, 120],
        [430, 160],
        [470, 160],
        [510, 160],
        [550, 160],
        [590, 160],
    ],
    [
        [430, 220],
        [470, 220],
        [510, 220],
        [550, 220],
        [590, 220],
        [430, 260],
        [470, 260],
        [510, 260],
        [550, 260],
        [590, 260],
    ],
];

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

fn ramp_wav() -> Vec<u8> {
    let raw: Vec<u8> = (0..80_000)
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

fn program_call(flags: u8, id: u16) -> Vec<u8> {
    instruction(0x14, &concat(&[vec![flags], u16le(id)]))
}

fn copy_var(dest: i32, source: i32) -> Vec<u8> {
    let mut payload = vec![0x20u8, 0u8];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(source));
    instruction(0x01, &payload)
}

fn save_title(title: &str) -> Vec<u8> {
    let raw = cp932(title);
    instruction(0x15, &concat(&[vec![raw.len() as u8], raw]))
}

fn main_script() -> Vec<u8> {
    build_script(
        &[
            instruction(0x19, &u32le(0)),
            save_title("PICK"),
            program_call(1, 2),
            copy_var(700, 12),
            copy_var(701, 13),
            instruction(0x04, b""),
        ],
        2,
        None,
        &[],
        b"",
    )
}

fn mark_at_json() -> Value {
    json!([
        MARK_POSITIONS[0].iter().map(|p| json!([p[0], p[1]])).collect::<Vec<_>>(),
        MARK_POSITIONS[1].iter().map(|p| json!([p[0], p[1]])).collect::<Vec<_>>()
    ])
}

fn character_pack_value() -> Value {
    json!({
        "schema_version": 1,
        "map": {
            "kind": "characters",
            "bgm_ref": "tune_pick",
            "variables": {
                "result": { "index": 12 },
                "choice": { "index": 13 }
            },
            "sounds": { "hover": "tick", "select": "tap", "confirm": "chime" },
            "gauge": {
                "mark": "dot.alp",
                "area": [GAUGE_AREA.x, GAUGE_AREA.y, GAUGE_AREA.width, GAUGE_AREA.height],
                "panel_at": [GAUGE_PANEL_AT[0], GAUGE_PANEL_AT[1]],
                "mark_at": mark_at_json()
            },
            "confirm": { "normal": "ok.alp", "hover": "ok_h.alp", "pressed": "ok_p.alp" },
            "choice_buttons": [
                { "normal": "one.alp", "hover": "one_h.alp", "pressed": "one_p.alp" },
                { "normal": "two.alp", "hover": "two_h.alp", "pressed": "two_p.alp" }
            ],
            "characters": [
                {
                    "result": 0,
                    "route": { "index": 100 },
                    "background": "bg_a.bmp",
                    "button": {
                        "normal": "tab_a.alp",
                        "selected": "tab_a_s.alp",
                        "hover": "tab_a_h.alp",
                        "pressed": "tab_a_p.alp"
                    },
                    "previews": [
                        { "picture": "a_1.alp", "choices": 1 },
                        { "picture": "a_2.alp", "choices": 2 }
                    ],
                    "gauge": {
                        "panel": "panel_a.alp",
                        "portrait": "face_a.alp",
                        "values": [ { "index": 110 }, { "index": 111 } ]
                    }
                },
                {
                    "result": 1,
                    "route": { "index": 101 },
                    "requires_route": true,
                    "background": "bg_b.bmp",
                    "button": {
                        "normal": "tab_b.alp",
                        "selected": "tab_b_s.alp",
                        "hover": "tab_b_h.alp",
                        "pressed": "tab_b_p.alp",
                        "locked": "tab_b_l.alp"
                    },
                    "previews": [ { "picture": "b_1.alp", "choices": 1 } ]
                }
            ]
        }
    })
}

fn character_assets(missing: &[&str]) -> Vec<AssetSpec> {
    let mut assets = Vec::new();
    let mut add = |name: &str, payload: Vec<u8>| {
        if !missing.iter().any(|m| m.eq_ignore_ascii_case(name)) {
            assets.push(AssetSpec::new("vrm", name, &payload));
        }
    };
    add("bg_a.bmp", solid_bmp(1280, 720, BG_A_COLOR));
    add("bg_b.bmp", solid_bmp(1280, 720, BG_B_COLOR));
    add("tab_a.alp", solid_ap2(TAB_A_RECT, TAB_A_NORMAL));
    add("tab_a_s.alp", solid_ap2(TAB_A_RECT, TAB_A_SELECTED));
    add("tab_a_h.alp", solid_ap2(TAB_A_RECT, TAB_A_HOVER));
    add("tab_a_p.alp", solid_ap2(TAB_A_RECT, TAB_A_PRESSED));
    add("tab_b.alp", solid_ap2(TAB_B_RECT, TAB_B_NORMAL));
    add("tab_b_s.alp", solid_ap2(TAB_B_RECT, TAB_B_SELECTED));
    add("tab_b_h.alp", solid_ap2(TAB_B_RECT, TAB_B_HOVER));
    add("tab_b_p.alp", solid_ap2(TAB_B_RECT, TAB_B_PRESSED));
    add("tab_b_l.alp", solid_ap2(TAB_B_RECT, TAB_B_LOCKED));
    add("a_1.alp", solid_ap2(PREVIEW_RECT, PREVIEW_A1));
    add("a_2.alp", solid_ap2(PREVIEW_RECT, PREVIEW_A2));
    add("b_1.alp", solid_ap2(PREVIEW_RECT, PREVIEW_B1));
    add("ok.alp", solid_ap2(CONFIRM_RECT, CONFIRM_NORMAL));
    add("ok_h.alp", solid_ap2(CONFIRM_RECT, CONFIRM_HOVER));
    add("ok_p.alp", solid_ap2(CONFIRM_RECT, CONFIRM_PRESSED));
    add("one.alp", solid_ap2(OPTION_ONE_RECT, ONE_NORMAL));
    add("one_h.alp", solid_ap2(OPTION_ONE_RECT, ONE_HOVER));
    add("one_p.alp", solid_ap2(OPTION_ONE_RECT, ONE_PRESSED));
    add("two.alp", solid_ap2(OPTION_TWO_RECT, TWO_NORMAL));
    add("two_h.alp", solid_ap2(OPTION_TWO_RECT, TWO_HOVER));
    add("two_p.alp", solid_ap2(OPTION_TWO_RECT, TWO_PRESSED));
    add("dot.alp", solid_ap(MARK_SIZE.0, MARK_SIZE.1, MARK_COLOR));
    add(
        "panel_a.alp",
        solid_ap(GAUGE_PANEL_SIZE.0, GAUGE_PANEL_SIZE.1, PANEL_COLOR),
    );
    add("face_a.alp", solid_ap2(PORTRAIT_RECT, PORTRAIT_COLOR));
    assets
}

struct Fixture {
    _tmp: TempDir,
    dir: std::path::PathBuf,
    saves: std::path::PathBuf,
}

fn fixture_with(
    script: &[u8],
    pack: Value,
    missing: &[&str],
    sounds: &[&str],
    message: MessageBuilder,
) -> Fixture {
    let tmp = TempDir::new("map_chars");
    let dir = tmp.path.join("game");
    let mut assets = vec![AssetSpec::new("scr", "main.scr", script)];
    assets.extend(character_assets(missing));
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    for _ in 0..10 {
        params.file_table.push(FileSpec::Plain("main.scr".into()));
    }
    for name in sounds {
        params.file_table.push(FileSpec::Plain((*name).into()));
        let (stem, archive) = name.split_once('.').unwrap();
        assets.push(AssetSpec::new(archive, &format!("{stem}.ogg"), &ramp_wav()));
    }
    write_game_dir(&dir, &params, &message, &assets);
    let saves = tmp.path.join("save");
    let _ = pack;
    Fixture {
        _tmp: tmp,
        dir,
        saves,
    }
}

fn default_message() -> MessageBuilder {
    let mut message = MessageBuilder::default();
    message.messages = vec![MessageItem::text("After character map")];
    message.commands = vec![(0, vec![0])];
    message
}

fn fixture() -> Fixture {
    fixture_with(
        &main_script(),
        character_pack_value(),
        &[],
        &[],
        default_message(),
    )
}

fn audio_fixture(sounds: &[&str]) -> Fixture {
    fixture_with(
        &main_script(),
        character_pack_value(),
        &[],
        sounds,
        default_message(),
    )
}

fn runtime_for(dir: &std::path::Path, script_spec: &str) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some(script_spec.into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn app_with(fixture: &Fixture, pack: Value, audio: bool) -> InteractiveApp {
    let runtime = runtime_for(&fixture.dir, "9");
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(fixture.saves.to_string_lossy().into_owned()),
            config_enabled: false,
            ui_pack: Some(UiPack::from_value(&pack).unwrap()),
            original_save_banner: Some([0x5A; 32]),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn make_app(fixture: &Fixture) -> InteractiveApp {
    app_with(fixture, character_pack_value(), false)
}

fn set_var(app: &mut InteractiveApp, index: i32, value: i32) {
    app.runtime
        .vm
        .vars
        .set(i64::from(index), i64::from(value))
        .unwrap();
}

fn get_var(app: &InteractiveApp, index: i32) -> i32 {
    app.runtime
        .vm
        .vars
        .values
        .get(index as usize)
        .copied()
        .unwrap_or(0)
}

fn open_screen(app: &mut InteractiveApp) {
    for _ in 0..80 {
        if app.map_active() {
            break;
        }
        app.logic_tick();
    }
    assert!(app.map_active(), "character map screen did not open");
    finish_transition(app);
}

fn finish_transition(app: &mut InteractiveApp) {
    for _ in 0..80 {
        let phase = app
            .map_screen
            .as_ref()
            .map(|s| s.phase)
            .unwrap_or(MapPhase::Idle);
        if phase == MapPhase::Idle {
            return;
        }
        app.logic_tick();
    }
    panic!("map transition did not finish");
}

fn click_rect(app: &mut InteractiveApp, rect: Rect) {
    let x = (rect.x + rect.width / 2) as f32;
    let y = (rect.y + rect.height / 2) as f32;
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, x, y, None));
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, x, y, None));
}

fn move_pointer(app: &mut InteractiveApp, x: f32, y: f32) {
    app.handle_event(&InputEvent::mouse_motion(x, y, 0.0, 0.0, None));
}

fn press(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown(key));
    app.handle_event(&InputEvent::keyup(key));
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

fn assert_pixel(frame: &FrameBuffer, x: i32, y: i32, expected: [u8; 4]) {
    assert_eq!(
        frame_pixel(frame, x, y),
        expected,
        "pixel at ({x}, {y})"
    );
}

fn rendered(app: &mut InteractiveApp) -> FrameBuffer {
    app.present_frame().unwrap()
}

fn selected(app: &InteractiveApp) -> usize {
    app.map_screen.as_ref().unwrap().selected_character
}

fn active_se(app: &InteractiveApp) -> Vec<(String, i32)> {
    app.audio_player
        .as_ref()
        .map(|player| {
            player
                .active_keys()
                .into_iter()
                .filter_map(|key| match key {
                    ChannelKey::Se(bank, slot) => Some((bank, slot)),
                    _ => None,
                })
                .collect()
        })
        .unwrap_or_default()
}

fn audio_events_named(app: &InteractiveApp, name: &str) -> usize {
    app.runtime
        .vm
        .events
        .iter()
        .filter(|event| {
            event.kind == "audio"
                && (event.data.get("name").and_then(Value::as_str) == Some(name)
                    || event.data.get("resolved_name").and_then(Value::as_str) == Some(name))
        })
        .count()
}

// ---------------------------------------------------------------------------
// opening, tabs, previews, buttons, results, sounds

#[test]
fn call_bytes_open_screen_and_script_waits() {
    assert_eq!(
        program_call(1, 2),
        vec![0x14, 0x00, 0x07, 0x00, 0x01, 0x02, 0x00]
    );
    let f = fixture();
    let mut app = make_app(&f);
    open_screen(&mut app);
    assert!(app.map_active());
    assert!(app.map_screen.as_ref().unwrap().is_characters_mode());
    assert_eq!(get_var(&app, 700), 0);
    assert_eq!(get_var(&app, 12), 0);
    assert_eq!(get_var(&app, 13), 0);
    app.close();
}

#[test]
fn track_voice_and_loops_stop_any_time_and_track_keeps_playing() {
    let script = build_script(
        &[
            instruction(0x0A, &i32le(10)), // story.bgm
            instruction(0x09, &concat(&[vec![1], i32le(11)])), // loop.sed
            instruction(0x19, &u32le(0)),
            save_title("PICK"),
            program_call(1, 2),
            copy_var(700, 12),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[],
        b"",
    );
    let f = fixture_with(
        &script,
        character_pack_value(),
        &[],
        &["story.bgm", "loop.sed", "tune_pick.bgm"],
        default_message(),
    );
    let mut app = app_with(&f, character_pack_value(), true);
    // Arbitrary day/time variables change nothing on this screen.
    set_var(&mut app, 100, 2);
    set_var(&mut app, 102, 1);
    open_screen(&mut app);
    let player = app.audio_player.as_ref().unwrap();
    assert_eq!(
        player.bgm_stored_filename().as_deref(),
        Some("tune_pick.ogg")
    );
    let keys = player.active_keys();
    assert!(
        !keys.iter().any(|k| matches!(k, ChannelKey::Se(_, _))),
        "effect loop still active: {keys:?}"
    );
    // Confirming leaves the track playing through the closing transition.
    press(&mut app, 0x79);
    assert_eq!(get_var(&app, 12), 0);
    finish_transition(&mut app);
    assert_eq!(
        app.audio_player
            .as_ref()
            .unwrap()
            .bgm_stored_filename()
            .as_deref(),
        Some("tune_pick.ogg")
    );
    app.close();
}

#[test]
fn same_track_continues_without_restarting() {
    let script = build_script(
        &[
            instruction(0x19, &u32le(0)),
            save_title("PICK"),
            program_call(1, 2),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[],
        b"",
    );
    let f = fixture_with(
        &script,
        character_pack_value(),
        &[],
        &["tune_pick.bgm"],
        default_message(),
    );
    let mut app = app_with(&f, character_pack_value(), true);
    // Start the same track as current story music and let it advance.
    let mut data = serde_json::Map::new();
    data.insert("command".into(), json!("bgm"));
    data.insert("action".into(), json!("play"));
    data.insert("name".into(), json!("tune_pick.ogg"));
    data.insert("source".into(), json!("story"));
    app.runtime.vm.emit("audio", data);
    let _ = app.update_audio(Some(44_100 * 2));
    let before = app
        .audio_player
        .as_ref()
        .unwrap()
        .bgm_stored_filename()
        .unwrap();
    open_screen(&mut app);
    assert_eq!(
        app.audio_player
            .as_ref()
            .unwrap()
            .bgm_stored_filename()
            .as_deref(),
        Some(before.as_str())
    );
    let noop = app.runtime.vm.events.iter().any(|event| {
        event.kind == "audio"
            && event.data.get("source").and_then(Value::as_str) == Some("map_screen")
            && event.data.get("action").and_then(Value::as_str) == Some("noop")
    });
    assert!(noop, "same track should continue with a noop play");
    app.close();
}

#[test]
fn first_selected_gate_locked_tab_ignores_clicks() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 101, -1);
    open_screen(&mut app);
    assert_eq!(selected(&app), 0);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 10, 700, BG_A_COLOR);
    assert_pixel(&frame, TAB_A_RECT.x + 10, TAB_A_RECT.y + 10, TAB_A_SELECTED);
    assert_pixel(&frame, TAB_B_RECT.x + 10, TAB_B_RECT.y + 10, TAB_B_LOCKED);
    click_rect(&mut app, TAB_B_RECT);
    assert_eq!(selected(&app), 0);
    assert_eq!(get_var(&app, 12), 0);
    app.close();

    // First character locked: select the first unlocked one.
    let mut pack = character_pack_value();
    pack["map"]["characters"][0]["requires_route"] = json!(true);
    let f = fixture_with(&main_script(), pack.clone(), &[], &[], default_message());
    let mut app = app_with(&f, pack, false);
    set_var(&mut app, 100, -1);
    set_var(&mut app, 101, 0);
    open_screen(&mut app);
    assert_eq!(selected(&app), 1);
    app.close();
}

#[test]
fn previews_and_button_modes_by_route_step() {
    // step 0 -> preview a_1 and confirm only.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 100, 0);
    open_screen(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(
        &frame,
        PREVIEW_RECT.x + 20,
        PREVIEW_RECT.y + 20,
        PREVIEW_A1,
    );
    assert_pixel(
        &frame,
        CONFIRM_RECT.x + 20,
        CONFIRM_RECT.y + 20,
        CONFIRM_NORMAL,
    );
    assert_pixel(
        &frame,
        OPTION_ONE_RECT.x + 20,
        OPTION_ONE_RECT.y + 20,
        BG_A_COLOR,
    );
    assert_pixel(
        &frame,
        OPTION_TWO_RECT.x + 20,
        OPTION_TWO_RECT.y + 20,
        BG_A_COLOR,
    );
    app.close();

    // step 1 -> preview a_2, two options, no confirm.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 100, 1);
    open_screen(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(
        &frame,
        PREVIEW_RECT.x + 20,
        PREVIEW_RECT.y + 20,
        PREVIEW_A2,
    );
    assert_pixel(
        &frame,
        CONFIRM_RECT.x + 20,
        CONFIRM_RECT.y + 20,
        BG_A_COLOR,
    );
    assert_pixel(
        &frame,
        OPTION_ONE_RECT.x + 20,
        OPTION_ONE_RECT.y + 20,
        ONE_NORMAL,
    );
    assert_pixel(
        &frame,
        OPTION_TWO_RECT.x + 20,
        OPTION_TWO_RECT.y + 20,
        TWO_NORMAL,
    );
    app.close();

    // step -1 -> no preview, no button, A still selected.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 100, -1);
    open_screen(&mut app);
    assert_eq!(selected(&app), 0);
    let frame = rendered(&mut app);
    assert_pixel(
        &frame,
        PREVIEW_RECT.x + 20,
        PREVIEW_RECT.y + 20,
        BG_A_COLOR,
    );
    assert_pixel(
        &frame,
        CONFIRM_RECT.x + 20,
        CONFIRM_RECT.y + 20,
        BG_A_COLOR,
    );
    assert_pixel(
        &frame,
        OPTION_ONE_RECT.x + 20,
        OPTION_ONE_RECT.y + 20,
        BG_A_COLOR,
    );
    app.close();

    // Past the last preview: no preview, confirm button.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 100, 5);
    open_screen(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(
        &frame,
        PREVIEW_RECT.x + 20,
        PREVIEW_RECT.y + 20,
        BG_A_COLOR,
    );
    assert_pixel(
        &frame,
        CONFIRM_RECT.x + 20,
        CONFIRM_RECT.y + 20,
        CONFIRM_NORMAL,
    );
    app.close();
}

#[test]
fn click_other_tab_switches_without_writing_and_plays_select() {
    let f = audio_fixture(&["tune_pick.bgm", "tick.sed", "tap.sed", "chime.sed"]);
    let mut app = app_with(&f, character_pack_value(), true);
    set_var(&mut app, 101, 0);
    set_var(&mut app, 12, 9);
    set_var(&mut app, 13, 7);
    open_screen(&mut app);
    assert_eq!(selected(&app), 0);
    click_rect(&mut app, TAB_B_RECT);
    assert_eq!(selected(&app), 1);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 10, 700, BG_B_COLOR);
    assert_pixel(
        &frame,
        PREVIEW_RECT.x + 20,
        PREVIEW_RECT.y + 20,
        PREVIEW_B1,
    );
    assert_pixel(
        &frame,
        CONFIRM_RECT.x + 20,
        CONFIRM_RECT.y + 20,
        CONFIRM_NORMAL,
    );
    assert_eq!(get_var(&app, 12), 9);
    assert_eq!(get_var(&app, 13), 7);
    assert!(audio_events_named(&app, "tap") >= 1, "select sound not played");
    app.close();
}

#[test]
fn y_confirms_sound_fade_and_track() {
    let f = audio_fixture(&["tune_pick.bgm", "tick.sed", "tap.sed", "chime.sed"]);
    let mut app = app_with(&f, character_pack_value(), true);
    set_var(&mut app, 100, 0);
    open_screen(&mut app);
    press(&mut app, 0x79);
    assert_eq!(get_var(&app, 12), 0);
    assert_eq!(get_var(&app, 13), 0);
    assert!(audio_events_named(&app, "chime") >= 1, "confirm sound not played");
    assert_eq!(app.map_screen.as_ref().unwrap().phase, MapPhase::Closing);
    for _ in 0..15 {
        app.logic_tick();
    }
    assert!(app.map_active());
    app.logic_tick();
    assert!(!app.map_active());
    let frame = rendered(&mut app);
    assert_pixel(&frame, 640, 360, [0, 0, 0, 255]);
    assert_eq!(
        app.audio_player
            .as_ref()
            .unwrap()
            .bgm_stored_filename()
            .as_deref(),
        Some("tune_pick.ogg")
    );
    app.close();
}

#[test]
fn option_buttons_and_keyboard() {
    // click first option -> 12 = 0, 13 = 0.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 100, 1);
    open_screen(&mut app);
    click_rect(&mut app, OPTION_ONE_RECT);
    assert_eq!(get_var(&app, 12), 0);
    assert_eq!(get_var(&app, 13), 0);
    app.close();

    // keypad 2 -> 12 = 0, 13 = 1.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 100, 1);
    open_screen(&mut app);
    press(&mut app, 0x4000_005A);
    assert_eq!(get_var(&app, 12), 0);
    assert_eq!(get_var(&app, 13), 1);
    app.close();

    // Number row 2 also activates the second option.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 100, 1);
    open_screen(&mut app);
    press(&mut app, 0x32);
    assert_eq!(get_var(&app, 13), 1);
    app.close();

    // two options, Y does nothing.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 100, 1);
    set_var(&mut app, 12, 42);
    open_screen(&mut app);
    press(&mut app, 0x79);
    assert!(app.map_active());
    assert_eq!(app.map_screen.as_ref().unwrap().phase, MapPhase::Idle);
    assert_eq!(get_var(&app, 12), 42);
    app.close();

    // confirm shown, 1 or 2 does nothing.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 100, 0);
    set_var(&mut app, 12, 42);
    open_screen(&mut app);
    press(&mut app, 0x31);
    press(&mut app, 0x4000_0059);
    assert!(app.map_active());
    assert_eq!(app.map_screen.as_ref().unwrap().phase, MapPhase::Idle);
    assert_eq!(get_var(&app, 12), 42);
    app.close();
}

#[test]
fn select_b_confirm_result_1_argument_0() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 101, 0);
    set_var(&mut app, 13, 1);
    open_screen(&mut app);
    click_rect(&mut app, TAB_B_RECT);
    assert_eq!(selected(&app), 1);
    click_rect(&mut app, CONFIRM_RECT);
    assert_eq!(get_var(&app, 12), 1);
    assert_eq!(get_var(&app, 13), 0);
    app.close();
}

// ---------------------------------------------------------------------------
// affection gauges

#[test]
fn affection_gauges() {
    // pointer outside area -> no gauge or portrait.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 110, 3);
    set_var(&mut app, 111, 12);
    open_screen(&mut app);
    move_pointer(&mut app, 10.0, 10.0);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 150, 150, BG_A_COLOR);
    assert_pixel(
        &frame,
        GAUGE_PANEL_AT[0] + 20,
        GAUGE_PANEL_AT[1] + 20,
        BG_A_COLOR,
    );
    assert_pixel(
        &frame,
        MARK_POSITIONS[0][0][0] + 10,
        MARK_POSITIONS[0][0][1] + 10,
        BG_A_COLOR,
    );

    // pointer at (300, 200), values 3 and 12 -> 3 and 10 marks.
    move_pointer(&mut app, 300.0, 200.0);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 150, 150, PORTRAIT_COLOR);
    assert_pixel(
        &frame,
        GAUGE_PANEL_AT[0] + 20,
        GAUGE_PANEL_AT[1] + 20,
        PANEL_COLOR,
    );
    for index in 0..3 {
        let pos = MARK_POSITIONS[0][index];
        assert_pixel(&frame, pos[0] + 10, pos[1] + 10, MARK_COLOR);
    }
    for index in 3..10 {
        let pos = MARK_POSITIONS[0][index];
        assert_pixel(&frame, pos[0] + 10, pos[1] + 10, PANEL_COLOR);
    }
    for index in 0..10 {
        let pos = MARK_POSITIONS[1][index];
        assert_pixel(&frame, pos[0] + 10, pos[1] + 10, MARK_COLOR);
    }

    // move out of the area -> gauge and portrait disappear.
    move_pointer(&mut app, 10.0, 10.0);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 150, 150, BG_A_COLOR);
    assert_pixel(
        &frame,
        MARK_POSITIONS[1][0][0] + 10,
        MARK_POSITIONS[1][0][1] + 10,
        BG_A_COLOR,
    );
    app.close();

    // value -4 -> no marks in that set.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 110, -4);
    set_var(&mut app, 111, 3);
    open_screen(&mut app);
    move_pointer(&mut app, 300.0, 200.0);
    let frame = rendered(&mut app);
    for index in 0..10 {
        let pos = MARK_POSITIONS[0][index];
        assert_pixel(&frame, pos[0] + 10, pos[1] + 10, PANEL_COLOR);
    }
    for index in 0..3 {
        let pos = MARK_POSITIONS[1][index];
        assert_pixel(&frame, pos[0] + 10, pos[1] + 10, MARK_COLOR);
    }
    let pos = MARK_POSITIONS[1][3];
    assert_pixel(&frame, pos[0] + 10, pos[1] + 10, PANEL_COLOR);
    app.close();

    // B selected has no gauge even with pointer in area.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 101, 0);
    open_screen(&mut app);
    click_rect(&mut app, TAB_B_RECT);
    move_pointer(&mut app, 300.0, 200.0);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 150, 150, BG_B_COLOR);
    assert_pixel(
        &frame,
        GAUGE_PANEL_AT[0] + 20,
        GAUGE_PANEL_AT[1] + 20,
        BG_B_COLOR,
    );
    app.close();
}

#[test]
fn gauge_one_value_marks_are_clamped_and_values_read_at_open() {
    let mut pack = character_pack_value();
    pack["map"]["characters"][0]["gauge"]["values"] = json!([{ "index": 110 }]);
    let f = fixture_with(&main_script(), pack.clone(), &[], &[], default_message());
    let mut app = app_with(&f, pack, false);
    set_var(&mut app, 110, 99);
    open_screen(&mut app);
    move_pointer(&mut app, 300.0, 200.0);
    let frame = rendered(&mut app);
    // Clamped to 10 marks, and only the first set exists.
    for pos in MARK_POSITIONS[0] {
        assert_pixel(&frame, pos[0] + 10, pos[1] + 10, MARK_COLOR);
    }
    for pos in MARK_POSITIONS[1] {
        assert_pixel(&frame, pos[0] + 10, pos[1] + 10, PANEL_COLOR);
    }
    // Changing the variable while open does not change the snapshot.
    set_var(&mut app, 110, 0);
    let frame = rendered(&mut app);
    for pos in MARK_POSITIONS[0] {
        assert_pixel(&frame, pos[0] + 10, pos[1] + 10, MARK_COLOR);
    }
    app.close();
}

// ---------------------------------------------------------------------------
// interaction, overlays, auto mode, save/load, fallback list

#[test]
fn click_selected_tab_does_nothing_and_no_sound() {
    let f = audio_fixture(&["tune_pick.bgm", "tick.sed", "tap.sed", "chime.sed"]);
    let mut app = app_with(&f, character_pack_value(), true);
    open_screen(&mut app);
    let before_events = app.runtime.vm.events.len();
    click_rect(&mut app, TAB_A_RECT);
    assert_eq!(selected(&app), 0);
    assert_eq!(get_var(&app, 12), 0);
    assert!(app.map_active());
    assert_eq!(app.map_screen.as_ref().unwrap().phase, MapPhase::Idle);
    assert!(!app.runtime.vm.events[before_events..]
        .iter()
        .any(|e| e.kind == "audio"));
    assert!(active_se(&app).is_empty(), "no sound should play");
    app.close();
}

#[test]
fn tab_hover_and_pressed_states_and_hover_sound() {
    let f = audio_fixture(&["tune_pick.bgm", "tick.sed", "tap.sed", "chime.sed"]);
    let mut app = app_with(&f, character_pack_value(), true);
    set_var(&mut app, 101, 0);
    open_screen(&mut app);
    move_pointer(
        &mut app,
        (TAB_B_RECT.x + 10) as f32,
        (TAB_B_RECT.y + 10) as f32,
    );
    let frame = rendered(&mut app);
    assert_pixel(&frame, TAB_B_RECT.x + 10, TAB_B_RECT.y + 10, TAB_B_HOVER);
    assert!(audio_events_named(&app, "tick") >= 1, "hover sound not played");
    let hover_events = audio_events_named(&app, "tick");
    // Moving within the same tab does not repeat the hover sound.
    move_pointer(
        &mut app,
        (TAB_B_RECT.x + 20) as f32,
        (TAB_B_RECT.y + 20) as f32,
    );
    assert_eq!(audio_events_named(&app, "tick"), hover_events);

    // Held down shows pressed picture and does not select until release.
    let x = (TAB_B_RECT.x + 50) as f32;
    let y = (TAB_B_RECT.y + 30) as f32;
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, x, y, None));
    let frame = rendered(&mut app);
    assert_pixel(&frame, x as i32, y as i32, TAB_B_PRESSED);
    assert_eq!(selected(&app), 0);
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, x, y, None));
    assert_eq!(selected(&app), 1);
    app.close();

    // Hovering a locked tab does not play the hover sound.
    let f = audio_fixture(&["tune_pick.bgm", "tick.sed", "tap.sed", "chime.sed"]);
    let mut app = app_with(&f, character_pack_value(), true);
    set_var(&mut app, 101, -1);
    open_screen(&mut app);
    move_pointer(
        &mut app,
        (TAB_B_RECT.x + 10) as f32,
        (TAB_B_RECT.y + 10) as f32,
    );
    assert_eq!(audio_events_named(&app, "tick"), 0);
    app.close();
}

#[test]
fn hover_sound_on_buttons_and_missing_sound_is_silent() {
    let f = audio_fixture(&["tune_pick.bgm", "tick.sed", "tap.sed", "chime.sed"]);
    let mut app = app_with(&f, character_pack_value(), true);
    set_var(&mut app, 100, 1);
    open_screen(&mut app);
    move_pointer(
        &mut app,
        (OPTION_TWO_RECT.x + 10) as f32,
        (OPTION_TWO_RECT.y + 10) as f32,
    );
    assert!(audio_events_named(&app, "tick") >= 1);
    let frame = rendered(&mut app);
    assert_pixel(
        &frame,
        OPTION_TWO_RECT.x + 10,
        OPTION_TWO_RECT.y + 10,
        TWO_HOVER,
    );
    app.close();

    // Pack names sounds that are absent: all three are silent.
    let mut pack = character_pack_value();
    pack["map"]["sounds"] =
        json!({"hover": "absent_h", "select": "absent_s", "confirm": "absent_c"});
    let f = fixture_with(&main_script(), pack.clone(), &[], &[], default_message());
    let mut app = app_with(&f, pack, true);
    set_var(&mut app, 100, 1);
    open_screen(&mut app);
    move_pointer(
        &mut app,
        (OPTION_TWO_RECT.x + 10) as f32,
        (OPTION_TWO_RECT.y + 10) as f32,
    );
    click_rect(&mut app, OPTION_TWO_RECT);
    assert_eq!(get_var(&app, 13), 1);
    assert!(active_se(&app).is_empty());
    app.close();
}

#[test]
fn escape_opens_menu_and_returns_with_selected_character() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 101, 0);
    open_screen(&mut app);
    click_rect(&mut app, TAB_B_RECT);
    assert_eq!(selected(&app), 1);
    press(&mut app, SDLK_ESCAPE);
    assert!(app.system_active);
    assert_eq!(get_var(&app, 12), 0);
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.system_active);
    assert!(app.map_active());
    assert_eq!(selected(&app), 1);
    assert_eq!(get_var(&app, 12), 0);

    // Right click does nothing (does not hide the screen).
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        640.0,
        360.0,
        None,
    ));
    assert!(app.map_active());
    assert!(!app.system_active);
    assert_eq!(selected(&app), 1);
    app.close();
}

#[test]
fn auto_mode_and_skip_never_choose() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 100, 0);
    open_screen(&mut app);
    app.auto_mode = true;
    app.runtime.set_auto_mode_flag(true);
    for _ in 0..1000 {
        app.logic_tick();
    }
    assert!(app.map_active());
    assert_eq!(app.map_screen.as_ref().unwrap().phase, MapPhase::Idle);
    assert_eq!(get_var(&app, 12), 0);
    app.close();
}

#[test]
fn save_and_load_keep_previous_variables_and_selection_rules() {
    let f = audio_fixture(&["tune_pick.bgm", "tick.sed", "tap.sed", "chime.sed"]);
    let mut app = app_with(&f, character_pack_value(), true);
    set_var(&mut app, 101, 0);
    set_var(&mut app, 12, 9);
    set_var(&mut app, 13, 5);
    open_screen(&mut app);
    click_rect(&mut app, TAB_B_RECT);
    assert_eq!(selected(&app), 1);
    assert!(app.save_slot(1));
    app.close();

    // Own-format restore keeps selected character and variables.
    let mut loaded = app_with(&f, character_pack_value(), true);
    assert!(loaded.load_slot(1));
    assert!(loaded.map_active());
    assert_eq!(selected(&loaded), 1);
    assert_eq!(get_var(&loaded, 12), 9);
    assert_eq!(get_var(&loaded, 13), 5);
    assert_eq!(
        loaded
            .audio_player
            .as_ref()
            .unwrap()
            .bgm_stored_filename()
            .as_deref(),
        Some("tune_pick.ogg")
    );
    loaded.close();

    // Original format: remove native JSON sidecar; resumes at save point and
    // opens with the first character selected.
    let slot_json = f.saves.join("slot_0001.json");
    if slot_json.is_file() {
        fs::remove_file(&slot_json).unwrap();
    }
    let mut original = app_with(&f, character_pack_value(), true);
    assert!(original.load_slot(1));
    for _ in 0..80 {
        if original.map_active() {
            break;
        }
        original.logic_tick();
    }
    finish_transition(&mut original);
    assert!(original.map_active());
    assert_eq!(selected(&original), 0);
    assert_eq!(get_var(&original, 12), 9);
    assert_eq!(get_var(&original, 13), 5);
    original.close();
}

fn script_testing_constants(constants: &[i32], arg_constants: &[i32]) -> Vec<u8> {
    let mut code = vec![
        instruction(0x19, &u32le(0)),
        save_title("PICK"),
        program_call(1, 2),
    ];
    for (index, constant) in constants.iter().enumerate() {
        let payload = concat(&[
            vec![0x02, 0x00],
            u16le(300 + index as u16),
            i32le(12),
            i32le(*constant),
        ]);
        code.push(instruction(0x0D, &payload));
    }
    for (index, constant) in arg_constants.iter().enumerate() {
        let payload = concat(&[
            vec![0x02, 0x00],
            u16le(400 + index as u16),
            i32le(13),
            i32le(*constant),
        ]);
        code.push(instruction(0x0D, &payload));
    }
    code.push(instruction(0x04, b""));
    build_script(&code, 2, None, &[], b"")
}

#[test]
fn no_map_section_offers_values_and_both_arguments() {
    let script = script_testing_constants(&[0, 1, 2, 3], &[0]);
    let pack = json!({"schema_version": 1});
    let f = fixture_with(&script, pack.clone(), &[], &[], MessageBuilder::default());
    let mut app = app_with(&f, pack.clone(), false);
    open_screen(&mut app);
    let choices = app.map_choices();
    let pairs: Vec<(i32, Option<i32>)> = choices
        .iter()
        .map(|choice| (choice.result, choice.arg))
        .collect();
    let mut expected = Vec::new();
    for value in 0..=4 {
        for arg in 0..=1 {
            expected.push((value, Some(arg)));
        }
    }
    assert_eq!(pairs, expected);
    assert_eq!(choices[0].label, "Choice 1");
    assert_eq!(choices[9].label, "Choice 10");
    // Pick (result 1, argument 1): index 3 in the list.
    press(&mut app, 0x4000_0051);
    press(&mut app, 0x4000_0051);
    press(&mut app, 0x4000_0051);
    press(&mut app, SDLK_RETURN);
    assert_eq!(get_var(&app, 12), 1);
    assert_eq!(get_var(&app, 13), 1);
    app.close();
}

// ---------------------------------------------------------------------------
// Transitions, overlays, command strip

#[test]
fn transitions_block_input_and_ctrl_or_enter_complete_them() {
    let f = fixture();
    let mut app = make_app(&f);
    // Stop at opening transition.
    for _ in 0..80 {
        if app.map_active() {
            break;
        }
        app.logic_tick();
    }
    assert_eq!(app.map_screen.as_ref().unwrap().phase, MapPhase::Opening);
    let before = app.runtime.vm.events.len();
    click_rect(&mut app, TAB_A_RECT);
    assert_eq!(selected(&app), 0);
    assert!(!app.runtime.vm.events[before..]
        .iter()
        .any(|event| event.kind == "map_screen_finish"));
    press(&mut app, 0x79);
    assert_eq!(get_var(&app, 12), 0);
    // Opening still not finished; Ctrl completes it.
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    app.logic_tick();
    assert_eq!(app.map_screen.as_ref().unwrap().phase, MapPhase::Idle);
    app.handle_event(&InputEvent::keyup(SDLK_LCTRL));
    // Now confirm; fade is 16 frames at default step 16.
    press(&mut app, 0x79);
    assert_eq!(get_var(&app, 12), 0);
    for _ in 0..15 {
        app.logic_tick();
    }
    assert!(app.map_active());
    // Enter completes the closing transition at once.
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    app.logic_tick();
    assert!(!app.map_active());
    app.close();

    // Effect speed changes the frame count (speed 0 -> step 4 -> 64 frames).
    let f = fixture();
    let mut app = make_app(&f);
    app.runtime.vm.scene.effect_settings.speed = 0;
    open_screen(&mut app);
    press(&mut app, 0x79);
    for _ in 0..63 {
        app.logic_tick();
    }
    assert!(app.map_active());
    app.logic_tick();
    assert!(!app.map_active());
    app.close();
}

#[test]
fn function_keys_command_strip_overlays_and_title_confirm_keep_selection() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 101, 0);
    open_screen(&mut app);
    click_rect(&mut app, TAB_B_RECT);
    assert_eq!(selected(&app), 1);

    press(&mut app, SDLK_F5);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Save);
    press(&mut app, SDLK_ESCAPE);
    assert_eq!(selected(&app), 1);
    press(&mut app, SDLK_F6);
    assert_eq!(app.system_page, SystemPage::Load);
    press(&mut app, SDLK_ESCAPE);
    press(&mut app, SDLK_F9);
    assert!(app.likability_active);
    press(&mut app, SDLK_ESCAPE);
    assert_eq!(selected(&app), 1);
    press(&mut app, SDLK_F7);
    assert!(f.saves.join("qsave01.dat").is_file());
    press(&mut app, SDLK_F8);
    for _ in 0..60 {
        if app.map_active() {
            break;
        }
        app.logic_tick();
    }
    finish_transition(&mut app);
    assert!(app.map_active());
    // Quick load is original-format by default -> first character.
    assert_eq!(selected(&app), 0);
    click_rect(&mut app, TAB_B_RECT);
    assert_eq!(selected(&app), 1);

    // Skip / voice / transparency command buttons do nothing.
    let before_vars = app.runtime.vm.vars.snapshot();
    let before_auto = app.auto_mode;
    for slot in [5usize, 6, 7] {
        click_rect(&mut app, COMMAND_BUTTONS[slot].rect);
    }
    assert_eq!(app.runtime.vm.vars.snapshot(), before_vars);
    assert_eq!(app.auto_mode, before_auto);
    assert!(app.map_active());

    // Auto button toggles auto mode.
    click_rect(&mut app, COMMAND_BUTTONS[4].rect);
    assert!(app.auto_mode);
    click_rect(&mut app, COMMAND_BUTTONS[4].rect);
    assert!(!app.auto_mode);

    // Likability button opens and returns to the same selected character.
    click_rect(&mut app, COMMAND_BUTTONS[8].rect);
    assert!(app.likability_active);
    press(&mut app, SDLK_ESCAPE);
    assert_eq!(selected(&app), 1);

    // Title button asks confirmation; declining returns to the screen.
    click_rect(&mut app, COMMAND_BUTTONS[9].rect);
    assert!(app.title_return_confirm_active);
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.title_return_confirm_active);
    assert!(app.map_active());
    assert_eq!(selected(&app), 1);
    assert_eq!(get_var(&app, 12), 0);
    app.close();
}

#[test]
fn command_strip_save_load_boxes_keep_selected_character() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 101, 0);
    open_screen(&mut app);
    click_rect(&mut app, TAB_B_RECT);
    click_rect(&mut app, COMMAND_BUTTONS[3].rect); // save
    assert!(app.system_active);
    press(&mut app, SDLK_ESCAPE);
    assert_eq!(selected(&app), 1);
    click_rect(&mut app, COMMAND_BUTTONS[2].rect); // load
    assert!(app.system_active);
    press(&mut app, SDLK_ESCAPE);
    assert_eq!(selected(&app), 1);
    app.close();
}

// ---------------------------------------------------------------------------
// Pack validation and missing-data fallbacks

#[test]
fn character_pack_validation_defaults_unknown_fields_and_rejection() {
    // Valid pack.
    let parsed = UiPack::from_value(&character_pack_value()).unwrap();
    let section = parsed.map.as_ref().unwrap();
    assert!(section.is_characters_kind());
    let pack = section
        .characters_pack
        .as_ref()
        .expect("characters pack parsed");
    assert_eq!(pack.result_index, 12);
    assert_eq!(pack.choice_index, 13);
    assert_eq!(pack.characters.len(), 2);
    assert_eq!(pack.characters[0].previews.len(), 2);
    assert_eq!(pack.characters[0].previews[1].choices, 2);
    assert!(section.locations.is_none());

    // Defaults: variables/sounds/confirm/choice_buttons/gauge absent, choices
    // and requires_route default, label/name ignored.
    let mut minimal = json!({
        "schema_version": 1,
        "map": {
            "kind": "characters",
            "variables": { "result": { "index": 20, "name": "result" } },
            "characters": [
                {
                    "result": 7,
                    "route": { "index": 100, "name": "route" },
                    "previews": [ { "picture": "a_1.alp" } ]
                }
            ]
        }
    });
    let parsed = UiPack::from_value(&minimal).unwrap();
    let section = parsed.map.as_ref().unwrap();
    assert_eq!(section.result_var_index, 20);
    let pack = section.characters_pack.as_ref().unwrap();
    assert_eq!(pack.result_index, 20);
    assert_eq!(pack.choice_index, 13);
    assert!(pack.sounds.hover.is_none());
    assert!(pack.gauge.is_none());
    assert!(pack.choice_buttons.is_empty());
    assert_eq!(pack.characters[0].previews[0].choices, 1);
    assert!(!pack.characters[0].requires_route);

    // Unknown fields warn and are ignored.
    minimal["map"]["extra"] = json!(1);
    minimal["map"]["characters"][0]["mystery"] = json!(true);
    let parsed = UiPack::from_value(&minimal).unwrap();
    assert!(parsed.map.as_ref().unwrap().characters_pack.is_some());
    assert!(parsed.warnings.iter().any(|w| w.contains("map.extra")));
    assert!(parsed
        .warnings
        .iter()
        .any(|w| w.contains("map.characters[0].mystery")));

    // Invalid optional fields are treated as absent with warnings.
    let mut optional = character_pack_value();
    optional["map"]["sounds"] = json!(5);
    optional["map"]["confirm"] = json!("bad");
    optional["map"]["choice_buttons"] = json!([json!({"normal":"one.alp"})]);
    optional["map"]["gauge"]["mark"] = json!(99);
    optional["map"]["characters"][0]["requires_route"] = json!("yes");
    optional["map"]["characters"][0]["background"] = json!(5);
    optional["map"]["characters"][0]["previews"][0]["picture"] = json!(5);
    optional["map"]["characters"][0]["gauge"] = json!({"values": [{"index": 999}]});
    let parsed = UiPack::from_value(&optional).unwrap();
    let section = parsed.map.as_ref().unwrap();
    let pack = section
        .characters_pack
        .as_ref()
        .expect("optional fields ignored");
    assert!(pack.sounds.hover.is_none());
    assert!(pack.confirm.normal.is_none());
    assert!(pack.choice_buttons.is_empty());
    assert!(pack.gauge.is_none());
    assert!(!pack.characters[0].requires_route);
    assert!(pack.characters[0].background.is_none());
    assert!(pack.characters[0].previews[0].picture.is_none());
    assert!(pack.characters[0].gauge.is_none());
    assert!(!parsed.warnings.is_empty());

    // bgm_ref list of 3 is accepted.
    let mut list_bgm = character_pack_value();
    list_bgm["map"]["bgm_ref"] = json!(["tune_a", "tune_b", "tune_c"]);
    let parsed = UiPack::from_value(&list_bgm).unwrap();
    let section = parsed.map.as_ref().unwrap();
    assert_eq!(section.bgm_ref.len(), 3);

    // Fatal errors reject the screen data.
    let mutations: Vec<Box<dyn Fn(&mut Value)>> = vec![
        Box::new(|v| {
            v["map"].as_object_mut().unwrap().remove("characters");
        }),
        Box::new(|v| {
            v["map"]["characters"] = json!([]);
        }),
        Box::new(|v| {
            v["map"]["characters"][0]
                .as_object_mut()
                .unwrap()
                .remove("result");
        }),
        Box::new(|v| {
            v["map"]["characters"][1]["result"] = json!(0);
        }),
        Box::new(|v| {
            v["map"]["characters"][0]
                .as_object_mut()
                .unwrap()
                .remove("route");
        }),
        Box::new(|v| {
            v["map"]["characters"][0]["route"]["index"] = json!(512);
        }),
        Box::new(|v| {
            v["map"]["characters"][0]
                .as_object_mut()
                .unwrap()
                .remove("previews");
        }),
        Box::new(|v| {
            v["map"]["characters"][0]["previews"] = json!([]);
        }),
        Box::new(|v| {
            v["map"]["characters"][0]["previews"][0]["choices"] = json!(3);
        }),
        Box::new(|v| {
            v["map"]["variables"]["result"]["index"] = json!(-1);
        }),
        Box::new(|v| {
            v["map"]["variables"]["choice"]["index"] = json!(512);
        }),
    ];
    for mutate in mutations {
        let mut value = character_pack_value();
        mutate(&mut value);
        let parsed = UiPack::from_value(&value).unwrap();
        let section = parsed.map.as_ref().unwrap();
        assert!(
            section.characters_pack.is_none() && section.unusable_reason.is_some(),
            "should reject: {value}"
        );
    }
}

#[test]
fn character_map_variable_entries_without_index_follow_section_rules() {
    // Optional result and choice without an index are treated as missing and
    // default to variables 12 and 13, without warnings.
    for (result, choice) in [
        (json!({"name": "result"}), json!({"name": "choice"})),
        (json!({"index": null}), json!({})),
        (json!({}), json!({"index": null})),
    ] {
        let mut value = character_pack_value();
        value["map"]["variables"] = json!({"result": result, "choice": choice});
        let parsed = UiPack::from_value(&value).unwrap();
        let section = parsed.map.as_ref().unwrap();
        let pack = section
            .characters_pack
            .as_ref()
            .unwrap_or_else(|| panic!("usable for {result}/{choice}: {:?}", section.unusable_reason));
        assert_eq!(pack.result_index, 12, "{result}/{choice}");
        assert_eq!(pack.choice_index, 13, "{result}/{choice}");
        assert_eq!(section.result_var_index, 12);
        assert!(
            !parsed
                .warnings
                .iter()
                .any(|warning| warning.contains("map.variables.result")
                    || warning.contains("map.variables.choice")),
            "{result}/{choice}: {:?}",
            parsed.warnings
        );
    }

    // Plain integers are still rejected for result/choice.
    for key in ["result", "choice"] {
        let mut value = character_pack_value();
        value["map"]["variables"][key] = json!(12);
        let parsed = UiPack::from_value(&value).unwrap();
        let section = parsed.map.as_ref().unwrap();
        assert!(
            section.characters_pack.is_none() && section.unusable_reason.is_some(),
            "plain integer {key} must reject"
        );
    }

    // Missing index on a required route makes the section unusable.
    let mut route = character_pack_value();
    route["map"]["characters"][0]["route"] = json!({"name": "route"});
    let parsed = UiPack::from_value(&route).unwrap();
    let section = parsed.map.as_ref().unwrap();
    assert!(
        section.characters_pack.is_none() && section.unusable_reason.is_some(),
        "route without index must reject"
    );

    // A gauge value entry without an index warns and the optional gauge is
    // ignored; the rest of the screen stays usable.
    let mut gauge = character_pack_value();
    gauge["map"]["characters"][0]["gauge"]["values"][0] = json!({"name": "value"});
    let parsed = UiPack::from_value(&gauge).unwrap();
    let section = parsed.map.as_ref().unwrap();
    let pack = section
        .characters_pack
        .as_ref()
        .expect("optional gauge failure keeps the screen");
    assert!(pack.characters[0].gauge.is_none());
    assert!(
        parsed
            .warnings
            .iter()
            .any(|warning| warning.contains("map.characters[0].gauge")),
        "{:?}",
        parsed.warnings
    );
}

#[test]
fn missing_tab_and_button_pictures_draw_plain_controls_and_still_work() {
    let f = fixture_with(
        &main_script(),
        character_pack_value(),
        &["tab_a_s.alp", "tab_b_h.alp", "ok.alp"],
        &[],
        default_message(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 101, 0);
    open_screen(&mut app);
    // Selected tab A has no selected picture: plain selected control using the
    // normal picture rectangle; confirm missing normal: plain button.
    let frame = rendered(&mut app);
    let selected_color = frame_pixel(&frame, TAB_A_RECT.x + 10, TAB_A_RECT.y + 10);
    assert_ne!(selected_color, TAB_A_NORMAL);
    assert_ne!(selected_color, BG_A_COLOR);
    let confirm_color = frame_pixel(&frame, CONFIRM_RECT.x + 10, CONFIRM_RECT.y + 10);
    assert_ne!(confirm_color, BG_A_COLOR);
    // Clicking still works with the fallback rectangles.
    click_rect(&mut app, TAB_B_RECT);
    assert_eq!(selected(&app), 1);
    move_pointer(
        &mut app,
        (TAB_B_RECT.x + 10) as f32,
        (TAB_B_RECT.y + 10) as f32,
    );
    click_rect(&mut app, CONFIRM_RECT);
    assert_eq!(get_var(&app, 12), 1);
    assert_eq!(get_var(&app, 13), 0);
    app.close();
}

#[test]
fn no_usable_control_pictures_use_simple_fallback_row_and_list() {
    let missing = [
        "tab_a.alp",
        "tab_a_s.alp",
        "tab_a_h.alp",
        "tab_a_p.alp",
        "tab_b.alp",
        "tab_b_s.alp",
        "tab_b_h.alp",
        "tab_b_p.alp",
        "tab_b_l.alp",
        "ok.alp",
        "ok_h.alp",
        "ok_p.alp",
        "one.alp",
        "one_h.alp",
        "one_p.alp",
        "two.alp",
        "two_h.alp",
        "two_p.alp",
    ];
    let f = fixture_with(
        &main_script(),
        character_pack_value(),
        &missing,
        &[],
        default_message(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 101, 0);
    open_screen(&mut app);
    assert!(app.map_screen.as_ref().unwrap().is_characters_mode());
    // Find the synthetic tab rectangles and click B, then the synthetic confirm.
    let (tab_b_rect, confirm_rect) = {
        let screen = app.map_screen.as_ref().unwrap();
        let runtime = screen.characters().unwrap();
        (
            runtime.tab_rect(1).unwrap(),
            runtime.button_rect(MapHit::CharConfirm).unwrap(),
        )
    };
    click_rect(&mut app, tab_b_rect);
    assert_eq!(selected(&app), 1);
    click_rect(&mut app, confirm_rect);
    assert_eq!(get_var(&app, 12), 1);
    app.close();

    // With two options, synthetic buttons labelled 1 and 2 are clickable.
    let f = fixture_with(
        &main_script(),
        character_pack_value(),
        &missing,
        &[],
        default_message(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 100, 1);
    open_screen(&mut app);
    let option_two = app
        .map_screen
        .as_ref()
        .unwrap()
        .characters()
        .unwrap()
        .button_rect(MapHit::CharOption(1))
        .unwrap();
    click_rect(&mut app, option_two);
    assert_eq!(get_var(&app, 12), 0);
    assert_eq!(get_var(&app, 13), 1);
    app.close();
}

#[test]
fn missing_background_and_gauge_pictures_fall_back_gracefully() {
    let missing = [
        "bg_a.bmp",
        "bg_b.bmp",
        "panel_a.alp",
        "face_a.alp",
        "dot.alp",
    ];
    let f = fixture_with(
        &main_script(),
        character_pack_value(),
        &missing,
        &[],
        default_message(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 101, 0);
    set_var(&mut app, 110, 5);
    open_screen(&mut app);
    move_pointer(&mut app, 300.0, 200.0);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 10, 700, PLAIN_BACKDROP);
    // Gauge omitted because its pictures are missing.
    assert_pixel(&frame, 150, 150, PLAIN_BACKDROP);
    assert_pixel(&frame, TAB_A_RECT.x + 10, TAB_A_RECT.y + 10, TAB_A_SELECTED);
    click_rect(&mut app, TAB_B_RECT);
    assert_eq!(selected(&app), 1);
    click_rect(&mut app, CONFIRM_RECT);
    assert_eq!(get_var(&app, 12), 1);
    app.close();
}

#[test]
fn no_unlocked_character_can_show_button_uses_the_fallback_list() {
    let script = script_testing_constants(&[0, 1, 2, 3], &[]);
    let f = fixture_with(&script, character_pack_value(), &[], &[], default_message());
    let mut app = app_with(&f, character_pack_value(), false);
    set_var(&mut app, 100, -1);
    set_var(&mut app, 101, -1);
    open_screen(&mut app);
    let choices = app.map_choices();
    let pairs: Vec<(i32, Option<i32>)> = choices
        .iter()
        .map(|choice| (choice.result, choice.arg))
        .collect();
    assert_eq!(
        pairs,
        vec![
            (0, Some(0)),
            (1, Some(0)),
            (2, Some(0)),
            (3, Some(0)),
            (4, Some(0))
        ]
    );
    assert!(app
        .logs
        .iter()
        .any(|line| line.contains("character map screen data is unusable")));
    press(&mut app, SDLK_RETURN);
    assert_eq!(get_var(&app, 12), 0);
    assert_eq!(get_var(&app, 13), 0);
    app.close();
}

#[test]
fn unusable_characters_pack_with_arg_compared_offers_pairs_and_warning() {
    let script = script_testing_constants(&[0, 2], &[0]);
    let mut pack = character_pack_value();
    pack["map"]["characters"][1]["result"] = json!(0); // duplicate result
    let f = fixture_with(&script, pack.clone(), &[], &[], default_message());
    let mut app = app_with(&f, pack, false);
    open_screen(&mut app);
    let choices = app.map_choices();
    let pairs: Vec<(i32, Option<i32>)> = choices
        .iter()
        .map(|choice| (choice.result, choice.arg))
        .collect();
    assert_eq!(
        pairs,
        vec![
            (0, Some(0)),
            (0, Some(1)),
            (2, Some(0)),
            (2, Some(1)),
            (3, Some(0)),
            (3, Some(1))
        ]
    );
    let warning = app
        .map_screen
        .as_ref()
        .unwrap()
        .warning_text()
        .unwrap_or("");
    assert!(warning.contains("Not every pair differs."));
    press(&mut app, 0x4000_0051);
    press(&mut app, SDLK_RETURN);
    assert_eq!(get_var(&app, 12), 0);
    assert_eq!(get_var(&app, 13), 1);
    app.close();
}

#[test]
fn custom_result_and_argument_variables_are_written_together() {
    let mut pack = character_pack_value();
    pack["map"]["variables"] = json!({
        "result": { "index": 30 },
        "choice": { "index": 31 }
    });
    let f = fixture_with(&main_script(), pack.clone(), &[], &[], default_message());
    let mut app = app_with(&f, pack, false);
    set_var(&mut app, 30, 99);
    set_var(&mut app, 31, 88);
    set_var(&mut app, 100, 1);
    open_screen(&mut app);
    press(&mut app, 0x32);
    assert_eq!(get_var(&app, 30), 0);
    assert_eq!(get_var(&app, 31), 1);
    app.close();
}

#[test]
fn pack_open_event_reports_characters_mode_and_selection() {
    let f = fixture();
    let mut app = make_app(&f);
    open_screen(&mut app);
    let event = app
        .runtime
        .vm
        .events
        .iter()
        .rev()
        .find(|event| event.kind == "map_screen_open")
        .expect("map_screen_open event");
    assert_eq!(
        event.data.get("mode").and_then(Value::as_str),
        Some("characters")
    );
    assert_eq!(event.data.get("character").and_then(Value::as_u64), Some(0));
    assert_eq!(event.data.get("location"), Some(&Value::Null));
    // Focused API still reports the map view.
    assert_eq!(app.map_view(), Some(MapView::Map));
    app.close();
}
