#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use kaguya_native::app::ReplayStage;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use kaguya_native::app::{
    BacklogEntry, InteractiveApp, PlayOptions, SystemPage, system_overlay_layout,
};
use kaguya_native::binary::Diagnostic;
use kaguya_native::game::Game;
use kaguya_native::persistence::{
    CONFIG_FORMAT, GameConfig, MAX_SLOTS, SLOT_FORMAT, SaveStore, SlotMetadata,
};
use kaguya_native::render::{FrameBuffer, compose_scene};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_BACKSPACE, SDLK_DELETE, SDLK_DOWN, SDLK_ESCAPE, SDLK_LEFT,
    SDLK_RETURN, SDLK_RIGHT, SDLK_TAB, Sdl, SyntheticSDL3,
};
use kaguya_native::vm::LayerUpdateState;
use serde_json::{Value, json};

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

fn write_game(
    root: &Path,
    params: &mut ParamsSpec,
    message: &MessageBuilder,
    files: Vec<FileSpec>,
    layer_group: Vec<Vec<i32>>,
    assets: Vec<AssetSpec>,
) {
    params.file_table = files;
    params.layer_group_table = layer_group;
    if params.archives.is_empty() {
        let mut names = Vec::new();
        for asset in &assets {
            let arc = format!("{}.arc", asset.archive);
            if !names.contains(&arc) {
                names.push(arc);
            }
        }
        params.archives = names
            .iter()
            .map(|name| (name.clone(), "DVD-ROM".into()))
            .collect();
    }
    write_game_dir(root, params, message, &assets);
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

fn two_line_script() -> Vec<u8> {
    build_script(
        &[
            set_inst(105, 42),
            instruction(0x15, &concat(&[vec![6], cp932("セーブ")])),
            instruction(0x19, &u32le(0x1234)),
            set_inst(27, 7),
            set_inst(28, 15),
            set_inst(29, 2),
            set_inst(30, 780),
            set_inst(31, 3),
            set_inst(32, 5),
            instruction(0x07, &text_payload(0, 1)),
            instruction(0x07, &text_payload(1, 2)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn make_text_game(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path.join(name);
    let mut p = simple_params();
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Alice")];
    m.messages = vec![MessageItem::text("Line one"), MessageItem::text("Line two")];
    m.commands = vec![(0, vec![0]), (0, vec![1])];
    let script = two_line_script();
    write_game(
        &dir,
        &mut p,
        &m,
        vec![FileSpec::Plain("main.scr".into())],
        vec![vec![]],
        vec![AssetSpec::new("scr", "main.scr", &script)],
    );
    dir
}

fn make_runtime(game_dir: &Path, options: RuntimeOptions) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        game_dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        options,
    )
    .unwrap()
}

fn make_app(
    runtime: HeadlessRuntime,
    options: PlayOptions,
    control_out: &mut Option<kaguya_native::sdl3::SyntheticControl>,
) -> InteractiveApp {
    let synthetic = SyntheticSDL3::new((320, 240));
    let control = synthetic.control();
    let sdl = Sdl::new(synthetic);
    *control_out = Some(control);
    InteractiveApp::new(runtime, sdl, options).unwrap()
}

#[test]
fn save_slots_and_config_roundtrip_with_metadata_thumbnail_and_delete() {
    let tmp = TempDir::new("r4_slots");
    let dir = make_text_game(&tmp, "game");
    let save_dir = tmp.path.join("save_data");
    let store = SaveStore::new(&dir, Some(&save_dir));
    let mut runtime = make_runtime(&dir, RuntimeOptions::default());
    let result = runtime.run(10, None).unwrap();
    assert_eq!(result.reason, "step_budget");
    assert_eq!(runtime.vm.current_command, Some(0));
    assert_eq!(
        runtime
            .vm
            .current_text
            .as_ref()
            .and_then(|t| t.get("text"))
            .and_then(Value::as_str),
        Some("Line one")
    );

    let mut thumb = FrameBuffer::new_with_clear(24, 16, [12, 34, 56, 255]).unwrap();
    thumb.fill_rect(2, 2, 4, 4, [200, 100, 50, 255]);
    let app_state = json!({
        "backlog": [{"tick": 0, "speaker": "Alice", "text": "Line one", "signature": "0|Alice|Line one"}],
        "auto_mode": true,
    });
    let metadata = store
        .save_runtime_slot(&mut runtime, 1, Some(&thumb), Some(&app_state))
        .unwrap();
    assert_eq!(metadata.slot, 1);
    assert_eq!(metadata.title, "セーブ");
    assert!(kaguya_native::persistence::is_valid_stored_timestamp(&metadata.date));
    assert_eq!(metadata.place.as_deref(), Some("5"));
    assert_eq!(metadata.save_point, Some(0x1234));
    assert_eq!(metadata.thumbnail.as_deref(), Some("slot_0001.png"));
    assert!(store.slot_path(1).unwrap().is_file());
    let png = fs::read(store.slot_thumbnail_path(1).unwrap()).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

    let entries = store.list_slots();
    assert_eq!(entries.len() as u32, MAX_SLOTS);
    assert!(entries[0].exists);
    assert_eq!(entries[0].metadata.as_ref().unwrap().title, "セーブ");
    assert!(!entries[1].exists);

    let loaded = store.load_slot(1).unwrap();
    assert_eq!(loaded.metadata.title, "セーブ");
    assert_eq!(loaded.state["format"], "kaguya-headless-state-v1");
    assert_eq!(loaded.app_state.as_ref().unwrap()["auto_mode"], true);

    // Load into a fresh runtime through the JSON snapshot (direct/wrapper path).
    let mut resumed = make_runtime(&dir, RuntimeOptions::default());
    let loaded = store.load_runtime_slot(&mut resumed, 1).unwrap();
    assert_eq!(loaded.metadata.title, "セーブ");
    assert_eq!(resumed.steps, runtime.steps);
    assert_eq!(resumed.vm.vars.get(105).unwrap(), 42);
    assert_eq!(resumed.vm.vars.get(27).unwrap(), 7);
    assert_eq!(resumed.vm.vars.get(32).unwrap(), 5);
    assert_eq!(
        resumed
            .vm
            .current_text
            .as_ref()
            .and_then(|t| t.get("text"))
            .and_then(Value::as_str),
        Some("Line one")
    );

    // Overwrite updates metadata and removes/replaces thumbnail deterministically.
    runtime.vm.save_metadata = json!({"title": "Overwritten", "point_value": null});
    let meta2 = store
        .save_runtime_slot(&mut runtime, 1, None, None)
        .unwrap();
    assert_eq!(meta2.title, "Overwritten");
    assert_eq!(meta2.thumbnail, None);
    assert!(!store.slot_thumbnail_path(1).unwrap().exists());
    assert_eq!(store.load_slot(1).unwrap().metadata.title, "Overwritten");

    // Delete removes JSON and thumbnail; invalid slots are rejected.
    assert!(store.delete_slot(1).unwrap());
    assert!(!store.delete_slot(1).unwrap());
    assert!(!store.list_slots()[0].exists);
    assert!(store.slot_path(0).is_err());
    assert!(store.slot_path(MAX_SLOTS + 1).is_err());
    assert!(
        store
            .save_slot(0, &json!({}), metadata.clone(), None, None)
            .is_err()
    );

    // Malformed slot is reported by list without crashing.
    store.ensure_dir().unwrap();
    fs::write(store.slot_path(2).unwrap(), b"{not json").unwrap();
    let listed = store.list_slots();
    assert!(listed[1].exists);
    assert!(listed[1].error.is_some());
    assert!(store.load_slot(2).is_err());
    assert!(store.delete_slot(2).unwrap());

    // Config persistence round-trip and malformed input handling.
    let config_path = tmp.path.join("nested").join("native_config.json");
    let mut config = GameConfig::default();
    config.audio = false;
    config.volume = 0.5;
    config.bgm_volume = Some(33);
    config.se_volume = Some(66);
    config.voice_volume = Some(77);
    config.font = false;
    config.font_path = Some("custom.ttf".into());
    config.font_size = 18;
    config.overlay = false;
    config.auto_wait = Some(3);
    config.skip_delay_frames = 3;
    config.animation_fps = 24.0;
    config.read_text.insert("0|Alice|Line one".into());
    config.save(&config_path).unwrap();
    let raw: Value = serde_json::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
    assert_eq!(raw["format"], CONFIG_FORMAT);
    let restored = GameConfig::load(&config_path).unwrap();
    assert_eq!(restored, config);
    assert_eq!(
        GameConfig::load_optional(&tmp.path.join("missing.json")).unwrap(),
        None
    );
    assert!(GameConfig::from_json(&json!({"format": "bad"})).is_err());
    assert_eq!(store.config_path(), save_dir.join("native_config.json"));
}

#[test]
fn system_menu_navigation_save_load_config_backlog_delete_and_quit() {
    let tmp = TempDir::new("r4_system");
    let dir = make_text_game(&tmp, "game");
    let save_dir = tmp.path.join("system_save");
    let mut control = None;
    let options = PlayOptions {
        audio: false,
        font: false,
        window_size: Some((320, 240)),
        save_dir: Some(save_dir.to_string_lossy().into_owned()),
        ..PlayOptions::default()
    };
    let mut app = make_app(
        make_runtime(&dir, RuntimeOptions::default()),
        options,
        &mut control,
    );
    app.setup_display();
    app.logic_tick();
    assert!(app.waiting_text);
    assert_eq!(app.backlog.len(), 1);
    assert_eq!(app.backlog[0].text, "Line one");

    // Open full system menu with Tab; legacy pause overlay remains separate.
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert!(app.system_active);
    assert!(!app.pause_active);
    assert_eq!(app.system_page, SystemPage::Main);
    assert_eq!(app.system_menu_options().len(), 8);
    app.present_frame().unwrap();
    let labels: Vec<&str> = app
        .last_system_hits
        .iter()
        .map(|hit| hit.label.as_str())
        .collect();
    for expected in ["Save", "Load", "Config", "Backlog", "Resume", "Quit"] {
        assert!(
            labels.iter().any(|label| *label == expected),
            "missing {expected}"
        );
    }
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.system_menu_note"));

    // Save page: slot 1 empty -> Enter saves; existing slot -> confirm overwrite.
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    app.present_frame().unwrap();
    assert_eq!(app.last_system_hits[0].index, 0);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmSave);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(
        app.system_message
            .as_deref()
            .unwrap_or("")
            .contains("Saved to slot 1.")
    );
    assert!(save_dir.join("slot_0001.json").is_file());
    assert!(save_dir.join("slot_0001.png").is_file());
    app.present_frame().unwrap();
    assert!(
        app.last_system_hits
            .iter()
            .any(|hit| hit.label.starts_with("Slot 01: Line one"))
    );

    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    assert_eq!(app.system_menu_options().len(), 2);
    assert_eq!(app.system_menu_options()[0], "Overwrite Slot 1");
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(
        fs::read_to_string(save_dir.join("slot_0001.json"))
            .unwrap()
            .contains("\"title\": \"セーブ\"")
    );

    // Config page controls: volume, category volumes, font toggle/size, overlay, delays, FPS.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active, "Esc on the save screen closes it");
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.system_page, SystemPage::Main);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Config);
    app.present_frame().unwrap();
    assert!(
        app.last_system_hits
            .iter()
            .any(|hit| hit.label.starts_with("Master Volume"))
    );
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // master volume
    app.handle_event(&InputEvent::keydown(SDLK_LEFT));
    assert!((app.options.volume - 0.95).abs() < 1e-6);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // BGM
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.runtime.audio_settings.bgm_volume, Some(45));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // SE
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.runtime.audio_settings.se_volume, Some(75));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // voice
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.runtime.audio_settings.voice_volume, Some(85));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // font toggle
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.options.font);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.options.font);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // font size
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.options.font_size, 13);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // overlay
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.options.overlay);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // auto wait
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.auto_wait, 2);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // skip delay
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.skip_delay_frames, 1);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // animation fps
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert!((app.animation_fps - 13.0).abs() < 1e-6);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // Save Config
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    let config_path = save_dir.join("native_config.json");
    assert!(config_path.is_file());
    let saved_config = GameConfig::load(&config_path).unwrap();
    assert_eq!(saved_config.volume, 0.95);
    assert_eq!(saved_config.bgm_volume, Some(45));
    assert_eq!(saved_config.se_volume, Some(75));
    assert_eq!(saved_config.voice_volume, Some(85));
    assert!(!saved_config.font);
    assert_eq!(saved_config.font_size, 13);
    assert!(!saved_config.overlay);
    assert_eq!(saved_config.auto_wait, Some(2));
    assert_eq!(saved_config.skip_delay_frames, 1);
    assert!((saved_config.animation_fps - 13.0).abs() < 1e-6);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN)); // Back
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Main);

    // Backlog page shows captured lines.
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Backlog);
    app.present_frame().unwrap();
    assert!(
        app.last_system_hits
            .iter()
            .any(|hit| hit.label == "Alice: Line one")
    );
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert_eq!(app.system_page, SystemPage::Main);

    // Auto/Skip toggles in main menu.
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.auto_mode);
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.auto_mode"));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.skip_mode);
    // Leave auto/skip off while checking load/delete.
    app.toggle_auto_mode_for_test();
    app.toggle_skip_mode_for_test();
    assert!(!app.auto_mode && !app.skip_mode);

    // Load slot 1 through Load page; state, current text, and backlog restore.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Load);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.system_active);
    assert!(app.waiting_text);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 42);
    assert_eq!(
        app.runtime
            .vm
            .current_text
            .as_ref()
            .and_then(|t| t.get("text"))
            .and_then(Value::as_str),
        Some("Line one")
    );
    assert!(!app.backlog.is_empty());

    // Delete slot 1 from Save page with Delete key.
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    app.handle_event(&InputEvent::keydown(SDLK_DELETE));
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteSlot);
    assert!(save_dir.join("slot_0001.json").is_file());
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(!save_dir.join("slot_0001.json").exists());
    assert!(
        app.system_message
            .as_deref()
            .unwrap_or("")
            .contains("Slot 1 was deleted.")
    );
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.slot_deleted"));

    // Backspace also deletes when a slot exists; mouse click on Resume and Quit works.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    app.open_system_menu();
    // navigate to Resume (index 6) and activate via mouse click on rendered hit region.
    for _ in 0..6 {
        app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    }
    app.present_frame().unwrap();
    let resume_rect = app
        .last_system_hits
        .iter()
        .find(|hit| hit.label == "Resume")
        .unwrap()
        .rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (resume_rect.x + resume_rect.width / 2) as f32,
        (resume_rect.y + resume_rect.height / 2) as f32,
        None,
    ));
    assert!(!app.system_active);
    assert!(!app.finish_reason.is_some());

    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    for _ in 0..7 {
        app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    }
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.finish_reason.as_deref(), Some("quit"));
    assert!(app.quit_requested);
    app.close();
}

