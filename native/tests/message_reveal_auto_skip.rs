//! Text reveal, auto mode and skip mode: progressive reveal, completing early,
//! the auto-advance countdown and skip fast-forwarding, using synthetic data.
//! All data is synthetic.
#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::audio::{FakeAudioBackend, PcmClip};
use kaguya_native::persistence::{CONFIG_FORMAT, CONFIG_VERSION, GameConfig, parse_env_ini};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_BACKSPACE, SDLK_DOWN, SDLK_ESCAPE,
    SDLK_LCTRL, SDLK_RETURN, SDLK_RIGHT, SDLK_S, Sdl, SyntheticSDL3,
};
use serde_json::{Value, json};

const FIVE: &str = "abcde";

enum Step {
    Line(&'static str),
    Voiced(&'static str),
    Wait(u16),
    Menu,
}
use Step::{Line, Menu, Voiced, Wait};

struct Game {
    tmp: TempDir,
    dir: PathBuf,
}

fn words(values: &[i32]) -> Vec<u8> {
    values.iter().flat_map(|v| i32le(*v)).collect()
}

fn game(steps: &[Step]) -> Game {
    let tmp = TempDir::new("reveal_auto_skip");
    let dir = tmp.path.join("game");
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.choices = vec![cp932("Yes"), cp932("No")];
    let mut code = Vec::new();
    for step in steps {
        match step {
            Line(body) | Voiced(body) => {
                let index = message.messages.len() as i32;
                let item = MessageItem::text(body);
                message.messages.push(if matches!(step, Voiced(_)) {
                    item.voices(&["v1.ogg"])
                } else {
                    item
                });
                message.commands.push((0, vec![index]));
                code.push(instruction(
                    0x07,
                    &words(&[index, 0, -1, -1, -1, -1, -1, -1, -1, index + 1]),
                ));
            }
            Wait(frames) => code.push(instruction(0x05, &concat(&[vec![0], u16le(*frames)]))),
            Menu => {
                if message.messages.is_empty() {
                    message.messages.push(MessageItem::text("Prompt"));
                }
                let row = message.commands.len() as i32;
                message.commands.push((0, vec![0]));
                let mut payload = vec![0xff, 2];
                payload.extend(words(&[0, 1, row, 0, -1, -1, -1, -1, -1, -1, -1, 7]));
                code.push(instruction(0x08, &payload));
            }
        }
    }
    code.push(instruction(0x05, &concat(&[vec![0], u16le(2000)])));
    code.push(instruction(0x04, b""));
    let groups = vec![vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]];
    let script = build_script(&code, 2, None, &groups, b"");
    let mut params = ParamsSpec::new((5, 7));
    params.character_loop_channels = 2;
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![("scr.arc".into(), "DVD-ROM".into())];
    write_game_dir(
        &dir,
        &params,
        &message,
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    Game { tmp, dir }
}

fn options() -> PlayOptions {
    PlayOptions {
        audio: false,
        font: false,
        window_size: Some((1280, 720)),
        config_enabled: false,
        show_title_menu: false,
        // Bit 1 set: skip mode passes already-read lines only.
        options_bitmask: 1,
        ..PlayOptions::default()
    }
}

fn open_with(game: &Game, mut options: PlayOptions) -> Box<InteractiveApp> {
    options.save_dir = Some(game.tmp.path.join("save").to_string_lossy().into_owned());
    fs::create_dir_all(game.tmp.path.join("save")).unwrap();
    let runtime = HeadlessRuntime::from_game_dir(
        &game.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let audio = options.audio;
    let mut app = InteractiveApp::new(runtime, sdl, options).unwrap();
    if audio {
        app = app.with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    }
    app.setup_display();
    Box::new(app)
}

/// Run to the first text wait; the next update is update 1 of the line.
fn present(app: &mut InteractiveApp) {
    for _ in 0..5 {
        if app.waiting_text {
            return;
        }
        app.logic_tick();
    }
    assert!(app.waiting_text);
}

fn line(app: &InteractiveApp) -> String {
    app.runtime
        .vm
        .current_text
        .as_ref()
        .and_then(|text| text["text"].as_str())
        .unwrap_or_default()
        .to_string()
}

fn shown(app: &InteractiveApp) -> usize {
    app.reveal_glyphs
        .unwrap_or_else(|| line(app).chars().count())
}

fn ticks(app: &mut InteractiveApp, count: usize) {
    for _ in 0..count {
        app.logic_tick();
    }
}

fn finish_reveal(app: &mut InteractiveApp) {
    while app.text_revealing() {
        app.logic_tick();
    }
}

fn counts(app: &mut InteractiveApp, updates: usize) -> Vec<usize> {
    (0..updates)
        .map(|_| {
            app.logic_tick();
            shown(app)
        })
        .collect()
}

fn key(app: &mut InteractiveApp, code: u32) {
    app.handle_event(&InputEvent::keydown(code));
    app.handle_event(&InputEvent::keyup(code));
}

/// Updates after the reveal ended until the line was left.
fn auto_updates(app: &mut InteractiveApp) -> usize {
    finish_reveal(app);
    let body = line(app);
    for update in 1..1000 {
        app.logic_tick();
        if !app.waiting_text || line(app) != body {
            return update;
        }
    }
    panic!("auto never advanced");
}

fn mark_read(app: &mut InteractiveApp, command: usize, body: &str) {
    app.read_signatures
        .insert(format!("{command}|Alice|{body}"));
}

// ---------------------------------------------------------------------------
// 10 to 18: reveal

#[test]
fn glyphs_per_update_for_each_text_speed() {
    let game = game(&[Line(FIVE)]);
    for (speed, expected) in [
        (0, vec![5]),
        (1, vec![2, 4, 5]),
        (2, vec![1, 2, 3, 4, 5]),
        (3, vec![1, 1, 1, 2, 2, 2, 3]),
        (4, vec![1, 1, 1, 1, 1, 2, 2, 2, 2, 2, 3]),
        (9, vec![5]),
        (-2, vec![5]),
    ] {
        let mut app = open_with(&game, options());
        app.text_speed = speed;
        present(&mut app);
        assert_eq!(shown(&app), 0);
        assert_eq!(counts(&mut app, expected.len()), expected, "speed {speed}");
    }
}

#[test]
fn the_first_advance_completes_the_line_and_the_second_leaves_it() {
    let game = game(&[Line(FIVE), Line("next")]);
    let inputs: [fn(&mut InteractiveApp); 2] = [
        |app| key(app, SDLK_RETURN),
        |app| {
            app.handle_event(&InputEvent::mouse_button(
                true,
                SDL_BUTTON_LEFT,
                640.0,
                600.0,
                None,
            ));
            app.handle_event(&InputEvent::mouse_button(
                false,
                SDL_BUTTON_LEFT,
                640.0,
                600.0,
                None,
            ));
        },
    ];
    for advance in inputs {
        let mut app = open_with(&game, options());
        present(&mut app);
        ticks(&mut app, 2);
        assert_eq!(shown(&app), 2);
        app.input.mouse.lock_counter = 0;
        advance(&mut app);
        assert!(app.waiting_text && !app.text_revealing());
        assert_eq!(line(&app), FIVE);
        app.input.mouse.lock_counter = 0;
        advance(&mut app);
        assert!(!app.waiting_text);
    }
}

#[test]
fn ctrl_completes_the_line_and_later_lines() {
    let game = game(&[Line(FIVE), Line("fghij"), Line("klmno")]);
    let mut app = open_with(&game, options());
    app.text_speed = 4;
    present(&mut app);
    app.logic_tick();
    assert_eq!(shown(&app), 1);
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    app.logic_tick();
    assert_eq!((line(&app).as_str(), shown(&app)), (FIVE, 5));
    for body in ["fghij", "klmno"] {
        app.logic_tick();
        assert_eq!(line(&app), body, "one line per update");
        assert!(!app.text_revealing());
    }
}

#[test]
fn a_speed_change_applies_from_the_next_update() {
    let game = game(&[Line(FIVE)]);
    let mut app = open_with(&game, options());
    present(&mut app);
    assert_eq!(counts(&mut app, 2), [1, 2]);
    app.text_speed = 4;
    assert_eq!(counts(&mut app, 5), [2, 2, 2, 2, 3]);
    app.text_speed = 1;
    assert_eq!(counts(&mut app, 1), [5]);
}

// ---------------------------------------------------------------------------
// 19 to 22: skip mode and Ctrl

fn skipping(bitmask: u32) -> PlayOptions {
    PlayOptions {
        skip_mode: true,
        options_bitmask: bitmask,
        ..options()
    }
}

#[test]
fn skip_passes_unread_lines_with_bit_1_clear() {
    let game = game(&[Line(FIVE), Line("fghij"), Line("klmno")]);
    let mut app = open_with(&game, skipping(0));
    present(&mut app);
    assert!(!app.text_revealing());
    app.logic_tick();
    assert_eq!(line(&app), "fghij");
    app.logic_tick();
    assert_eq!(line(&app), "klmno");
}

#[test]
fn read_only_skip_waits_on_unread_and_passes_read_lines() {
    let game = game(&[Line(FIVE), Line("fghij"), Line("klmno")]);
    let mut app = open_with(&game, skipping(1));
    present(&mut app);
    assert_eq!(counts(&mut app, 5), [1, 2, 3, 4, 5]);
    ticks(&mut app, 200);
    assert_eq!(line(&app), FIVE);
    assert!(app.runtime.skip_mode_flag());
    // The next line was read before: skip resumes on it.
    mark_read(&mut app, 1, "fghij");
    key(&mut app, SDLK_RETURN);
    present(&mut app);
    assert_eq!(
        (line(&app).as_str(), app.text_revealing()),
        ("fghij", false)
    );
    app.logic_tick();
    assert_eq!(line(&app), "klmno");
    assert!(app.text_revealing());
}

#[test]
fn ctrl_passes_unread_lines_even_with_bit_1_set() {
    let game = game(&[Line(FIVE), Line("fghij")]);
    let mut app = open_with(&game, options());
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    present(&mut app);
    assert!(!app.text_revealing());
    app.logic_tick();
    assert_eq!(line(&app), "fghij");
}

#[test]
fn a_line_without_glyphs_is_complete_at_once() {
    let game = game(&[Line("")]);
    let mut app = open_with(&game, options());
    present(&mut app);
    assert!(!app.text_revealing());
}

// ---------------------------------------------------------------------------
// 23 to 31: auto mode

fn auto() -> PlayOptions {
    PlayOptions {
        auto_mode: true,
        ..options()
    }
}

const TWENTY: &str = "abcdefghijklmnopqrst";
const HUNDRED: &str = concat!(
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
    "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa"
);
const FIFTY: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[test]
fn delay_follows_glyph_count_and_wait_setting() {
    for (body, wait, expected) in [
        (TWENTY, 1, 30),
        (HUNDRED, 1, 100),
        (TWENTY, 2, 60),
        (HUNDRED, 4, 400),
        (FIFTY, 0, 1),
        // Out of range: the default wait of 1.
        (TWENTY, 7, 30),
        ("", 1, 30),
    ] {
        let game = game(&[Line(body), Line("next")]);
        let mut app = open_with(&game, auto());
        app.auto_wait = wait;
        present(&mut app);
        assert_eq!(auto_updates(&mut app), expected, "{} {wait}", body.len());
    }
}

fn audio_auto(game: &Game, delay: i32) -> Box<InteractiveApp> {
    let mut app = open_with(
        game,
        PlayOptions {
            audio: true,
            audio_sample_rate: 8_000,
            auto_delay_frames: delay,
            ..auto()
        },
    );
    present(&mut app);
    app.update_audio(Some(0));
    app.audio_player
        .as_mut()
        .unwrap()
        .put_voice_clip("v1.ogg", clip(8_000));
    app
}

fn clip(samples: usize) -> PcmClip {
    PcmClip::new(vec![100i16; samples], 1, 8_000, None).unwrap()
}

fn voice_playing(app: &InteractiveApp) -> bool {
    app.audio_player.as_ref().unwrap().voice_bank_playing()
}

#[test]
fn countdown_runs_under_the_voice_which_holds_the_advance() {
    let game = game(&[Voiced(TWENTY), Line("next")]);
    let mut app = audio_auto(&game, -1);
    finish_reveal(&mut app);
    assert!(voice_playing(&app));
    assert_eq!(app.auto_wait_counter, 30);
    ticks(&mut app, 10);
    assert_eq!(app.auto_wait_counter, 20);
    ticks(&mut app, 100);
    assert_eq!(app.auto_wait_counter, 0);
    assert_eq!(line(&app), TWENTY);
    app.update_audio(Some(8_000));
    assert!(!voice_playing(&app));
    app.logic_tick();
    assert!(!app.waiting_text);
}

#[test]
fn a_voice_that_ends_early_leaves_the_rest_of_the_countdown() {
    let game = game(&[Voiced(TWENTY), Line("next")]);
    let mut app = audio_auto(&game, -1);
    finish_reveal(&mut app);
    app.update_audio(Some(8_000));
    assert!(!voice_playing(&app));
    ticks(&mut app, 29);
    assert_eq!(line(&app), TWENTY);
    app.logic_tick();
    assert!(!app.waiting_text);
}

#[test]
fn character_loop_and_music_do_not_hold_auto_back() {
    let game = game(&[Line(FIVE), Line("next")]);
    let mut app = audio_auto(&game, 0);
    let player = app.audio_player.as_mut().unwrap();
    player.put_index_clip(1, clip(8_000));
    for event in [
        json!({"command": "bgm", "action": "play", "file_index": 1, "name": "m.ogg"}),
        json!({"command": "se", "action": "play", "bank": "first", "slot": 0,
               "file_index": 1, "name": "loop.ogg", "volume": 100}),
    ] {
        player.handle_audio_event(event.as_object().unwrap(), None);
    }
    assert_eq!(player.active_key_labels().len(), 2);
    assert_eq!(auto_updates(&mut app), 1);
}

#[test]
fn auto_never_picks_a_choice() {
    let game = game(&[Menu]);
    let mut app = open_with(&game, auto());
    app.auto_wait = 3000;
    ticks(&mut app, 600);
    assert!(app.runtime.vm.current_menu.is_some());
    assert!(app.runtime.auto_mode_flag());
}

/// Click a command strip slot (4 is auto, 5 is skip).
fn strip(app: &mut InteractiveApp, slot: i32) {
    app.present_frame().unwrap();
    let rect = app
        .last_command_strip_hits
        .iter()
        .find(|hit| hit.index == slot)
        .unwrap()
        .rect;
    let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
    app.input.mouse.lock_counter = 0;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        x as f32,
        y as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        x as f32,
        y as f32,
        None,
    ));
}

/// Press the right button with its configured action.
fn right_click(app: &mut InteractiveApp, action: u8) {
    // No scene assignment: the right button has its settings-file action.
    let assignments = &mut app.runtime.click_assignments;
    assignments.erase = 0;
    assignments.save = 0;
    assignments.load = 0;
    assignments.skip = 0;
    assignments.auto = 0;
    let env = env_ini(2, 1, i32::from(action));
    app.legacy_env = Some(Box::new(parse_env_ini(&env).unwrap()));
    app.env_settings = app
        .legacy_env
        .as_ref()
        .map(|e| Box::new(e.effective_settings()));
    app.input.mouse.lock_counter = 0;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
}

#[test]
fn strip_buttons_and_right_button_actions() {
    let game = game(&[Line(FIVE)]);
    let mut app = open_with(&game, options());
    present(&mut app);
    for expected in [true, false] {
        strip(&mut app, 4);
        assert_eq!(app.runtime.auto_mode_flag(), expected);
        assert_eq!(app.auto_mode, expected);
    }
    right_click(&mut app, 5);
    assert!(app.runtime.auto_mode_flag() && app.auto_mode);
    for expected in [true, false] {
        strip(&mut app, 5);
        app.logic_tick();
        assert_eq!(app.runtime.skip_mode_flag(), expected);
        assert!(!app.input.held(6));
    }
    right_click(&mut app, 4);
    assert!(app.runtime.skip_mode_flag());
}

#[test]
fn switching_auto_off_and_on_keeps_the_remaining_countdown() {
    let game = game(&[Line(TWENTY), Line("next")]);
    let mut app = open_with(&game, auto());
    present(&mut app);
    finish_reveal(&mut app);
    ticks(&mut app, 12);
    strip(&mut app, 4);
    ticks(&mut app, 100);
    assert_eq!(app.auto_wait_counter, 18);
    strip(&mut app, 4);
    ticks(&mut app, 17);
    assert_eq!(line(&app), TWENTY);
    app.logic_tick();
    assert!(!app.waiting_text);
}

#[test]
fn auto_switched_on_after_the_reveal_starts_a_full_countdown() {
    let game = game(&[Line(TWENTY), Line("next")]);
    let mut app = open_with(&game, options());
    present(&mut app);
    finish_reveal(&mut app);
    ticks(&mut app, 50);
    strip(&mut app, 4);
    app.logic_tick();
    assert_eq!(app.auto_wait_counter, 30);
}

#[test]
fn only_ctrl_vetoes_auto_and_other_input_advances_once() {
    let game = game(&[Line(TWENTY), Line("next"), Line("last")]);
    let mut app = open_with(&game, auto());
    present(&mut app);
    finish_reveal(&mut app);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(auto_updates(&mut app), 30, "a held key does not veto");
    present(&mut app);
    finish_reveal(&mut app);
    key(&mut app, SDLK_RETURN);
    present(&mut app);
    assert_eq!(line(&app), "last");
}

// ---------------------------------------------------------------------------
// 34 to 36: sound while fast-forwarding

fn audio_skip(game: &Game, bitmask: u32) -> Box<InteractiveApp> {
    let mut app = open_with(
        game,
        PlayOptions {
            audio: true,
            audio_sample_rate: 8_000,
            options_bitmask: bitmask,
            ..options()
        },
    );
    present(&mut app);
    app.update_audio(Some(0));
    let player = app.audio_player.as_mut().unwrap();
    player.put_voice_clip("v1.ogg", clip(80_000));
    player.put_index_clip(1, clip(80_000));
    app
}

#[test]
fn bit_2_stops_the_voice_and_starts_no_new_one() {
    let game = game(&[Voiced("one"), Voiced("two"), Voiced("three")]);
    let mut app = audio_skip(&game, 2);
    app.logic_tick();
    assert!(voice_playing(&app));
    key(&mut app, SDLK_S);
    assert!(!voice_playing(&app));
    for _ in 0..3 {
        app.logic_tick();
        assert!(!voice_playing(&app));
    }
    assert_eq!(line(&app), "three");
}

#[test]
fn bit_32_stops_the_effect_loop_but_not_the_music() {
    let game = game(&[Line(FIVE)]);
    let mut app = audio_skip(&game, 32);
    for event in [
        json!({"command": "bgm", "action": "play", "file_index": 1, "name": "m.ogg"}),
        json!({"command": "se", "action": "play", "bank": "second", "slot": 0,
               "file_index": 1, "name": "loop.ogg", "volume": 100}),
    ] {
        app.runtime
            .vm
            .emit("audio", event.as_object().unwrap().clone());
        app.audio_player
            .as_mut()
            .unwrap()
            .handle_audio_event(event.as_object().unwrap(), None);
    }
    app.runtime.vm.audio_state.se_second_bank.insert(
        0,
        json!({"command": "se", "name": "loop.ogg", "file_index": 1}),
    );
    assert_eq!(
        app.audio_player.as_ref().unwrap().active_key_labels().len(),
        2
    );
    key(&mut app, SDLK_S);
    assert_eq!(
        app.audio_player.as_ref().unwrap().active_key_labels(),
        ["bgm"]
    );
}

#[test]
fn bit_4_stops_the_voice_when_skip_is_switched_on() {
    let game = game(&[Voiced(FIVE)]);
    // Bit 1 keeps this unread line from fast-forwarding, so only bit 4 acts.
    let mut app = audio_skip(&game, 1 | 4);
    app.logic_tick();
    assert!(voice_playing(&app));
    key(&mut app, SDLK_S);
    assert!(!voice_playing(&app));
}

// ---------------------------------------------------------------------------
// 37 to 40: script waits and choices

#[test]
fn skip_ends_a_script_wait_and_auto_does_not() {
    let game = game(&[Wait(120), Line(FIVE)]);
    let mut app = open_with(&game, skipping(1));
    ticks(&mut app, 2);
    assert!(app.waiting_text, "the wait ended at the next update");

    let mut app = open_with(&game, auto());
    app.logic_tick();
    assert_eq!(app.runtime.wait_frames, 120);
    ticks(&mut app, 119);
    assert!(!app.waiting_text);
    app.logic_tick();
    assert!(app.waiting_text);
}

#[test]
fn bit_8_decides_whether_skip_survives_a_choice() {
    let game = game(&[Menu, Line(FIVE)]);
    for (bitmask, survives) in [(1, false), (1 | 8, true)] {
        let mut app = open_with(&game, skipping(bitmask));
        ticks(&mut app, 100);
        assert!(app.runtime.vm.current_menu.is_some(), "never chosen");
        app.runtime.menu_selected_index = 0;
        key(&mut app, SDLK_RETURN);
        assert_eq!(app.runtime.skip_mode_flag(), survives);
    }
}

// ---------------------------------------------------------------------------
// Drawing, screens and saving

/// Opaque white glyph pixels within a rectangle of the message window.
fn ink(app: &mut InteractiveApp, x: (i32, i32), y: (i32, i32)) -> Vec<(i32, i32)> {
    let (frame, _) = app.render_frame().unwrap();
    let text = app.runtime.ui_theme.text_color;
    let mut found = Vec::new();
    for py in y.0..y.1 {
        for px in x.0..x.1 {
            let at = ((py * frame.width + px) * 4) as usize;
            if frame.rgba[at..at + 3] == text[..3] {
                found.push((px, py));
            }
        }
    }
    found
}

fn body_ink(app: &mut InteractiveApp) -> Vec<(i32, i32)> {
    ink(app, (260, 800), (562, 600))
}

fn name_ink(app: &mut InteractiveApp) -> Vec<(i32, i32)> {
    ink(app, (60, 220), (562, 600))
}

#[test]
fn glyphs_stay_in_place_and_the_name_is_complete_from_the_start() {
    let game = game(&[Line(FIVE)]);
    let mut app = open_with(&game, options());
    present(&mut app);
    assert!(body_ink(&mut app).is_empty());
    let name = name_ink(&mut app);
    assert!(!name.is_empty());
    let mut seen = Vec::new();
    for _ in 0..5 {
        app.logic_tick();
        assert_eq!(name_ink(&mut app), name);
        let now = body_ink(&mut app);
        assert!(now.len() > seen.len());
        assert!(seen.iter().all(|pixel| now.contains(pixel)));
        seen = now;
    }
}

#[test]
fn the_reveal_pauses_under_screens_and_continues() {
    let game = game(&[Line(FIVE)]);
    let mut app = open_with(&game, auto());
    present(&mut app);
    ticks(&mut app, 2);
    for open in [SDLK_BACKSPACE, SDLK_ESCAPE] {
        key(&mut app, open);
        assert!(app.system_active);
        ticks(&mut app, 50);
        app.present_frame().unwrap();
        key(&mut app, SDLK_ESCAPE);
        assert!(!app.system_active);
        assert_eq!(shown(&app), 2);
    }
    assert_eq!(counts(&mut app, 3), [3, 4, 5]);
}

#[test]
fn save_thumbnails_show_the_whole_line() {
    let game = game(&[Line(HUNDRED)]);
    let mut app = open_with(&game, options());
    present(&mut app);
    let thumbnail = |app: &mut InteractiveApp, name: &str| {
        app.present_frame().unwrap();
        assert!(app.save_slot(1), "{name}");
        fs::read(game.tmp.path.join("save").join(name)).unwrap()
    };
    app.open_system_page(SystemPage::Main, 0);
    key(&mut app, SDLK_ESCAPE);
    app.logic_tick();
    let partial = app.render_frame().unwrap().0.rgba;
    let early = thumbnail(&mut app, "slot_0001.png");
    assert!(app.text_revealing());
    assert_eq!(app.render_frame().unwrap().0.rgba, partial);
    finish_reveal(&mut app);
    let late = thumbnail(&mut app, "slot_0001.png");
    assert_eq!(early, late);
}

#[test]
fn a_loaded_line_appears_again_from_the_start() {
    let game = game(&[Line(FIVE)]);
    let mut app = open_with(&game, options());
    present(&mut app);
    finish_reveal(&mut app);
    assert!(app.save_slot(1));
    assert!(app.load_slot(1));
    assert!(app.text_revealing());
    assert_eq!(counts(&mut app, 5), [1, 2, 3, 4, 5]);
}

#[test]
fn loading_an_original_save_and_a_new_game_clear_the_modes() {
    let game = game(&[Line(FIVE), Line("next")]);
    let mut app = open_with(&game, options());
    present(&mut app);
    app.quick_save();
    let switch_on = |app: &mut InteractiveApp| {
        app.runtime.set_auto_mode_flag(true);
        app.runtime.set_skip_mode_flag(true);
    };
    switch_on(&mut app);
    app.quick_load();
    app.logic_tick();
    assert!(!app.runtime.auto_mode_flag() && !app.runtime.skip_mode_flag());

    switch_on(&mut app);
    app.runtime.start_new_game(None).unwrap();
    app.logic_tick();
    assert!(!app.auto_mode && !app.skip_mode);
}

// ---------------------------------------------------------------------------
// Settings

fn env_ini(text_speed: i32, auto_wait: i32, right_action: i32) -> Vec<u8> {
    let mut tail = vec![0u8; 63];
    tail[0..4].copy_from_slice(&(-1i32).to_le_bytes());
    tail[4..8].copy_from_slice(&166i32.to_le_bytes());
    tail[8..12].copy_from_slice(&(-1i32).to_le_bytes());
    tail[12..16].copy_from_slice(&102i32.to_le_bytes());
    tail[59..63].copy_from_slice(&right_action.to_le_bytes());
    concat(&[
        vec![0, 1, 0, 0],
        words(&[1, 1, 0]),
        words(&[0]),
        vec![1],
        words(&[0, 0]),
        words(&[text_speed, 1, auto_wait]),
        vec![0],
        b"Taro\0Sato\0".to_vec(),
        tail,
    ])
}

fn with_settings(game: &Game, env: Option<Vec<u8>>, config: Value) -> Box<InteractiveApp> {
    let save = game.tmp.path.join("save");
    fs::create_dir_all(&save).unwrap();
    if let Some(env) = env {
        fs::write(save.join("env.ini"), env).unwrap();
    }
    let path = save.join("native_config.json");
    fs::write(&path, config.to_string()).unwrap();
    open_with(
        game,
        PlayOptions {
            config_enabled: true,
            config_path: Some(path.to_string_lossy().into_owned()),
            ..options()
        },
    )
}

fn config(changes: Value) -> Value {
    let mut value = GameConfig::default().to_json();
    for (name, change) in changes.as_object().unwrap() {
        value[name] = change.clone();
    }
    value
}

#[test]
fn settings_come_from_config_then_env_ini_then_defaults() {
    let game_ = game(&[Line(FIVE)]);
    let app = with_settings(&game_, None, config(json!({})));
    assert_eq!((app.text_speed, app.auto_wait), (2, 1));
    let app = with_settings(&game_, Some(env_ini(4, 3, 1)), config(json!({})));
    assert_eq!((app.text_speed, app.auto_wait), (4, 3));
    let app = with_settings(
        &game_,
        Some(env_ini(4, 3, 1)),
        config(json!({"text_speed": 0, "auto_wait": 2, "auto_delay_frames": 500})),
    );
    assert_eq!((app.text_speed, app.auto_wait), (0, 2));
    assert_eq!(app.auto_delay_frames, -1);
    // An out-of-range stored speed shows lines at once.
    let other = game(&[Line(FIVE)]);
    let mut app = with_settings(&other, Some(env_ini(9, 9, 1)), config(json!({})));
    assert_eq!(app.auto_wait, 1);
    present(&mut app);
    assert_eq!(counts(&mut app, 1), [5]);
}

#[test]
fn the_settings_screen_changes_both_and_saves_them() {
    let game = game(&[Line(FIVE)]);
    let mut app = with_settings(&game, None, config(json!({})));
    present(&mut app);
    app.logic_tick();
    app.open_system_page(SystemPage::Config, 0);
    for label in ["Auto Wait: 1", "Text Speed: 2"] {
        let index = app
            .system_menu_options()
            .iter()
            .position(|option| option == label)
            .unwrap();
        app.system_selected_index = index;
        key(&mut app, SDLK_RIGHT);
        key(&mut app, SDLK_RIGHT);
    }
    let options = app.system_menu_options();
    assert!(options.contains(&"Auto Wait: 3".to_string()));
    assert!(options.contains(&"Text Speed: 4".to_string()));
    let saved = GameConfig::load(&game.tmp.path.join("save/native_config.json")).unwrap();
    assert_eq!((saved.text_speed, saved.auto_wait), (Some(4), Some(3)));
}

#[test]
fn auto_and_skip_are_off_at_start_and_not_stored_in_the_config() {
    let game = game(&[Line(FIVE)]);
    let older = json!({"format": CONFIG_FORMAT, "config_version": 2,
                       "auto_mode": true, "skip_mode": true});
    let mut app = with_settings(&game, None, older);
    let off = |app: &InteractiveApp| {
        !app.auto_mode
            && !app.skip_mode
            && !app.runtime.auto_mode_flag()
            && !app.runtime.skip_mode_flag()
    };
    assert!(off(&app));
    present(&mut app);
    strip(&mut app, 4);
    strip(&mut app, 5);
    assert!(app.runtime.auto_mode_flag() && app.runtime.skip_mode_flag());
    // Switching skip on saved the config while both modes were on.
    let path = game.tmp.path.join("save/native_config.json");
    let saved: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    assert_eq!(saved["config_version"], json!(CONFIG_VERSION));
    assert!(saved.get("auto_mode").is_none() && saved.get("skip_mode").is_none());
    assert!(off(&with_settings(&game, None, saved)));

    // The command-line options still switch them on.
    let app = open_with(
        &game,
        PlayOptions {
            auto_mode: true,
            skip_mode: true,
            ..options()
        },
    );
    assert!(app.runtime.auto_mode_flag() && app.runtime.skip_mode_flag());
}
