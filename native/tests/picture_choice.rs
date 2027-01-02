//! Picture choice prompt tests: buttons, results, system functions, auto/skip,
//! saving and loading, using synthetic data only.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::audio::{OPTION_CONTINUE_SKIP_AFTER_CHOICE, OPTION_SKIP_ONLY_ALREADY_READ};
use kaguya_native::original_save::{encode_original_save_dat, parse_original_save_dat};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_A, SDLK_BACKSPACE, SDLK_DOWN, SDLK_ESCAPE, SDLK_LCTRL, SDLK_RETURN,
    SDLK_S, SDLK_SPACE, Sdl, SyntheticSDL3,
};
use serde_json::{Value, json};

const NAMES: [&str; 4] = [
    "特殊選択肢_83101015",
    "特殊選択肢_10158310",
    "特殊選択肢_10150831",
    "特殊選択肢_08311015",
];
const CORNERS: [(i32, i32); 4] = [(176, 97), (822, 97), (176, 322), (822, 322)];
const HEADER: [u8; 32] = [7; 32];

fn color(button: usize, state: usize) -> [u8; 4] {
    [40 + button as u8 * 50, 60 + state as u8 * 80, 200, 255]
}

fn center(button: usize) -> (f32, f32) {
    let (x, y) = CORNERS[button];
    ((x + 113) as f32, (y + 83) as f32)
}

fn set_inst(dest: u16, value: i32) -> Vec<u8> {
    let payload = concat(&[vec![0, 0], u16le(dest), i32le(0), i32le(value)]);
    instruction(0x01, &payload)
}

/// `dest = source`
fn copy_var(dest: u16, source: i32) -> Vec<u8> {
    let payload = concat(&[vec![0x20, 0], u16le(dest), i32le(0), i32le(source)]);
    instruction(0x01, &payload)
}

/// A text line with music file 1 and one looping sound.
fn text(command: i32) -> Vec<u8> {
    let words = [command, 0, 1, 2, -1, -1, -1, -1, -1, -1, 1];
    instruction(0x07, &words.iter().flat_map(|w| i32le(*w)).collect::<Vec<_>>())
}

/// Show layer group 0 and start the music the text lines also name.
fn scene_setup() -> [Vec<u8>; 2] {
    let update = concat(&[u32le(0), i32le(-1), vec![0]]);
    [instruction(0x06, &update), instruction(0x0A, &i32le(1))]
}

fn p19() -> Vec<u8> {
    instruction(0x14, &concat(&[vec![1], u16le(19)]))
}

fn end() -> Vec<u8> {
    instruction(0x04, b"")
}

/// T1, variable 13 = `mask`, P19, variable 100 = variable 0, T2.
fn standard(mask: i32) -> Vec<Vec<u8>> {
    vec![text(0), set_inst(13, mask), p19(), copy_var(100, 0), text(1), end()]
}

struct Game {
    _tmp: TempDir,
    dir: PathBuf,
    saves: PathBuf,
}

fn game_with(version: (u8, u8), script: &[Vec<u8>], skip_picture: impl Fn(&str) -> bool) -> Game {
    let tmp = TempDir::new("picture");
    let dir = tmp.path.join("game");
    let script = build_script(
        script,
        3,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &script)];
    for (button, name) in NAMES.iter().enumerate() {
        for (state, suffix) in ["on", "target", "click"].iter().enumerate() {
            let file = format!("{name}_{suffix}.alp");
            if skip_picture(&file) {
                continue;
            }
            let (x, y) = CORNERS[button];
            let rows: Rows = vec![vec![color(button, state); 227]; 166];
            assets.push(AssetSpec::new("vrm", &file, &build_ap2(x, y, 227, 166, &rows, 24, b"")));
        }
    }
    assets.push(AssetSpec::new("bgm", "bgm.wav", b"RIFFmade up"));
    assets.push(AssetSpec::new("sed", "loop.wav", b"RIFFmade up"));
    let mut params = ParamsSpec::new(version);
    params.screen = (1280, 720);
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("bgm.bgm".into()),
        FileSpec::Plain("loop.sed".into()),
    ];
    let mut message = MessageBuilder::default();
    message.messages = vec![MessageItem::text("Line one"), MessageItem::text("Line two")];
    message.commands = vec![(0, vec![0]), (0, vec![1])];
    write_game_dir(&dir, &params, &message, &assets);
    let saves = tmp.path.join("save");
    Game {
        dir,
        saves,
        _tmp: tmp,
    }
}

