//! Location map screen tests: map view, location page, badges, results,
//! keyboard, command strip, saving, transitions and missing data, using
//! synthetic clean-room data only (a made-up pack plus an appended character B).

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;

use common::*;
use kaguya_native::audio::ChannelKey;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_DOWN, SDLK_ESCAPE, SDLK_LCTRL,
    SDLK_LEFT, SDLK_RETURN, SDLK_RIGHT, SDLK_UP, Sdl, SyntheticSDL3,
    SDLK_F5, SDLK_F6, SDLK_F7, SDLK_F8, SDLK_F9,
};
use kaguya_native::ui::{COMMAND_BUTTONS, Rect};
use kaguya_native::ui_pack::UiPack;
use serde_json::{Value, json};

const DAY_COLOR: [u8; 4] = [200, 40, 40, 255];
const EVE_COLOR: [u8; 4] = [40, 200, 40, 255];
const NIGHT_COLOR: [u8; 4] = [40, 40, 200, 255];
const MILL_HOVER_COLOR: [u8; 4] = [240, 200, 40, 255];
const MILL_PRESSED_COLOR: [u8; 4] = [180, 240, 40, 255];
const MILL_LOCK_COLOR: [u8; 4] = [110, 110, 110, 255];
const WELL_HOVER_COLOR: [u8; 4] = [40, 240, 240, 255];
const WELL_PRESSED_COLOR: [u8; 4] = [40, 180, 240, 255];
const MILL_BG_COLOR: [u8; 4] = [120, 80, 200, 170];
const WELL_BG_COLOR: [u8; 4] = [80, 180, 120, 170];
const CARD_A_COLOR: [u8; 4] = [190, 60, 120, 255];
const CARD_A_LOCK_COLOR: [u8; 4] = [90, 90, 90, 255];
const CARD_A_HOVER_COLOR: [u8; 4] = [230, 100, 160, 255];
const CARD_A_PRESSED_COLOR: [u8; 4] = [150, 40, 90, 255];
const CARD_B_COLOR: [u8; 4] = [60, 120, 190, 255];
const CARD_B_LOCK_COLOR: [u8; 4] = [80, 80, 80, 255];
const CARD_B_HOVER_COLOR: [u8; 4] = [100, 170, 240, 255];
const CARD_B_PRESSED_COLOR: [u8; 4] = [30, 80, 140, 255];
const EXPLORE_COLOR: [u8; 4] = [90, 190, 90, 255];
const EXPLORE_LOCK_COLOR: [u8; 4] = [70, 70, 70, 255];
const EXPLORE_HOVER_COLOR: [u8; 4] = [130, 240, 130, 255];
const EXPLORE_PRESSED_COLOR: [u8; 4] = [40, 130, 40, 255];
const BACK_COLOR: [u8; 4] = [160, 160, 60, 255];
const BACK_HOVER_COLOR: [u8; 4] = [210, 210, 100, 255];
const BACK_PRESSED_COLOR: [u8; 4] = [120, 120, 20, 255];
const TALK_COLOR: [u8; 4] = [250, 120, 20, 255];
const STAR_COLOR: [u8; 4] = [250, 230, 30, 255];
const MARK_A_COLOR: [u8; 4] = [240, 60, 240, 255];
const MARK_B_COLOR: [u8; 4] = [60, 240, 240, 255];
const DIGIT_COLOR_BASE: [u8; 4] = [230, 200, 80, 255];

const MILL_RECT: Rect = Rect::new(120, 160, 200, 150);
const WELL_RECT: Rect = Rect::new(500, 160, 200, 150);
const CARD_A_RECT: Rect = Rect::new(300, 260, 180, 220);
const CARD_B_RECT: Rect = Rect::new(540, 260, 180, 220);
const EXPLORE_RECT: Rect = Rect::new(420, 480, 200, 80);
const BACK_RECT: Rect = Rect::new(1000, 600, 120, 50);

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