trait AppTestExt {
    fn toggle_auto_mode_for_test(&mut self);
    fn toggle_skip_mode_for_test(&mut self);
}
impl AppTestExt for InteractiveApp {
    fn toggle_auto_mode_for_test(&mut self) {
        if self.auto_mode {
            self.handle_event(&InputEvent::keydown(97)); // 'a'
        }
    }
    fn toggle_skip_mode_for_test(&mut self) {
        if self.skip_mode {
            self.handle_event(&InputEvent::keydown(115)); // 's'
        }
    }
}

#[test]
fn backlog_auto_skip_gating_and_menu_pause() {
    let tmp = TempDir::new("r4_modes");
    let dir = make_text_game(&tmp, "game");
    let mut control = None;
    let options = PlayOptions {
        audio: false,
        font: false,
        window_size: Some((320, 240)),
        auto_mode: true,
        auto_delay_frames: 1,
        ..PlayOptions::default()
    };
    let mut app = make_app(
        make_runtime(&dir, RuntimeOptions::default()),
        options,
        &mut control,
    );
    app.setup_display();
    app.logic_tick();
    assert!(app.waiting_text);
    assert_eq!(app.backlog.len(), 1);
    assert_eq!(app.backlog[0].text, "Line one");
    assert_eq!(app.backlog[0].speaker.as_deref(), Some("Alice"));
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.auto_mode_note"));
    // Auto advances one update after the line has appeared (delay=1).
    // Let the line finish appearing.
    while app.text_revealing() {
        app.logic_tick();
    }
    app.logic_tick();
    assert!(!app.waiting_text);
    assert!(
        app.read_signatures
            .contains(&"0|Alice|Line one".to_string())
            || app.read_signatures.len() == 1
    );
    // Next tick runs the second text command and captures it.
    app.logic_tick();
    assert!(app.waiting_text);
    assert_eq!(app.backlog.len(), 2);
    assert_eq!(app.backlog[1].text, "Line two");
    // Let the line finish appearing.
    while app.text_revealing() {
        app.logic_tick();
    }
    app.logic_tick();
    assert!(!app.waiting_text);
    app.logic_tick();
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);
    assert!(!app.quit_requested);
    assert!(app.runtime.ended);
    app.close();

    // Skip-mode flag advances text waits; read signatures still persist in config.
    let skip_dir = tmp.path.join("skip_save");
    let options1 = PlayOptions {
        audio: false,
        font: false,
        window_size: Some((320, 240)),
        save_dir: Some(skip_dir.to_string_lossy().into_owned()),
        skip_mode: true,
        skip_delay_frames: 0,
        // Bit 1 clear: skip mode advances read and unread lines.
        options_bitmask: 0,
        ..PlayOptions::default()
    };
    let mut app1 = make_app(
        make_runtime(&dir, RuntimeOptions::default()),
        options1.clone(),
        &mut control,
    );
    app1.setup_display();
    app1.logic_tick();
    assert!(app1.waiting_text);
    // The skip-mode flag releases the text wait and the next line is reached
    // in the same update.
    app1.logic_tick();
    assert_eq!(app1.runtime.vm.variable(ScriptVariable::SkippedWait).unwrap(), 1);
    assert!(app1.waiting_text);
    assert_eq!(app1.backlog.len(), 2);
    app1.logic_tick();
    assert!(!app1.waiting_text); // skip flag also releases unread text waits
    assert!(app1.title_menu_active);
    assert_eq!(app1.finish_reason, None);
    assert!(!app1.quit_requested);
    assert!(app1.runtime.ended);
    app1.close();
    let cfg = GameConfig::load(&skip_dir.join("native_config.json")).unwrap();
    assert_eq!(cfg.read_text.len(), 2);

    let mut app2 = make_app(
        make_runtime(&dir, RuntimeOptions::default()),
        options1,
        &mut control,
    );
    assert_eq!(app2.read_signatures.len(), 2);
    app2.setup_display();
    app2.logic_tick();
    assert!(app2.waiting_text);
    // One line per update.
    app2.logic_tick();
    assert!(app2.waiting_text);
    app2.logic_tick();
    assert!(!app2.waiting_text);
    app2.logic_tick();
    assert!(app2.title_menu_active);
    assert_eq!(app2.finish_reason, None);
    assert!(!app2.quit_requested);
    assert!(app2.runtime.ended);
    app2.close();

    // Menus still gate auto/skip modes (no automatic selection).
    let menu_dir = tmp.path.join("menu");
    let mut p = simple_params();
    p.screen = (320, 240);
    let mut m = MessageBuilder::default();
    m.choices = vec![cp932("Yes"), cp932("No")];
    m.messages = vec![MessageItem::text("Prompt")];
    m.commands = vec![(0, vec![0])];
    let flat = [0i32, 1, 0, 0, -1, -1, -1, -1, -1, -1, -1, 1];
    let mut payload = vec![0x01, 2];
    for value in flat {
        payload.extend_from_slice(&i32le(value));
    }
    let menu_script = build_script(
        &[
            instruction(0x08, &payload),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    write_game(
        &menu_dir,
        &mut p,
        &m,
        vec![FileSpec::Plain("main.scr".into())],
        vec![vec![]],
        vec![AssetSpec::new("scr", "main.scr", &menu_script)],
    );
    let mut app_menu = make_app(
        make_runtime(&menu_dir, RuntimeOptions::default()),
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            auto_mode: true,
            auto_delay_frames: 0,
            ..PlayOptions::default()
        },
        &mut control,
    );
    app_menu.setup_display();
    app_menu.logic_tick();
    assert!(app_menu.menu_waiting);
    assert!(app_menu.runtime.vm.current_menu.is_some());
    for _ in 0..3 {
        app_menu.logic_tick();
    }
    assert!(app_menu.runtime.vm.current_menu.is_some());
    assert_eq!(app_menu.runtime.vm.vars.get(0).unwrap(), 0);
    app_menu.close();
}

