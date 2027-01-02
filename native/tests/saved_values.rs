//! The runtime values kept in state files and native save slots.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::input::{ClickAction, ClickAssignments};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use serde_json::Value;

/// Saved under "runtime".
const RUNTIME_KEYS: [&str; 27] = [
    "mouse_click_assignments",
    "skip_flags",
    "auto_flags",
    "auto_hold",
    "line_ready",
    "selection_options",
    "confirm_leave_setting",
    "post_load_value",
    "spare_value",
    "mouse_preset",
    "overlay_visible",
    "title_value_a",
    "title_value_b",
    "title_value_c",
    "selection_input_flag",
    "title_flag_a",
    "title_flag_b",
    "title_flag_c",
    "title_flag_d",
    "overlay_flag_a",
    "overlay_flag_b",
    "modal_flag_a",
    "modal_flag_b",
    "session_flag",
    "save_chosen",
    "saved_skip_flags",
    "saved_overlay_visible",
];
/// Saved at the top level.
const VM_KEYS: [&str; 6] = [
    "shared_option_bits",
    "shared_setting_value",
    "shared_skip_movies",
    "shared_skip_flags",
    "map_context",
    "skip_gate_lock",
];

/// A story that shows a picture and stops at a line of text.
fn game(root: &Path) -> PathBuf {
    let words = [0i32, 0, -1, -1, -1, -1, -1, -1, -1, 1];
    let text: Vec<u8> = words.iter().flat_map(|&word| i32le(word)).collect();
    let mut set = vec![0u8, 0];
    set.extend_from_slice(&u16le(20));
    set.extend_from_slice(&i32le(0));
    set.extend_from_slice(&i32le(41));
    let script = build_script(
        &[
            instruction(0x01, &set),
            instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![0]])),
            instruction(0x07, &text),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 10, 20, 0, b"\xff\0")]],
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("vrm:\\picture.ap2".into()),
    ];
    params.layer_group_table = vec![vec![1]];
    let picture: Rows = vec![vec![[200, 40, 40, 255]; 64]; 48];
    let mut message = MessageBuilder::default();
    message.messages = vec![MessageItem::text("Hello")];
    message.commands = vec![(0, vec![0])];
    write_game_dir(
        root,
        &params,
        &message,
        &[
            AssetSpec::new("scr", "main.scr", &script),
            AssetSpec::new("vrm", "picture.ap2", &build_ap2(0, 0, 64, 48, &picture, 32, b"")),
        ],
    );
    root.to_path_buf()
}