fn digit_color(digit: usize) -> [u8; 4] {
    [
        DIGIT_COLOR_BASE[0].wrapping_sub(digit as u8 * 10),
        DIGIT_COLOR_BASE[1],
        DIGIT_COLOR_BASE[2].wrapping_add(digit as u8 * 10),
        255,
    ]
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
            save_title("MAP"),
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

fn map_pack_value() -> Value {
    json!({
        "schema_version": 1,
        "map": {
            "kind": "locations",
            "bgm_ref": ["tune_day", "tune_eve", "tune_night"],
            "variables": {
                "result": { "index": 12 },
                "time": { "index": 100 },
                "day": { "index": 101 },
                "open_all": { "index": 102 }
            },
            "base": ["town_day.bmp", "town_eve.bmp", "town_night.bmp"],
            "day_digits": ["n0.alp", "n1.alp", "n2.alp", "n3.alp", "n4.alp",
                           "n5.alp", "n6.alp", "n7.alp", "n8.alp", "n9.alp"],
            "day_ones_at": [60, 8],
            "day_tens_at": [20, 8],
            "marker_step": [40, 0],
            "digit_keys": [1, 0],
            "locations": [
                {
                    "result": 20,
                    "hit": "mill_area.alp",
                    "hover": "mill_hover.alp",
                    "pressed": "mill_down.alp",
                    "lock": "mill_locked.alp",
                    "marker_at": [300, 200],
                    "background": ["mill_day.alp", "mill_eve.alp", "mill_night.alp"]
                },
                {
                    "result": 21,
                    "hit": "well_area.alp",
                    "hover": "well_hover.alp",
                    "pressed": "well_down.alp",
                    "marker_at": [800, 400],
                    "background": "well.alp"
                }
            ],
            "characters": [
                {
                    "variables": {
                        "route": { "index": 110 },
                        "location": { "index": 120 },
                        "event": { "index": 130 }
                    },
                    "marker": "mark_a.alp",
                    "card": {
                        "result": 3,
                        "normal": "card_a.alp",
                        "lock": "card_a_locked.alp",
                        "hover": "card_a_hover.alp",
                        "pressed": "card_a_down.alp"
                    },
                    "badge_at": [390, 140],
                    "badges": ["talk.alp", "star.alp"]
                },
                {
                    "variables": {
                        "route": { "index": 111 },
                        "location": { "index": 121 },
                        "event": { "index": 131 }
                    },
                    "marker": "mark_b.alp",
                    "card": {
                        "result": 4,
                        "normal": "card_b.alp",
                        "lock": "card_b_locked.alp",
                        "hover": "card_b_hover.alp",
                        "pressed": "card_b_down.alp"
                    },
                    "badge_at": [590, 140],
                    "badges": ["talk.alp"]
                }
            ],
            "explore_card": {
                "normal": "explore.alp",
                "lock": "explore_locked.alp",
                "hover": "explore_hover.alp",
                "pressed": "explore_down.alp"
            },
            "back": {
                "normal": "back.alp",
                "hover": "back_hover.alp",
                "pressed": "back_down.alp"
            }
        }
    })
}

fn map_assets(missing: &[&str]) -> Vec<AssetSpec> {
    let mut assets = Vec::new();
    let mut add = |name: &str, payload: Vec<u8>| {
        if !missing.iter().any(|m| m.eq_ignore_ascii_case(name)) {
            assets.push(AssetSpec::new("vrm", name, &payload));
        }
    };
    add("town_day.bmp", solid_bmp(1280, 720, DAY_COLOR));
    add("town_eve.bmp", solid_bmp(1280, 720, EVE_COLOR));
    add("town_night.bmp", solid_bmp(1280, 720, NIGHT_COLOR));
    for digit in 0..10usize {
        add(
            &format!("n{digit}.alp"),
            solid_ap(20, 20, digit_color(digit)),
        );
    }
    add("mill_area.alp", solid_ap2(MILL_RECT, [30, 30, 30, 255]));
    add("mill_hover.alp", solid_ap2(MILL_RECT, MILL_HOVER_COLOR));
    add("mill_down.alp", solid_ap2(MILL_RECT, MILL_PRESSED_COLOR));
    add("mill_locked.alp", solid_ap2(MILL_RECT, MILL_LOCK_COLOR));
    add(
        "mill_day.alp",
        solid_ap2(Rect::new(280, 60, 720, 580), MILL_BG_COLOR),
    );
    add(
        "mill_eve.alp",
        solid_ap2(Rect::new(280, 60, 720, 580), [200, 120, 60, 170]),
    );
    add(
        "mill_night.alp",
        solid_ap2(Rect::new(280, 60, 720, 580), [40, 60, 200, 170]),
    );
    add("well_area.alp", solid_ap2(WELL_RECT, [35, 35, 35, 255]));
    add("well_hover.alp", solid_ap2(WELL_RECT, WELL_HOVER_COLOR));
    add("well_down.alp", solid_ap2(WELL_RECT, WELL_PRESSED_COLOR));
    add(
        "well.alp",
        solid_ap2(Rect::new(280, 60, 720, 580), WELL_BG_COLOR),
    );
    add("mark_a.alp", solid_ap(16, 16, MARK_A_COLOR));
    add("mark_b.alp", solid_ap(16, 16, MARK_B_COLOR));
    add("card_a.alp", solid_ap2(CARD_A_RECT, CARD_A_COLOR));
    add("card_a_locked.alp", solid_ap2(CARD_A_RECT, CARD_A_LOCK_COLOR));
    add("card_a_hover.alp", solid_ap2(CARD_A_RECT, CARD_A_HOVER_COLOR));
    add("card_a_down.alp", solid_ap2(CARD_A_RECT, CARD_A_PRESSED_COLOR));
    add("card_b.alp", solid_ap2(CARD_B_RECT, CARD_B_COLOR));
    add("card_b_locked.alp", solid_ap2(CARD_B_RECT, CARD_B_LOCK_COLOR));
    add("card_b_hover.alp", solid_ap2(CARD_B_RECT, CARD_B_HOVER_COLOR));
    add("card_b_down.alp", solid_ap2(CARD_B_RECT, CARD_B_PRESSED_COLOR));
    add("explore.alp", solid_ap2(EXPLORE_RECT, EXPLORE_COLOR));
    add(
        "explore_locked.alp",
        solid_ap2(EXPLORE_RECT, EXPLORE_LOCK_COLOR),
    );
    add(
        "explore_hover.alp",
        solid_ap2(EXPLORE_RECT, EXPLORE_HOVER_COLOR),
    );
    add(
        "explore_down.alp",
        solid_ap2(EXPLORE_RECT, EXPLORE_PRESSED_COLOR),
    );
    add("back.alp", solid_ap2(BACK_RECT, BACK_COLOR));
    add("back_hover.alp", solid_ap2(BACK_RECT, BACK_HOVER_COLOR));
    add("back_down.alp", solid_ap2(BACK_RECT, BACK_PRESSED_COLOR));
    add("talk.alp", solid_ap(24, 24, TALK_COLOR));
    add("star.alp", solid_ap(24, 24, STAR_COLOR));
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
    let tmp = TempDir::new("map_screen");
    let dir = tmp.path.join("game");
    let mut assets = vec![AssetSpec::new("scr", "main.scr", script)];
    assets.extend(map_assets(missing));
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    for _ in 0..10 {
        params.file_table.push(FileSpec::Plain("main.scr".into()));
    }
    for (index, name) in sounds.iter().enumerate() {
        params.file_table.push(FileSpec::Plain((*name).into()));
        let (stem, archive) = name.split_once('.').unwrap();
        assets.push(AssetSpec::new(archive, &format!("{stem}.ogg"), &ramp_wav()));
        let _ = index;
    }
    if !sounds.is_empty() {
        assets.push(AssetSpec::new("voice", "v.ogg", &ramp_wav()));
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

fn fixture() -> Fixture {
    let mut message = MessageBuilder::default();
    message.messages = vec![MessageItem::text("After map")];
    message.commands = vec![(0, vec![0])];
    fixture_with(&main_script(), map_pack_value(), &[], &[], message)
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

fn runtime_for(dir: &Path, script_spec: &str) -> HeadlessRuntime {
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
    app_with(fixture, map_pack_value(), false)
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

fn open_map(app: &mut InteractiveApp) {
    for _ in 0..80 {
        if app.map_active() {
            break;
        }
        app.logic_tick();
    }
    assert!(app.map_active(), "map screen did not open");
    finish_transition(app);
}

fn finish_transition(app: &mut InteractiveApp) {
    for _ in 0..80 {
        let phase = app
            .map_screen
            .as_ref()
            .map(|s| s.phase)
            .unwrap_or(kaguya_native::map_screen::MapPhase::Idle);
        if phase == kaguya_native::map_screen::MapPhase::Idle {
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

fn composite(fg: [u8; 4], bg: [u8; 4]) -> [u8; 4] {
    kaguya_native::render::blend_straight_floor(fg, bg, 255)
}

fn rendered(app: &mut InteractiveApp) -> FrameBuffer {
    app.present_frame().unwrap()
}

fn choose_card_a(app: &mut InteractiveApp) {
    click_rect(app, CARD_A_RECT);
}

// ---------------------------------------------------------------------------
// map view data and drawing

#[test]
fn call_opens_map_and_waits() {
    let f = fixture();
    let mut app = make_app(&f);
    open_map(&mut app);
    assert!(app.map_active());
    assert_eq!(get_var(&app, 700), 0);
    assert_eq!(get_var(&app, 12), 0);
    app.close();
}

#[test]
fn time_of_day_base_and_music() {
    for (time, color) in [
        (1, EVE_COLOR),
        (7, DAY_COLOR),
        (-1, DAY_COLOR),
        (2, NIGHT_COLOR),
    ] {
        let f = fixture();
        let mut app = make_app(&f);
        set_var(&mut app, 100, time);
        open_map(&mut app);
        let frame = rendered(&mut app);
        assert_pixel(&frame, 10, 700, color);
        app.close();
    }
}

#[test]
fn day_digits() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 101, 0);
    open_map(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 60, 8, digit_color(1));
    assert_pixel(&frame, 20, 8, DAY_COLOR);

    set_var(&mut app, 101, 11);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 60, 8, digit_color(2));
    assert_pixel(&frame, 20, 8, digit_color(1));
    app.close();

    // Negative day draws no number.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 101, -1);
    open_map(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 60, 8, DAY_COLOR);
    assert_pixel(&frame, 20, 8, DAY_COLOR);
    app.close();
}

#[test]
fn lock_rule_and_lock_picture() {
    // flag 0, A at 0, B at -1: location 0 available, 1 locked
    // (no lock picture draws nothing); clicking location 1 does nothing.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(&frame, MILL_RECT.x + 10, MILL_RECT.y + 10, DAY_COLOR);
    assert_pixel(&frame, WELL_RECT.x + 10, WELL_RECT.y + 10, DAY_COLOR);
    click_rect(&mut app, WELL_RECT);
    assert_eq!(app.map_view(), Some(kaguya_native::map_screen::MapView::Map));
    assert_eq!(get_var(&app, 12), 0);
    click_rect(&mut app, MILL_RECT);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    app.close();

    // both locked; mill_locked drawn.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 120, -1);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(&frame, MILL_RECT.x + 10, MILL_RECT.y + 10, MILL_LOCK_COLOR);
    assert_pixel(&frame, WELL_RECT.x + 10, WELL_RECT.y + 10, DAY_COLOR);
    app.close();

    // flag 1, both -1: both available at rest -> base only.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 120, -1);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(&frame, MILL_RECT.x + 10, MILL_RECT.y + 10, DAY_COLOR);
    assert_pixel(&frame, WELL_RECT.x + 10, WELL_RECT.y + 10, DAY_COLOR);
    click_rect(&mut app, WELL_RECT);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(1))
    );
    app.close();
}

#[test]
fn character_markers() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 121, 0);
    open_map(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 300, 200, MARK_A_COLOR);
    assert_pixel(&frame, 340, 200, MARK_B_COLOR);
    app.close();

    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 120, 5);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 300, 200, DAY_COLOR);
    assert_pixel(&frame, 340, 200, DAY_COLOR);
    app.close();
}

// ---------------------------------------------------------------------------
// location page, cards, badges, results, back

#[test]
fn card_availability_and_explore() {
    //
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 111, 0);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 500, 300, composite(MILL_BG_COLOR, DAY_COLOR));
    assert_pixel(&frame, 350, 320, CARD_A_COLOR);
    assert_pixel(&frame, 590, 320, CARD_B_LOCK_COLOR);
    assert_pixel(&frame, 470, 510, EXPLORE_LOCK_COLOR);
    app.close();

    // A at 0 route -1 => locked, no badge.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, -1);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 130, 1);
    set_var(&mut app, 111, 0);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 350, 320, CARD_A_LOCK_COLOR);
    assert_pixel(&frame, 390, 140, composite(MILL_BG_COLOR, DAY_COLOR));
    assert_pixel(&frame, 470, 510, EXPLORE_COLOR);
    app.close();

    // A at 1 route 20, open location 0 => A locked, explore available.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 20);
    set_var(&mut app, 120, 1);
    set_var(&mut app, 111, 0);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 350, 320, CARD_A_LOCK_COLOR);
    assert_pixel(&frame, 470, 510, EXPLORE_COLOR);
    app.close();
}

#[test]
fn badges() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 130, 1);
    set_var(&mut app, 111, -1);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 390, 140, STAR_COLOR);
    // Event 2 is outside the two badges: none.
    set_var(&mut app, 130, 2);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 390, 140, composite(MILL_BG_COLOR, DAY_COLOR));
    app.close();
}

#[test]
fn results_and_closing_track() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 111, -1);
    set_var(&mut app, 121, -1);
    set_var(&mut app, 12, 99);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    choose_card_a(&mut app);
    assert_eq!(get_var(&app, 12), 3);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 10, 700, DAY_COLOR);
    app.close();

    // location 1 explore gives 21.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 111, -1);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    click_rect(&mut app, WELL_RECT);
    click_rect(&mut app, EXPLORE_RECT);
    assert_eq!(get_var(&app, 12), 21);
    app.close();
}

#[test]
fn back_controls_esc_right_and_button() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    for step in 0..3 {
        click_rect(&mut app, MILL_RECT);
        assert_eq!(
            app.map_view(),
            Some(kaguya_native::map_screen::MapView::Location(0))
        );
        match step {
            0 => press(&mut app, SDLK_ESCAPE),
            1 => app.handle_event(&InputEvent::mouse_button(
                true,
                SDL_BUTTON_RIGHT,
                640.0,
                360.0,
                None,
            )),
            _ => click_rect(&mut app, BACK_RECT),
        }
        assert_eq!(
            app.map_view(),
            Some(kaguya_native::map_screen::MapView::Map)
        );
        assert_eq!(get_var(&app, 12), 0);
    }
    app.close();
}

// ---------------------------------------------------------------------------
// keyboard, menu, command strip, auto mode

#[test]
fn esc_on_map_opens_menu_and_returns() {
    let f = fixture();
    let mut app = make_app(&f);
    open_map(&mut app);
    press(&mut app, SDLK_ESCAPE);
    assert!(app.system_active);
    assert_eq!(get_var(&app, 12), 0);
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.system_active);
    assert!(app.map_active());
    assert_eq!(get_var(&app, 12), 0);
    app.close();
}

