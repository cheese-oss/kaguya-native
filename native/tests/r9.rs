#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{
    BacklogEntry, InteractiveApp, PlayOptions, SystemPage,
    music_overlay_layout, save_confirm_overlay_layout,
};
use kaguya_native::binary::Diagnostic;
use kaguya_native::controller::{
    ControllerScreenKind, resolve_controller_status,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_DOWN, SDLK_ESCAPE, SDLK_F1, SDLK_RETURN,
    Sdl, SyntheticSDL3,
};
use kaguya_native::ui::{
    FULLSCREEN_BASE, GALLERY_GEOMETRY, SAVE_LOAD_V57, SETTINGS_GEOMETRY_V57,
    scaled_rect,
};
use serde_json::json;

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn program(program_id: i32) -> Vec<u8> {
    instruction(0x14, &concat(&[vec![1], u16le(program_id as u16)]))
}

fn simple_params(version: (u8, u8)) -> ParamsSpec {
    let mut p = ParamsSpec::new(version);
    p.screen = (320, 240);
    p
}

fn write_game_with_files(
    root: &Path,
    params: &mut ParamsSpec,
    message: &MessageBuilder,
    files: Vec<FileSpec>,
    script: &[u8],
) {
    params.file_table = files;
    write_game_dir(
        root,
        params,
        message,
        &[AssetSpec::new("scr", "main.scr", script)],
    );
}

fn app_for(dir: &Path, build_profile: Option<&str>) -> InteractiveApp {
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

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn text_game(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path.join(name);
    let script = build_script(
        &[
            instruction(0x07, &text_payload(0, 1)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut p = simple_params((5, 7));
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Alice")];
    m.messages = vec![MessageItem::text("Line one")];
    m.commands = vec![(0, vec![0])];
    write_game_with_files(
        &dir,
        &mut p,
        &m,
        vec![FileSpec::Plain("main.scr".into())],
        &script,
    );
    dir
}

#[test]
fn controller_screen_kinds_status6_refresh_and_script_error_message() {
    for (status, kind) in [
        (6, ControllerScreenKind::InPlaceRefresh),
        (8, ControllerScreenKind::Ending),
        (9, ControllerScreenKind::Map),
        (10, ControllerScreenKind::DateChange),
        (11, ControllerScreenKind::Movie),
        (12, ControllerScreenKind::TextScreen),
        (13, ControllerScreenKind::Selection),
        (15, ControllerScreenKind::ItemAcquisition),
    ] {
        let info = resolve_controller_status(status, Some("C")).unwrap();
        assert_eq!(info.screen_kind(), kind, "status {status}");
    }
    let info16c = resolve_controller_status(16, Some("C")).unwrap();
    assert_eq!(info16c.screen_kind(), ControllerScreenKind::Page);
    let info16d = resolve_controller_status(16, Some("D")).unwrap();
    assert_eq!(info16d.screen_kind(), ControllerScreenKind::Noop);
    assert!(resolve_controller_status(16, Some("A")).is_none());
    assert!(ControllerScreenKind::Ending.is_fullscreen());
    assert!(!ControllerScreenKind::Selection.is_fullscreen());

    // Headless 0x16 during a replay ends the run; nothing after it runs.
    let tmp = TempDir::new("r9_status6");
    let dir = tmp.path.join("recall");
    let script = build_script(
        &[
            set_inst(5, 1),
            instruction(0x16, &u16le(5)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut p = simple_params((5, 7));
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    let m = MessageBuilder::default();
    write_game_dir(&dir, &p, &m, &[AssetSpec::new("scr", "main.scr", &script)]);
    let mut runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions {
            stub_status_frames: 10,
            ..RuntimeOptions::default()
        },
    )
    .unwrap();
    let result = runtime.run(100, None).unwrap();
    assert_eq!(result.reason, "scene_replay_end");
    assert_eq!(result.ticks, 0);
    assert_eq!(runtime.vm.vars.get(7).unwrap(), 0, "0x16 ends the replay");
    assert!(!runtime.events().iter().any(|e| e.kind == "controller_stub"));
}

#[test]
fn controller_fullscreen_and_placeholder_screens_input_and_resume() {
    let tmp = TempDir::new("r9_controller_app");
    // Not 14: the selection call is never passed over.
    let statuses = [0i32, 2, 3, 8, 11, 20, 23];
    // Id 23 has no page_screen data here, so it shows nothing and goes on.
    let mut instructions: Vec<Vec<u8>> = statuses.iter().map(|id| program(*id)).collect();
    instructions.push(set_inst(7, 1));
    instructions.push(instruction(0x04, b""));
    let script = build_script(&instructions, 3, Some(vec![]), &[], b"");
    let dir = tmp.path.join("screens");
    let mut p = ParamsSpec::new((5, 8));
    p.screen = (320, 240);
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    let m = MessageBuilder::default();
    write_game_dir(&dir, &p, &m, &[AssetSpec::new("scr", "main.scr", &script)]);
    let mut app = app_for(&dir, Some("C"));
    app.runtime.register_screen_hook("date change");
    app.runtime.register_screen_hook("item pickup");
    let expected = [
        (9, ControllerScreenKind::Map, "Continue"),
        (10, ControllerScreenKind::DateChange, "Continue"),
        (12, ControllerScreenKind::TextScreen, "Continue"),
        (15, ControllerScreenKind::ItemAcquisition, "Continue"),
    ];
    for (status, kind, label) in expected {
        assert!(app.logic_tick(), "status {status}");
        assert!(app.controller_screen_active, "status {status}");
        assert_eq!(app.controller_screen_status, Some(status));
        assert_eq!(app.controller_screen_kind, Some(kind));
        app.present_frame().unwrap();
        assert_eq!(app.last_controller_hits.len(), 1);
        assert_eq!(app.last_controller_hits[0].label, label, "status {status}");
        let hit_rect = app.last_controller_hits[0].rect;
        if kind.is_fullscreen() {
            assert_eq!(hit_rect, scaled_rect(FULLSCREEN_BASE, 320, 240));
            app.handle_event(&InputEvent::keydown(SDLK_RETURN));
        } else {
            let info = app.controller_screen_info.as_ref().unwrap();
            assert!(info.screen_name.is_some());
            app.handle_event(&InputEvent::mouse_button(
                true,
                SDL_BUTTON_LEFT,
                (hit_rect.x + hit_rect.width / 2) as f32,
                (hit_rect.y + hit_rect.height / 2) as f32,
                None,
            ));
        }
        assert!(!app.controller_screen_active, "dismiss status {status}");
    }
    assert!(!app.runtime.events().iter().any(|e| {
        e.kind == "controller_resume" && e.data.get("status") == Some(&json!(11))
    }));
    // Status 8 without a sequences entry must not open the debug placeholder; it
    // resumes immediately with a missing-sequence diagnostic.
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"runtime.sequence_ending_missing"));
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "sequence_complete" && e.data.get("reason") == Some(&json!("missing_sequence"))
    }));
    assert!(
        app.runtime
            .events()
            .iter()
            .any(|e| e.kind == "controller_resume" && e.data.get("status") == Some(&json!(9)))
    );
    assert_eq!(app.runtime.controller_state, 0);
    assert!(app.logic_tick());
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"page_screen.data_missing"));
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);
    assert!(!app.quit_requested);
    assert!(app.runtime.ended);
    app.close();
}