fn runtime(dir: &Path) -> HeadlessRuntime {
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

/// Give every saved value something a fresh start does not have.
fn change_all(runtime: &mut HeadlessRuntime) {
    let mut clicks = ClickAssignments::for_preset(4).unwrap();
    for (button, action) in (3..).zip(ClickAction::ALL) {
        clicks.set(action, button);
    }
    runtime.click_assignments = clicks;
    runtime.skip_flags = 11;
    runtime.auto_flags = 12;
    runtime.auto_hold = 13;
    runtime.line_ready = 14;
    runtime.selection_options = 15;
    runtime.confirm_leave_setting = 16;
    runtime.post_load_value = 17;
    runtime.spare_value = 18;
    runtime.mouse_preset = 4;
    runtime.overlay_visible = 19;
    runtime.title_value_a = 20;
    runtime.title_value_b = 21;
    runtime.title_value_c = 22;
    runtime.selection_input_flag = 23;
    runtime.title_flag_a = 24;
    runtime.title_flag_b = 25;
    runtime.title_flag_c = 26;
    runtime.title_flag_d = 27;
    runtime.overlay_flag_a = 28;
    runtime.overlay_flag_b = 29;
    runtime.modal_flag_a = 30;
    runtime.modal_flag_b = 31;
    runtime.session_flag = 32;
    runtime.save_chosen = 33;
    runtime.selection_menu.saved_skip_flags = 34;
    runtime.selection_menu.saved_overlay_visible = 35;
    runtime.selection_menu.save_chosen = 36;
    runtime.vm.shared_option_bits = 37;
    runtime.vm.shared_setting_value = 38;
    runtime.vm.shared_skip_movies = 39;
    runtime.vm.shared_skip_flags = 40;
    runtime.vm.map_context = 41;
    runtime.vm.skip_gate_lock = 42;
    runtime.vm.set_program_word(0, 43).unwrap();
    runtime.vm.set_program_word(5, 44).unwrap();
}

fn values(runtime: &HeadlessRuntime) -> (Vec<i32>, ClickAssignments, Vec<i32>) {
    let r = runtime;
    (
        vec![
            r.skip_flags,
            r.auto_flags,
            r.auto_hold,
            r.line_ready,
            r.selection_options,
            r.confirm_leave_setting,
            r.post_load_value,
            r.spare_value,
            i32::from(r.mouse_preset),
            r.overlay_visible,
            r.title_value_a,
            r.title_value_b,
            r.title_value_c,
            r.selection_input_flag,
            r.title_flag_a,
            r.title_flag_b,
            r.title_flag_c,
            r.title_flag_d,
            r.overlay_flag_a,
            r.overlay_flag_b,
            r.modal_flag_a,
            r.modal_flag_b,
            r.session_flag,
            r.save_chosen,
            r.selection_menu.saved_skip_flags,
            r.selection_menu.saved_overlay_visible,
            r.selection_menu.save_chosen,
            r.vm.shared_option_bits,
            r.vm.shared_setting_value,
            r.vm.shared_skip_movies,
            r.vm.shared_skip_flags,
            r.vm.map_context,
            r.vm.skip_gate_lock,
        ],
        r.click_assignments,
        r.vm.program_table.clone(),
    )
}

/// Drop the named values, as in a file that never had them.
fn remove_values(state: &mut Value) {
    for key in VM_KEYS {
        assert!(state.as_object_mut().unwrap().remove(key).is_some(), "{key}");
    }
    let runtime = state["runtime"].as_object_mut().unwrap();
    for key in RUNTIME_KEYS {
        let inside = runtime["selection_menu"].as_object_mut().unwrap();
        let nested = inside.remove(key).is_some();
        assert!(runtime.remove(key).is_some() || nested, "{key}");
    }
}

#[test]
fn all_values_survive_a_state_file() {
    let tmp = TempDir::new("saved_round_trip");
    let dir = game(&tmp.path.join("game"));
    let mut saved = runtime(&dir);
    saved.run(3, None).unwrap();
    assert!(saved.vm.current_text.is_some());
    change_all(&mut saved);
    let file = tmp.path.join("state.json");
    saved.save_state(&file).unwrap();
    let mut loaded = runtime(&dir);
    loaded.load_state(&file).unwrap();
    assert_eq!(values(&loaded), values(&saved));
}

#[test]
fn a_state_file_without_the_values_gives_those_of_a_fresh_start() {
    let tmp = TempDir::new("saved_without_state");
    let dir = game(&tmp.path.join("game"));
    let mut saved = runtime(&dir);
    saved.run(3, None).unwrap();
    assert!(saved.vm.current_text.is_some());
    change_all(&mut saved);
    let mut state = saved.snapshot();
    remove_values(&mut state);
    let fresh = values(&runtime(&dir));

    // Loaded in the middle of a session: nothing of that session stays.
    let mut loaded = runtime(&dir);
    change_all(&mut loaded);
    // The player's own settings are not part of the story's state.
    loaded.click_assignments = fresh.1;
    loaded.mouse_preset = 1;
    loaded.confirm_leave_setting = 1;
    loaded.load_state_value(&state).unwrap();
    let mut expected = fresh;
    expected.2 = saved.vm.program_table.clone();
    expected.2[0] = 43;
    assert_eq!(values(&loaded), expected);
    assert_eq!(loaded.vm.pc, saved.vm.pc);
    assert_eq!(loaded.vm.vars.snapshot(), saved.vm.vars.snapshot());
    assert_eq!(loaded.vm.current_text, saved.vm.current_text);
    assert_eq!(loaded.vm.vars.get(20).unwrap(), 41);
    assert!(loaded.last_error.is_none());
}

fn app(dir: &Path, saves: &Path) -> InteractiveApp {
    let mut app = InteractiveApp::new(
        runtime(dir),
        Sdl::new(SyntheticSDL3::new((320, 240))),
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            save_dir: Some(saves.to_string_lossy().into_owned()),
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn settle(app: &mut InteractiveApp) -> Vec<u8> {
    for _ in 0..120 {
        app.logic_tick();
    }
    app.present_frame().unwrap().rgba
}

/// The slot's file: the one that holds the saved state.
fn slot_file(saves: &Path) -> (PathBuf, Value) {
    let mut dirs = vec![saves.to_path_buf()];
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                dirs.push(path);
                continue;
            }
            let json = fs::read(&path)
                .ok()
                .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
            if let Some(json) = json.filter(|json| json["state"]["runtime"].is_object()) {
                return (path, json);
            }
        }
    }
    panic!("no slot file");
}

#[test]
fn a_slot_without_the_values_loads_quietly_with_its_text_and_picture() {
    let tmp = TempDir::new("saved_without_slot");
    let dir = game(&tmp.path.join("game"));
    let saves = tmp.path.join("save");
    let mut saver = app(&dir, &saves);
    settle(&mut saver);
    assert!(saver.runtime.vm.current_text.is_some());
    assert!(saver.save_slot(1));
    // What the complete slot shows; the line counts as read by then.
    let mut complete = app(&dir, &saves);
    assert!(complete.load_slot(1));
    let shown = settle(&mut complete);
    assert!(shown.chunks(4).any(|pixel| pixel[..3] == [200, 40, 40]));

    let (path, mut slot) = slot_file(&saves);
    remove_values(&mut slot["state"]);
    fs::write(&path, serde_json::to_vec(&slot).unwrap()).unwrap();

    let mut loader = app(&dir, &saves);
    assert!(loader.load_slot(1));
    let loaded = settle(&mut loader);
    assert!(loader.open_message().is_none());
    assert!(loader.error.is_none());
    assert!(loader.runtime.last_error.is_none());
    assert_eq!(loader.runtime.vm.pc, saver.runtime.vm.pc);
    assert_eq!(loader.runtime.vm.vars.snapshot(), saver.runtime.vm.vars.snapshot());
    assert_eq!(loader.runtime.vm.current_text, saver.runtime.vm.current_text);
    assert_eq!(loaded, shown);
    assert!(!loader.runtime.message_window_erased);
    assert_eq!(loader.runtime.skip_flags, 0);
    assert_eq!(loader.runtime.auto_flags, 0);
    assert_eq!(loader.runtime.line_ready, 1);
}
