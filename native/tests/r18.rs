#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::persistence::SaveStore;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{InputEvent, SDLK_DOWN, SDLK_RETURN, Sdl, SyntheticSDL3};
use serde_json::json;

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn follow_inst(target_files_index: u32) -> Vec<u8> {
    instruction(0x1A, &concat(&[vec![0x04], u32le(target_files_index)]))
}

fn write_follow_game(root: &Path) -> PathBuf {
    let caller = build_script(
        &[
            set_inst(105, 10),
            follow_inst(1),
            set_inst(105, 20),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let callee = build_script(
        &[set_inst(6, 42), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.file_table = vec![
        FileSpec::Plain("caller.scr".into()),
        FileSpec::Plain("callee.scr".into()),
    ];
    params.archives = vec![("scr.arc".into(), "DVD-ROM".into())];
    write_game_dir(
        root,
        &params,
        &MessageBuilder::default(),
        &[
            AssetSpec::new("scr", "caller.scr", &caller),
            AssetSpec::new("scr", "callee.scr", &callee),
        ],
    );
    root.to_path_buf()
}

fn write_error_game(root: &Path) -> PathBuf {
    let script = build_script(
        &[set_inst(7, 0), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![("scr.arc".into(), "DVD-ROM".into())];
    write_game_dir(
        root,
        &params,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    root.to_path_buf()
}

fn runtime_for_follow(dir: &Path) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("caller.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn app_for(dir: &Path, script: &str) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some(script.into()),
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
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn diag_codes(app: &InteractiveApp) -> Vec<&str> {
    app.runtime.diagnostics().iter().map(|d| d.code.as_str()).collect()
}

fn reach_callee_and_save(runtime: &mut HeadlessRuntime) -> (i32, i32, i32) {
    // caller: set var5=10, follow instruction -> callee offset; callee: set var6=42.
    assert_eq!(runtime.run(2, None).unwrap().reason, "step_budget");
    assert_eq!(runtime.vm.script_index, Some(1));
    assert_eq!(runtime.vm.vars.get(7).unwrap(), 3);
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    assert_eq!(runtime.vm.vars.get(105).unwrap(), 10);
    assert_eq!(runtime.vm.vars.get(6).unwrap(), 42);
    (
        runtime.vm.vars.get(7).unwrap(),
        runtime.vm.vars.get(8).unwrap(),
        runtime.vm.vars.get(9).unwrap(),
    )
}

fn clobber_saved_vars(runtime: &mut HeadlessRuntime) {
    runtime.vm.set_variable(ScriptVariable::EndAction, 0).unwrap();
    runtime.vm.set_variable(ScriptVariable::ReturnScript, -1).unwrap();
    runtime.vm.set_variable(ScriptVariable::ReturnPosition, -1).unwrap();
    runtime.vm.vars.set(105, 999).unwrap();
    runtime.vm.vars.set(6, 888).unwrap();
}

fn assert_restored(runtime: &mut HeadlessRuntime, expected: (i32, i32, i32)) {
    assert_eq!(runtime.vm.script_index, Some(1));
    assert_eq!(runtime.vm.script_name.as_deref(), Some("callee.scr"));
    assert_eq!(runtime.vm.vars.get(105).unwrap(), 10);
    assert_eq!(runtime.vm.vars.get(6).unwrap(), 42);
    assert_eq!(runtime.vm.vars.get(7).unwrap(), expected.0);
    assert_eq!(runtime.vm.vars.get(8).unwrap(), expected.1);
    assert_eq!(runtime.vm.vars.get(9).unwrap(), expected.2);
    assert_eq!(runtime.vm.vars.get(7).unwrap(), 3);
}

fn finish_follow_run(runtime: &mut HeadlessRuntime) {
    let result = runtime.run(100, None).unwrap();
    assert_eq!(result.reason, "scene_end");
    assert!(result.error.is_none(), "unexpected resume error: {:?}", result.error);
    assert_eq!(runtime.vm.vars.get(105).unwrap(), 20);
    assert!(runtime.events().iter().any(|e| {
        e.kind == "end" && e.data.get("action") == Some(&json!("return_script"))
    }));
    assert!(!runtime.diagnostics().iter().any(|d| {
        d.code == "vm.end_action_zero"
    }));
}

/// The start button closes the title with a wipe before the new game begins.
fn finish_title_wipe(app: &mut InteractiveApp) {
    while app.title_menu_active && app.title_closing_transition_remaining > 0 {
        app.logic_tick();
    }
}

#[test]
fn followed_script_save_and_load_preserves_follow_context_and_returns_to_caller() {
    let tmp = TempDir::new("r18_follow_state");
    let dir = write_follow_game(&tmp.path.join("game"));
    let mut runtime = runtime_for_follow(&dir);
    let expected = reach_callee_and_save(&mut runtime);
    assert!(expected.1 >= 0 && expected.2 >= 0);

    let state_path = tmp.path.join("follow_state.json");
    runtime.save_state(&state_path).unwrap();
    let saved: serde_json::Value =
        serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    assert_eq!(saved["variables"][7], 3);
    assert_eq!(saved["variables"][8], expected.1);
    assert_eq!(saved["variables"][9], expected.2);

    clobber_saved_vars(&mut runtime);
    runtime.load_state(&state_path).unwrap();
    assert_restored(&mut runtime, expected);
    assert!(
        runtime
            .diagnostics()
            .iter()
            .any(|d| d.code == "runtime.state_load_direct")
    );
    assert!(!runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "runtime.state_load_via_wrapper"));
    finish_follow_run(&mut runtime);
}

#[test]
fn followed_script_slot_load_preserves_follow_context_and_returns_to_caller() {
    let tmp = TempDir::new("r18_follow_slot");
    let dir = write_follow_game(&tmp.path.join("game"));
    let save_dir = tmp.path.join("saves");
    let store = SaveStore::new(&dir, Some(&save_dir));
    let mut runtime = runtime_for_follow(&dir);
    let expected = reach_callee_and_save(&mut runtime);
    store
        .save_runtime_slot(&mut runtime, 1, None, Some(&json!({"backlog": []})))
        .unwrap();
    clobber_saved_vars(&mut runtime);
    store.load_runtime_slot(&mut runtime, 1).unwrap();
    assert_restored(&mut runtime, expected);
    finish_follow_run(&mut runtime);
}

#[test]
fn interactive_vm_error_returns_to_title_and_explicit_exit_still_exits() {
    let tmp = TempDir::new("r18_app_error");
    let dir = write_error_game(&tmp.path.join("game"));
    let mut app = app_for(&dir, "main.scr");
    assert!(app.logic_tick());
    // The box comes first; the title follows its OK.
    assert_eq!(app.open_message().map(|(id, _)| id.id()), Some("story-end"));
    assert!(!app.title_menu_active);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);
    assert!(!app.quit_requested);
    assert!(app
        .runtime
        .last_error
        .as_deref()
        .unwrap_or("")
        .contains("end instruction"));
    assert!(app
        .error
        .as_deref()
        .unwrap_or("")
        .contains("end instruction"));
    assert_eq!(app.title_menu_message, None);
    assert!(app.logs.iter().any(|line| line.contains("end instruction")));
    let codes = diag_codes(&app);
    assert!(codes.contains(&"vm.end_action_zero"));
    assert!(codes.contains(&"app.runtime_error_returns_to_title"));
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "runtime_error_to_title"));
    let steps = app.runtime.steps;
    assert!(!app.logic_tick());
    assert_eq!(app.runtime.steps, steps);
    assert!(app.title_menu_active);

    // New Game clears the retained error state and starts a fresh attempt.
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    finish_title_wipe(&mut app);
    assert!(!app.title_menu_active);
    assert!(app.error.is_none());
    assert!(app.runtime.last_error.is_none());
    // The same script errors again; interactive play returns to title again.
    assert!(app.logic_tick());
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);

    // Explicit Exit from the error-returned title menu still quits.
    for _ in 0..5 {
        app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    }
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.quit_requested);
    assert_eq!(app.finish_reason.as_deref(), Some("quit"));
    app.close();

    // Window close/quit still exits after an error return.
    let mut window_app = app_for(&dir, "main.scr");
    assert!(window_app.logic_tick());
    window_app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(window_app.title_menu_active);
    window_app.handle_event(&InputEvent::quit());
    assert!(window_app.quit_requested);
    assert_eq!(window_app.finish_reason.as_deref(), Some("quit"));
    window_app.close();
}

#[test]
fn headless_run_preserves_vm_error_results() {
    let tmp = TempDir::new("r18_headless_error");
    let dir = write_error_game(&tmp.path.join("game"));
    let mut runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let result = runtime.run(100, None).unwrap();
    assert_eq!(result.reason, "scene_end");
    assert!(result.error.as_deref().unwrap_or("").contains("end instruction"));
    assert!(runtime
        .last_error
        .as_deref()
        .unwrap_or("")
        .contains("end instruction"));
    assert!(runtime.diagnostics().iter().any(|d| d.code == "vm.end_action_zero"));
}