#[test]
fn number_keys_and_focus() {
    // flag 1, key 1 focuses location 1, Enter opens its page.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    press(&mut app, 0x31);
    assert_eq!(
        app.map_screen.as_ref().and_then(|s| s.focus_location),
        Some(1)
    );
    let frame = rendered(&mut app);
    assert_pixel(&frame, WELL_RECT.x + 10, WELL_RECT.y + 10, WELL_HOVER_COLOR);
    press(&mut app, SDLK_RETURN);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(1))
    );
    app.close();

    // flag 0, A at 0, key 1 (location 1 locked) -> no focus.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    press(&mut app, 0x31);
    assert_eq!(app.map_screen.as_ref().and_then(|s| s.focus_location), None);
    app.close();
}

#[test]
fn skip_button_click_does_nothing() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    let before_vars = app.runtime.vm.vars.snapshot();
    let before_auto = app.auto_mode;
    let before_skip = app.skip_mode;
    let skip_rect = COMMAND_BUTTONS[5].rect;
    click_rect(&mut app, skip_rect);
    assert_eq!(app.runtime.vm.vars.snapshot(), before_vars);
    assert_eq!(app.auto_mode, before_auto);
    assert_eq!(app.skip_mode, before_skip);
    assert!(app.map_active());
    assert!(!app.system_active);
    app.close();
}

#[test]
fn auto_mode_never_chooses() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 120, 0);
    open_map(&mut app);
    app.auto_mode = true;
    app.runtime.set_auto_mode_flag(true);
    for _ in 0..1000 {
        app.logic_tick();
    }
    assert!(app.map_active());
    assert_eq!(get_var(&app, 12), 0);
    app.close();
}

// ---------------------------------------------------------------------------
// saving, transitions, missing data

#[test]
fn save_page_then_load_original_format() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 12, 99);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    assert!(app.save_slot(1));
    assert!(app.map_active());
    assert_eq!(get_var(&app, 12), 99);
    app.close();

    // Original format only: remove native JSON sidecar.
    let slot_json = f.saves.join("slot_0001.json");
    if slot_json.is_file() {
        fs::remove_file(&slot_json).unwrap();
    }
    let mut loaded = make_app(&f);
    assert!(loaded.load_slot(1));
    // Resume at the explicit save point and reach the call again -> map view.
    for _ in 0..40 {
        if loaded.map_active() {
            break;
        }
        loaded.logic_tick();
    }
    finish_transition(&mut loaded);
    assert!(loaded.map_active());
    assert_eq!(
        loaded.map_view(),
        Some(kaguya_native::map_screen::MapView::Map)
    );
    assert_eq!(get_var(&loaded, 12), 99);
    loaded.close();
}

#[test]
fn transition_frames_and_skip() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    click_rect(&mut app, CARD_A_RECT);
    assert_eq!(get_var(&app, 12), 3);
    for _ in 0..15 {
        app.logic_tick();
    }
    assert!(
        app.map_active(),
        "screen closed before default 16-frame fade"
    );
    app.logic_tick();
    assert!(!app.map_active(), "screen should be black/closed after 16 frames");
    let frame = rendered(&mut app);
    assert_pixel(&frame, 640, 360, [0, 0, 0, 255]);
    app.close();

    // Ctrl held completes on the next frame.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    click_rect(&mut app, CARD_A_RECT);
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    app.logic_tick();
    assert!(!app.map_active());
    let frame = rendered(&mut app);
    assert_pixel(&frame, 640, 360, [0, 0, 0, 255]);
    app.close();
}

fn script_testing_constants(constants: &[i32]) -> Vec<u8> {
    // Compare variable 12 with each constant (equality), then end.
    let mut code = vec![
        instruction(0x19, &u32le(0)),
        save_title("MAP"),
        program_call(1, 2),
    ];
    for (index, constant) in constants.iter().enumerate() {
        let payload = concat(&[
            vec![0x02, 0x00], // a is variable 12
            u16le(300 + index as u16),
            i32le(12),
            i32le(*constant),
        ]);
        code.push(instruction(0x0D, &payload));
    }
    code.push(instruction(0x04, b""));
    build_script(&code, 2, None, &[], b"")
}

#[test]
fn bgm_ref_only_and_kind_unknown_choice_list() {
    let f = fixture_with(
        &script_testing_constants(&[2, 0, 5]),
        json!({"schema_version": 1, "map": {"bgm_ref": "tune_day"}}),
        &[],
        &["tune_day.bgm"],
        MessageBuilder::default(),
    );
    let mut app = app_with(
        &f,
        json!({"schema_version": 1, "map": {"bgm_ref": "tune_day"}}),
        false,
    );
    open_map(&mut app);
    let choices = app.map_choices();
    let labels: Vec<String> = choices.iter().map(|c| c.label.clone()).collect();
    assert_eq!(labels, ["Choice 1", "Choice 2", "Choice 3", "Choice 4"]);
    let results: Vec<i32> = choices.iter().map(|c| c.result).collect();
    assert_eq!(results, [0, 2, 5, 6]);
    // Choose Choice 2 (result 2) -> variable 12 = 2, variable 13 = 0.
    press(&mut app, SDLK_DOWN);
    press(&mut app, SDLK_RETURN);
    assert_eq!(get_var(&app, 12), 2);
    assert_eq!(get_var(&app, 13), 0);
    app.close();
}

#[test]
fn duplicate_results_rejected_one_log_entry() {
    let mut pack = map_pack_value();
    pack["map"]["locations"][0]["result"] = json!(3);
    pack["map"]["characters"][0]["card"]["result"] = json!(3);
    let f = fixture_with(
        &script_testing_constants(&[0, 1]),
        pack.clone(),
        &[],
        &[],
        MessageBuilder::default(),
    );
    let mut app = app_with(&f, pack, false);
    open_map(&mut app);
    let choices = app.map_choices();
    let results: Vec<i32> = choices.iter().map(|c| c.result).collect();
    // Kind is locations: no largest+1 additional entry.
    assert_eq!(results, [0, 1]);
    let map_logs = app
        .logs
        .iter()
        .filter(|line| line.contains("location map screen data is unusable"))
        .count();
    assert_eq!(map_logs, 1, "logs: {:?}", app.logs);
    // Choosing offers only found values and leaves variable 13 alone.
    set_var(&mut app, 13, 77);
    press(&mut app, SDLK_RETURN);
    assert_eq!(get_var(&app, 12), 0);
    assert_eq!(get_var(&app, 13), 77);
    app.close();
}

#[test]
fn missing_back_pictures_still_closes_with_esc_and_right_click() {
    let f = fixture_with(
        &main_script(),
        map_pack_value(),
        &["back.alp", "back_hover.alp", "back_down.alp"],
        &[],
        MessageBuilder::default(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    press(&mut app, SDLK_ESCAPE);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Map)
    );
    click_rect(&mut app, MILL_RECT);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        640.0,
        360.0,
        None,
    ));
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Map)
    );
    assert_eq!(get_var(&app, 12), 0);
    app.close();
}


#[test]
fn music_opens_with_time_track_stops_loops_and_keeps_playing_after_choice() {
    // Script: story music (file 13), looping SE (file 14), save point, call.
    let code = vec![
        instruction(0x0A, &i32le(13)),
        instruction(0x09, &concat(&[vec![1], i32le(14)])),
        instruction(0x19, &u32le(0)),
        save_title("MAP"),
        program_call(1, 2),
        copy_var(700, 12),
        instruction(0x04, b""),
    ];
    let script = build_script(&code, 3, None, &[], b"");
    let f = fixture_with(
        &script,
        map_pack_value(),
        &[],
        &[
            "tune_day.bgm",
            "tune_eve.bgm",
            "tune_night.bgm",
            "story.bgm",
            "loop.sed",
        ],
        MessageBuilder::default(),
    );
    let mut app = app_with(&f, map_pack_value(), true);
    set_var(&mut app, 100, 1);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    let player = app.audio_player.as_ref().unwrap();
    assert_eq!(
        player.bgm_stored_filename().as_deref(),
        Some("tune_eve.ogg")
    );
    let keys = player.active_keys();
    assert!(
        !keys.iter().any(|k| matches!(k, ChannelKey::Se(_, _))),
        "looping effect still active: {keys:?}"
    );
    // Choosing a card leaves the track playing.
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    click_rect(&mut app, MILL_RECT);
    click_rect(&mut app, CARD_A_RECT);
    finish_transition(&mut app);
    assert_eq!(
        app.audio_player
            .as_ref()
            .unwrap()
            .bgm_stored_filename()
            .as_deref(),
        Some("tune_eve.ogg")
    );
    app.close();
}

// ---------------------------------------------------------------------------
// Additional edge cases and missing-data fallbacks