fn game(script: &[Vec<u8>]) -> Game {
    game_with((5, 8), script, |_| false)
}

fn headless(game: &Game, options: RuntimeOptions) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        &game.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        options,
    )
    .unwrap()
}

fn app_sized(game: &Game, window: (i32, i32)) -> InteractiveApp {
    let mut app = InteractiveApp::new(
        headless(game, RuntimeOptions::default()),
        Sdl::new(SyntheticSDL3::new(window)),
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some(window),
            save_dir: Some(game.saves.to_string_lossy().into_owned()),
            config_enabled: false,
            original_save_banner: Some(HEADER),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn app(game: &Game) -> InteractiveApp {
    app_sized(game, (1280, 720))
}

fn ticks(app: &mut InteractiveApp, count: usize) {
    for _ in 0..count {
        app.logic_tick();
    }
}

fn prompt_open(app: &InteractiveApp) -> bool {
    app.runtime
        .vm
        .current_menu
        .as_ref()
        .is_some_and(|menu| menu.get("picture_buttons").is_some())
}

/// Advance over T1 until the prompt is open.
fn open_prompt(app: &mut InteractiveApp) {
    for _ in 0..600 {
        ticks(app, 1);
        if prompt_open(app) {
            return;
        }
        if app.waiting_text {
            app.advance_input();
        }
    }
    panic!("prompt did not open");
}

fn mouse(app: &mut InteractiveApp, down: bool, point: (f32, f32)) {
    app.handle_event(&InputEvent::mouse_button(
        down,
        SDL_BUTTON_LEFT,
        point.0,
        point.1,
        None,
    ));
}

fn click(app: &mut InteractiveApp, point: (f32, f32)) {
    mouse(app, true, point);
    mouse(app, false, point);
}

fn var(app: &mut InteractiveApp, index: i64) -> i32 {
    app.runtime.vm.vars.get(index).unwrap()
}

fn pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let at = ((y * frame.width + x) * 4) as usize;
    frame.rgba[at..at + 4].try_into().unwrap()
}

/// Which of the four places show their normal picture.
fn shown(app: &mut InteractiveApp) -> Vec<usize> {
    app.handle_event(&InputEvent::mouse_motion(640.0, 40.0, 0.0, 0.0, None));
    let frame = app.present_frame().unwrap();
    (0..4)
        .filter(|&n| {
            let (x, y) = center(n);
            pixel(&frame, x as i32, y as i32) == color(n, 0)
        })
        .collect()
}

fn codes(app: &InteractiveApp) -> Vec<&str> {
    app.runtime.diagnostics().iter().map(|d| d.code.as_str()).collect()
}

fn files_starting(dir: &Path, prefix: &str) -> usize {
    fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter(|e| {
                    let name = e.as_ref().unwrap().file_name();
                    name.to_string_lossy().starts_with(prefix)
                })
                .count()
        })
        .unwrap_or(0)
}

#[test]
fn offered_buttons_keep_their_places() {
    for (mask, expected) in [
        (15, vec![0, 1, 2, 3]),
        (6, vec![1, 2]),
        (9, vec![0, 3]),
        (-1, vec![0, 1, 2, 3]),
    ] {
        let game = game(&standard(mask));
        let mut app = app(&game);
        open_prompt(&mut app);
        assert_eq!(shown(&mut app), expected, "mask {mask}");
        assert!(!app.controller_screen_active);
        if mask == 6 {
            click(&mut app, center(0));
            assert!(prompt_open(&app));
        }
    }
}

