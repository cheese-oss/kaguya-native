#[path = "common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use kaguya_native::app::{
    InteractiveApp, PlayOptions, SystemPage, TITLE_MENU_LABELS, title_overlay_layout,
};
use kaguya_native::binary::Diagnostic;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_DOWN, SDLK_ESCAPE, SDLK_F10, SDLK_RETURN, SDLK_TAB,
    Sdl, SyntheticSDL3,
};
use kaguya_native::ui::{TITLE_GEOMETRY, TOP_MENU_BUTTONS, scaled_rect};
use serde_json::Value;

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

fn simple_params() -> ParamsSpec {
    let mut p = ParamsSpec::new((5, 7));
    p.screen = (320, 240);
    p
}

fn make_text_game(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path.join(name);
    let script = build_script(
        &[
            set_inst(105, 42),
            instruction(0x07, &text_payload(0, 1)),
            instruction(0x07, &text_payload(1, 2)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut p = simple_params();
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Alice")];
    m.messages = vec![MessageItem::text("Line one"), MessageItem::text("Line two")];
    m.commands = vec![(0, vec![0]), (0, vec![1])];
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(&dir, &p, &m, &[AssetSpec::new("scr", "main.scr", &script)]);
    dir
}

fn app_for(
    dir: &Path,
    save_dir: Option<&Path>,
    show_title_menu: bool,
    script_spec: Option<&str>,
) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: script_spec.map(|s| s.to_string()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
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
            show_title_menu,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn run_native_cli(args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args(args)
        .output()
        .expect("run kaguya-native");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

fn click_rect(app: &mut InteractiveApp, rect: kaguya_native::ui::Rect) {
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (rect.x + rect.width / 2) as f32,
        (rect.y + rect.height / 2) as f32,
        None,
    ));
}

/// The start button closes the title with a wipe before the new game begins.
fn finish_title_wipe(app: &mut InteractiveApp) {
    while app.title_menu_active && app.title_closing_transition_remaining > 0 {
        app.logic_tick();
    }
}

/// The title and the galleries change with two wipes; let them finish.
fn settle(app: &mut InteractiveApp) {
    while matches!(
        app.replay_stage(),
        Some(
            kaguya_native::app::ReplayStage::CloseScreen
                | kaguya_native::app::ReplayStage::OpenScreen
        )
    ) {
        app.logic_tick();
    }
}

#[test]
fn title_screen_geometry_and_cleanroom_entry_actions() {
    // Geometry: first six entries use title menu button rects;
    // Config is an extra clean-room entry on the settings button rect.
    let options: Vec<String> = TITLE_MENU_LABELS.iter().map(|s| s.to_string()).collect();
    let (panel, hits, _) = title_overlay_layout(1280, 720, &options, 0);
    assert_eq!(panel, TITLE_GEOMETRY.initial_settings_panel);
    assert_eq!(hits.len(), 7);
    for (index, button) in TITLE_GEOMETRY.menu_buttons.iter().enumerate() {
        assert_eq!(hits[index].rect, *button, "title button {index}");
    }
    assert_eq!(hits[6].label, "Config");
    assert_eq!(hits[6].rect, TOP_MENU_BUTTONS[2].rect);
    for required in ["New Game", "Continue", "Config", "Exit"] {
        assert!(
            options.iter().any(|label| label == required),
            "missing {required}"
        );
    }

    let tmp = TempDir::new("r10_title");
    let dir = make_text_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&dir, Some(&save_dir), true, Some("main.scr"));
    assert!(app.title_menu_active);
    assert_eq!(app.title_menu_selected, 0);
    assert!(!app.logic_tick());
    assert_eq!(app.runtime.steps, 0, "title menu must gate VM execution");
    let frame = app.present_frame().unwrap();
    assert_eq!((frame.width, frame.height), (320, 240));
    assert_eq!(app.last_title_hits.len(), 7);
    for (index, button) in TITLE_GEOMETRY.menu_buttons.iter().enumerate() {
        assert_eq!(
            app.last_title_hits[index].rect,
            scaled_rect(*button, 320, 240),
            "scaled title button {index}"
        );
    }
    assert!(
        diag_codes(app.runtime.diagnostics()).contains(&"app.title_screen_layout")
    );

    // Continue with no saves opens the load screen with empty slots.
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.title_menu_selected, 1);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.title_menu_active);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    assert!(app.title_menu_active);

    // CG/Replay placeholders are clearly diagnostic and stay on title.
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.title_menu_active);
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.title_placeholder"));
    assert!(app.title_menu_message.as_deref().unwrap_or("").contains("not available"));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.title_menu_active);
    assert!(app.title_menu_message.as_deref().unwrap_or("").contains("not available"));

    // Music entry opens existing music gallery placeholder over title; Esc closes it.
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    settle(&mut app);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    settle(&mut app);
    assert!(app.music_mode_active);
    assert!(app.title_menu_active);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    settle(&mut app);
    assert!(!app.music_mode_active);
    assert!(app.title_menu_active);

    // Config entry opens full system menu Config page; closing returns to title.
    app.present_frame().unwrap();
    let config_rect = app
        .last_title_hits
        .iter()
        .find(|hit| hit.label == "Config")
        .unwrap()
        .rect;
    click_rect(&mut app, config_rect);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Config);
    assert!(app.title_menu_active);
    assert!(!app.logic_tick());
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE)); // Config -> Main
    assert_eq!(app.system_page, SystemPage::Main);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE)); // close system -> title
    assert!(!app.system_active);
    assert!(app.title_menu_active);

    // New Game starts the normal flow (via mouse on start button).
    app.present_frame().unwrap();
    let new_game_rect = app
        .last_title_hits
        .iter()
        .find(|hit| hit.label == "New Game")
        .unwrap()
        .rect;
    click_rect(&mut app, new_game_rect);
    finish_title_wipe(&mut app);
    assert!(!app.title_menu_active);
    assert!(app.logic_tick());
    assert!(app.waiting_text);
    assert!(
        app.runtime
            .events()
            .iter()
            .any(|e| e.kind == "title_action" && e.data.get("action") == Some(&serde_json::json!("new_game")))
    );
    app.close();

    // Exit quits from title without stepping the VM.
    let mut exit_app = app_for(&dir, Some(&save_dir), true, Some("main.scr"));
    exit_app.present_frame().unwrap();
    let exit_rect = exit_app
        .last_title_hits
        .iter()
        .find(|hit| hit.label == "Exit")
        .unwrap()
        .rect;
    click_rect(&mut exit_app, exit_rect);
    assert!(exit_app.quit_requested);
    assert_eq!(exit_app.finish_reason.as_deref(), Some("quit"));
    assert_eq!(exit_app.runtime.steps, 0);
    exit_app.close();
}