#[test]
fn missing_base_and_background_use_plain_backdrops_controls_unchanged() {
    let f = fixture_with(
        &main_script(),
        map_pack_value(),
        &[
            "town_day.bmp",
            "town_eve.bmp",
            "town_night.bmp",
            "mill_day.alp",
            "mill_eve.alp",
            "mill_night.alp",
            "well.alp",
        ],
        &[],
        MessageBuilder::default(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 10, 700, [18, 26, 36, 255]);
    assert_pixel(&frame, 60, 8, digit_color(1));
    click_rect(&mut app, MILL_RECT);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    let frame = rendered(&mut app);
    assert_pixel(&frame, 350, 320, CARD_A_COLOR);
    app.close();
}

#[test]
fn missing_card_picture_draws_plain_button_with_control_rectangle() {
    let f = fixture_with(
        &main_script(),
        map_pack_value(),
        &["card_a.alp"],
        &[],
        MessageBuilder::default(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    let frame = rendered(&mut app);
    assert_ne!(frame_pixel(&frame, 350, 320), CARD_A_COLOR);
    // The plain button keeps the rectangle from the other state pictures.
    click_rect(&mut app, CARD_A_RECT);
    assert_eq!(get_var(&app, 12), 3);
    app.close();
}

#[test]
fn missing_back_normal_only_uses_other_picture_rectangle_and_closes() {
    let f = fixture_with(
        &main_script(),
        map_pack_value(),
        &["back.alp"],
        &[],
        MessageBuilder::default(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    let frame = rendered(&mut app);
    assert_ne!(frame_pixel(&frame, 1010, 610), BACK_COLOR);
    click_rect(&mut app, BACK_RECT);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Map)
    );
    assert_eq!(get_var(&app, 12), 0);
    app.close();
}

#[test]
fn unusable_control_rectangles_fall_back_to_available_choice_list() {
    // Remove all pictures of card A: its rectangle disappears.
    let f = fixture_with(
        &main_script(),
        map_pack_value(),
        &["card_a.alp", "card_a_locked.alp", "card_a_hover.alp", "card_a_down.alp"],
        &[],
        MessageBuilder::default(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 102, 0);
    set_var(&mut app, 111, -1);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    let choices = app.map_choices();
    assert_eq!(
        choices
            .iter()
            .map(|c| (c.label.as_str(), c.result))
            .collect::<Vec<_>>(),
        vec![("card_a", 3)]
    );
    press(&mut app, SDLK_RETURN);
    assert_eq!(get_var(&app, 12), 3);
    app.close();

    // With open_all on, every location offers explore and available cards.
    let f = fixture_with(
        &main_script(),
        map_pack_value(),
        &["card_a.alp", "card_a_locked.alp", "card_a_hover.alp", "card_a_down.alp"],
        &[],
        MessageBuilder::default(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 111, -1);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    let choices = app.map_choices();
    assert_eq!(
        choices
            .iter()
            .map(|c| (c.label.as_str(), c.result))
            .collect::<Vec<_>>(),
        vec![("card_a", 3), ("explore", 20), ("explore", 21)]
    );
    app.close();
}

#[test]
fn fallback_control_list_empty_uses_choice_list_10_1() {
    // All card/location pictures usable? Instead make variables unlock nothing
    // and remove all pictures of explore card so the 10.2 list would be empty.
    let f = fixture_with(
        &main_script(),
        map_pack_value(),
        &["explore.alp", "explore_locked.alp", "explore_hover.alp", "explore_down.alp"],
        &[],
        MessageBuilder::default(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 102, 0);
    set_var(&mut app, 110, -1);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 111, -1);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    // Kind is locations: script has no comparisons -> 0..16.
    let choices = app.map_choices();
    assert_eq!(choices.len(), 17);
    assert_eq!(choices[0].label, "Choice 1");
    assert_eq!(choices[16].result, 16);
    app.close();
}

#[test]
fn location_page_arrow_focus_skips_locked_and_wraps() {
    let f = fixture_with(
        &main_script(),
        map_pack_value(),
        &[],
        &[],
        MessageBuilder::default(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 111, -1);
    set_var(&mut app, 121, -1);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    // Only card A and explore are available; reading order is A then explore.
    press(&mut app, SDLK_RIGHT);
    assert_eq!(app.map_screen.as_ref().unwrap().focus_card, Some(0));
    press(&mut app, SDLK_RIGHT);
    assert_eq!(app.map_screen.as_ref().unwrap().focus_card, Some(2));
    press(&mut app, SDLK_RIGHT);
    assert_eq!(app.map_screen.as_ref().unwrap().focus_card, Some(0));
    press(&mut app, SDLK_LEFT);
    assert_eq!(app.map_screen.as_ref().unwrap().focus_card, Some(2));
    // Explore alone in its column keeps focus on Down/Up.
    press(&mut app, SDLK_DOWN);
    assert_eq!(app.map_screen.as_ref().unwrap().focus_card, Some(2));
    press(&mut app, SDLK_UP);
    assert_eq!(app.map_screen.as_ref().unwrap().focus_card, Some(2));
    // Enter on focused explore chooses location result 20.
    press(&mut app, SDLK_RETURN);
    assert_eq!(get_var(&app, 12), 20);
    app.close();
}

#[test]
fn location_page_keyboard_vertical_moves_same_column() {
    // Modify pack and images so A and B share the same column, explore alone.
    let mut pack = map_pack_value();
    pack["map"]["characters"][1]["card"]["normal"] = json!("card_b_col.alp");
    pack["map"]["characters"][1]["card"]["lock"] = json!("card_b_col_locked.alp");
    pack["map"]["characters"][1]["card"]["hover"] = json!("card_b_col_hover.alp");
    pack["map"]["characters"][1]["card"]["pressed"] = json!("card_b_col_down.alp");
    let f = fixture_with(&main_script(), pack.clone(), &[], &[], MessageBuilder::default());
    // Add extra column-aligned pictures to the archive.
    let mut assets = map_assets(&[]);
    let col_a = Rect::new(250, 220, 180, 120);
    let col_b = Rect::new(250, 380, 180, 120);
    // Override the fixed-rect card pictures by adding new names.
    assets.push(AssetSpec::new("vrm", "card_b_col.alp", &solid_ap2(col_b, CARD_B_COLOR)));
    assets.push(AssetSpec::new(
        "vrm",
        "card_b_col_locked.alp",
        &solid_ap2(col_b, CARD_B_LOCK_COLOR),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "card_b_col_hover.alp",
        &solid_ap2(col_b, CARD_B_HOVER_COLOR),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "card_b_col_down.alp",
        &solid_ap2(col_b, CARD_B_PRESSED_COLOR),
    ));
    // Replace archive with added entries.
    let vrm: Vec<LinkEntry> = assets
        .into_iter()
        .filter(|a| a.archive == "vrm")
        .map(|a| LinkEntry::new(&a.name, &a.payload).flags(a.flags))
        .collect();
    let mut all = vec![LinkEntry::new(
        "main.scr",
        &main_script(),
    )];
    all.extend(vrm);
    let bytes = build_link6(&all, b"vrm", 0, b"", false);
    fs::write(f.dir.join("vrm.arc"), bytes).unwrap();
    let _ = col_a;
    // Use pack with A card moved too? A's fixed rect at (300,260) and B at
    // (250,380) do not share x, but their horizontal intervals overlap 150/180,
    // which counts as the same column.
    let mut app = app_with(&f, pack, false);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 111, 0);
    set_var(&mut app, 121, 0);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    // Reading order: A then B then explore; focus A via Right.
    press(&mut app, SDLK_RIGHT);
    assert_eq!(app.map_screen.as_ref().unwrap().focus_card, Some(0));
    press(&mut app, SDLK_DOWN);
    assert_eq!(app.map_screen.as_ref().unwrap().focus_card, Some(1));
    press(&mut app, SDLK_UP);
    assert_eq!(app.map_screen.as_ref().unwrap().focus_card, Some(0));
    app.close();
}

#[test]
fn map_pack_validation_and_defaults() {
    // Unknown fields warn and are ignored.
    let pack = UiPack::from_json_str(
        r#"{"schema_version":1,"map":{"kind":"locations","bgm_ref":"tune_day","extra":1}}"#,
    )
    .unwrap();
    let section = pack.map.as_ref().unwrap();
    assert_eq!(section.kind.as_deref(), Some("locations"));
    assert!(section.locations.is_none());
    assert!(section.unusable_reason.is_some());
    assert!(pack.warnings.iter().any(|w| w.contains("map.extra")));

    // bgm_ref-only is valid and warning-free.
    let pack = UiPack::from_value(&json!({"map":{"bgm_ref":["a","b","c"]}})).unwrap();
    let section = pack.map.as_ref().unwrap();
    assert!(section.kind.is_none());
    assert!(section.locations.is_none());
    assert!(section.unusable_reason.is_none());
    assert_eq!(section.bgm_ref.len(), 3);
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);

    // Invalid optional fields are treated as absent with warnings.
    let mut bad_optional = map_pack_value();
    bad_optional["map"]["base"] = json!(5);
    bad_optional["map"]["day_digits"] = json!(["a", "b"]);
    bad_optional["map"]["locations"][0]["marker_at"] = json!("bad");
    bad_optional["map"]["characters"][0]["variables"]["event"] = json!({"index": 999});
    let parsed = UiPack::from_value(&bad_optional).unwrap();
    let section = parsed.map.as_ref().unwrap();
    let locations = section.locations.as_ref().expect("optional fields ignored");
    assert!(locations.base.is_empty());
    assert!(locations.day_digits.is_none());
    assert!(locations.locations[0].marker_at.is_none());
    assert!(locations.characters[0].event_index.is_none());
    assert!(!parsed.warnings.is_empty());

    // Missing required fields and out-of-range index/digit key reject.
    for mutate in [
        |v: &mut Value| {
            v["map"]["variables"].as_object_mut().unwrap().remove("time");
        },
        |v: &mut Value| {
            v["map"]["variables"]["result"]["index"] = json!(512);
        },
        |v: &mut Value| {
            v["map"]["variables"]["day"]["index"] = json!(-1);
        },
        |v: &mut Value| {
            v["map"]["marker_step"] = json!([1]);
        },
        |v: &mut Value| {
            v["map"]["digit_keys"] = json!([99]);
        },
        |v: &mut Value| {
            v["map"]["locations"] = json!([]);
        },
        |v: &mut Value| {
            v["map"]["characters"] = json!([]);
        },
        |v: &mut Value| {
            v["map"]["locations"][0]["result"] = json!(-1);
        },
        |v: &mut Value| {
            v["map"]["locations"][0]["result"] = json!(3);
        },
    ] {
        let mut value = map_pack_value();
        mutate(&mut value);
        let parsed = UiPack::from_value(&value).unwrap();
        let section = parsed.map.as_ref().unwrap();
        assert!(
            section.locations.is_none() && section.unusable_reason.is_some(),
            "should reject: {value}"
        );
    }
}

#[test]
fn map_variable_entries_without_index_follow_section_rules() {
    // Optional variables.result without an index is treated as missing and
    // defaults to variable 12, without a warning.
    for result in [json!({"name": "result"}), json!({"index": null}), json!({})] {
        let mut value = map_pack_value();
        value["map"]["variables"]["result"] = result.clone();
        let parsed = UiPack::from_value(&value).unwrap();
        let section = parsed.map.as_ref().unwrap();
        let locations = section.locations.as_ref().unwrap_or_else(|| {
            panic!(
                "result {result} should keep the section usable: {:?}",
                section.unusable_reason
            )
        });
        assert_eq!(locations.variables.result, 12, "result {result}");
        assert!(
            !parsed
                .warnings
                .iter()
                .any(|warning| warning.contains("map.variables.result")),
            "result {result}: {:?}",
            parsed.warnings
        );
    }

    // Required map variables still make the section unusable when index is
    // absent.
    for key in ["time", "day", "open_all"] {
        let mut value = map_pack_value();
        value["map"]["variables"][key] = json!({"name": key});
        let parsed = UiPack::from_value(&value).unwrap();
        let section = parsed.map.as_ref().unwrap();
        assert!(
            section.locations.is_none() && section.unusable_reason.is_some(),
            "required {key} without index must reject"
        );
    }

    // Required character route/location stay unusable without an index.
    for key in ["route", "location"] {
        let mut value = map_pack_value();
        value["map"]["characters"][0]["variables"][key] = json!({"name": key});
        let parsed = UiPack::from_value(&value).unwrap();
        let section = parsed.map.as_ref().unwrap();
        assert!(
            section.locations.is_none() && section.unusable_reason.is_some(),
            "required {key} without index must reject"
        );
    }

    // The optional event entry warns when present without an index; an absent
    // event entry is silent.
    let mut absent = map_pack_value();
    absent["map"]["characters"][0]["variables"]
        .as_object_mut()
        .unwrap()
        .remove("event");
    let parsed = UiPack::from_value(&absent).unwrap();
    assert!(parsed.map.as_ref().unwrap().locations.is_some());
    assert!(
        !parsed
            .warnings
            .iter()
            .any(|warning| warning.contains("variables.event")),
        "{:?}",
        parsed.warnings
    );

    let mut no_index = map_pack_value();
    no_index["map"]["characters"][0]["variables"]["event"] = json!({"name": "event"});
    let parsed = UiPack::from_value(&no_index).unwrap();
    let locations = parsed
        .map
        .as_ref()
        .unwrap()
        .locations
        .as_ref()
        .expect("optional event keeps section usable");
    assert_eq!(locations.characters[0].event_index, None);
    assert!(
        parsed
            .warnings
            .iter()
            .any(|warning| warning.contains("map.characters[0].variables.event")),
        "{:?}",
        parsed.warnings
    );

    // Map variable fields require the object form: plain integers still
    // reject the section.
    let mut plain = map_pack_value();
    plain["map"]["variables"]["result"] = json!(12);
    let parsed = UiPack::from_value(&plain).unwrap();
    let section = parsed.map.as_ref().unwrap();
    assert!(
        section.locations.is_none() && section.unusable_reason.is_some(),
        "plain integer map variable must reject"
    );
}

#[test]
fn choice_list_kind_unknown_adds_arg_and_duplicates_when_arg_compared() {
    // Script compares variable 12 with 0, 1 and variable 13 with 0.
    let mut code = vec![
        instruction(0x19, &u32le(0)),
        save_title("MAP"),
        program_call(1, 2),
        instruction(
            0x0D,
            &concat(&[vec![0x02, 0], u16le(300), i32le(12), i32le(0)]),
        ),
        instruction(
            0x0D,
            &concat(&[vec![0x02, 0], u16le(301), i32le(12), i32le(1)]),
        ),
        instruction(
            0x0D,
            &concat(&[vec![0x02, 0], u16le(302), i32le(13), i32le(0)]),
        ),
        instruction(0x04, b""),
    ];
    code.truncate(code.len());
    let script = build_script(&code, 2, None, &[], b"");
    let pack = json!({"schema_version":1,"map":{"kind":"characters","bgm_ref":"tune_day"}});
    let f = fixture_with(
        &script,
        pack.clone(),
        &[],
        &["tune_day.bgm"],
        MessageBuilder::default(),
    );
    let mut app = app_with(&f, pack, false);
    // Map section is present but kind is not locations -> unknown-kind
    // additions apply: values 0,1,2 each twice with arg 0/1.
    open_map(&mut app);
    let choices = app.map_choices();
    let pairs: Vec<(i32, Option<i32>)> =
        choices.iter().map(|c| (c.result, c.arg)).collect();
    assert_eq!(
        pairs,
        vec![
            (0, Some(0)),
            (0, Some(1)),
            (1, Some(0)),
            (1, Some(1)),
            (2, Some(0)),
            (2, Some(1))
        ]
    );
    // Pick the second entry (result 0, arg 1).
    press(&mut app, SDLK_DOWN);
    press(&mut app, SDLK_RETURN);
    assert_eq!(get_var(&app, 12), 0);
    assert_eq!(get_var(&app, 13), 1);
    app.close();
}

#[test]
fn overlays_save_load_likability_title_survive_location_page() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    // Save button opens the save page over the location page.
    click_rect(&mut app, COMMAND_BUTTONS[3].rect);
    assert!(app.system_active);
    assert!(app.map_active());
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.system_active);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    // Load button.
    click_rect(&mut app, COMMAND_BUTTONS[2].rect);
    assert!(app.system_active);
    press(&mut app, SDLK_ESCAPE);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    // Likability button.
    click_rect(&mut app, COMMAND_BUTTONS[8].rect);
    assert!(app.likability_active);
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.likability_active);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    // Title button opens confirm; declining returns to the same page.
    click_rect(&mut app, COMMAND_BUTTONS[9].rect);
    assert!(app.title_return_confirm_active);
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.title_return_confirm_active);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    assert_eq!(get_var(&app, 12), 0);
    // Auto button toggles auto mode.
    let before_auto = app.auto_mode;
    click_rect(&mut app, COMMAND_BUTTONS[4].rect);
    assert_eq!(app.auto_mode, !before_auto);
    // Accepting title returns to title and writes no result.
    click_rect(&mut app, COMMAND_BUTTONS[9].rect);
    assert!(app.title_return_confirm_active);
    press(&mut app, SDLK_RETURN);
    assert!(!app.map_active());
    assert!(app.title_menu_active);
    assert_eq!(get_var(&app, 12), 0);
    app.close();
}