#[test]
fn system_screen_geometry_layouts_and_mouse_actions() {
    // Save/overwrite confirmation uses 556x416 frame and 208x53 buttons.
    let options = vec!["Overwrite Slot 1".to_string(), "Cancel".to_string()];
    let (frame, hits, _) =
        save_confirm_overlay_layout(1280, 720, (5, 7), &options, 0);
    assert_eq!(frame, SAVE_LOAD_V57.save_confirm);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].rect, SAVE_LOAD_V57.accept_button);
    assert_eq!(hits[1].rect, SAVE_LOAD_V57.cancel_button);
    let (scaled_frame, scaled_hits, _) =
        save_confirm_overlay_layout(320, 240, (5, 7), &options, 0);
    assert_eq!(scaled_frame, scaled_rect(frame, 320, 240));
    assert_eq!(scaled_hits[1].rect, scaled_rect(SAVE_LOAD_V57.cancel_button, 320, 240));

    // Music layout uses gallery title panel/list row size and toggle.
    let music_options: Vec<String> = (0..5).map(|i| format!("Row {i}")).collect();
    let (panel, music_hits, toggle, _) =
        music_overlay_layout(1280, 720, &music_options, 0);
    assert_eq!(panel, GALLERY_GEOMETRY.music_title_panel);
    assert_eq!(toggle, GALLERY_GEOMETRY.music_playback_toggle);
    assert_eq!(music_hits.len(), 5);
    assert_eq!((music_hits[0].rect.width, music_hits[0].rect.height), (504, 48));

    // Settings geometry remains exposed alongside system geometry.
    assert_eq!(SETTINGS_GEOMETRY_V57.backdrop, FULLSCREEN_BASE);

    // App-level: overwrite confirmation hit rects, backlog scroll buttons and music rows.
    let tmp = TempDir::new("r9_system_geom");
    let dir = text_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");
    let runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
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
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    assert!(app.waiting_text);
    // Save slot 1, then trigger overwrite confirmation.
    app.open_system_menu();
    app.handle_event(&InputEvent::keydown(SDLK_RETURN)); // Save page
    assert_eq!(app.system_page, SystemPage::Save);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN)); // empty -> confirm save
    assert_eq!(app.system_page, SystemPage::ConfirmSave);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN)); // save slot 1
    app.handle_event(&InputEvent::keydown(SDLK_RETURN)); // existing -> confirm overwrite
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    app.present_frame().unwrap();
    let accept = app
        .last_system_hits
        .iter()
        .find(|h| h.label == "Confirm")
        .unwrap()
        .rect;
    let cancel = app
        .last_system_hits
        .iter()
        .find(|h| h.label == "Cancel")
        .unwrap()
        .rect;
    assert_eq!(accept, scaled_rect(SAVE_LOAD_V57.accept_button, 320, 240));
    assert_eq!(cancel, scaled_rect(SAVE_LOAD_V57.cancel_button, 320, 240));
    // Cancel via cancel-button hit region returns to Save page.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (cancel.x + cancel.width / 2) as f32,
        (cancel.y + cancel.height / 2) as f32,
        None,
    ));
    // This generation's controls act when the button is released over them.
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        (cancel.x + cancel.width / 2) as f32,
        (cancel.y + cancel.height / 2) as f32,
        None,
    ));
    assert_eq!(app.system_page, SystemPage::Save);
    app.present_frame().unwrap();
    assert_eq!(app.last_system_options, app.system_menu_options());
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE)); // close the save screen
    app.open_system_menu();
    // Backlog screen: scroll hit regions and entry hit region exist.
    app.backlog = vec![
        BacklogEntry {
            tick: 0,
            speaker: Some("Alice".into()),
            text: "One".into(),
            signature: "0|Alice|One".into(),
        },
        BacklogEntry {
            tick: 1,
            speaker: Some("Alice".into()),
            text: "Two".into(),
            signature: "1|Alice|Two".into(),
        },
    ];
    for _ in 0..3 {
        app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    }
    app.handle_event(&InputEvent::keydown(SDLK_RETURN)); // Backlog page
    assert_eq!(app.system_page, SystemPage::Backlog);
    app.present_frame().unwrap();
    assert!(
        app.last_system_hits
            .iter()
            .any(|h| h.label == "[Scroll Up]")
    );
    assert!(
        app.last_system_hits
            .iter()
            .any(|h| h.label == "[Scroll Down]")
    );
    assert!(app.last_system_hits.iter().any(|h| h.label.contains("One")));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE)); // Backlog -> Main
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE)); // close system
    assert!(!app.system_active);

    // F1 does nothing in a story scene.
    app.handle_event(&InputEvent::keydown(SDLK_F1));
    assert!(!app.music_mode_active);
    app.close();
}