#[test]
fn no_button_waits_and_system_functions_work() {
    let empty = game(&standard(16));
    let mut app = app(&empty);
    open_prompt(&mut app);
    ticks(&mut app, 60);
    assert!(prompt_open(&app));
    assert!(shown(&mut app).is_empty());
    assert!(codes(&app).contains(&"vm.picture_choice_empty"));
    assert!(app.command_strip_visible());
    assert!(app.save_slot(1));
    assert!(app.load_slot(1));
    ticks(&mut app, 2);
    assert!(prompt_open(&app));
    app.command_strip_activate(9);
    assert!(app.title_return_confirm_active);
    app.activate_title_return_confirm(Some(0));
    ticks(&mut app, 120);
    assert!(app.title_menu_active);

    let one = game(&standard(17));
    let mut app = self::app(&one);
    open_prompt(&mut app);
    assert_eq!(shown(&mut app), vec![0]);
}

#[test]
fn click_writes_the_button_number_and_goes_on() {
    for button in 0..4 {
        let game = game(&standard(15));
        let mut app = app(&game);
        open_prompt(&mut app);
        app.present_frame().unwrap();
        click(&mut app, center(button));
        assert!(!prompt_open(&app));
        ticks(&mut app, 5);
        assert_eq!(var(&mut app, 0), button as i32);
        assert_eq!(var(&mut app, 100), button as i32);
        assert_eq!(var(&mut app, 13), 15);
        assert!(app.waiting_text);
        assert_eq!(app.runtime.vm.current_text.as_ref().unwrap()["text"], "Line two");
    }
}

#[test]
fn script_branches_on_the_result() {
    let mut script = vec![
        set_inst(13, 15),
        p19(),
        // variable 20 = (variable 0 == 1)
        instruction(0x0D, &concat(&[vec![2, 0], u16le(20), i32le(0), i32le(1)])),
        Vec::new(), // branch if false, patched below
        set_inst(21, 1),
        end(),
        set_inst(21, 2),
        end(),
    ];
    let branch = |target: u32| instruction(0x0F, &concat(&[vec![2], u16le(20), u32le(target)]));
    script[3] = branch(0);
    let target = 0x10 + script[..6].iter().map(Vec::len).sum::<usize>();
    script[3] = branch(target as u32);
    let game = game(&script);
    for button in 0..4 {
        let mut runtime = headless(
            &game,
            RuntimeOptions {
                menu_inputs: vec![button],
                ..RuntimeOptions::default()
            },
        );
        assert_eq!(runtime.run(100, None).unwrap().reason, "scene_end");
        let expected = if button == 1 { 1 } else { 2 };
        assert_eq!(runtime.vm.vars.get(21).unwrap(), expected, "button {button}");
    }
}

#[test]
fn headless_run_only_chooses_offered_buttons() {
    let game = game(&[set_inst(13, 6), p19(), end()]);
    for (inputs, auto, reason) in [
        (vec![], None, "menu_input_required"),
        (vec![], Some(0), "menu_input_required"),
        (vec![], Some(2), "scene_end"),
        (vec![3], None, "error"),
    ] {
        let mut runtime = headless(
            &game,
            RuntimeOptions {
                menu_inputs: inputs,
                auto_menu_choice: auto,
                ..RuntimeOptions::default()
            },
        );
        assert_eq!(runtime.run(100, None).unwrap().reason, reason);
    }
}

#[test]
fn scene_music_and_sounds_are_untouched() {
    let mut script = scene_setup().to_vec();
    script.extend(standard(15));
    let game = game(&script);
    let mut app = app(&game);
    ticks(&mut app, 2);
    assert!(app.waiting_text);
    assert!(app.runtime.vm.audio_state.bgm.is_some());
    // Something that changed after the line must not be undone by the prompt.
    app.runtime.vm.audio_state.bgm = None;
    let layers = app.runtime.vm.layer_state.clone();
    let audio = app.runtime.vm.audio_state.to_json();
    let line = app.runtime.vm.current_text.clone();
    open_prompt(&mut app);
    assert_eq!(app.runtime.vm.audio_state.to_json(), audio);
    assert_eq!(app.runtime.vm.layer_state, layers);
    assert_eq!(app.runtime.vm.current_text, line);
    click(&mut app, center(2));
    assert_eq!(app.runtime.vm.audio_state.to_json(), audio);
    assert_eq!(app.runtime.vm.layer_state, layers);
}