#[test]
fn skip_and_auto_modes_follow_the_selection_rules() {
    // Without option bit 0x08 skip mode is cleared on entry and stays off.
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    app.skip_mode = true;
    app.runtime.set_skip_mode_flag(true);
    app.auto_mode = true;
    app.runtime.set_auto_mode_flag(true);
    open_map(&mut app);
    assert!(!app.skip_mode);
    assert!(app.auto_mode);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    click_rect(&mut app, MILL_RECT);
    click_rect(&mut app, CARD_A_RECT);
    finish_transition(&mut app);
    assert!(app.auto_mode);
    assert!(!app.skip_mode);
    app.close();

    // With option bit 0x08 skip mode stays on while open and after choice.
    let f = fixture();
    let mut app = make_app(&f);
    app.runtime
        .set_options_bitmask(kaguya_native::audio::DEFAULT_OPTIONS_BITMASK | 0x08);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    app.skip_mode = true;
    app.runtime.set_skip_mode_flag(true);
    open_map(&mut app);
    assert!(app.skip_mode);
    click_rect(&mut app, MILL_RECT);
    click_rect(&mut app, CARD_A_RECT);
    finish_transition(&mut app);
    assert!(app.skip_mode);
    app.close();
}

#[test]
fn own_format_restore_reopens_location_page_and_falls_back_when_locked() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 12, 99);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    assert!(app.save_slot(1));
    app.close();

    // Native JSON slot present: own-format restore keeps location page.
    let mut loaded = make_app(&f);
    assert!(loaded.load_slot(1));
    assert!(loaded.map_active());
    assert_eq!(
        loaded.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    assert_eq!(get_var(&loaded, 12), 99);
    loaded.close();

    // Make the saved location locked in the saved variables -> reopen map.
    let slot_path = f.saves.join("slot_0001.json");
    let mut slot: Value = serde_json::from_str(&fs::read_to_string(&slot_path).unwrap()).unwrap();
    slot["state"]["variables"][102] = json!(0);
    slot["state"]["variables"][120] = json!(-1);
    slot["state"]["variables"][121] = json!(-1);
    fs::write(&slot_path, serde_json::to_string(&slot).unwrap()).unwrap();
    let mut locked = make_app(&f);
    assert!(locked.load_slot(1));
    assert!(locked.map_active());
    assert_eq!(
        locked.map_view(),
        Some(kaguya_native::map_screen::MapView::Map)
    );
    assert_eq!(get_var(&locked, 12), 99);
    locked.close();

    // Out-of-range saved location also reopens map.
    slot["state"]["variables"] = json!(vec![0i32; 512]);
    slot["app"]["map"]["view"] = json!({"kind":"location","location":99});
    fs::write(&slot_path, serde_json::to_string(&slot).unwrap()).unwrap();
    let mut range = make_app(&f);
    assert!(range.load_slot(1));
    assert!(range.map_active());
    assert_eq!(
        range.map_view(),
        Some(kaguya_native::map_screen::MapView::Map)
    );
    range.close();
}