#[test]
fn status13_passthrough_does_not_pause_vm_and_preview_still_opens() {
    let tmp = TempDir::new("r9_status13");
    let dir = tmp.path.join("game");
    let script = build_script(
        &[
            program(14),
            set_inst(9, 1),
            program(14),
            set_inst(9, 2),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut p = simple_params((5, 7));
    let m = MessageBuilder::default();
    write_game_with_files(
        &dir,
        &mut p,
        &m,
        vec![FileSpec::Plain("main.scr".into())],
        &script,
    );
    let mut app = app_for(&dir, Some("A"));
    assert!(app.runtime.vm.variable(ScriptVariable::CallResult).unwrap() == 0);
    // Status 13 must not open a modal or pause the VM: the entire script
    // including both program-14 calls runs to normal scene end in one tick.
    assert!(app.logic_tick());
    assert!(!app.controller_screen_active);
    assert_eq!(app.controller_screen_status, None);
    assert_eq!(app.runtime.controller_state, 0);
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);
    assert!(!app.quit_requested);
    assert!(app.runtime.ended);
    assert_eq!(app.runtime.vm.vars.get(9).unwrap(), 2);
    assert_eq!(app.runtime.vm.variable(ScriptVariable::CallResult).unwrap(), 0);
    let passthroughs: Vec<_> = app
        .runtime
        .events()
        .iter()
        .filter(|e| e.kind == "controller_passthrough" && e.data.get("status") == Some(&json!(13)))
        .collect();
    assert_eq!(passthroughs.len(), 2);
    assert!(passthroughs
        .iter()
        .all(|e| e.data.get("skipped") == Some(&json!(true))));
    assert!(
        diag_codes(app.runtime.diagnostics())
            .contains(&"runtime.controller_status13_passthrough")
    );
    assert!(!app.runtime.events().iter().any(|e| {
        e.kind == "controller_stub" && e.data.get("status") == Some(&json!(13))
    }));
    app.close();

    // Explicit debug preview remains available for inspecting the status-13
    // diagnostic placeholder screen.
    let mut preview = app_for(&dir, Some("A"));
    preview.preview_controller_status(13).unwrap();
    assert!(preview.controller_screen_active);
    assert_eq!(preview.controller_screen_status, Some(13));
    preview.present_frame().unwrap();
    assert!(!preview.last_controller_hits.is_empty());
    preview.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!preview.controller_screen_active);
    preview.close();
}