#[test]
fn title_continue_loads_existing_save_and_default_cli_opens_title() {
    let tmp = TempDir::new("r10_title_continue");
    let dir = make_text_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");

    // Save a slot from a non-title run at the first text wait.
    let mut saver = app_for(&dir, Some(&save_dir), false, Some("main.scr"));
    saver.logic_tick();
    assert!(saver.waiting_text);
    assert!(saver.save_slot(1));
    let saved_steps = saver.runtime.steps;
    saver.close();

    // New title launch: Continue opens Load page on the existing slot and
    // Enter loads it, dismissing the title.
    let mut app = app_for(&dir, Some(&save_dir), true, Some("main.scr"));
    assert!(app.title_menu_active);
    assert!(app.title_menu_has_saves());
    app.present_frame().unwrap();
    let continue_rect = app
        .last_title_hits
        .iter()
        .find(|hit| hit.label == "Continue")
        .unwrap()
        .rect;
    click_rect(&mut app, continue_rect);
    assert!(app.title_menu_active);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    assert_eq!(app.system_selected_index, 0);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.system_active);
    assert!(!app.title_menu_active);
    assert!(app.waiting_text);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 42);
    assert_eq!(app.runtime.steps, saved_steps);
    assert!(
        app.runtime
            .events()
            .iter()
            .any(|e| e.kind == "title_action" && e.data.get("action") == Some(&serde_json::json!("continue")))
    );
    app.close();

    // CLI default play opens title menu and executes zero VM steps with --frames 1.
    let game_path = dir.to_str().unwrap();
    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--backend",
        "synthetic",
        "--frames",
        "1",
        "--save-dir",
        save_dir.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["system"]["title_menu_active"], true);
    assert_eq!(data["state"]["steps"], 0);
    let labels: Vec<String> = data["system"]["title_menu_options"]
        .as_array()
        .unwrap()
        .iter()
        .map(|v| v.as_str().unwrap_or("").to_string())
        .collect();
    for required in ["New Game", "Continue", "Config", "Exit"] {
        assert!(labels.iter().any(|l| l == required), "missing {required}");
    }

    // Explicit --script and --startup new preserve direct startup (no title menu).
    for extra in [["--script", "main.scr"], ["--startup", "new"]] {
        let mut args = vec![
            "play",
            game_path,
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--save-dir",
            save_dir.to_str().unwrap(),
            "--json",
        ];
        args.extend_from_slice(&extra);
        let (code, stdout, stderr) = run_native_cli(&args);
        assert_eq!(code, 0, "{stderr}");
        let data: Value = serde_json::from_str(&stdout).unwrap();
        assert_eq!(data["system"]["title_menu_active"], false, "{extra:?}");
        assert!(data["state"]["steps"].as_u64().unwrap() > 0, "{extra:?}");
    }

    // Headless run remains menu-free and executes script steps.
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        game_path,
        "--script",
        "main.scr",
        "--steps",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert!(data.get("system").is_none());
    assert!(data["run"]["steps"].as_u64().unwrap() >= 1);
}