#[test]
fn original_save_carries_explicit_save_point_and_previous_result() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 12, 99);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    assert!(app.save_slot(1));
    app.close();
    let dat_path = f.saves.join("save0001_01.dat");
    assert!(dat_path.is_file(), "original slot sidecar written");
    let dat = kaguya_native::original_save::parse_original_save_dat(
        &fs::read(&dat_path).unwrap(),
        &[0x5A; 32],
    )
    .unwrap();
    assert_eq!(dat.script_index, 9);
    assert_eq!(dat.save_point_index, 0);
    assert_eq!(dat.variables[12], 99);
    assert_eq!(dat.variables[120], 0);
}

fn listen(app: &mut InteractiveApp, seconds: f64) -> i16 {
    let pcm = app.update_audio(Some((seconds * 44_100.0) as usize));
    let tail = &pcm[pcm.len() - 2..];
    i16::from_le_bytes([tail[0], tail[1]])
}

#[test]
fn music_time_outside_range_uses_day_track_and_missing_bgm_keeps_story_music() {
    let f = fixture_with(
        &main_script(),
        map_pack_value(),
        &[],
        &["tune_day.bgm", "tune_eve.bgm", "tune_night.bgm", "story.bgm"],
        MessageBuilder::default(),
    );
    let mut app = app_with(&f, map_pack_value(), true);
    set_var(&mut app, 100, 7);
    open_map(&mut app);
    assert_eq!(
        app.audio_player.as_ref().unwrap().bgm_stored_filename().as_deref(),
        Some("tune_day.ogg")
    );
    app.close();

    // Missing map.bgm_ref leaves the story's music unchanged.
    let mut pack = map_pack_value();
    pack["map"].as_object_mut().unwrap().remove("bgm_ref");
    let script = build_script(
        &[
            instruction(0x0A, &i32le(13)),
            instruction(0x19, &u32le(0)),
            save_title("MAP"),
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
        pack.clone(),
        &[],
        &["tune_day.bgm", "tune_eve.bgm", "tune_night.bgm", "story.bgm"],
        MessageBuilder::default(),
    );
    let mut app = app_with(&f, pack, true);
    open_map(&mut app);
    assert_eq!(
        app.audio_player.as_ref().unwrap().bgm_stored_filename().as_deref(),
        Some("story.ogg")
    );
    app.close();
}

#[test]
fn load_while_map_open_starts_its_track_from_the_beginning() {
    let script = build_script(
        &[
            instruction(0x19, &u32le(0)),
            save_title("MAP"),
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
        map_pack_value(),
        &[],
        &["tune_day.bgm", "tune_eve.bgm", "tune_night.bgm"],
        MessageBuilder::default(),
    );
    let mut app = app_with(&f, map_pack_value(), true);
    set_var(&mut app, 100, 0);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    assert!(app.save_slot(1));
    let _ = listen(&mut app, 2.0);
    let after_play = listen(&mut app, 0.02);
    assert!(after_play > 700, "track did not advance: {after_play}");
    assert!(app.load_slot(1));
    // Own-format restore reopens the page and restarts the track at 0.
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    let restarted = listen(&mut app, 0.02);
    assert!(
        restarted < 900,
        "track did not restart from the beginning: {restarted} (after {after_play})"
    );
    app.close();
}

#[test]
fn opening_transition_blocks_input_and_can_be_completed_with_ctrl() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    for _ in 0..80 {
        if app.map_active() {
            break;
        }
        app.logic_tick();
    }
    assert!(app.map_active());
    assert_eq!(
        app.map_screen.as_ref().unwrap().phase,
        kaguya_native::map_screen::MapPhase::Opening
    );
    // Input during the opening transition is ignored.
    click_rect(&mut app, MILL_RECT);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Map)
    );
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    app.logic_tick();
    assert_eq!(
        app.map_screen.as_ref().unwrap().phase,
        kaguya_native::map_screen::MapPhase::Idle
    );
    // After the transition clicks work.
    click_rect(&mut app, MILL_RECT);
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(0))
    );
    app.close();
}

#[test]
fn effect_speed_zero_takes_sixty_four_frames() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    app.runtime.vm.scene.effect_settings.speed = 0;
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    click_rect(&mut app, CARD_A_RECT);
    for _ in 0..63 {
        app.logic_tick();
    }
    assert!(app.map_active(), "speed 0 should last 64 frames");
    app.logic_tick();
    assert!(!app.map_active());
    app.close();
}

#[test]
fn quick_save_and_quick_load_from_location_page_reopen_map() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    set_var(&mut app, 12, 99);
    open_map(&mut app);
    click_rect(&mut app, MILL_RECT);
    assert!(app.quick_save());
    assert!(app.quick_load_now());
    for _ in 0..40 {
        if app.map_active() {
            break;
        }
        app.logic_tick();
    }
    finish_transition(&mut app);
    assert!(app.map_active());
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Map)
    );
    assert_eq!(get_var(&app, 12), 99);
    app.close();
}

#[test]
fn map_bgm_ref_only_track_is_used_by_fallback_list() {
    let f = fixture_with(
        &script_testing_constants(&[0]),
        json!({"schema_version": 1, "map": {"bgm_ref": "tune_day"}}),
        &[],
        &["tune_day.bgm"],
        MessageBuilder::default(),
    );
    let mut app = app_with(
        &f,
        json!({"schema_version": 1, "map": {"bgm_ref": "tune_day"}}),
        true,
    );
    open_map(&mut app);
    assert_eq!(
        app.audio_player.as_ref().unwrap().bgm_stored_filename().as_deref(),
        Some("tune_day.ogg")
    );
    app.close();
}

#[test]
fn map_defaults_single_base_background_and_default_result_variable() {
    let mut pack = map_pack_value();
    let map = pack["map"].as_object_mut().unwrap();
    map["variables"].as_object_mut().unwrap().remove("result");
    map["variables"]["time"]["name"] = json!("time");
    map["base"] = json!("town_day.bmp");
    map["locations"][0]["background"] = json!("mill_day.alp");
    map["locations"][0].as_object_mut().unwrap().remove("marker_at");
    map["characters"][0]["variables"].as_object_mut().unwrap().remove("event");
    map["day_digits"].as_array_mut().unwrap().clear();
    let f = fixture_with(&main_script(), pack.clone(), &[], &[], MessageBuilder::default());
    let mut app = app_with(&f, pack, false);
    set_var(&mut app, 100, 2);
    set_var(&mut app, 101, 0);
    set_var(&mut app, 102, 1);
    set_var(&mut app, 110, 0);
    set_var(&mut app, 120, 0);
    open_map(&mut app);
    let frame = rendered(&mut app);
    // Single base picture used for time 2, no day number drawn.
    assert_pixel(&frame, 10, 700, DAY_COLOR);
    assert_pixel(&frame, 60, 8, DAY_COLOR);
    assert_pixel(&frame, 300, 200, DAY_COLOR);
    click_rect(&mut app, MILL_RECT);
    let frame = rendered(&mut app);
    assert_pixel(&frame, 500, 300, composite(MILL_BG_COLOR, DAY_COLOR));
    click_rect(&mut app, CARD_A_RECT);
    // Omitted variables.result defaults to variable 12.
    assert_eq!(get_var(&app, 12), 3);
    app.close();
}

#[test]
fn function_keys_on_map_open_save_load_quick_likability() {
    let f = fixture();
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    press(&mut app, kaguya_native::sdl3::SDLK_F5);
    assert!(app.system_active);
    assert_eq!(app.system_page, kaguya_native::app::SystemPage::Save);
    press(&mut app, SDLK_ESCAPE);
    assert!(app.map_active());
    press(&mut app, kaguya_native::sdl3::SDLK_F6);
    assert_eq!(app.system_page, kaguya_native::app::SystemPage::Load);
    press(&mut app, SDLK_ESCAPE);
    press(&mut app, kaguya_native::sdl3::SDLK_F9);
    assert!(app.likability_active);
    press(&mut app, SDLK_ESCAPE);
    assert!(app.map_active());
    // Quick save/load keys use the rotating quick slot.
    press(&mut app, kaguya_native::sdl3::SDLK_F7);
    assert!(f.saves.join("qsave01.dat").is_file());
    press(&mut app, kaguya_native::sdl3::SDLK_F8);
    for _ in 0..40 {
        if app.map_active() {
            break;
        }
        app.logic_tick();
    }
    finish_transition(&mut app);
    assert!(app.map_active());
    app.close();
}

fn overlap_pack() -> Value {
    json!({
        "schema_version": 1,
        "map": {
            "kind": "locations",
            "variables": {
                "result": { "index": 12 },
                "time": { "index": 100 },
                "day": { "index": 101 },
                "open_all": { "index": 102 }
            },
            "base": "town_day.bmp",
            "marker_step": [0, 0],
            "locations": [
                { "result": 20, "hit": "ov0.alp" },
                { "result": 21, "hit": "ov1.alp" },
                { "result": 22, "hit": "ov2.alp" }
            ],
            "characters": [
                {
                    "variables": {
                        "route": { "index": 110 },
                        "location": { "index": 120 }
                    },
                    "card": {
                        "result": 10,
                        "normal": "card_a.alp",
                        "lock": "card_a_locked.alp",
                        "hover": "card_a_hover.alp",
                        "pressed": "card_a_down.alp"
                    }
                }
            ],
            "explore_card": {
                "normal": "explore.alp",
                "lock": "explore_locked.alp",
                "hover": "explore_hover.alp",
                "pressed": "explore_down.alp"
            },
            "back": {
                "normal": "back.alp",
                "hover": "back_hover.alp",
                "pressed": "back_down.alp"
            }
        }
    })
}