#[test]
fn pointed_and_pressed_pictures() {
    let game = game(&standard(15));
    let mut app = app(&game);
    open_prompt(&mut app);
    let (x, y) = center(1);
    let at = |app: &mut InteractiveApp| pixel(&app.present_frame().unwrap(), x as i32, y as i32);
    app.handle_event(&InputEvent::mouse_motion(x, y, 0.0, 0.0, None));
    assert_eq!(at(&mut app), color(1, 1));
    mouse(&mut app, true, (x, y));
    assert_eq!(at(&mut app), color(1, 2));
    assert!(prompt_open(&app));
    // Releasing elsewhere chooses nothing.
    mouse(&mut app, false, (640.0, 40.0));
    assert!(prompt_open(&app));
    assert_eq!(at(&mut app), color(1, 0));
}

#[test]
fn auto_ctrl_and_keys_choose_nothing() {
    let game = game(&standard(15));
    let mut app = app(&game);
    open_prompt(&mut app);
    app.handle_event(&InputEvent::keydown(SDLK_A));
    assert!(app.runtime.auto_mode_flag());
    ticks(&mut app, 600);
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    ticks(&mut app, 60);
    for key in [SDLK_DOWN, SDLK_RETURN, SDLK_SPACE] {
        app.handle_event(&InputEvent::keydown(key));
    }
    click(&mut app, (640.0, 40.0));
    ticks(&mut app, 5);
    assert!(prompt_open(&app));
}

#[test]
fn skip_stops_and_follows_option_bit_8() {
    for keep in [false, true] {
        let game = game(&standard(15));
        let mut app = app(&game);
        if keep {
            app.runtime.options_bitmask |= OPTION_CONTINUE_SKIP_AFTER_CHOICE;
        } else {
            app.runtime.options_bitmask &= !OPTION_CONTINUE_SKIP_AFTER_CHOICE;
        }
        // Lines count as unread here; let skip pass them anyway.
        app.runtime.options_bitmask &= !OPTION_SKIP_ONLY_ALREADY_READ;
        app.handle_event(&InputEvent::keydown(SDLK_S));
        ticks(&mut app, 60);
        assert!(prompt_open(&app));
        // The strip's skip button does nothing here.
        app.command_strip_activate(5);
        assert!(app.runtime.skip_mode_flag());
        click(&mut app, center(0));
        assert_eq!(app.runtime.skip_mode_flag(), keep);
    }
}

#[test]
fn no_automatic_save() {
    let game = game(&standard(15));
    let mut app = app(&game);
    assert!(app.runtime.vm.scene.effect_settings.auto_save_choices);
    open_prompt(&mut app);
    ticks(&mut app, 60);
    assert_eq!(files_starting(&game.saves, "asave"), 0);
}

#[test]
fn own_save_restores_the_open_prompt() {
    let game = game(&standard(6));
    let mut app = app(&game);
    open_prompt(&mut app);
    assert!(app.save_slot(1));
    click(&mut app, center(1));
    ticks(&mut app, 3);
    assert!(app.load_slot(1));
    ticks(&mut app, 3);
    assert!(prompt_open(&app));
    assert_eq!(var(&mut app, 13), 6);
    assert_eq!(app.runtime.vm.current_text.as_ref().unwrap()["text"], "Line one");
    assert_eq!(shown(&mut app), vec![1, 2]);
}