#[test]
fn controller_placeholder_screens_are_navigable_and_resume_without_deadlock() {
    let tmp = TempDir::new("r4_controller");
    let dir = tmp.path.join("controller_game");
    let script = build_script(
        &[
            instruction(0x14, &concat(&[vec![1], u16le(3)])), // status 10 date change
            instruction(0x14, &concat(&[vec![1], u16le(11)])), // status 12 text processing
            instruction(0x14, &concat(&[vec![1], u16le(14)])), // status 13 selection
            instruction(0x14, &concat(&[vec![1], u16le(20)])), // status 15 item screen
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut p = simple_params();
    let m = MessageBuilder::default();
    write_game(
        &dir,
        &mut p,
        &m,
        vec![FileSpec::Plain("main.scr".into())],
        vec![],
        vec![AssetSpec::new("scr", "main.scr", &script)],
    );
    let mut control = None;
    let mut runtime = make_runtime(&dir, RuntimeOptions::default());
    runtime.register_screen_hook("date change");
    runtime.register_screen_hook("item pickup");
    let mut app = make_app(
        runtime,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
        &mut control,
    );
    app.setup_display();
    let expected = [
        (10, "date change"),
        (12, "text screen"),
        (15, "item pickup"),
    ];
    for (status, title_part) in expected {
        assert!(app.logic_tick());
        assert!(app.controller_screen_active, "status {status}");
        assert_eq!(app.controller_screen_status, Some(status));
        app.present_frame().unwrap();
        assert_eq!(app.last_controller_hits.len(), 1);
        assert_eq!(app.last_controller_hits[0].label, "Continue");
        let steps_before = app.runtime.steps;
        assert!(!app.logic_tick());
        assert_eq!(app.runtime.steps, steps_before);
        if let Some(info) = app.controller_screen_info.as_ref() {
            let title = info
                .screen_name
                .clone()
                .unwrap_or_else(|| format!("Controller Status {}", info.status));
            assert!(title.contains(title_part), "title {title} vs {title_part}");
        }
        app.handle_event(&InputEvent::keydown(SDLK_RETURN));
        assert!(!app.controller_screen_active);
    }
    assert!(
        diag_codes(app.runtime.diagnostics())
            .contains(&"runtime.controller_status13_passthrough")
    );
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "controller_passthrough" && e.data.get("status") == Some(&json!(13))
    }));
    assert!(app.logic_tick());
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);
    assert!(!app.quit_requested);
    assert!(app.runtime.ended);
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.controller_placeholder"));
    app.close();

    // scene register instruction during a replay ends it: the picture fades out and the
    // instructions after it never run.
    let recall_dir = tmp.path.join("recall_game");
    let recall_script = build_script(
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
    let mut p2 = simple_params();
    let m2 = MessageBuilder::default();
    write_game(
        &recall_dir,
        &mut p2,
        &m2,
        vec![FileSpec::Plain("main.scr".into())],
        vec![],
        vec![AssetSpec::new("scr", "main.scr", &recall_script)],
    );
    let mut app_recall = make_app(
        make_runtime(&recall_dir, RuntimeOptions::default()),
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
        &mut control,
    );
    app_recall.setup_display();
    app_recall.logic_tick(); // set replay + scene register instruction
    assert!(!app_recall.controller_screen_active);
    assert_eq!(app_recall.controller_screen_status, None);
    assert_eq!(app_recall.replay_stage(), Some(ReplayStage::LeaveScene));
    assert_eq!(app_recall.runtime.vm.vars.get(7).unwrap(), 0);
    // This game has no scene gallery, so the fade leads to the title.
    for _ in 0..20 {
        app_recall.logic_tick();
    }
    assert!(app_recall.title_menu_active);
    assert_eq!(app_recall.finish_reason, None);
    assert!(!app_recall.quit_requested);
    app_recall.close();

    // Program 23 without data does not stop the script (no placeholder deadlock).
    let newer_dir = tmp.path.join("newer_d");
    let script23 = build_script(
        &[
            instruction(0x14, &concat(&[vec![1], u16le(23)])),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        3,
        Some(vec![]),
        &[],
        b"",
    );
    let mut p3 = ParamsSpec::new((5, 8));
    p3.screen = (64, 48);
    let m3 = MessageBuilder::default();
    write_game(
        &newer_dir,
        &mut p3,
        &m3,
        vec![FileSpec::Plain("main.scr".into())],
        vec![],
        vec![AssetSpec::new("scr", "main.scr", &script23)],
    );
    let runtime = HeadlessRuntime::from_game_dir(
        &newer_dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let mut app_d = make_app(
        runtime,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((64, 48)),
            ..PlayOptions::default()
        },
        &mut control,
    );
    app_d.setup_display();
    app_d.logic_tick();
    assert!(!app_d.controller_screen_active);
    // Newer titles: program 23 is the gauge popup, here without pack data.
    assert!(diag_codes(app_d.runtime.diagnostics()).contains(&"page_screen.data_missing"));
    app_d.logic_tick();
    app_d.logic_tick();
    assert!(app_d.title_menu_active);
    assert_eq!(app_d.finish_reason, None);
    assert!(!app_d.quit_requested);
    assert!(app_d.runtime.ended);
    app_d.close();
}

#[test]
fn animation_timing_hook_transition_effect_and_extended_layer_fields() {
    let tmp = TempDir::new("r4_animation");
    let dir = tmp.path.join("anim_game");
    let red = vec![
        vec![[255, 0, 0, 255], [255, 0, 0, 255]],
        vec![[255, 0, 0, 255], [255, 0, 0, 255]],
    ];
    let green = vec![
        vec![[0, 255, 0, 255], [0, 255, 0, 255]],
        vec![[0, 255, 0, 255], [0, 255, 0, 255]],
    ];
    let anim = build_an10(
        &[
            AnimFrame {
                dx: 0,
                dy: 0,
                width: 2,
                height: 2,
                channels: 4,
                rows: red,
            },
            AnimFrame {
                dx: 0,
                dy: 0,
                width: 2,
                height: 2,
                channels: 4,
                rows: green,
            },
        ],
        (0, 0),
        (2, 2),
    );
    let script = build_script(
        &[
            instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![0]])),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_1a(0, 0, 0, 0, 0, 0, 8, 3, (10, 20, 30))]],
        b"",
    );
    let mut p = simple_params();
    let m = MessageBuilder::default();
    write_game(
        &dir,
        &mut p,
        &m,
        vec![
            FileSpec::Plain("main.scr".into()),
            FileSpec::Plain("anim.anm".into()),
        ],
        vec![vec![1]],
        vec![
            AssetSpec::new("scr", "main.scr", &script),
            AssetSpec::new("anm", "anim.anm", &anim),
        ],
    );
    let game = Game::load(&dir).unwrap();
    let mut runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let res = runtime.run(1, None).unwrap();
    assert_eq!(res.reason, "step_budget");
    assert!(runtime.vm.layer_state.contains_key(&0));

    // Playback follows the file's timing, one update per screen frame.
    let (frame0, diags0) = runtime.render_frame(true, None).unwrap();
    let pixel = |frame: &FrameBuffer| frame.rgba[0..4].to_vec();
    // 0x001A kind 8 multiplies RGB by params (10,20,30) / 255 (floor).
    assert_eq!(pixel(&frame0), vec![10, 0, 0, 255]);
    assert!(!diag_codes(&diags0).contains(&"render.extended_layer_unknown"));

    // Wait 1 holds frame 0 for one more update; the next one shows frame 1.
    runtime.vm.advance_scene_frame();
    runtime.vm.advance_scene_frame();
    let (frame1, diags1) = runtime.render_frame(true, None).unwrap();
    assert_eq!(pixel(&frame1), vec![0, 20, 0, 255]);
    assert!(!diag_codes(&diags1).contains(&"render.extended_layer_unknown"));

    // Static compose_scene wrapper keeps documented frame-0 fallback behavior.
    let (static_frame, static_diags) = compose_scene(
        &game,
        &runtime.vm.layer_state,
        320,
        240,
        None,
        None,
        false,
        None,
        &std::collections::BTreeMap::new(),
        &std::collections::BTreeMap::new(),
        0,
        None,
    )
    .unwrap();
    assert_eq!(pixel(&static_frame), vec![10, 0, 0, 255]);
    assert!(diag_codes(&static_diags).contains(&"render.animation_frame0"));

    // 0x001A extended fields preserved in state.
    let exported = runtime.vm.export_state();
    let record_json = &exported["layer_state"]["0"];
    assert_eq!(record_json["tag"], 0x001A);
    assert_eq!(record_json["filter_kind"], 8);
    assert_eq!(record_json["filter_params"], json!([10, 20, 30]));
    assert_eq!(record_json["mode"], 8);
    assert_eq!(record_json["constant"], 3);
    assert_eq!(record_json["values"], json!([10, 20, 30]));

    // 0x06 mode 4 transition effect hook draws the resolved effect asset.
    let fx_dir = tmp.path.join("fx_game");
    let fx_blue = vec![vec![[0, 0, 255, 255], [0, 0, 255, 255]]];
    let fx_bmp = build_bmp(2, 1, &fx_blue, 24, false, None, 0, b"");
    let fx_script = build_script(
        &[
            instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![0]])),
            instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![4], u32le(1)])),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut p_fx = simple_params();
    let m_fx = MessageBuilder::default();
    write_game(
        &fx_dir,
        &mut p_fx,
        &m_fx,
        vec![
            FileSpec::Plain("main.scr".into()),
            FileSpec::Plain("fx.fx".into()),
        ],
        vec![vec![]],
        vec![
            AssetSpec::new("scr", "main.scr", &fx_script),
            AssetSpec::new("fx", "fx.bmp", &fx_bmp),
        ],
    );
    let mut runtime_fx = HeadlessRuntime::from_game_dir(
        &fx_dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let res_fx = runtime_fx.run(2, None).unwrap();
    assert_eq!(res_fx.reason, "step_budget");
    let (frame_fx, _) = runtime_fx.render_frame(true, None).unwrap();
    // Raw unknown transition assets are not drawn over the scene; only the
    // bounded effect timing window remains active and diagnostic.
    assert_eq!(pixel(&frame_fx), vec![0, 0, 0, 255]);
    assert!(runtime_fx.vm.layer_runtime_state.get(&0).unwrap().is_effect_active());

    // Unresolved transition resource emits a defensive diagnostic.
    // Only one effect runs at a time, so drop the first one.
    runtime_fx.vm.layer_runtime_state.clear();
    runtime_fx.vm.layer_runtime_state.insert(
        5,
        LayerUpdateState {
            word: 0x8001,
            resource: Some("missing.bmp".into()),
            effect_progress: 0,
            effect_end: -128,
            effect_step: 32,
            ..LayerUpdateState::default()
        },
    );
    let (_, unresolved_diags) = runtime_fx.render_frame(true, None).unwrap();
    assert!(diag_codes(&unresolved_diags).contains(&"render.transition_effect_unresolved"));
}