fn overlap_fixture(transparent: &[usize]) -> Fixture {
    let tmp = TempDir::new("map_overlap");
    let dir = tmp.path.join("game");
    let tint = Rect::new(200, 200, 200, 200);
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &main_script())];
    assets.extend(map_assets(&[]));
    for index in 0..3usize {
        let color = if transparent.contains(&index) {
            [0, 0, 0, 0]
        } else {
            [50 + index as u8 * 40, 60, 70, 255]
        };
        assets.push(AssetSpec::new(
            "vrm",
            &format!("ov{index}.alp"),
            &solid_ap2(tint, color),
        ));
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    for _ in 0..10 {
        params.file_table.push(FileSpec::Plain("main.scr".into()));
    }
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    let saves = tmp.path.join("save");
    Fixture {
        _tmp: tmp,
        dir,
        saves,
    }
}

#[test]
fn overlapping_locations_tie_break_uses_later_opaque_candidate() {
    // Locations 0 and 1 are opaque at the shared point; location 2 is
    // transparent there. The later opaque location (1) must win.
    let f = overlap_fixture(&[2]);
    let pack = overlap_pack();
    let mut app = app_with(&f, pack, false);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    let values = app
        .map_screen
        .as_ref()
        .unwrap()
        .values_at(&app.runtime.vm.vars);
    assert_eq!(app.runtime.vm.vars.values[102], 1);
    let hit = app
        .map_screen
        .as_ref()
        .unwrap()
        .location_at(300.0, 300.0, &values);
    assert_eq!(hit, Some(1), "later opaque candidate should win");
    click_rect(&mut app, Rect::new(200, 200, 200, 200));
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(1))
    );
    app.close();

    // All candidates transparent at the shared point: the later candidate
    // (index 2) wins.
    let f = overlap_fixture(&[0, 1, 2]);
    let pack = overlap_pack();
    let mut app = app_with(&f, pack, false);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    let values = app
        .map_screen
        .as_ref()
        .unwrap()
        .values_at(&app.runtime.vm.vars);
    let hit = app
        .map_screen
        .as_ref()
        .unwrap()
        .location_at(300.0, 300.0, &values);
    assert_eq!(hit, Some(2), "none opaque should use later candidate");
    click_rect(&mut app, Rect::new(200, 200, 200, 200));
    assert_eq!(
        app.map_view(),
        Some(kaguya_native::map_screen::MapView::Location(2))
    );
    app.close();
}

// ---------------------------------------------------------------------------
// Returning to the scene after a choice

const SCENE_A: [u8; 4] = [0, 0, 255, 255];
const SCENE_B: [u8; 4] = [255, 0, 0, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];
/// Layer groups of the pictures A and B, and the mask's index in the file table.
const GROUP_A: u32 = 0;
const GROUP_B: u32 = 1;
const FILE_MASK: u32 = 12;

fn show(group: u32) -> Vec<u8> {
    instruction(0x06, &concat(&[u32le(group), i32le(-1), vec![0]]))
}

/// A layer update with an effect word.
fn effect(group: u32, word: u32) -> Vec<u8> {
    instruction(0x06, &concat(&[u32le(group), i32le(-1), vec![1], u32le(word)]))
}

fn mask_effect(group: u32) -> Vec<u8> {
    instruction(
        0x06,
        &concat(&[u32le(group), i32le(-1), vec![4], u32le(FILE_MASK)]),
    )
}

fn wait(frames: u16) -> Vec<u8> {
    instruction(0x05, &concat(&[vec![0], u16le(frames)]))
}

fn set_700() -> Vec<u8> {
    let payload = concat(&[vec![0, 0], u16le(700), i32le(0), i32le(1)]);
    instruction(0x01, &payload)
}

/// Show picture A, call the map, then run `after` and set variable 700.
fn scene_fixture(after: Vec<Vec<u8>>) -> Fixture {
    let tmp = TempDir::new("map_return");
    let dir = tmp.path.join("game");
    let mut code = vec![show(GROUP_A), instruction(0x19, &u32le(0)), program_call(1, 2)];
    code.extend(after);
    code.extend([set_700(), wait(2000), instruction(0x04, b"")]);
    let groups = vec![
        vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")],
        vec![layer_record_0e(1, 0, 0, 0, 0, 0, b"\xff\0")],
    ];
    let script = build_script(&code, 2, None, &groups, b"");
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = (0..10).map(|_| FileSpec::Plain("main.scr".into())).collect();
    for name in ["a.base", "b.base", "mask.base"] {
        params.file_table.push(FileSpec::Plain(name.into()));
    }
    params.layer_group_table = vec![vec![10], vec![11]];
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &script)];
    assets.extend(map_assets(&[]));
    for (name, color) in [
        ("a.bmp", SCENE_A),
        ("b.bmp", SCENE_B),
        ("mask.bmp", [128, 128, 128, 255]),
    ] {
        assets.push(AssetSpec::new("base", name, &solid_bmp(1280, 720, color)));
    }
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    let saves = tmp.path.join("save");
    Fixture {
        _tmp: tmp,
        dir,
        saves,
    }
}

#[derive(Debug, Clone, Copy)]
enum MapKind {
    Locations,
    Characters,
    List,
}

fn kind_app(f: &Fixture, kind: MapKind) -> InteractiveApp {
    let pack = match kind {
        MapKind::Locations => map_pack_value(),
        MapKind::Characters => json!({"schema_version": 1, "map": {
            "kind": "characters",
            "characters": [{"result": 0, "route": {"index": 100},
                            "previews": [{"choices": 1}]}]
        }}),
        MapKind::List => json!({"schema_version": 1}),
    };
    let mut app = app_with(f, pack, false);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    app
}

fn step(app: &mut InteractiveApp) -> FrameBuffer {
    app.logic_tick();
    rendered(app)
}

/// Make a choice and run the closing fade until the screen is gone. The frame
/// after the closing tick is not drawn.
fn choose_and_close(app: &mut InteractiveApp, kind: MapKind) {
    rendered(app);
    match kind {
        MapKind::Locations => {
            click_rect(app, MILL_RECT);
            click_rect(app, EXPLORE_RECT);
        }
        MapKind::Characters => press(app, 'y' as u32),
        MapKind::List => press(app, SDLK_RETURN),
    }
    rendered(app);
    for _ in 0..80 {
        app.logic_tick();
        if !app.map_active() {
            return;
        }
        rendered(app);
    }
    panic!("map did not close");
}

/// The frames drawn until the script has passed its effect.
fn frames_to_700(app: &mut InteractiveApp, first: Option<FrameBuffer>) -> Vec<[u8; 4]> {
    let mut pixels: Vec<[u8; 4]> = first.iter().map(|f| frame_pixel(f, 640, 200)).collect();
    for _ in 0..200 {
        if get_var(app, 700) == 1 {
            return pixels;
        }
        pixels.push(frame_pixel(&step(app), 640, 200));
    }
    panic!("script did not finish the effect");
}

/// Black, then a mix of black and B only, ending on B.
fn assert_black_to_b(pixels: &[[u8; 4]], context: &str) {
    assert_eq!(pixels.first(), Some(&BLACK), "{context}: {pixels:?}");
    assert_eq!(pixels.last(), Some(&SCENE_B), "{context}: {pixels:?}");
    for p in pixels {
        assert_eq!((p[1], p[2]), (0, 0), "{context}: A came back: {pixels:?}");
    }
}

#[test]
fn effect_after_map_choice_starts_from_black() {
    for kind in [MapKind::Locations, MapKind::Characters, MapKind::List] {
        for (style, update) in [
            ("blend", effect(GROUP_B, 0x8000)),
            ("mosaic", effect(GROUP_B, 0x8002)),
            ("pattern", effect(GROUP_B, 0x8007)),
            ("mask", mask_effect(GROUP_B)),
        ] {
            // Every style on one kind; the other kinds close the same way.
            if style != "blend" && !matches!(kind, MapKind::Locations) {
                continue;
            }
            for waited in [true, false] {
                let after = if waited {
                    vec![wait(5), update.clone()]
                } else {
                    vec![update.clone()]
                };
                let f = scene_fixture(after);
                let mut app = kind_app(&f, kind);
                choose_and_close(&mut app, kind);
                let pixels = frames_to_700(&mut app, None);
                assert_black_to_b(&pixels, &format!("{kind:?} {style} waited={waited}"));
                app.close();
            }
        }
    }
}

#[test]
fn picture_change_without_effect_after_map_shows_at_once() {
    let f = scene_fixture(vec![show(GROUP_B)]);
    let mut app = kind_app(&f, MapKind::Locations);
    choose_and_close(&mut app, MapKind::Locations);
    assert_eq!(frame_pixel(&step(&mut app), 640, 200), SCENE_B);
    app.close();
}

