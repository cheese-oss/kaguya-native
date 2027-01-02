//! Page-screen gauge popup tests: count-up, hold, input handling, rows, missing
//! data and pack validation, using made-up data only.

#[path = "common/mod.rs"]
mod common;

use std::path::PathBuf;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::audio::ChannelKey;
use kaguya_native::page_screen::{PageScreenData, Popup};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_MIDDLE, SDL_BUTTON_RIGHT, SDLK_A, SDLK_DOWN,
    SDLK_ESCAPE, SDLK_F1, SDLK_F5, SDLK_F6, SDLK_F7, SDLK_F8, SDLK_F9, SDLK_LCTRL, SDLK_LEFT,
    SDLK_RETURN, SDLK_RIGHT, SDLK_S, SDLK_SPACE, SDLK_TAB, SDLK_UP, Sdl, SyntheticSDL3,
};
use kaguya_native::ui_pack::UiPack;
use serde_json::{Value, json};

const UP: [u8; 4] = [250, 240, 10, 255];
const MAX: [u8; 4] = [250, 20, 200, 255];
const NORMAL: [[u8; 4]; 4] = [
    [100, 0, 0, 255],
    [0, 0, 100, 255],
    [100, 100, 0, 255],
    [0, 100, 100, 255],
];
const FILL: [[u8; 4]; 4] = [
    [220, 60, 60, 255],
    [60, 60, 220, 255],
    [220, 220, 60, 255],
    [60, 220, 220, 255],
];
/// Variable set by the instruction after the call.
const AFTER: u16 = 300;

fn digit_color(digit: usize) -> [u8; 4] {
    [15 * digit as u8 + 40, 200, 15 * digit as u8 + 40, 255]
}

fn solid(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    build_ap(w, h, &vec![vec![color; w as usize]; h as usize], 24, b"")
}

/// A picture with a stored position, which the popup must ignore.
fn placed(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    build_ap2(31, 47, w, h, &vec![vec![color; w as usize]; h as usize], 24, b"")
}

fn pack_value() -> Value {
    let families = [0, 1, 2, 0, 1, 2, 0, 1, 2, 3];
    let gauges: Vec<Value> = (0..10)
        .map(|id| {
            json!({ "id": id, "frame": families[id],
                    "variable": { "index": 200 + id, "name": format!("Secret {id}") } })
        })
        .collect();
    let frames: Vec<Value> = ["a", "b", "c", "d"]
        .iter()
        .map(|f| json!({ "normal": format!("frame_{f}.alp"), "fill": format!("frame_{f}_fill.alp") }))
        .collect();
    let digits: Vec<String> = (0..10).map(|d| format!("digit_{d}.alp")).collect();
    json!({
        "schema_version": 1,
        "page_screen": {
            "kind": "gauge_popup",
            "gauges": gauges,
            "frames": frames,
            "icons": { "up": "up_icon.alp", "max": "max_icon.alp" },
            "digits": digits,
            "sound": "syn_heart.ogg"
        }
    })
}

fn assets(missing: &[&str]) -> Vec<AssetSpec> {
    let mut list: Vec<(String, Vec<u8>)> = Vec::new();
    for (i, f) in ["a", "b", "c", "d"].iter().enumerate() {
        list.push((format!("frame_{f}.alp"), placed(187, 152, NORMAL[i])));
        list.push((format!("frame_{f}_fill.alp"), placed(183, 148, FILL[i])));
    }
    for digit in 0..10 {
        list.push((format!("digit_{digit}.alp"), solid(48, 50, digit_color(digit))));
    }
    list.push(("up_icon.alp".into(), solid(64, 55, UP)));
    list.push(("max_icon.alp".into(), solid(83, 57, MAX)));
    list.iter()
        .filter(|(name, _)| !missing.contains(&name.as_str()))
        .map(|(name, data)| AssetSpec::new("vrm", name, data))
        .collect()
}