#[test]
fn original_save_returns_to_the_last_line() {
    let mut script = vec![text(0)];
    script.extend([text(1), set_inst(13, 6), p19(), end()]);
    let game = game(&script);
    let mut app = app(&game);
    for _ in 0..2 {
        ticks(&mut app, 2);
        app.advance_input();
    }
    open_prompt(&mut app);
    assert!(app.save_slot(1));
    fs::remove_file(game.saves.join("slot_0001.json")).unwrap();
    click(&mut app, center(1));
    assert!(app.load_slot(1));
    ticks(&mut app, 3);
    assert!(app.waiting_text);
    assert_eq!(app.runtime.vm.current_text.as_ref().unwrap()["text"], "Line two");
    open_prompt(&mut app);
    assert_eq!(shown(&mut app), vec![1, 2]);
}

/// Resuming at a save point between the line and the prompt: the scene comes
/// from the line, which does not run again.
#[test]
fn resuming_straight_at_the_prompt_rebuilds_the_scene() {
    let save_point = instruction(0x19, &i32le(0));
    let mut script = scene_setup().to_vec();
    script.extend([text(0), save_point, set_inst(13, 1), p19(), end()]);
    let game = game(&script);
    let mut app = app(&game);
    open_prompt(&mut app);
    let layers = app.runtime.vm.layer_state.clone();
    assert!(!layers.is_empty());
    assert!(app.save_slot(1));
    fs::remove_file(game.saves.join("slot_0001.json")).unwrap();
    let path = game.saves.join("save0001_01.dat");
    let mut dat = parse_original_save_dat(&fs::read(&path).unwrap(), &HEADER).unwrap();
    assert_eq!(dat.save_point_index, 0, "the line, not the save point after it");
    dat.save_point_index = 1;
    fs::write(&path, encode_original_save_dat(&dat).unwrap()).unwrap();
    let mut app = self::app(&game);
    assert!(app.load_slot(1));
    open_prompt(&mut app);
    assert!(app.runtime.vm.current_text.is_none());
    assert_eq!(app.runtime.vm.layer_state, layers);
    assert!(app.runtime.vm.audio_state.bgm.is_some());
}

#[test]
fn older_own_saves_still_load() {
    let game = game(&standard(6));
    let mut app = app(&game);
    ticks(&mut app, 2);
    assert!(app.save_slot(1));
    let path = game.saves.join("slot_0001.json");
    let mut slot: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    let state = slot["state"].as_object_mut().unwrap();
    state.insert("restart_snapshot".into(), json!({"layer_index": 0, "bgm_file": 1}));
    state["runtime"]["last_controller_status"] = json!(14);
    fs::write(&path, slot.to_string()).unwrap();
    assert!(app.load_slot(1));
    open_prompt(&mut app);
}

#[test]
fn screens_return_to_the_prompt() {
    let game = game(&standard(15));
    let mut app = app(&game);
    open_prompt(&mut app);
    set_var_0(&mut app, 9);
    app.open_system_page(SystemPage::Save, 0);
    assert!(app.system_active);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert!(app.system_active);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    for _ in 0..4 {
        if app.system_active {
            app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
        }
    }
    ticks(&mut app, 5);
    assert!(!app.system_active);
    assert!(prompt_open(&app));
    assert_eq!(var(&mut app, 0), 9);
    assert_eq!(shown(&mut app), vec![0, 1, 2, 3]);
}

fn set_var_0(app: &mut InteractiveApp, value: i32) {
    app.runtime.vm.vars.set(0, i64::from(value)).unwrap();
}

#[test]
fn hiding_the_window_hides_the_buttons_until_a_click() {
    let game = game(&standard(15));
    let mut app = app(&game);
    open_prompt(&mut app);
    app.command_strip_activate(10);
    assert!(app.message_window_erased);
    assert!(shown(&mut app).is_empty());
    // The click only brings the window back.
    click(&mut app, center(0));
    assert!(!app.message_window_erased);
    assert!(prompt_open(&app));
    assert_eq!(shown(&mut app), vec![0, 1, 2, 3]);
}