#[test]
fn escape_and_right_click_open_full_system_menu_not_resume_quit_overlay() {
    let tmp = TempDir::new("r10_pause_menu");
    let dir = make_text_game(&tmp, "game");
    let mut app = app_for(&dir, None, false, Some("main.scr"));
    app.logic_tick();
    assert!(app.waiting_text);
    let steps = app.runtime.steps;

    // Escape opens the complete 8-entry system menu.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(app.system_active);
    assert!(!app.pause_active);
    assert_eq!(app.system_page, SystemPage::Main);
    assert_eq!(app.system_menu_options().len(), 8);
    for expected in [
        "Save", "Load", "Config", "Backlog", "Auto: OFF", "Skip: OFF", "Resume", "Quit",
    ] {
        assert!(
            app.system_menu_options().iter().any(|o| o == expected),
            "missing {expected}"
        );
    }
    assert!(!app.logic_tick());
    assert_eq!(app.runtime.steps, steps);
    app.present_frame().unwrap();
    assert_eq!(app.last_system_hits.len(), 8);
    assert!(app.last_pause_hits.is_empty());
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    assert!(app.waiting_text);

    // Default mouse preset 1 assigns right-click to window erase
    // (ウィンドウ消去), not the system menu; Escape/Tab/F10 still access it.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
    assert!(!app.system_active);
    assert!(!app.pause_active);
    assert!(app.message_window_erased);
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "click_assignment"
            && e.data.get("assignment") == Some(&serde_json::json!("window_erase"))
            && e.data.get("action") == Some(&serde_json::json!("window_erase"))));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
    // A left click restores the erased message window without advancing.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        10.0,
        10.0,
        None,
    ));
    assert!(!app.message_window_erased);
    assert!(app.waiting_text);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        10.0,
        10.0,
        None,
    ));

    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Main);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    // F10 opens the menu in a story scene and closes it again.
    app.handle_event(&InputEvent::keydown(SDLK_F10));
    assert!(app.system_active);
    app.handle_event(&InputEvent::keyup(SDLK_F10));
    app.handle_event(&InputEvent::keydown(SDLK_F10));
    assert!(!app.system_active);
    app.handle_event(&InputEvent::keyup(SDLK_F10));

    // Up/Down navigation and Config activation still work from the pause path.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Config);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert_eq!(app.system_page, SystemPage::Main);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    assert!(app.waiting_text);
    app.close();
}
