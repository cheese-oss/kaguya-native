#[path = "common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDLK_DOWN, SDLK_RETURN, SDLK_UP, Sdl, SyntheticSDL3,
};
use serde_json::json;

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn make_game(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path.join(name);
    let script = build_script(
        &[
            set_inst(105, 1),
            instruction(0x07, &text_payload(0, 1)),
            set_inst(105, 2),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Line one")];
    message.commands = vec![(0, vec![0])];
    write_game_dir(
        &dir,
        &params,
        &message,
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    dir
}

fn runtime_for(dir: &Path, options: RuntimeOptions) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        options,
    )
    .unwrap()
}

fn app_for(dir: &Path, save_dir: Option<&Path>, show_title: bool) -> InteractiveApp {
    let runtime = runtime_for(dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((320, 240));
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            save_dir: save_dir.map(|p| p.to_string_lossy().into_owned()),
            show_title_menu: show_title,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn run_to_scene_end_from_text(app: &mut InteractiveApp) {
    app.logic_tick();
    assert!(app.waiting_text);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 1);
    // Pretend a BGM/layer transition was active when the scene ends.
    app.runtime.vm.audio_state.bgm = Some(json!({"file_index": 99}));
    app.runtime.vm.layer_runtime_state.insert(
        3,
        kaguya_native::vm::LayerUpdateState {
            resource: Some("transition.bmp".into()),
            effect_progress: 0,
            effect_end: 30,
            effect_step: 1,
            ..Default::default()
        },
    );
    app.advance_text();
    // The script waits for the 30-frame effect before it can reach the end.
    for tick in 0..40 {
        app.logic_tick();
        if tick < 29 {
            assert!(!app.runtime.ended, "ended during the effect at tick {tick}");
        }
        if app.runtime.ended {
            break;
        }
    }
    assert!(app.runtime.ended);
}

/// The start button closes the title with a wipe before the new game begins.
fn finish_title_wipe(app: &mut InteractiveApp) {
    while app.title_menu_active && app.title_closing_transition_remaining > 0 {
        app.logic_tick();
    }
}

#[test]
fn interactive_scene_end_returns_to_title_and_new_game_is_fresh() {
    let tmp = TempDir::new("r17_scene_end");
    let dir = make_game(&tmp, "game");
    let mut app = app_for(&dir, None, false);
    run_to_scene_end_from_text(&mut app);

    // Normal scene end returns to title rather than finishing/leaving the app.
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);
    assert!(!app.quit_requested);
    assert!(!app.waiting_text);
    assert_eq!(app.current_text_signature, None);
    assert!(app.backlog.is_empty());
    assert!(app.runtime.vm.audio_state.bgm.is_none());
    assert!(app.runtime.vm.current_text.is_none());
    assert!(app.runtime.vm.layer_runtime_state.is_empty());
    assert!(
        app.runtime
            .diagnostics()
            .iter()
            .any(|d| d.code == "app.scene_end_returns_to_title")
    );
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "scene_end_to_title"));
    let steps_at_title = app.runtime.steps;
    assert!(!app.logic_tick());
    assert_eq!(app.runtime.steps, steps_at_title);
    assert!(app.title_menu_active);

    // New Game from the returned title starts a clean second playthrough.
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    finish_title_wipe(&mut app);
    assert!(!app.title_menu_active);
    assert!(!app.runtime.ended);
    assert!(!app.waiting_text);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 0);
    assert!(app.runtime.vm.current_text.is_none());
    assert!(app.logic_tick());
    assert!(app.waiting_text);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 1);
    assert_eq!(
        app.runtime
            .vm
            .current_text
            .as_ref()
            .and_then(|t| t.get("text"))
            .and_then(|v| v.as_str()),
        Some("Line one")
    );
    assert_eq!(app.backlog.len(), 1);
    assert_eq!(app.finish_reason, None);
    app.close();
}

#[test]
fn continue_after_scene_end_loads_save_and_title_exit_still_quits() {
    let tmp = TempDir::new("r17_continue");
    let dir = make_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");

    // Save a mid-game slot at the text wait.
    let mut saver = app_for(&dir, Some(&save_dir), false);
    saver.logic_tick();
    assert!(saver.waiting_text);
    assert!(saver.save_slot(1));
    saver.close();

    let mut app = app_for(&dir, Some(&save_dir), false);
    run_to_scene_end_from_text(&mut app);
    assert!(app.title_menu_active);
    // Continue opens the Load page and loads slot 1, dismissing both overlays.
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    assert!(app.title_menu_active);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.system_active);
    assert!(!app.title_menu_active);
    assert!(!app.runtime.ended);
    assert!(app.waiting_text);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 1);
    assert_eq!(
        app.runtime
            .vm
            .current_text
            .as_ref()
            .and_then(|t| t.get("text"))
            .and_then(|v| v.as_str()),
        Some("Line one")
    );
    assert_eq!(app.finish_reason, None);
    app.close();

    // Explicit Exit on the returned title menu still quits the app.
    let mut exit_app = app_for(&dir, Some(&save_dir), false);
    run_to_scene_end_from_text(&mut exit_app);
    assert!(exit_app.title_menu_active);
    for _ in 0..5 {
        exit_app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    }
    exit_app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(exit_app.quit_requested);
    assert_eq!(exit_app.finish_reason.as_deref(), Some("quit"));
    exit_app.close();

    // Window close/quit event still exits from the title menu.
    let mut window_app = app_for(&dir, Some(&save_dir), true);
    assert!(window_app.title_menu_active);
    window_app.handle_event(&InputEvent::quit());
    assert!(window_app.quit_requested);
    assert_eq!(window_app.finish_reason.as_deref(), Some("quit"));
    window_app.close();

    // An unrelated cursor key at title must not quit.
    let mut up_app = app_for(&dir, Some(&save_dir), true);
    up_app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert!(up_app.title_menu_active);
    assert_eq!(up_app.finish_reason, None);
    up_app.close();
}

#[test]
fn headless_run_still_reports_scene_end() {
    let tmp = TempDir::new("r17_headless");
    let dir = make_game(&tmp, "game");
    let mut runtime = runtime_for(&dir, RuntimeOptions::default());
    let result = runtime.run(100, None).unwrap();
    assert_eq!(result.reason, "scene_end");
    assert!(runtime.ended);
    assert!(result.error.is_none());
}
