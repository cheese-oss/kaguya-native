#[path = "common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::controller::resolve_controller_status;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{InputEvent, SDLK_RETURN, Sdl, SyntheticSDL3};
use serde_json::Value;

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn simple_params() -> ParamsSpec {
    let mut p = ParamsSpec::new((5, 7));
    p.screen = (320, 240);
    p
}

fn make_game(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path.join(name);
    let script = build_script(
        &[set_inst(7, 1), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut p = simple_params();
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    let m = MessageBuilder::default();
    write_game_dir(&dir, &p, &m, &[AssetSpec::new("scr", "main.scr", &script)]);
    dir
}

fn app_for(dir: &Path, build_profile: Option<&str>, show_title_menu: bool) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: build_profile.map(|s| s.to_string()),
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
            show_title_menu,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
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

fn diag_codes(app: &InteractiveApp) -> Vec<&str> {
    app.runtime
        .diagnostics()
        .iter()
        .map(|d| d.code.as_str())
        .collect()
}

fn json_diag_codes(data: &Value) -> Vec<&str> {
    data["diagnostics"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|d| d["code"].as_str())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn preview_controller_status_help_and_invalid_values() {
    let tmp = TempDir::new("r12_help");
    let dir = make_game(&tmp, "game");
    let game_path = dir.to_str().unwrap();

    for subcommand in ["play", "run"] {
        let (code, stdout, stderr) = run_native_cli(&[subcommand, "--help"]);
        assert_eq!(code, 0, "{stderr}");
        assert!(stdout.contains("--preview-controller-status"), "{subcommand}");
        assert!(stdout.contains("6, 8..13, 15 or 16"), "{subcommand}");
        assert!(stdout.contains("debug preview"), "{subcommand}");
    }

    for bad in ["0", "5", "7", "14", "17", "999", "-1", "abc"] {
        for subcommand in ["play", "run"] {
            let mut args = vec![subcommand, game_path];
            args.extend_from_slice(&[
                "--script",
                "main.scr",
                "--preview-controller-status",
                bad,
            ]);
            if subcommand == "play" {
                args.extend_from_slice(&["--backend", "synthetic", "--frames", "1"]);
            }
            let (code, _, stderr) = run_native_cli(&args);
            assert_eq!(code, 2, "{subcommand} {bad}: {stderr}");
            assert!(
                stderr.contains("--preview-controller-status"),
                "{subcommand} {bad}: {stderr}"
            );
            assert!(
                stderr.contains("6, 8..13, 15 or 16"),
                "{subcommand} {bad}: {stderr}"
            );
        }
    }
}

#[test]
fn preview_controller_status_opens_and_dismisses_each_valid_screen() {
    let tmp = TempDir::new("r12_app");
    let dir = make_game(&tmp, "game");
    for status in [6, 8, 9, 10, 11, 12, 13, 15, 16] {
        let mut app = app_for(&dir, Some("C"), true);
        assert!(app.title_menu_active, "status {status} starts on title");
        app.preview_controller_status(status)
            .unwrap_or_else(|exc| panic!("status {status}: {exc}"));
        assert!(!app.title_menu_active, "status {status} bypasses title");
        assert!(app.controller_screen_active, "status {status}");
        assert_eq!(app.controller_screen_status, Some(status));
        let expected = resolve_controller_status(status, Some("C")).unwrap();
        assert_eq!(app.controller_screen_kind, Some(expected.screen_kind()));
        assert_eq!(app.runtime.last_controller_status, Some(status));
        if let Some(state) = expected.state {
            assert_eq!(app.runtime.controller_state, state);
        }
        assert!(!app.logic_tick(), "status {status} must gate VM while open");
        app.present_frame().unwrap();
        assert!(
            !app.last_controller_hits.is_empty(),
            "status {status} hit regions"
        );
        assert!(
            diag_codes(&app).contains(&"app.controller_preview_debug"),
            "status {status} preview diagnostic"
        );
        assert!(app.runtime.vm.events.iter().any(|e| {
            e.kind == "controller_preview"
                && e.data.get("status") == Some(&serde_json::json!(status))
                && e.data.get("debug_preview") == Some(&serde_json::json!(true))
        }));
        // Normal dismiss/input behavior resumes without deadlock.
        app.handle_event(&InputEvent::keydown(SDLK_RETURN));
        assert!(!app.controller_screen_active, "status {status} dismiss");
        let _ = app.logic_tick();
        app.close();
    }

    // Status 16 respects build profile D (no-op epilogue preview) and A (error).
    let mut app_d = app_for(&dir, Some("D"), false);
    app_d.preview_controller_status(16).unwrap();
    assert!(app_d.controller_screen_active);
    assert_eq!(
        app_d.controller_screen_kind,
        Some(kaguya_native::controller::ControllerScreenKind::Noop)
    );
    app_d.present_frame().unwrap();
    assert_eq!(app_d.last_controller_hits.len(), 1);
    app_d.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app_d.controller_screen_active);
    app_d.close();

    let mut app_a = app_for(&dir, Some("A"), false);
    assert!(app_a.preview_controller_status(16).is_err());
    assert!(!app_a.controller_screen_active);
    app_a.close();
}

#[test]
fn preview_controller_status_cli_play_and_run_paths() {
    let tmp = TempDir::new("r12_cli");
    let dir = make_game(&tmp, "game");
    let game_path = dir.to_str().unwrap();

    // Default play without --script would show the title menu, but preview
    // bypasses title gating and opens immediately; JSON exposes preview state.
    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--preview-controller-status",
        "10",
        "--backend",
        "synthetic",
        "--frames",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["system"]["title_menu_active"], false);
    assert_eq!(data["system"]["controller_screen_active"], true);
    assert_eq!(data["system"]["controller_screen_status"], 10);
    assert_eq!(data["system"]["preview_controller_status"], 10);
    assert_eq!(data["state"]["last_controller_status"], 10);
    assert!(json_diag_codes(&data).contains(&"app.controller_preview_debug"));

    // Status 16 previews follow build profile C (page) / D (noop) / A (error).
    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--preview-controller-status",
        "16",
        "--build-profile",
        "C",
        "--backend",
        "synthetic",
        "--frames",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["system"]["controller_screen_active"], true);
    assert_eq!(data["system"]["controller_screen_kind"], "page");
    assert_eq!(data["system"]["controller_screen_status"], 16);

    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--preview-controller-status",
        "16",
        "--build-profile",
        "D",
        "--backend",
        "synthetic",
        "--frames",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["system"]["controller_screen_active"], true);
    assert_eq!(data["system"]["controller_screen_kind"], "noop");
    assert_eq!(data["system"]["controller_screen_status"], 16);

    for subcommand in ["play", "run"] {
        let mut args = vec![
            subcommand,
            game_path,
            "--script",
            "main.scr",
            "--preview-controller-status",
            "16",
            "--build-profile",
            "A",
        ];
        if subcommand == "play" {
            args.extend_from_slice(&["--backend", "synthetic", "--frames", "1"]);
        } else {
            args.extend_from_slice(&["--steps", "1", "--json"]);
        }
        let (code, _, stderr) = run_native_cli(&args);
        assert_eq!(code, 2, "{subcommand}: {stderr}");
        assert!(stderr.contains("status 16"), "{subcommand}: {stderr}");
        assert!(stderr.contains("build profile"), "{subcommand}: {stderr}");
    }

    // Headless run preview emits the debug event/diagnostic immediately.
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        game_path,
        "--script",
        "main.scr",
        "--preview-controller-status",
        "12",
        "--steps",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["preview_controller_status"], 12);
    assert_eq!(data["state"]["last_controller_status"], 12);
    assert!(json_diag_codes(&data).contains(&"runtime.controller_preview_debug"));
    assert!(data["events"].as_array().unwrap().iter().any(|event| {
        event["kind"] == "controller_preview"
            && event["data"]["status"] == 12
            && event["data"]["debug_preview"] == true
    }));
}
