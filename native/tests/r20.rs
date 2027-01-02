#[path = "common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::binary::Diagnostic;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_ESCAPE, Sdl, SyntheticSDL3,
};
use serde_json::Value;

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn sequence_string(text: &str) -> Vec<u8> {
    let mut raw = Vec::new();
    for unit in text.encode_utf16() {
        raw.extend_from_slice(&unit.to_le_bytes());
    }
    let mut out = vec![raw.len() as u8];
    out.extend_from_slice(&raw);
    out
}

fn load_cmd(path: &str) -> (u8, Vec<u8>) {
    let mut payload = vec![0];
    payload.extend_from_slice(&sequence_string(path));
    (4, payload)
}

fn wait_cmd(frames: i32) -> (u8, Vec<u8>) {
    let mut payload = vec![0];
    payload.extend_from_slice(&i32le(frames));
    (2, payload)
}

fn sound_cmd(path: &str) -> (u8, Vec<u8>) {
    let mut payload = vec![0, 0];
    payload.extend_from_slice(&sequence_string(path));
    (3, payload)
}

fn transit_cmd(style: &str, frames: i32, asset: &str) -> (u8, Vec<u8>) {
    let mut payload = sequence_string(style);
    payload.extend_from_slice(&i32le(frames));
    payload.extend_from_slice(&sequence_string(asset));
    (5, payload)
}

fn solid_bmp(width: i32, height: i32, color: [u8; 4]) -> Vec<u8> {
    let rows: Vec<Vec<[u8; 4]>> = (0..height)
        .map(|_| vec![color; width as usize])
        .collect();
    build_bmp(width, height, &rows, 24, false, None, 0, b"")
}

fn ending_commands() -> Vec<(u8, Vec<u8>)> {
    vec![
        load_cmd("vrm:\\img1.bmp"),
        (7, vec![]), // present img1
        wait_cmd(2),
        load_cmd("vrm:\\img2.bmp"),
        (7, vec![]), // present img2
        transit_cmd("BLEND_BLT", 3, ""),
        wait_cmd(2),
        sound_cmd("bgm:\\BGM.ogg"),
        sound_cmd("bgm:\\MISSING.ogg"),
        (8, (0..21).collect::<Vec<u8>>()),
        (0, vec![]), // End
    ]
}

fn write_sequence_game(
    root: &Path,
    sequences: Vec<SequenceSpec>,
    script_program0_resume: bool,
) -> PathBuf {
    let mut instrs = Vec::new();
    if script_program0_resume {
        instrs.push(instruction(0x14, &concat(&[vec![1], u16le(0)])));
        instrs.push(set_inst(9, 1));
        instrs.push(set_inst(7, 1));
        instrs.push(instruction(0x04, b""));
    } else {
        instrs.push(set_inst(9, 1));
        instrs.push(set_inst(7, 1));
        instrs.push(instruction(0x04, b""));
    }
    let script = build_script(&instrs, 2, Some(vec![]), &[], b"");
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (320, 240);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
        ("bgm.arc".into(), "DVD-ROM".into()),
    ];
    params.sequences = sequences;
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &script),
        AssetSpec::new("vrm", "img1.bmp", &solid_bmp(4, 4, [255, 0, 0, 255])),
        AssetSpec::new("vrm", "img2.bmp", &solid_bmp(4, 4, [0, 255, 0, 255])),
        AssetSpec::new("bgm", "BGM.ogg", b"OggS-synthetic"),
    ];
    write_game_dir(root, &params, &MessageBuilder::default(), &assets);
    root.to_path_buf()
}