#[test]
fn no_read_flag_or_log_entry_for_the_prompt() {
    let game = game(&standard(15));
    let mut app = app(&game);
    open_prompt(&mut app);
    let logged = app.backlog.len();
    click(&mut app, center(3));
    assert_eq!(app.backlog.len(), logged);
    ticks(&mut app, 5);
    assert_eq!(app.backlog.len(), logged + 1);
    assert!(app.save_slot(1));
    let dat = fs::read(game.saves.join("save0001_01.dat")).unwrap();
    assert_eq!(parse_original_save_dat(&dat, &HEADER).unwrap().command_ids, vec![0, 1]);
}

#[test]
fn buttons_work_in_an_enlarged_window() {
    // Twice the size, with bars above and below.
    let game = game(&standard(15));
    let mut app = app_sized(&game, (2560, 1600));
    open_prompt(&mut app);
    app.present_frame().unwrap();
    let window = |(x, y): (f32, f32)| (x * 2.0, y * 2.0 + 80.0);
    app.handle_event(&InputEvent::mouse_motion(
        window(center(3)).0,
        window(center(3)).1,
        0.0,
        0.0,
        None,
    ));
    let (x, y) = center(3);
    assert_eq!(pixel(&app.present_frame().unwrap(), x as i32, y as i32), color(3, 1));
    click(&mut app, window(center(3)));
    assert_eq!(var(&mut app, 0), 3);
}

#[test]
fn missing_pictures_are_reported_once_and_drawn_as_boxes() {
    let missing = format!("{}_click.alp", NAMES[1]);
    let script = [set_inst(13, 3), p19(), set_inst(13, 3), p19(), text(0), end()];
    let game = game_with((5, 8), &script, |file| file == missing);
    let mut app = app(&game);
    open_prompt(&mut app);
    let frame = app.present_frame().unwrap();
    assert_eq!(pixel(&frame, 822, 97), [230, 230, 230, 255]);
    assert_eq!(pixel(&frame, 830, 105), [40, 40, 40, 255]);
    click(&mut app, center(1));
    assert_eq!(var(&mut app, 0), 1);
    open_prompt(&mut app);
    let reports: Vec<_> = app
        .runtime
        .diagnostics()
        .iter()
        .filter(|d| d.code == "vm.picture_choice_missing")
        .collect();
    assert_eq!(reports.len(), 1);
    assert!(reports[0].message.ends_with(&missing));
}

#[test]
fn older_title_without_the_pictures_goes_on() {
    let script = [set_inst(13, 15), p19(), set_inst(7, 1), end()];
    let game = game_with((5, 7), &script, |_| true);
    let mut runtime = headless(&game, RuntimeOptions::default());
    assert_eq!(runtime.run(100, None).unwrap().reason, "scene_end");
    assert_eq!(runtime.vm.vars.get(7).unwrap(), 1);
    assert!(runtime.diagnostics().iter().any(|d| d.code == "vm.picture_choice_unavailable"));
}

#[test]
fn saving_works_when_the_script_has_no_text_line_of_its_own() {
    let save_point = instruction(0x19, &i32le(0));
    let game = game(&[save_point, set_inst(13, 3), p19(), end()]);
    let mut app = app(&game);
    open_prompt(&mut app);
    // Variable 54 names a line of some other script.
    app.runtime.vm.vars.set(54, 4096).unwrap();
    assert!(app.save_slot(1));
    assert!(game.saves.join("save0001_01.dat").is_file());
}

#[test]
fn command_strip_quick_save_and_quick_load_at_the_prompt() {
    let game = game(&standard(6));
    let mut app = app(&game);
    open_prompt(&mut app);
    app.command_strip_activate(1);
    ticks(&mut app, 2);
    assert!(prompt_open(&app));
    assert_eq!(files_starting(&game.saves, "qsave01.dat"), 1);
    click(&mut app, center(1));
    ticks(&mut app, 3);
    app.command_strip_activate(0);
    ticks(&mut app, 3);
    // A quick save is in the original format: back to the line first.
    assert!(app.waiting_text);
    assert_eq!(app.runtime.vm.current_text.as_ref().unwrap()["text"], "Line one");
    open_prompt(&mut app);
    assert_eq!(shown(&mut app), vec![1, 2]);
}