#[test]
fn effect_after_first_picture_change_starts_from_that_picture() {
    // With and without a frame between the two updates.
    for between in [vec![wait(3)], vec![]] {
        let mut after = vec![show(GROUP_B)];
        after.extend(between);
        after.push(effect(GROUP_A, 0x8000));
        let f = scene_fixture(after);
        let mut app = kind_app(&f, MapKind::Locations);
        choose_and_close(&mut app, MapKind::Locations);
        let pixels = frames_to_700(&mut app, None);
        assert_eq!(pixels.first(), Some(&SCENE_B), "{pixels:?}");
        assert_eq!(pixels.last(), Some(&SCENE_A), "{pixels:?}");
        app.close();
    }
}

#[test]
fn load_or_title_during_black_hold_leaves_no_black_picture() {
    for load in [true, false] {
        let f = scene_fixture(vec![wait(500)]);
        let mut app = kind_app(&f, MapKind::Locations);
        if load {
            assert!(app.quick_save());
        }
        choose_and_close(&mut app, MapKind::Locations);
        step(&mut app);
        assert!(app.map_black_hold);
        if load {
            assert!(app.quick_load_now());
        } else {
            app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
            app.runtime.vm.vars.set(5, 0).unwrap();
            app.open_title_menu();
        }
        assert!(!app.map_black_hold);
        let kept = app.runtime.last_rendered_frame.as_ref();
        assert!(
            kept.is_none_or(|f| frame_pixel(f, 640, 200) != BLACK),
            "load={load}"
        );
        app.close();
    }
}

// ---------------------------------------------------------------------------
// Held function keys

fn hold(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown(key));
    for _ in 0..12 {
        app.handle_event(&InputEvent::keydown_full(key, 0, true, 0));
        app.logic_tick();
    }
}

fn release(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keyup(key));
}

fn quick_slots(f: &Fixture) -> usize {
    fs::read_dir(&f.saves)
        .map(|dir| {
            dir.filter_map(Result::ok)
                .map(|e| e.file_name().to_string_lossy().to_ascii_lowercase())
                .filter(|name| name.starts_with('q') && name.ends_with(".dat"))
                .count()
        })
        .unwrap_or(0)
}

fn command_count(app: &InteractiveApp) -> usize {
    app.runtime
        .vm
        .events
        .iter()
        .filter(|e| format!("{e:?}").contains("map_command_strip"))
        .count()
}

#[test]
fn held_f7_quick_saves_once_per_press() {
    for (kind, page) in [
        (MapKind::Locations, false),
        (MapKind::Locations, true),
        (MapKind::Characters, false),
        (MapKind::List, false),
    ] {
        let f = scene_fixture(vec![]);
        let mut app = kind_app(&f, kind);
        if page {
            rendered(&mut app);
            click_rect(&mut app, MILL_RECT);
        }
        hold(&mut app, SDLK_F7);
        assert_eq!(quick_slots(&f), 1, "{kind:?} page={page}");
        assert!(app.system_message.is_none(), "{kind:?} page={page}");
        assert!(app.open_message().is_none(), "{kind:?} page={page}");
        assert!(!app.system_active, "{kind:?} page={page}");
        release(&mut app, SDLK_F7);
        hold(&mut app, SDLK_F7);
        assert_eq!(quick_slots(&f), 2, "{kind:?} page={page}");
        app.close();
    }
}

#[test]
fn quick_save_on_a_map_screen_is_silent_and_leaves_the_picture_unchanged() {
    let f = scene_fixture(vec![]);
    let mut app = kind_app(&f, MapKind::Locations);
    let before = rendered(&mut app);
    assert!(app.quick_save());
    assert!(app.system_message.is_none());
    assert!(app.open_message().is_none());
    assert!(!app.system_active);
    assert!(app.map_active());
    assert_eq!(quick_slots(&f), 1);
    let after = rendered(&mut app);
    assert_eq!(before.rgba, after.rgba);
    app.close();
}

#[test]
fn held_f5_f6_f8_f9_act_once() {
    for key in [SDLK_F5, SDLK_F6, SDLK_F8, SDLK_F9] {
        let f = scene_fixture(vec![]);
        let mut app = kind_app(&f, MapKind::Locations);
        assert!(app.quick_save());
        let loads = |app: &InteractiveApp| {
            app.logs
                .iter()
                .filter(|l| l.contains("loaded quick slot"))
                .count()
        };
        app.handle_event(&InputEvent::keydown(key));
        // F5 and F6 also turn pages on the save and load screens they open.
        let turns = |app: &InteractiveApp| {
            app.runtime
                .vm
                .events
                .iter()
                .filter(|e| format!("{e:?}").contains("page delta"))
                .count()
        };
        let after_press = (command_count(&app), loads(&app), turns(&app));
        assert_eq!(after_press.0, 1, "key {key:#x}");
        // Longer than the fade with which a loaded map opens again.
        for _ in 0..60 {
            app.handle_event(&InputEvent::keydown_full(key, 0, true, 0));
            app.logic_tick();
        }
        assert_eq!(
            (command_count(&app), loads(&app), turns(&app)),
            after_press,
            "key {key:#x}"
        );
        app.close();
    }
}

#[test]
fn held_arrow_keys_on_the_fallback_list_still_repeat() {
    let f = scene_fixture(vec![]);
    let mut app = kind_app(&f, MapKind::List);
    hold(&mut app, SDLK_DOWN);
    assert_eq!(app.map_screen.as_ref().unwrap().list_selected, 13);
    app.close();
}

// ---------------------------------------------------------------------------
// Missing pictures are logged

fn lines<'a>(app: &'a InteractiveApp, needle: &str) -> Vec<&'a String> {
    app.logs.iter().filter(|l| l.contains(needle)).collect()
}

#[test]
fn missing_and_undecodable_pictures_are_logged_once_per_build() {
    let mut pack = map_pack_value();
    // The same missing name twice, and names left out of the pack.
    pack["map"]["back"]["hover"] = json!("gone.alp");
    pack["map"]["back"]["pressed"] = json!("gone.alp");
    pack["map"]["locations"][0].as_object_mut().unwrap().remove("lock");
    pack["map"]["characters"][0]["card"]["hover"] = json!("broken.alp");
    let f = fixture_with(&main_script(), pack.clone(), &[], &[], MessageBuilder::default());
    // Add an entry that is not a picture.
    let mut assets = map_assets(&[]);
    assets.push(AssetSpec::new("vrm", "broken.alp", b"not a picture"));
    let entries: Vec<LinkEntry> = assets
        .iter()
        .map(|a| LinkEntry::new(&a.name, &a.payload).flags(a.flags))
        .collect();
    fs::write(
        f.dir.join("vrm.arc"),
        build_link6(&entries, b"vrm", 0, b"", false),
    )
    .unwrap();
    let mut app = app_with(&f, pack, false);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    rendered(&mut app);
    assert_eq!(lines(&app, "gone.alp").len(), 1, "{:?}", app.logs);
    assert!(lines(&app, "gone.alp")[0].contains("not found"));
    assert_eq!(lines(&app, "broken.alp").len(), 1, "{:?}", app.logs);
    assert!(lines(&app, "broken.alp")[0].contains("could not be decoded"));
    assert_eq!(lines(&app, "map picture").len(), 2, "{:?}", app.logs);
    let warnings = app
        .runtime
        .vm
        .diagnostics
        .iter()
        .filter(|d| d.code.starts_with("map.picture") && d.level == "warning")
        .count();
    assert_eq!(warnings, 2);
    assert!(app.open_message().is_none());
    // The screen is built again after a load.
    assert!(app.quick_save());
    assert!(app.quick_load_now());
    open_map(&mut app);
    assert_eq!(lines(&app, "gone.alp").len(), 2, "{:?}", app.logs);
    app.close();
}

#[test]
fn control_list_replacement_is_logged_once() {
    let f = fixture_with(
        &main_script(),
        map_pack_value(),
        &["card_a.alp", "card_a_locked.alp", "card_a_hover.alp", "card_a_down.alp"],
        &[],
        MessageBuilder::default(),
    );
    let mut app = make_app(&f);
    set_var(&mut app, 102, 1);
    open_map(&mut app);
    rendered(&mut app);
    assert_eq!(lines(&app, "no usable rectangle").len(), 1, "{:?}", app.logs);
    assert_eq!(lines(&app, "map picture").len(), 4, "{:?}", app.logs);
    assert!(app.open_message().is_none());
    app.close();
}

#[test]
fn complete_pack_logs_no_picture_warning() {
    let f = fixture();
    let mut app = make_app(&f);
    open_map(&mut app);
    assert!(lines(&app, "map picture").is_empty(), "{:?}", app.logs);
    assert!(lines(&app, "no usable rectangle").is_empty());
    app.close();
}

#[test]
fn one_wheel_step_moves_the_choice_list_once_in_its_direction() {
    let pack = json!({"schema_version": 1, "map": {"bgm_ref": "tune_day"}});
    let f = fixture_with(
        &script_testing_constants(&[2, 0, 5]),
        pack.clone(),
        &[],
        &["tune_day.bgm"],
        MessageBuilder::default(),
    );
    let mut app = app_with(&f, pack, false);
    open_map(&mut app);
    let at = |app: &InteractiveApp| app.map_screen.as_ref().unwrap().list_selected;
    let wheel = |app: &mut InteractiveApp, notches: f32| {
        app.handle_event(&InputEvent::mouse_wheel(640.0, 360.0, 0.0, notches));
        at(app)
    };
    assert_eq!(wheel(&mut app, -1.0), 1);
    assert_eq!(wheel(&mut app, -1.0), 2);
    assert_eq!(wheel(&mut app, -1.0), 3);
    assert_eq!(wheel(&mut app, 1.0), 2);
    assert_eq!(wheel(&mut app, 1.0), 1);
    assert_eq!(wheel(&mut app, -1.0), 2);
}