fn runtime_for(dir: &Path) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn app_for(dir: &Path) -> InteractiveApp {
    let runtime = runtime_for(dir);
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

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn pixel(frame: &kaguya_native::render::FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = (y as usize * frame.width as usize + x as usize) * 4;
    [
        frame.rgba[o],
        frame.rgba[o + 1],
        frame.rgba[o + 2],
        frame.rgba[o + 3],
    ]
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

#[test]
fn ending_sequence_loads_presents_images_and_waits_deterministically() {
    let tmp = TempDir::new("r20_sequence_frames");
    let dir = write_sequence_game(
        &tmp.path.join("game"),
        vec![SequenceSpec {
            name: "エンディング".into(),
            commands: ending_commands(),
        }],
        false,
    );
    let mut runtime = runtime_for(&dir);
    assert!(runtime.start_ending_sequence());
    assert!(runtime.ending_sequence_active());
    let state = runtime.ending_sequence.as_ref().unwrap();
    assert_eq!(state.presented_image_name.as_deref(), Some("vrm:\\img1.bmp"));
    assert_eq!(state.wait_frames, 2);
    let (frame, diags) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame, 10, 10), [255, 0, 0, 255]);
    assert!(diag_codes(&diags).contains(&"render.sequence_image_scaled"));

    // Wait 2: one frame remains and image is still img1.
    assert_eq!(runtime.advance_ending_sequence_frames(1), 1);
    assert_eq!(runtime.ending_sequence.as_ref().unwrap().wait_frames, 1);
    let (frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame, 10, 10), [255, 0, 0, 255]);

    // Second frame consumes wait and runs Load img2 + Update + Transit(3).
    assert_eq!(runtime.advance_ending_sequence_frames(1), 1);
    let state = runtime.ending_sequence.as_ref().unwrap();
    assert_eq!(state.presented_image_name.as_deref(), Some("vrm:\\img2.bmp"));
    assert_eq!(state.transition_remaining, 3);
    assert_eq!(state.transition_total, 3);
    assert_eq!(state.transition_style.as_deref(), Some("BLEND_BLT"));
    let (frame, diags) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame, 10, 10), [0, 255, 0, 255]);
    assert!(diag_codes(&diags).contains(&"render.sequence_transition_approximated"));

    // Transit countdown is deterministic (3 frames), then Wait(2) starts.
    assert_eq!(runtime.advance_ending_sequence_frames(2), 2);
    assert_eq!(runtime.ending_sequence.as_ref().unwrap().transition_remaining, 1);
    assert_eq!(runtime.advance_ending_sequence_frames(1), 1);
    let state = runtime.ending_sequence.as_ref().unwrap();
    assert_eq!(state.transition_remaining, 0);
    assert_eq!(state.wait_frames, 2);

    // Finish remaining frames; natural End completes and diagnostics record
    // Sound resolution, unresolved sound, unknown code-8 skip, and completion.
    let consumed = runtime.advance_ending_sequence_frames(100);
    assert!(consumed >= 2);
    assert!(!runtime.ending_sequence_active());
    let summary = runtime.last_ending_sequence.as_ref().unwrap();
    assert_eq!(summary["name"], "エンディング");
    assert_eq!(summary["reason"], "natural_end");
    let codes = diag_codes(runtime.diagnostics());
    assert!(codes.contains(&"runtime.sequence_sound_unsupported"));
    assert!(codes.contains(&"runtime.sequence_sound_unresolved"));
    assert!(codes.contains(&"runtime.sequence_command_unsupported"));
    assert!(codes.contains(&"runtime.sequence_transition_approximated"));
    assert!(codes.contains(&"runtime.sequence_complete"));
    assert!(runtime.events().iter().any(|e| {
        e.kind == "sequence_redraw" && e.data.get("image") == Some(&serde_json::json!("vrm:\\img2.bmp"))
    }));
    assert!(runtime.events().iter().any(|e| {
        e.kind == "sequence_command_skipped" && e.data.get("code") == Some(&serde_json::json!(8))
    }));
    assert!(runtime.events().iter().any(|e| {
        e.kind == "sequence_complete" && e.data.get("reason") == Some(&serde_json::json!("natural_end"))
    }));
}

#[test]
fn interactive_ending_sequence_skips_on_esc_and_mouse_and_resumes_script() {
    let tmp = TempDir::new("r20_sequence_skip");
    let dir = write_sequence_game(
        &tmp.path.join("game"),
        vec![SequenceSpec {
            name: "エンディング".into(),
            commands: vec![
                load_cmd("vrm:\\img1.bmp"),
                (7, vec![]),
                wait_cmd(100),
                (0, vec![]),
            ],
        }],
        true,
    );
    for (label, event) in [
        ("esc", InputEvent::keydown(SDLK_ESCAPE)),
        (
            "left",
            InputEvent::mouse_button(true, SDL_BUTTON_LEFT, 10.0, 10.0, None),
        ),
        (
            "right",
            InputEvent::mouse_button(true, SDL_BUTTON_RIGHT, 10.0, 10.0, None),
        ),
    ] {
        let mut app = app_for(&dir);
        assert!(app.logic_tick(), "{label}");
        assert!(app.runtime.ending_sequence_active(), "{label}");
        assert!(!app.controller_screen_active, "{label}");
        app.present_frame().unwrap();
        assert_eq!(pixel(app.last_frame.as_ref().unwrap(), 10, 10), [255, 0, 0, 255]);
        app.handle_event(&event);
        assert!(!app.runtime.ending_sequence_active(), "{label} skip");
        assert!(app.runtime.events().iter().any(|e| {
            e.kind == "sequence_complete"
                && e.data.get("reason") == Some(&serde_json::json!("skipped_input"))
        }));
        // Resumed script sets var9=1 and reaches normal scene-end -> title.
        app.logic_tick();
        assert_eq!(app.runtime.vm.vars.get(9).unwrap(), 1);
        assert!(app.title_menu_active, "{label}");
        assert_eq!(app.finish_reason, None);
        app.close();
    }
}