fn wav() -> Vec<u8> {
    let raw: Vec<u8> = (0..80_000).flat_map(|i| (500 + (i / 8) as i16).to_le_bytes()).collect();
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

fn set_inst(dest: u16, value: i32) -> Vec<u8> {
    instruction(0x01, &concat(&[vec![0, 0], u16le(dest), i32le(0), i32le(value)]))
}

fn text(command: i32) -> Vec<u8> {
    let words = [command, 0, -1, -1, -1, -1, -1, -1, -1, -1, 1];
    instruction(0x07, &words.iter().flat_map(|w| i32le(*w)).collect::<Vec<_>>())
}

/// The parameters of one call.
#[derive(Clone)]
struct Call {
    count: i32,
    centre: (i32, i32),
    start: i32,
    step: i32,
    hold: i32,
    /// Gauge, delta, maximum.
    rows: Vec<[i32; 3]>,
    values: Vec<(u16, i32)>,
}

/// The call of test 1.
fn one() -> Call {
    Call {
        count: 1,
        centre: (640, 360),
        start: 3,
        step: 0,
        hold: 4,
        rows: vec![[0, 2, 10]],
        values: vec![(200, 5)],
    }
}

/// The setup of test 17.
fn long() -> Call {
    Call { start: 30, hold: 60, ..one() }
}

struct Game {
    _tmp: TempDir,
    dir: PathBuf,
    saves: PathBuf,
}

fn game_with(version: (u8, u8), call: &Call, missing: &[&str], sound: bool) -> Game {
    let tmp = TempDir::new("page_screen");
    let dir = tmp.path.join("game");
    let mut code = vec![text(0)];
    let header = [call.count, call.centre.0, call.centre.1, call.start, call.step, call.hold];
    for (offset, value) in header.into_iter().enumerate() {
        code.push(set_inst(13 + offset as u16, value));
    }
    for (row, values) in call.rows.iter().enumerate() {
        for (offset, value) in values.iter().enumerate() {
            code.push(set_inst(23 + 3 * row as u16 + offset as u16, *value));
        }
    }
    for &(variable, value) in &call.values {
        code.push(set_inst(variable, value));
    }
    code.push(instruction(0x14, &concat(&[vec![1], u16le(23)])));
    code.push(set_inst(AFTER, 1));
    code.push(text(1));
    code.push(text(2));
    code.push(instruction(0x04, b""));
    let script = build_script(
        &code,
        3,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut list = assets(missing);
    list.push(AssetSpec::new("scr", "main.scr", &script));
    list.push(AssetSpec::new("sed", "other.ogg", &wav()));
    if sound {
        list.push(AssetSpec::new("sed", "syn_heart.ogg", &wav()));
    }
    let mut params = ParamsSpec::new(version);
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut message = MessageBuilder::default();
    message.messages = ["One", "Two", "Three"].map(MessageItem::text).into();
    message.commands = vec![(0, vec![0]), (0, vec![1]), (0, vec![2])];
    write_game_dir(&dir, &params, &message, &list);
    let saves = tmp.path.join("save");
    Game { dir, saves, _tmp: tmp }
}

fn game(call: &Call) -> Game {
    game_with((5, 8), call, &[], true)
}

fn headless(game: &Game) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        &game.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn app_with(game: &Game, pack: Option<Value>, audio: bool) -> InteractiveApp {
    let mut app = InteractiveApp::new(
        headless(game),
        Sdl::new(SyntheticSDL3::new((1280, 720))),
        PlayOptions {
            audio,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(game.saves.to_string_lossy().into_owned()),
            config_enabled: false,
            ui_pack: pack.map(|p| UiPack::from_value(&p).unwrap()),
            original_save_banner: Some([7; 32]),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn var(app: &InteractiveApp, index: i64) -> i32 {
    app.runtime.vm.vars.values[index as usize]
}

fn is_open(app: &InteractiveApp) -> bool {
    app.page_popup_state().is_some()
}

/// Tick past the first line until the call has been made.
fn reach_call(app: &mut InteractiveApp) {
    for _ in 0..200 {
        if is_open(app) || var(app, AFTER.into()) == 1 {
            return;
        }
        if app.waiting_text {
            app.advance_input();
        } else {
            app.logic_tick();
        }
    }
    panic!("the call was not reached");
}

fn open(game: &Game) -> InteractiveApp {
    let mut app = app_with(game, Some(pack_value()), false);
    reach_call(&mut app);
    assert!(is_open(&app), "{:?}", codes(&app));
    app
}

/// Updates until the popup closes.
fn run_out(app: &mut InteractiveApp) -> usize {
    for ticks in 1..2000 {
        app.logic_tick();
        if !is_open(app) {
            return ticks;
        }
    }
    panic!("the popup did not close");
}

fn ticks(app: &mut InteractiveApp, count: usize) {
    for _ in 0..count {
        app.logic_tick();
    }
}

fn shown(app: &InteractiveApp) -> Vec<i32> {
    app.page_popup_state().unwrap().rows.iter().map(|r| r.displayed).collect()
}

fn fills(app: &InteractiveApp) -> Vec<i32> {
    app.page_popup_state().unwrap().rows.iter().map(|r| r.fill_rows()).collect()
}

fn codes(app: &InteractiveApp) -> Vec<String> {
    app.runtime
        .diagnostics()
        .iter()
        .filter(|d| d.code.starts_with("page_screen."))
        .map(|d| d.code.clone())
        .collect()
}

fn heart_sounds(app: &InteractiveApp) -> usize {
    app.runtime
        .events()
        .iter()
        .filter(|e| e.kind == "audio" && e.data.get("source") == Some(&json!("page_screen")))
        .count()
}

fn frame(app: &mut InteractiveApp) -> FrameBuffer {
    app.render_frame().unwrap().0
}

fn pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let at = ((y * frame.width + x) * 4) as usize;
    frame.rgba[at..at + 4].try_into().unwrap()
}

/// Fill rows visible in the column near the left edge of a frame.
fn drawn_fill(frame: &FrameBuffer, left: i32, top: i32, family: usize) -> i32 {
    (top..top + 152)
        .filter(|&y| pixel(frame, left + 7, y) == FILL[family])
        .count() as i32
}

fn key(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown(key));
    app.handle_event(&InputEvent::keyup(key));
}

fn button(app: &mut InteractiveApp, down: bool, button: u32) {
    app.handle_event(&InputEvent::mouse_button(down, button, 30.0, 30.0, None));
}

fn click(app: &mut InteractiveApp) {
    button(app, true, SDL_BUTTON_LEFT);
    button(app, false, SDL_BUTTON_LEFT);
}

#[test]
fn counts_up_holds_and_writes_back() {
    let game = game(&one());
    let mut app = open(&game);
    let before: Vec<i32> = (0..512).map(|i| var(&app, i)).collect();
    let picture = frame(&mut app);
    assert_eq!((shown(&app), fills(&app)), (vec![5], vec![70]));
    assert_eq!(drawn_fill(&picture, 530, 284, 0), 70);
    assert_eq!(pixel(&picture, 532, 286), NORMAL[0]);
    assert_eq!(pixel(&picture, 532, 433), FILL[0]);
    assert_eq!(pixel(&picture, 530, 284), NORMAL[0]);
    assert_eq!(pixel(&picture, 716, 435), NORMAL[0]);
    assert_ne!(pixel(&picture, 529, 300), NORMAL[0]);
    assert_eq!(pixel(&picture, 600, 347), digit_color(5));
    assert_eq!(pixel(&picture, 668, 367), UP);
    assert_eq!(pixel(&picture, 731, 421), UP);
    assert!(!app.waiting_text);

    ticks(&mut app, 3);
    assert_eq!((shown(&app), fills(&app)), (vec![5], vec![70]));
    assert_eq!(heart_sounds(&app), 0);
    ticks(&mut app, 13);
    assert_eq!(shown(&app), [5]);
    assert_eq!(heart_sounds(&app), 1);
    ticks(&mut app, 1);
    assert_eq!((shown(&app), fills(&app)), (vec![6], vec![84]));
    ticks(&mut app, 13);
    assert_eq!(var(&app, 200), 5, "nothing is written while showing");
    ticks(&mut app, 1);
    assert_eq!((shown(&app), fills(&app)), (vec![7], vec![98]));
    let picture = frame(&mut app);
    assert_eq!(drawn_fill(&picture, 530, 284, 0), 98);
    assert_eq!(pixel(&picture, 605, 390), digit_color(7));
    assert_ne!(pixel(&picture, 680, 400), UP);
    assert_eq!(run_out(&mut app), 4);
    assert_eq!(var(&app, 200), 7);
    let changed: Vec<i64> = (0..512)
        .filter(|&i| var(&app, i) != before[i as usize])
        .collect();
    assert_eq!(changed, [200]);
    assert_eq!(heart_sounds(&app), 1);
    ticks(&mut app, 1);
    assert_eq!(var(&app, AFTER.into()), 1);
    assert!(app.waiting_text);
}

#[test]
fn clamps_to_the_maximum_and_waits_for_the_remainder() {
    let mut call = one();
    call.values = vec![(200, 9)];
    let game = game(&call);
    let mut app = open(&game);
    assert_eq!(fills(&app), [126]);
    ticks(&mut app, 3 + 21);
    assert_eq!(shown(&app), [9]);
    ticks(&mut app, 1);
    assert_eq!((shown(&app), fills(&app)), (vec![10], vec![148]));
    let picture = frame(&mut app);
    assert_eq!(drawn_fill(&picture, 530, 284, 0), 148);
    assert_eq!(pixel(&picture, 580, 390), digit_color(1));
    assert_eq!(pixel(&picture, 660, 390), digit_color(0));
    assert_eq!(pixel(&picture, 578, 390), digit_color(1));
    assert_eq!(pixel(&picture, 575, 390), FILL[0]);
    assert_eq!(pixel(&picture, 668, 295), MAX);
    assert_eq!(pixel(&picture, 750, 351), MAX);
    run_out(&mut app);
    assert_eq!(var(&app, 200), 10);
}

#[test]
fn a_full_gauge_completes_after_the_pause() {
    let mut call = one();
    call.values = vec![(200, 10)];
    call.rows = vec![[0, 1, 10]];
    let game = game(&call);
    let mut app = open(&game);
    let picture = frame(&mut app);
    assert_eq!(drawn_fill(&picture, 530, 284, 0), 140);
    assert_eq!(pixel(&picture, 668, 295), MAX);
    assert_eq!(pixel(&picture, 580, 390), digit_color(1));
    assert_ne!(pixel(&picture, 700, 400), UP);
    ticks(&mut app, 2);
    assert_eq!(fills(&app), [140]);
    ticks(&mut app, 1);
    assert_eq!(fills(&app), [148]);
    assert_eq!(run_out(&mut app), 4);
    assert_eq!(var(&app, 200), 10);
    assert_eq!(heart_sounds(&app), 0);
}

#[test]
fn two_rows_side_by_side() {
    let call = Call {
        count: 2,
        start: 0,
        hold: 2,
        rows: vec![[1, 2, 6], [2, 2, 6]],
        values: vec![(201, 1), (202, 4)],
        ..one()
    };
    let game = game(&call);
    let mut app = open(&game);
    let picture = frame(&mut app);
    assert_eq!(pixel(&picture, 421, 284), NORMAL[1]);
    assert_eq!(pixel(&picture, 639, 284), NORMAL[2]);
    assert_eq!(fills(&app), [24, 96]);
    ticks(&mut app, 1);
    assert_eq!(heart_sounds(&app), 1);
    // Row 0 rises 24 per unit; row 1's last step waits 24 + 4.
    ticks(&mut app, 47);
    assert_eq!((shown(&app), fills(&app)), (vec![3, 5], vec![72, 144]));
    ticks(&mut app, 4);
    assert_eq!((shown(&app), fills(&app)), (vec![3, 6], vec![72, 148]));
    let picture = frame(&mut app);
    assert_eq!(drawn_fill(&picture, 421, 284, 1), 72);
    assert_eq!(drawn_fill(&picture, 639, 284, 2), 148);
    assert_eq!(pixel(&picture, 639 + 140, 295), MAX);
    run_out(&mut app);
    assert_eq!((var(&app, 201), var(&app, 202)), (3, 6));
}

#[test]
fn three_rows() {
    let call = Call {
        count: 3,
        centre: (640, 400),
        start: 0,
        hold: 0,
        rows: vec![[0, 1, 10], [1, 1, 10], [2, 1, 10]],
        values: vec![(200, 1), (201, 2), (202, 3)],
        ..one()
    };
    let game = game(&call);
    let mut app = open(&game);
    let picture = frame(&mut app);
    for (row, left) in [312, 530, 748].into_iter().enumerate() {
        assert_eq!(pixel(&picture, left + 1, 324), NORMAL[row]);
        assert_eq!(pixel(&picture, left + 138, 407), UP);
        assert_eq!(pixel(&picture, left + 75, 420), digit_color(row + 1));
        assert_eq!(pixel(&picture, left + 70, 387), digit_color(row + 1));
    }
    ticks(&mut app, 14);
    assert_eq!(shown(&app), [2, 3, 4]);
    run_out(&mut app);
    assert_eq!((var(&app, 200), var(&app, 201), var(&app, 202)), (2, 3, 4));
}

#[test]
fn click_or_enter_jumps_to_the_hold() {
    for enter in [false, true] {
        for during_count in [false, true] {
            let game = game(&one());
            let mut app = open(&game);
            ticks(&mut app, if during_count { 10 } else { 1 });
            if enter {
                key(&mut app, SDLK_RETURN);
            } else {
                click(&mut app);
            }
            assert_eq!((shown(&app), fills(&app)), (vec![7], vec![98]));
            assert_eq!(run_out(&mut app), 4);
            assert_eq!(var(&app, 200), 7);
        }
        let game = game(&one());
        let mut app = open(&game);
        ticks(&mut app, 10);
        click(&mut app);
        ticks(&mut app, 1);
        if enter {
            key(&mut app, SDLK_RETURN);
        } else {
            click(&mut app);
        }
        assert_eq!(run_out(&mut app), 1);
        assert_eq!(var(&app, 200), 7);
    }
}

#[test]
fn skip_mode_closes_without_a_hold() {
    for after in [0, 10] {
        let game = game(&long());
        let mut app = open(&game);
        ticks(&mut app, after);
        app.runtime.set_skip_mode_flag(true);
        ticks(&mut app, 1);
        assert_eq!(shown(&app), [7]);
        assert!(run_out(&mut app) <= 3);
        assert_eq!(var(&app, 200), 7);
        assert!(app.runtime.skip_mode_flag(), "skip mode stays on");
    }
}

#[test]
fn skip_mode_during_the_hold() {
    let game = game(&long());
    let mut app = open(&game);
    click(&mut app);
    ticks(&mut app, 2);
    app.runtime.set_skip_mode_flag(true);
    assert_eq!(run_out(&mut app), 1);
    assert_eq!(var(&app, 200), 7);
}

#[test]
fn missing_sound_is_silent_and_logged_once() {
    let game = game_with((5, 8), &one(), &[], false);
    let mut app = open(&game);
    assert_eq!(run_out(&mut app), 35);
    assert_eq!(var(&app, 200), 7);
    assert_eq!(heart_sounds(&app), 0);
    assert_eq!(codes(&app), ["page_screen.sound_missing"]);
}

#[test]
fn without_the_section_the_script_goes_on() {
    let game = game(&one());
    let invalid = json!({ "schema_version": 1, "page_screen": { "kind": "other" } });
    for (pack, code) in [
        (None, "page_screen.data_missing"),
        (Some(json!({ "schema_version": 1 })), "page_screen.data_missing"),
        (Some(invalid), "page_screen.data_invalid"),
    ] {
        let mut app = app_with(&game, pack, false);
        reach_call(&mut app);
        assert!(!is_open(&app));
        assert!(!app.controller_screen_active);
        assert_eq!(var(&app, AFTER.into()), 1);
        assert_eq!(var(&app, 200), 5);
        assert_eq!(codes(&app), [code]);
    }
    let mut runtime = headless(&game);
    runtime.run(1000, None).unwrap();
    assert_eq!(runtime.vm.vars.get(AFTER.into()).unwrap(), 1);
    assert_eq!(runtime.vm.vars.get(200).unwrap(), 5);
    assert!(runtime.diagnostics().iter().any(|d| d.code == "page_screen.data_missing"));
}

#[test]
fn older_titles_do_not_get_the_popup() {
    let game = game_with((5, 7), &one(), &[], true);
    let mut app = app_with(&game, Some(pack_value()), false);
    for _ in 0..20 {
        if app.waiting_text {
            app.advance_input();
        }
        app.logic_tick();
        assert!(!is_open(&app));
    }
    assert!(codes(&app).is_empty());
}

fn without_popup(call: &Call, code: &str) {
    let game = game(call);
    let mut app = app_with(&game, Some(pack_value()), false);
    reach_call(&mut app);
    assert!(!is_open(&app));
    assert_eq!(var(&app, AFTER.into()), 1);
    assert_eq!(var(&app, 200), 5);
    assert!(codes(&app).iter().any(|c| c == code), "{:?}", codes(&app));
}

#[test]
fn unknown_gauge() {
    let mut call = one();
    call.rows = vec![[42, 2, 10]];
    without_popup(&call, "page_screen.row_omitted");
}

#[test]
fn bad_row_count() {
    for count in [0, -1] {
        without_popup(&Call { count, ..one() }, "page_screen.bad_count");
    }
    let call = Call {
        count: 5,
        rows: vec![[0, 1, 10], [42, 1, 10], [2, 1, 10]],
        ..one()
    };
    let game = game(&call);
    let mut app = open(&game);
    // The omitted middle row leaves its column empty.
    let picture = frame(&mut app);
    assert_eq!(pixel(&picture, 312, 284), NORMAL[0]);
    assert_eq!(pixel(&picture, 748, 284), NORMAL[2]);
    assert_ne!(pixel(&picture, 600, 284), NORMAL[1]);
    assert_eq!(codes(&app), ["page_screen.bad_count", "page_screen.row_omitted"]);
    run_out(&mut app);
    assert_eq!((var(&app, 200), var(&app, 202)), (6, 1));
}

#[test]
fn zero_maximum_does_nothing() {
    let mut call = one();
    call.rows = vec![[0, 2, 0]];
    let game = game(&call);
    let mut app = open(&game);
    assert_eq!(fills(&app), [0]);
    frame(&mut app);
    assert_eq!(run_out(&mut app), 7);
    assert_eq!(var(&app, 200), 5);
    assert_eq!(codes(&app), ["page_screen.bad_maximum"]);
}

#[test]
fn no_increase() {
    let mut call = one();
    call.rows = vec![[0, 0, 10]];
    call.values = vec![(200, 7)];
    let game = game(&call);
    let mut app = open(&game);
    let picture = frame(&mut app);
    assert_ne!(pixel(&picture, 700, 400), UP);
    assert_eq!(run_out(&mut app), 7);
    assert_eq!(var(&app, 200), 7);
    assert_eq!(heart_sounds(&app), 0);
}

#[test]
fn two_rows_of_one_gauge() {
    let call = Call {
        count: 2,
        rows: vec![[0, 1, 10], [0, 2, 10]],
        ..one()
    };
    let game = game(&call);
    let mut app = open(&game);
    let targets: Vec<i32> = app.page_popup_state().unwrap().rows.iter().map(|r| r.target).collect();
    assert_eq!(targets, [6, 7]);
    run_out(&mut app);
    assert_eq!(var(&app, 200), 7);
}

#[test]
fn a_held_button_skips_only_once() {
    let game = game(&one());
    let mut app = open(&game);
    ticks(&mut app, 10);
    button(&mut app, true, SDL_BUTTON_LEFT);
    assert_eq!(run_out(&mut app), 4);
    assert_eq!(var(&app, 200), 7);
}

#[test]
fn negative_value_is_clamped() {
    let call = Call {
        count: 2,
        rows: vec![[0, 1, 10], [1, 1, 10]],
        values: vec![(200, 5), (201, -3)],
        ..one()
    };
    let game = game(&call);
    let mut app = open(&game);
    assert_eq!(shown(&app), [5, 0]);
    run_out(&mut app);
    assert_eq!((var(&app, 200), var(&app, 201)), (6, 1));
    assert_eq!(codes(&app), ["page_screen.value_out_of_range"]);
}

#[test]
fn abnormal_parameters_are_made_safe() {
    let call = Call {
        count: 2,
        start: -5,
        step: -1,
        hold: -9,
        rows: vec![[0, -4, 10], [1, 3, 10]],
        values: vec![(200, 5), (201, 25)],
        ..one()
    };
    let game = game(&call);
    let mut app = open(&game);
    assert_eq!(shown(&app), [5, 10]);
    assert!(run_out(&mut app) <= 3);
    assert_eq!((var(&app, 200), var(&app, 201)), (5, 25), "never decreased");
}

#[test]
fn step_pause_leaves_blank_frames() {
    let call = Call { start: 0, step: 2, ..one() };
    let game = game(&call);
    let mut app = open(&game);
    ticks(&mut app, 1);
    assert_eq!(fills(&app), [71]);
    ticks(&mut app, 2);
    assert_eq!(fills(&app), [71]);
    ticks(&mut app, 1);
    assert_eq!(fills(&app), [72]);
}

/// Run `long()`, giving `input` at one update, and report what can be seen.
fn observe(at: usize, auto: bool, input: impl Fn(&mut InteractiveApp)) -> (Vec<Vec<i32>>, i32, usize) {
    let game = game(&long());
    let mut app = open(&game);
    if auto {
        app.runtime.set_auto_mode_flag(true);
    }
    let mut seen = Vec::new();
    for tick in 0..400 {
        if tick == at {
            input(&mut app);
        }
        app.logic_tick();
        if !is_open(&app) {
            break;
        }
        seen.push(fills(&app));
    }
    assert!(!is_open(&app));
    assert!(!app.system_active && !app.pause_active && !app.likability_active);
    (seen, var(&app, 200), heart_sounds(&app))
}

/// Updates of `long()` in the pause, the count-up and the hold.
const PHASES: [usize; 3] = [10, 40, 80];

#[test]
fn other_input_does_nothing() {
    let plain = observe(0, false, |_| {});
    assert_eq!((plain.0.len(), plain.1, plain.2), (117, 7, 1));
    let keys = [
        SDLK_SPACE, SDLK_ESCAPE, SDLK_UP, SDLK_DOWN, SDLK_LEFT, SDLK_RIGHT, SDLK_F1, SDLK_TAB,
        SDLK_A, SDLK_S,
    ];
    for at in PHASES {
        for code in keys {
            assert_eq!(observe(at, false, |app| key(app, code)), plain, "key {code:#x}");
        }
        for other in [SDL_BUTTON_RIGHT, SDL_BUTTON_MIDDLE] {
            let run = observe(at, false, |app| {
                button(app, true, other);
                button(app, false, other);
            });
            assert_eq!(run, plain, "button {other}");
        }
        for dy in [1.0, -1.0] {
            let run = observe(at, false, |app| {
                app.handle_event(&InputEvent::mouse_wheel(30.0, 30.0, 0.0, dy));
            });
            assert_eq!(run, plain, "wheel {dy}");
        }
    }
}

#[test]
fn ctrl_in_the_pause() {
    let game = game(&long());
    let mut app = open(&game);
    ticks(&mut app, 5);
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    ticks(&mut app, 1);
    assert_eq!(shown(&app), [7]);
    assert!(run_out(&mut app) <= 3);
    assert_eq!((var(&app, 200), heart_sounds(&app)), (7, 0));
}

#[test]
fn ctrl_tapped_in_the_count_up() {
    let game = game(&long());
    let mut app = open(&game);
    ticks(&mut app, 40);
    key(&mut app, SDLK_LCTRL);
    ticks(&mut app, 1);
    assert_eq!(shown(&app), [7]);
    assert!(run_out(&mut app) <= 3);
    assert_eq!(var(&app, 200), 7);
}

#[test]
fn ctrl_in_the_hold() {
    let game = game(&long());
    let mut app = open(&game);
    ticks(&mut app, 80);
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    assert_eq!(run_out(&mut app), 1);
    assert_eq!(var(&app, 200), 7);
}

#[test]
fn ctrl_already_held() {
    let game = game(&long());
    let mut app = app_with(&game, Some(pack_value()), false);
    for _ in 0..100 {
        app.logic_tick();
        if app.waiting_text {
            break;
        }
    }
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    reach_call(&mut app);
    assert!(is_open(&app));
    ticks(&mut app, 1);
    assert_eq!(shown(&app), [7]);
    assert!(run_out(&mut app) <= 3);
    assert_eq!((var(&app, 200), heart_sounds(&app)), (7, 0));
}

#[test]
fn enter_twice() {
    let game = game(&long());
    let mut app = open(&game);
    ticks(&mut app, 10);
    key(&mut app, SDLK_RETURN);
    assert_eq!(shown(&app), [7]);
    ticks(&mut app, 5);
    key(&mut app, SDLK_RETURN);
    assert_eq!(run_out(&mut app), 1);
}

#[test]
fn auto_mode_changes_nothing() {
    assert_eq!(observe(0, true, |_| {}), observe(0, false, |_| {}));
}

#[test]
fn function_keys_do_nothing() {
    let plain = observe(0, false, |_| {});
    for at in PHASES {
        let run = observe(at, false, |app| {
            for code in [SDLK_F5, SDLK_F6, SDLK_F7, SDLK_F8, SDLK_F9] {
                key(app, code);
            }
        });
        assert_eq!(run, plain);
    }
    let game = game(&long());
    let mut app = open(&game);
    app.handle_event(&InputEvent::keydown(SDLK_F7));
    run_out(&mut app);
    ticks(&mut app, 3);
    assert!(app.waiting_text);
    app.handle_event(&InputEvent::keydown(SDLK_F7));
    app.handle_event(&InputEvent::keydown_full(SDLK_F7, 0, true, 0));
    ticks(&mut app, 3);
    let saved = std::fs::read_dir(&game.saves).map(|d| d.count()).unwrap_or(0);
    assert_eq!(saved, 0, "nothing was saved");
    // Released and pressed again it works.
    app.handle_event(&InputEvent::keyup(SDLK_F7));
    app.handle_event(&InputEvent::keydown(SDLK_F7));
    ticks(&mut app, 3);
    assert!(std::fs::read_dir(&game.saves).unwrap().count() > 0);
}

#[test]
fn a_full_row_waits_for_the_other() {
    let call = Call {
        count: 2,
        rows: vec![[0, 1, 10], [1, 2, 10]],
        values: vec![(200, 10), (201, 5)],
        ..one()
    };
    let game = game(&call);
    let mut app = open(&game);
    ticks(&mut app, 3 + 27);
    assert_eq!((shown(&app), fills(&app)), (vec![10, 6], vec![140, 97]));
    ticks(&mut app, 1);
    assert_eq!((shown(&app), fills(&app)), (vec![10, 7], vec![148, 98]));
}

#[test]
fn the_closing_press_and_a_held_key_do_not_advance_the_story() {
    for enter in [false, true] {
        let game = game(&one());
        let mut app = open(&game);
        click(&mut app);
        if enter {
            app.handle_event(&InputEvent::keydown(SDLK_RETURN));
        } else {
            button(&mut app, true, SDL_BUTTON_LEFT);
        }
        run_out(&mut app);
        ticks(&mut app, 3);
        assert!(app.waiting_text);
        let line = app.runtime.vm.current_position;
        if enter {
            app.handle_event(&InputEvent::keydown_full(SDLK_RETURN, 0, true, 0));
        } else {
            button(&mut app, false, SDL_BUTTON_LEFT);
        }
        ticks(&mut app, 3);
        assert_eq!(app.runtime.vm.current_position, line);
    }
}

#[test]
fn the_scene_stays_behind_the_popup_without_a_window() {
    let game = game(&one());
    let mut app = app_with(&game, Some(pack_value()), false);
    for _ in 0..100 {
        app.logic_tick();
        if app.waiting_text {
            break;
        }
    }
    reach_call(&mut app);
    let during = frame(&mut app);
    run_out(&mut app);
    // A corner far from the popup and the message window is as before.
    ticks(&mut app, 1);
    let after = frame(&mut app);
    assert_eq!(pixel(&during, 5, 5), pixel(&after, 5, 5));
    assert!(app.last_command_strip_hits.len() > 0);
}

#[test]
fn missing_pictures_are_replaced_and_logged_once() {
    let call = Call {
        count: 2,
        rows: vec![[0, 2, 10], [3, 2, 10]],
        values: vec![(200, 5), (203, 5)],
        ..one()
    };
    let game = game_with(
        (5, 8),
        &call,
        &["frame_a.alp", "frame_a_fill.alp", "digit_5.alp", "up_icon.alp"],
        true,
    );
    let mut app = open(&game);
    let picture = frame(&mut app);
    // An outline where the normal frame is missing.
    assert_eq!(pixel(&picture, 421, 284), [220, 220, 220, 255]);
    assert_eq!(codes(&app), ["page_screen.picture_missing"; 4]);
    run_out(&mut app);
    assert_eq!((var(&app, 200), var(&app, 203)), (7, 7));
    let messages: String = app.runtime.diagnostics().iter().map(|d| d.message.clone()).collect();
    assert!(!messages.contains("frame_a.alp") && !messages.contains("Secret"));
}

#[test]
fn the_sound_plays_once_in_its_own_slot() {
    let game = game(&one());
    let mut app = app_with(&game, Some(pack_value()), true);
    reach_call(&mut app);
    ticks(&mut app, 4);
    let player = app.audio_player.as_ref().unwrap();
    assert!(player.active_keys().contains(&ChannelKey::Se("third".into(), 23)));
    run_out(&mut app);
    assert_eq!(heart_sounds(&app), 1);
}

fn parsed(edit: impl FnOnce(&mut Value)) -> UiPack {
    let mut pack = pack_value();
    edit(&mut pack["page_screen"]);
    UiPack::from_value(&pack).unwrap()
}

#[test]
fn a_complete_section_loads_without_warnings() {
    let pack = parsed(|_| {});
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
    let PageScreenData::Usable(section) = pack.page_screen else {
        panic!("not usable");
    };
    assert_eq!(section.gauges[9].variable, 209);
    assert_eq!(section.gauges[9].frame, 3);
    let absent = UiPack::from_value(&json!({ "schema_version": 1 })).unwrap();
    assert_eq!(absent.page_screen, PageScreenData::Missing);
}

#[test]
fn optional_parts_and_unknown_fields() {
    let pack = parsed(|s| {
        s.as_object_mut().unwrap().remove("sound");
        for gauge in s["gauges"].as_array_mut().unwrap() {
            gauge.as_object_mut().unwrap().remove("id");
        }
    });
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
    assert!(matches!(&pack.page_screen, PageScreenData::Usable(s) if s.sound.is_none()));
    let pack = parsed(|s| {
        s["extra"] = json!(1);
        s["gauges"][0]["extra"] = json!(1);
        s["sound"] = json!(3);
        s["icons"] = json!({ "up": "u" });
        s["digits"] = json!(["only one"]);
    });
    assert_eq!(pack.warnings.len(), 5, "{:?}", pack.warnings);
    let PageScreenData::Usable(section) = pack.page_screen else {
        panic!("not usable");
    };
    assert!(section.sound.is_none() && section.digits.is_none() && section.icon_max.is_none());
}

#[test]
fn unusable_sections() {
    let cases: [fn(&mut Value); 11] = [
        |s| *s = json!([]),
        |s| s["kind"] = json!("popup"),
        |s| {
            s["gauges"].as_array_mut().unwrap().pop();
        },
        |s| s["gauges"][1]["id"] = json!(0),
        |s| s["gauges"][1]["id"] = json!(10),
        |s| {
            s["gauges"][1].as_object_mut().unwrap().remove("id");
        },
        |s| s["gauges"][2]["variable"]["index"] = json!(512),
        |s| s["gauges"][2]["frame"] = json!(4),
        |s| s["frames"][3]["fill"] = json!(""),
        |s| {
            s["frames"].as_array_mut().unwrap().pop();
        },
        |s| {
            s.as_object_mut().unwrap().remove("gauges");
        },
    ];
    for (index, edit) in cases.into_iter().enumerate() {
        let pack = parsed(edit);
        assert_eq!(pack.page_screen, PageScreenData::Invalid, "case {index}");
        assert!(!pack.warnings.is_empty());
        assert!(!pack.warnings.join(" ").contains("Secret"));
    }
}

#[test]
fn variable_entries_require_the_object_form_and_ignore_name() {
    let pack = parsed(|s| {
        s["gauges"][0]["variable"] = json!(200);
    });
    assert_eq!(pack.page_screen, PageScreenData::Invalid);
    assert!(!pack.warnings.is_empty());

    let pack = parsed(|s| {
        s["gauges"][0]["variable"] = json!({"index": 200, "name": "ignored"});
    });
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
    let PageScreenData::Usable(section) = pack.page_screen else {
        panic!("name member must be ignored without invalidating");
    };
    assert_eq!(section.gauges[0].variable, 200);

    let pack = parsed(|s| {
        s["gauges"][0]["variable"] = json!({"name": "missing index"});
    });
    assert_eq!(pack.page_screen, PageScreenData::Invalid);
}

#[test]
fn large_values_stay_skippable() {
    let PageScreenData::Usable(section) = parsed(|_| {}).page_screen else {
        panic!("not usable");
    };
    let values = |index: i32| {
        Some(match index {
            13 => 1,
            24 => i32::MAX,
            25 => i32::MAX,
            16 => i32::MAX,
            18 => i32::MAX,
            _ => 0,
        })
    };
    let mut popup = Popup::open(&section, &values, &mut Vec::new()).unwrap();
    popup.tick();
    popup.press();
    assert_eq!(popup.rows[0].fill_rows(), 148);
    popup.press();
    popup.tick();
    assert_eq!(popup.phase, kaguya_native::page_screen::Phase::Done);
}

#[test]
fn f11_switches_full_screen_while_the_popup_is_open() {
    let game = game(&long());
    let mut app = open(&game);
    let state = app.page_popup_state().cloned();
    for expected in [true, false] {
        app.handle_event(&InputEvent::keydown(kaguya_native::sdl3::SDLK_F11));
        app.handle_event(&InputEvent::keyup(kaguya_native::sdl3::SDLK_F11));
        assert_eq!(app.sdl.is_fullscreen(), expected);
        assert_eq!(app.page_popup_state().cloned(), state);
    }
}