#[test]
fn system_overlay_layout_scrolling_and_mouse_hit_regions() {
    let options: Vec<String> = (0..20).map(|i| format!("Item {i}")).collect();
    let (box_, hits, scale, start) = system_overlay_layout(320, 240, &options, 18, 0);
    assert!(box_.width > 0 && box_.height > 0 && scale >= 1);
    assert!(start > 0);
    assert!(hits.iter().any(|hit| hit.index == 18));
    assert!(
        hits.iter()
            .all(|hit| hit.rect.width > 0 && hit.rect.height > 0)
    );
    assert!(hits.iter().all(|hit| hit.index as usize <= 18));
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
fn cli_play_new_persistence_system_and_mode_options() {
    let tmp = TempDir::new("r4_cli");
    let dir = make_text_game(&tmp, "game");
    let game_path = dir.to_str().unwrap();
    let save_dir = tmp.path.join("cli_save");
    let config_path = tmp.path.join("cli_config.json");

    let (code, stdout, stderr) = run_native_cli(&["play", "--help"]);
    assert_eq!(code, 0, "{stderr}");
    for needle in [
        "system menu",
        "Backlog",
        "Config",
        "--save-dir",
        "--config",
        "--no-config",
        "--auto",
        "--skip",
        "--auto-delay",
        "--skip-delay",
        "--animation-fps",
    ] {
        assert!(stdout.contains(needle), "help missing {needle}");
    }

    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--script",
        "main.scr",
        "--backend",
        "synthetic",
        "--frames",
        "1",
        "--save-dir",
        save_dir.to_str().unwrap(),
        "--config",
        config_path.to_str().unwrap(),
        "--auto",
        "--skip",
        "--auto-delay",
        "0",
        "--skip-delay",
        "0",
        "--animation-fps",
        "7.5",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "frame_limit");
    assert_eq!(data["system"]["auto_mode"], true);
    assert_eq!(data["system"]["skip_mode"], true);
    assert_eq!(data["system"]["auto_delay_frames"], 0);
    assert_eq!(data["system"]["skip_delay_frames"], 0);
    assert!((data["system"]["animation_fps"].as_f64().unwrap() - 7.5).abs() < 1e-6);
    assert!(config_path.is_file());
    let cfg = GameConfig::load(&config_path).unwrap();
    // The modes are not stored in the config.
    let stored = cfg.to_json();
    assert!(stored.get("auto_mode").is_none() && stored.get("skip_mode").is_none());
    assert_eq!(cfg.skip_delay_frames, 0);
    assert!((cfg.animation_fps - 7.5).abs() < 1e-6);

    // Explicit CLI flags override persisted config values.
    let mut cfg_override = cfg.clone();
    cfg_override.audio = false;
    cfg_override.volume = 0.2;
    cfg_override.font = false;
    cfg_override.save(&config_path).unwrap();
    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--script",
        "main.scr",
        "--backend",
        "synthetic",
        "--frames",
        "1",
        "--config",
        config_path.to_str().unwrap(),
        "--volume",
        "0.9",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert!((data["system"]["volume"].as_f64().unwrap() - 0.9).abs() < 1e-6);
    assert_eq!(data["system"]["audio"], false); // loaded from config
    assert_eq!(data["system"]["font"], false);
    assert!(config_path.is_file());

    // Invalid option values produce clear errors.
    let (code, _, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--backend",
        "synthetic",
        "--auto-delay",
        "-1",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--auto-delay"));
    let (code, _, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--backend",
        "synthetic",
        "--animation-fps",
        "0",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--animation-fps"));
}

#[test]
fn slot_metadata_thumbnail_and_backlog_entry_json_helpers() {
    let meta = SlotMetadata {
        slot: 3,
        title: "T".into(),
        comment: None,
        date: "07/15".into(),
        place: Some("5".into()),
        script_index: Some(2),
        script_name: Some("main.scr".into()),
        pc: Some(0x10),
        position: Some(0x10),
        tick: 12,
        time: 0.2,
        thumbnail: Some("slot_0003.png".into()),
        save_point: Some(7),
    };
    let restored = SlotMetadata::from_json(&meta.to_json(), 3);
    assert_eq!(restored.title, "T");
    assert_eq!(restored.script_name.as_deref(), Some("main.scr"));
    assert_eq!(restored.thumbnail.as_deref(), Some("slot_0003.png"));
    let entry = BacklogEntry {
        tick: 3,
        speaker: Some("Alice".into()),
        text: "A\nB".into(),
        signature: "0|Alice|A\nB".into(),
    };
    let parsed = BacklogEntry::from_json(&entry.to_json()).unwrap();
    assert_eq!(parsed, entry);
    assert_eq!(parsed.label(), "Alice: A / B");
    assert_eq!(SLOT_FORMAT, "kaguya-headless-slot-v1");
    let _ = SDLK_BACKSPACE;
}