#[test]
fn ending_sequence_natural_end_resumes_script_and_headless_run_exposes_state() {
    let tmp = TempDir::new("r20_sequence_natural");
    let dir = write_sequence_game(
        &tmp.path.join("game"),
        vec![SequenceSpec {
            name: "エンディング".into(),
            commands: vec![
                load_cmd("vrm:\\img1.bmp"),
                (7, vec![]),
                wait_cmd(2),
                (0, vec![]),
            ],
        }],
        true,
    );
    let mut app = app_for(&dir);
    assert!(app.logic_tick());
    assert!(app.runtime.ending_sequence_active());
    // Advance through Wait(2) and natural End (two logic frames).
    assert!(app.logic_tick());
    assert!(app.logic_tick());
    assert!(!app.runtime.ending_sequence_active());
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "sequence_complete"
            && e.data.get("reason") == Some(&serde_json::json!("natural_end"))));
    // Script continues and reaches scene-end title return.
    assert!(app.logic_tick());
    assert_eq!(app.runtime.vm.vars.get(9).unwrap(), 1);
    assert!(app.title_menu_active);
    app.close();

    // Headless run completes the same sequence deterministically and exposes state.
    let mut runtime = runtime_for(&dir);
    let result = runtime.run(100, None).unwrap();
    assert_eq!(result.reason, "scene_end");
    assert!(result.error.is_none());
    assert_eq!(runtime.vm.vars.get(9).unwrap(), 1);
    assert!(!runtime.ending_sequence_active());
    let summary = runtime.last_ending_sequence.as_ref().unwrap();
    assert_eq!(summary["reason"], "natural_end");
    assert_eq!(summary["name"], "エンディング");
    assert!(runtime
        .events()
        .iter()
        .any(|e| e.kind == "sequence_complete"
            && e.data.get("reason") == Some(&serde_json::json!("natural_end"))));
    assert!(!runtime
        .events()
        .iter()
        .any(|e| e.kind == "controller_stub" && e.data.get("status") == Some(&serde_json::json!(8))));
}

#[test]
fn ending_sequence_fallback_missing_and_preview_still_works() {
    let tmp = TempDir::new("r20_sequence_fallback");
    // No sequences entries at all: diagnostic and immediate completion, no debug placeholder.
    let dir_empty = write_sequence_game(&tmp.path.join("empty"), vec![], true);
    let mut empty_app = app_for(&dir_empty);
    assert!(empty_app.logic_tick());
    assert!(!empty_app.controller_screen_active);
    assert!(!empty_app.runtime.ending_sequence_active());
    assert_eq!(empty_app.runtime.vm.vars.get(9).unwrap(), 1);
    assert!(diag_codes(empty_app.runtime.diagnostics()).contains(&"runtime.sequence_ending_missing"));
    assert!(empty_app.runtime.events().iter().any(|e| {
        e.kind == "sequence_complete"
            && e.data.get("reason") == Some(&serde_json::json!("missing_sequence"))
    }));
    empty_app.close();

    // Only a ロゴ sequence exists: fallback to last sequence with diagnostic.
    let dir_logo = write_sequence_game(
        &tmp.path.join("logo"),
        vec![SequenceSpec {
            name: "ロゴ".into(),
            commands: vec![(0, vec![])],
        }],
        true,
    );
    let mut runtime = runtime_for(&dir_logo);
    let started = runtime.start_ending_sequence();
    assert!(!started); // End command completed immediately
    assert!(diag_codes(runtime.diagnostics()).contains(&"runtime.sequence_ending_fallback"));
    assert!(runtime.events().iter().any(|e| {
        e.kind == "sequence_start"
            && e.data.get("name") == Some(&serde_json::json!("ロゴ"))
            && e.data.get("fallback") == Some(&serde_json::json!(true))
    }));

    // Explicit preview status 8 still opens the diagnostic controller screen.
    let dir_ending = write_sequence_game(
        &tmp.path.join("ending"),
        vec![SequenceSpec {
            name: "エンディング".into(),
            commands: vec![load_cmd("vrm:\\img1.bmp"), (7, vec![]), wait_cmd(10), (0, vec![])],
        }],
        true,
    );
    let mut preview_app = app_for(&dir_ending);
    preview_app.preview_controller_status(8).unwrap();
    assert!(preview_app.controller_screen_active);
    assert_eq!(preview_app.controller_screen_status, Some(8));
    assert!(!preview_app.runtime.ending_sequence_active());
    preview_app.present_frame().unwrap();
    assert!(!preview_app.last_controller_hits.is_empty());
    preview_app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!preview_app.controller_screen_active);
    preview_app.close();

    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        dir_ending.to_str().unwrap(),
        "--preview-controller-status",
        "8",
        "--backend",
        "synthetic",
        "--frames",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["system"]["controller_screen_active"], true);
    assert_eq!(data["system"]["controller_screen_status"], 8);
    assert_eq!(data["system"]["controller_screen_kind"], "ending");
}
