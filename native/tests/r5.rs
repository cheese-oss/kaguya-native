#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::audio::{
    AudioPlayer, FakeAudioBackend, value_to_decibels, decibels_to_value, user_volume_to_gain,
    volume_hundredths_db_to_gain,
};
use kaguya_native::binary::Diagnostic;
use kaguya_native::fonts::{
    TextGlyphRect,
    TextLayoutContainer, TextRenderer,
};
use kaguya_native::input::{
    BindingEntry, DEFAULT_KEY_TABLE, InputAction, InputState, KeyBindingTable, KeyboardHandler,
    MouseButton, MouseEventHandler, MouseSnapshot, SLOT_COUNT, VK_BACK, VK_CONTROL, VK_DELETE,
    VK_DOWN, VK_ESCAPE, VK_HOME, VK_INSERT, VK_LEFT, VK_NEXT, VK_PRIOR, VK_RETURN, VK_RIGHT,
    VK_SHIFT, VK_SPACE, VK_TAB, VK_UP, action_for_slot, action_usage_note, keycode_for_slot,
    sdl_keycode_to_vk, slot_for_keycode,
};
use kaguya_native::persistence::{
    LEGACY_AUTO_SLOT_PATTERN, LEGACY_NORMAL_SLOT_INDEX_GUARD, LEGACY_NORMAL_SLOT_PATTERN,
    LEGACY_QUICK_SLOT_PATTERN, LEGACY_TIMESTAMP_FORMAT, SaveStore, SlotFamily,
    format_legacy_timestamp, legacy_normal_slot_base_prefix, legacy_pattern_summary,
    metadata_from_runtime,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_DELETE, SDLK_DOWN, SDLK_ESCAPE, SDLK_F1,
    SDLK_F2, SDLK_F6, SDLK_LCTRL, SDLK_PAGEDOWN, SDLK_PAGEUP, SDLK_RETURN, SDLK_SPACE,
    SDLK_TAB, SDLK_UP, Sdl, SyntheticSDL3,
};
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

fn text_game(tmp: &TempDir, name: &str) -> PathBuf {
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

fn make_runtime(dir: &Path) -> HeadlessRuntime {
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

fn make_app(dir: &Path, options: PlayOptions) -> InteractiveApp {
    let runtime = make_runtime(dir);
    let synthetic = SyntheticSDL3::new((320, 240));
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(runtime, sdl, options).unwrap();
    app.setup_display();
    app
}

#[test]
fn input_key_table_keyboard_and_edge_hold_semantics() {
    assert_eq!(DEFAULT_KEY_TABLE.len(), SLOT_COUNT);
    assert_eq!(SLOT_COUNT, 51);
    let expected = [
        (0, VK_ESCAPE),
        (1, VK_UP),
        (2, VK_DOWN),
        (3, VK_LEFT),
        (4, VK_RIGHT),
        (5, VK_RETURN),
        (6, VK_CONTROL),
        (7, VK_BACK),
        (8, VK_DELETE),
        (9, VK_PRIOR),
        (10, VK_NEXT),
        (11, VK_TAB),
        (12, VK_INSERT),
        (13, VK_SHIFT),
        (26, VK_SPACE),
        (27, VK_HOME),
        (28, 0x30),
        (37, 0x39),
        (38, 0x60),
        (47, 0x69),
        (48, 0x49),
        (49, 0x4E),
        (50, 0x59),
    ];
    for (slot, vk) in expected {
        assert_eq!(keycode_for_slot(slot), Some(vk), "slot {slot}");
        assert_eq!(slot_for_keycode(vk), Some(slot), "vk {vk:#x}");
    }
    for index in 0..12 {
        assert_eq!(keycode_for_slot(14 + index), Some(0x70 + index));
    }
    for index in 0..10 {
        assert_eq!(keycode_for_slot(28 + index as u8), Some(0x30 + index as u8));
        assert_eq!(keycode_for_slot(38 + index as u8), Some(0x60 + index as u8));
    }
    assert_eq!(action_for_slot(0), InputAction::CancelBack);
    assert_eq!(action_for_slot(1), InputAction::Up);
    assert_eq!(action_for_slot(2), InputAction::Down);
    assert_eq!(action_for_slot(3), InputAction::Left);
    assert_eq!(action_for_slot(4), InputAction::Right);
    assert_eq!(action_for_slot(5), InputAction::Confirm);
    assert_eq!(action_for_slot(6), InputAction::CtrlSkip);
    assert_eq!(action_for_slot(7), InputAction::Backlog);
    assert_eq!(action_for_slot(8), InputAction::Delete);
    assert_eq!(action_for_slot(9), InputAction::PageUp);
    assert_eq!(action_for_slot(10), InputAction::PageDown);
    assert_eq!(action_for_slot(11), InputAction::TabToggle);
    assert_eq!(action_for_slot(14), InputAction::MusicButton(0));
    assert_eq!(action_for_slot(17), InputAction::MusicButton(3));
    assert_eq!(action_for_slot(18), InputAction::CgPageF5);
    assert_eq!(action_for_slot(19), InputAction::CgPageF6);
    assert_eq!(action_for_slot(26), InputAction::SpaceFallback);
    assert_eq!(action_for_slot(30), InputAction::Unbound);
    assert!(action_usage_note(26).contains("advances"));

    // Keyboard handler: keydown/keyup, focus reset, Ctrl suppression and ignored context.
    let mut keyboard = KeyboardHandler::new();
    assert!(!keyboard.handle_keydown(VK_RETURN, false, true));
    assert_eq!(keyboard.query(VK_RETURN), 0);
    assert!(keyboard.handle_keydown(VK_RETURN, false, false));
    assert_eq!(keyboard.query(VK_RETURN), 1);
    keyboard.handle_keyup(VK_RETURN);
    assert_eq!(keyboard.query(VK_RETURN), 0);

    assert!(keyboard.handle_keydown(VK_CONTROL, false, false));
    assert!(keyboard.ctrl_down());
    assert!(!keyboard.handle_keydown(VK_RETURN, true, false));
    assert_eq!(keyboard.query(VK_RETURN), 0);
    assert!(!keyboard.handle_keydown(VK_ESCAPE, false, false));
    assert_eq!(keyboard.query(VK_ESCAPE), 0);
    keyboard.handle_keyup(VK_CONTROL);
    assert!(!keyboard.ctrl_down());
    assert!(keyboard.handle_keydown(VK_ESCAPE, false, false));
    assert_eq!(keyboard.query(VK_ESCAPE), 1);
    keyboard.handle_killfocus();
    assert_eq!(keyboard.query(VK_ESCAPE), 0);
    keyboard.handle_syskeyup();
    assert_eq!(keyboard.states, [0u8; 256]);

    // Binding poller: held and one-poll rising edge.
    let mut table = KeyBindingTable::new();
    assert_eq!(table.slots.len(), 51);
    assert!(!table.held(5));
    assert!(!table.edge(5));
    keyboard.handle_keydown(VK_RETURN, false, false);
    table.poll(&keyboard);
    assert!(table.held(5));
    assert!(table.edge(5));
    table.poll(&keyboard);
    assert!(table.held(5));
    assert!(!table.edge(5), "edge lasts exactly one poll");
    keyboard.handle_keyup(VK_RETURN);
    table.poll(&keyboard);
    assert!(!table.held(5));
    assert!(!table.edge(5));
    keyboard.handle_keydown(VK_RETURN, false, false);
    table.poll(&keyboard);
    assert!(table.edge(5));
    // Ctrl held suppresses other key states, but Ctrl slot itself stays held.
    keyboard.handle_keydown(VK_CONTROL, false, false);
    assert!(!keyboard.handle_keydown(VK_UP, false, false));
    table.poll(&keyboard);
    assert!(table.held(6));
    assert!(!table.held(1));
    assert!(!table.edge(1));
    assert!(table.edge(6));
    table.poll(&keyboard);
    assert!(table.held(6));
    assert!(!table.edge(6));

    let entry = BindingEntry::new(VK_RETURN);
    assert_eq!(
        (entry.keycode, entry.state_a, entry.state_b),
        (VK_RETURN, 0, 0)
    );
    assert_eq!(entry.current(0), 0);
    assert_eq!(entry.previous(0), 0);

    // SDL3 keycode mapping to virtual-key codes.
    assert_eq!(sdl_keycode_to_vk(SDLK_RETURN), Some(VK_RETURN));
    assert_eq!(sdl_keycode_to_vk(SDLK_ESCAPE), Some(VK_ESCAPE));
    assert_eq!(sdl_keycode_to_vk(SDLK_UP), Some(VK_UP));
    assert_eq!(sdl_keycode_to_vk(SDLK_DOWN), Some(VK_DOWN));
    assert_eq!(sdl_keycode_to_vk(SDLK_F1), Some(0x70));
    assert_eq!(sdl_keycode_to_vk(SDLK_F6), Some(0x75));
    assert_eq!(sdl_keycode_to_vk(SDLK_LCTRL), Some(VK_CONTROL));
    assert_eq!(sdl_keycode_to_vk(SDLK_PAGEUP), Some(VK_PRIOR));
    assert_eq!(sdl_keycode_to_vk(SDLK_PAGEDOWN), Some(VK_NEXT));
    assert_eq!(sdl_keycode_to_vk(SDLK_DELETE), Some(VK_DELETE));
}

#[test]
fn mouse_handler_snapshot_wheel_and_click_predicates() {
    let mut event = MouseEventHandler::new();
    event.handle_button(MouseButton::Left, true);
    assert_eq!(event.held, [true, false, false]);
    assert_eq!(event.press, [true, false, false]);
    event.handle_button(MouseButton::Left, false);
    assert_eq!(event.held, [false, false, false]);
    assert_eq!(event.press, [true, false, false]);
    event.handle_sdl_button(3, true); // SDL right = 3
    assert_eq!(event.held, [false, true, false]);
    assert_eq!(event.press, [true, true, false]);
    event.handle_sdl_button(2, true); // SDL middle = 2
    assert_eq!(event.held, [false, true, true]);
    assert_eq!(event.press, [true, true, true]);

    // Mouse move: middle copies the right-button bit.
    event.handle_move(0);
    assert_eq!(event.held, [false, false, false]);
    event.handle_move(1);
    assert_eq!(event.held, [true, false, false]);
    event.handle_move(2);
    assert_eq!(event.held, [false, true, true]);
    event.handle_move(3);
    assert_eq!(event.held, [true, true, true]);

    // Wheel accumulation with 120-unit steps and signed remainder.
    let mut wheel = MouseEventHandler::new();
    wheel.handle_wheel(60);
    assert_eq!((wheel.wheel_steps, wheel.wheel_accum), (0, 60));
    wheel.handle_wheel(60);
    assert_eq!((wheel.wheel_steps, wheel.wheel_accum), (1, 0));
    wheel.handle_wheel(-240);
    assert_eq!((wheel.wheel_steps, wheel.wheel_accum), (-1, 0));
    wheel.handle_wheel(-100);
    wheel.handle_wheel(-50);
    assert_eq!((wheel.wheel_steps, wheel.wheel_accum), (-2, -30));
    wheel.handle_wheel(150);
    assert_eq!((wheel.wheel_steps, wheel.wheel_accum), (-1, 0));
    let _ = InputAction::Unbound;

    // Snapshot copier: lock/second countdowns, held/prev/edges, cursor, wheel,
    // and clearing of event edges + wheel accumulator after snapshot.
    let mut snapshot = MouseSnapshot::new();
    let mut event = MouseEventHandler::new();
    event.handle_wheel(120); // wheel_steps=1
    event.handle_button(MouseButton::Left, true);
    snapshot.update(&mut event, 10, 20);
    assert_eq!(snapshot.prev_held, [false, false, false]);
    assert_eq!(snapshot.held, [true, false, false]);
    assert_eq!(snapshot.press_edges, [true, false, false]);
    assert_eq!((snapshot.cursor_x, snapshot.cursor_y), (10, 20));
    assert!(snapshot.cursor_changed);
    assert_eq!(snapshot.wheel_step, 1);
    assert_eq!(event.press, [false, false, false]);
    assert_eq!(event.wheel_accum, 0);
    assert!(snapshot.left_click());
    assert!(!snapshot.right_click());
    assert!(snapshot.press_flag(2)); // mode 2 = left
    assert!(!snapshot.press_flag(1));
    assert!(!snapshot.press_flag(3));
    assert!(!snapshot.press_flag(9));

    // Next update while held: no second rising edge (edge flags clear after snapshot).
    snapshot.update(&mut event, 10, 20);
    assert_eq!(snapshot.prev_held, [true, false, false]);
    assert!(!snapshot.cursor_changed);
    assert!(!snapshot.left_click());
    assert!(!snapshot.press_edges[0]);

    // Release and press right: right edge predicate + keyboard query mode 1.
    event.handle_button(MouseButton::Left, false);
    snapshot.update(&mut event, 10, 20);
    event.handle_button(MouseButton::Right, true);
    snapshot.update(&mut event, 10, 20);
    assert!(snapshot.right_click());
    assert!(snapshot.press_flag(1));
    assert_eq!(snapshot.prev_held[1], false);
    assert!(snapshot.held[1]);
    event.handle_button(MouseButton::Right, false);
    snapshot.update(&mut event, 10, 20);
    assert!(!snapshot.right_click());

    // Lock counter suppresses click edges while nonzero and counts down per update.
    snapshot.set_lock(5);
    event.handle_button(MouseButton::Left, true);
    snapshot.update(&mut event, 10, 20);
    assert_eq!(snapshot.lock_counter, 4);
    assert!(!snapshot.left_click());
    for _ in 0..4 {
        event.handle_button(MouseButton::Left, false);
        snapshot.update(&mut event, 10, 20);
    }
    assert_eq!(snapshot.lock_counter, 0);
    event.handle_button(MouseButton::Left, true);
    snapshot.update(&mut event, 10, 20);
    assert!(snapshot.left_click());

    // InputState keyboard queries and wait-skip predicate.
    let mut input = InputState::new();
    input.keydown(VK_RETURN, false, false);
    input.poll();
    assert!(input.enter_edge());
    assert!(input.keyboard_query_edge(1));
    input.keyup(VK_RETURN);
    input.poll();
    assert!(!input.enter_edge());
    input.keydown(VK_ESCAPE, false, false);
    input.poll();
    assert!(input.esc_edge());
    assert!(input.keyboard_query_edge(2));
    input.keyup(VK_ESCAPE);
    input.poll();
    input.keydown(VK_DELETE, false, false);
    input.poll();
    assert!(input.delete_edge());
    assert!(input.keyboard_query_edge(3));
    assert!(
        input.wait_skip_pressed(0x02),
        "the skip flag causes early wait release"
    );
    assert_eq!(input.wait_skip_source(0x02), Some("skip_flag"));
    assert!(!input.wait_skip_pressed(0x00));
    input.keyup(VK_DELETE);
    input.poll();
    input.handle_mouse_button(MouseButton::Left, true);
    input.update_mouse_snapshot();
    assert!(input.left_click());
    assert!(input.wait_skip_pressed(0));
}

#[test]
fn app_input_actions_wait_skip_clicks_and_music_cg_screens() {
    let tmp = TempDir::new("r5_input_app");
    let text_dir = text_game(&tmp, "text");
    let options = PlayOptions {
        audio: false,
        font: false,
        window_size: Some((320, 240)),
        ..PlayOptions::default()
    };
    let mut app = make_app(&text_dir, options.clone());
    app.logic_tick();
    assert!(app.waiting_text);
    // Let the line finish appearing.
    while app.text_revealing() {
        app.logic_tick();
    }
    // Space is only a documented fallback and emits a diagnostic.
    app.handle_event(&InputEvent::keydown(SDLK_SPACE));
    assert!(!app.waiting_text);
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"input.space_note"));
    app.logic_tick();
    assert!(app.waiting_text);
    // Ctrl held skips text wait (slot 6).
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    assert!(app.input.held(6));
    // Ctrl suppresses other key state writes.
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.input.held(5));
    // The first update completes the reveal; the next one leaves the line and
    // runs on in the same update.
    let steps_before = app.runtime.steps;
    app.logic_tick();
    assert!(app.waiting_text);
    assert_eq!(app.runtime.steps, steps_before);
    app.logic_tick();
    assert!(!app.waiting_text);
    app.handle_event(&InputEvent::keyup(SDLK_LCTRL));
    app.logic_tick();
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);
    assert!(!app.quit_requested);
    assert!(app.runtime.ended);
    app.close();

    // Timed wait skip: Enter edge, Ctrl held, mouse click edges or the
    // skip flag release the wait early and set skipped_wait.
    let wait_dir = tmp.path.join("wait_game");
    let wait_script = build_script(
        &[
            instruction(0x05, &concat(&[vec![0], u16le(60)])),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut p = simple_params();
    let mut m = MessageBuilder::default();
    m.messages = vec![MessageItem::text("x")];
    write_game(
        &wait_dir,
        &mut p,
        &m,
        vec![FileSpec::Plain("main.scr".into())],
        vec![],
        vec![AssetSpec::new("scr", "main.scr", &wait_script)],
    );
    let mut app_wait = make_app(&wait_dir, options.clone());
    app_wait.logic_tick(); // executes wait status 7 -> wait_frames=60
    assert_eq!(app_wait.runtime.wait_frames, 60);
    app_wait.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app_wait.input.enter_edge());
    app_wait.logic_tick();
    assert!(app_wait.title_menu_active);
    assert_eq!(app_wait.finish_reason, None);
    assert!(!app_wait.quit_requested);
    assert!(app_wait.runtime.ended);
    assert_eq!(app_wait.runtime.vm.variable(ScriptVariable::SkippedWait).unwrap(), 1);
    app_wait.close();

    let mut app_wait2 = make_app(&wait_dir, options.clone());
    app_wait2.logic_tick();
    app_wait2.runtime.skip_flags = 0x02;
    app_wait2.logic_tick();
    assert!(app_wait2.title_menu_active);
    assert_eq!(app_wait2.finish_reason, None);
    assert!(!app_wait2.quit_requested);
    assert!(app_wait2.runtime.ended);
    assert_eq!(
        app_wait2.runtime.vm.variable(ScriptVariable::SkippedWait).unwrap(),
        1
    );
    app_wait2.close();

    let mut app_wait3 = make_app(&wait_dir, options.clone());
    app_wait3.logic_tick();
    app_wait3.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
    app_wait3.logic_tick();
    assert!(app_wait3.title_menu_active);
    assert_eq!(app_wait3.finish_reason, None);
    assert!(!app_wait3.quit_requested);
    assert!(app_wait3.runtime.ended);
    assert_eq!(
        app_wait3.runtime.vm.variable(ScriptVariable::SkippedWait).unwrap(),
        1
    );
    app_wait3.close();

    // Click assignments drive mouse press actions.
    let mut app_r5 = make_app(&text_dir, options.clone());
    app_r5.logic_tick();
    assert!(app_r5.waiting_text);
    app_r5.runtime.click_assignments.load = 2; // left -> load screen
    app_r5.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        50.0,
        50.0,
        None,
    ));
    assert!(app_r5.system_active);
    assert_eq!(app_r5.system_page, SystemPage::Load);
    assert!(
        app_r5
            .runtime
            .events()
            .iter()
            .any(|e| e.kind == "click_assignment" && e.data.get("assignment") == Some(&json!("load")))
    );
    assert!(
        diag_codes(app_r5.runtime.diagnostics()).contains(&"input.click_presets")
    );
    app_r5.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        50.0,
        50.0,
        None,
    ));
    app_r5.handle_event(&InputEvent::keydown(SDLK_ESCAPE)); // close the load screen
    assert!(!app_r5.system_active);
    app_r5.runtime.click_assignments = Default::default();
    app_r5.runtime.click_assignments.auto = 1; // right -> toggle auto
    app_r5.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        50.0,
        50.0,
        None,
    ));
    assert_eq!(app_r5.runtime.auto_flags & 2, 2);
    assert!(!app_r5.pause_active);
    assert!(
        app_r5
            .runtime
            .events()
            .iter()
            .any(|e| e.kind == "click_assignment" && e.data.get("assignment") == Some(&json!("auto")))
    );
    assert!(diag_codes(app_r5.runtime.diagnostics()).contains(&"input.click_assignment"));
    app_r5.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_RIGHT,
        50.0,
        50.0,
        None,
    ));
    app_r5.runtime.click_assignments = Default::default();
    app_r5.runtime.click_assignments.skip = 2; // left -> set skip
    app_r5.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        50.0,
        50.0,
        None,
    ));
    assert_eq!(app_r5.runtime.skip_flags & 2, 2);
    assert_eq!(app_r5.runtime.vm.shared_skip_flags & 2, 2);
    app_r5.runtime.click_assignments.save = 2; // save screen
    app_r5.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        50.0,
        50.0,
        None,
    ));
    app_r5.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        50.0,
        50.0,
        None,
    ));
    assert_eq!(app_r5.system_page, SystemPage::Save);
    app_r5.runtime.click_assignments = Default::default();
    app_r5.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        50.0,
        50.0,
        None,
    ));
    app_r5.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app_r5.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app_r5.close();

    // F1 does nothing in a story scene; PgUp/PgDn paging and Backspace diag.
    let mut app_keys = make_app(&text_dir, options.clone());
    app_keys.logic_tick();
    app_keys.handle_event(&InputEvent::keydown(SDLK_F1));
    assert!(!app_keys.music_mode_active);
    app_keys.handle_event(&InputEvent::keyup(SDLK_F1));
    app_keys.handle_event(&InputEvent::keydown(SDLK_F2));
    assert!(!app_keys.music_mode_active);
    app_keys.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert!(app_keys.system_active);
    app_keys.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    app_keys.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
    for slot in [10u64, 9] {
        assert!(
            app_keys
                .runtime
                .events()
                .iter()
                .filter(|e| e.kind == "input_action")
                .any(|e| e.data.get("slot") == Some(&json!(slot)))
        );
    }
    // A second page needs a save on it.
    assert!(app_keys.save_slot(1));
    assert!(app_keys.save_slot(7));
    app_keys.handle_event(&InputEvent::keydown(SDLK_RETURN)); // open Save page
    assert_eq!(app_keys.system_page, SystemPage::Save);
    let page1 = app_keys.system_menu_options();
    app_keys.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    let page2 = app_keys.system_menu_options();
    assert!(page1[0].contains("Slot 01"));
    assert!(page2[0].contains("Slot 07"));
    assert_eq!(app_keys.save_load_page.page(), 1);
    app_keys.handle_event(&InputEvent::keydown(SDLK_ESCAPE)); // close the save screen
    assert!(!app_keys.system_active);
    app_keys.handle_event(&InputEvent::keydown(SDLK_TAB));
    app_keys.handle_event(&InputEvent::keydown(SDLK_RETURN)); // Save page
    app_keys.handle_event(&InputEvent::keydown(0x08)); // SDL backspace keycode 0x08
    assert!(
        diag_codes(app_keys.runtime.diagnostics()).contains(&"input.backspace_note")
    );
    app_keys.close();
}

#[test]
fn sound_volume_formulas_and_bank_active_predicate() {
    assert_eq!(value_to_decibels(100, 0), -10000);
    assert_eq!(value_to_decibels(100, 100), 0);
    assert_eq!(value_to_decibels(100, 50), -2000);
    assert_eq!(value_to_decibels(100, 25), -3000);
    assert_eq!(value_to_decibels(100, 75), -1000);
    assert_eq!(value_to_decibels(100, 1), -3960);
    assert_eq!(value_to_decibels(100, -5), -10000);
    assert_eq!(value_to_decibels(0, 1), -10000);

    assert_eq!(decibels_to_value(100, -10000), 0);
    assert_eq!(decibels_to_value(100, -10001), 0);
    assert_eq!(decibels_to_value(100, 0), 100);
    assert_eq!(decibels_to_value(100, -2000), 50);
    assert_eq!(decibels_to_value(100, -1000), 25);
    assert_eq!(decibels_to_value(100, -40), 1);

    assert_eq!(volume_hundredths_db_to_gain(-10000), 0.0);
    assert!((volume_hundredths_db_to_gain(0) - 1.0).abs() < 1e-6);
    assert!((volume_hundredths_db_to_gain(-2000) - 0.1).abs() < 1e-5);
    assert!((volume_hundredths_db_to_gain(-6000) - 0.001).abs() < 1e-5);
    assert_eq!(user_volume_to_gain(100, 0), 0.0);
    assert!((user_volume_to_gain(100, 100) - 1.0).abs() < 1e-6);
    assert!((user_volume_to_gain(100, 40) - 0.0630957).abs() < 1e-4);

    // Mixer applies category gain from the dB conversion.
    let backend = FakeAudioBackend::new(true, false);
    let handle = backend.handle.clone();
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8000, 2, 1.0).unwrap();
    player.open();
    let unit = kaguya_native::audio::PcmClip::new(vec![1000, 1000], 1, 8000, None).unwrap();
    player.put_index_clip(1, unit.clone());
    player.put_index_clip(2, unit);
    player.set_audio_settings(kaguya_native::audio::AudioSettings {
        bgm_volume: Some(40),
        se_volume: Some(70),
        voice_volume: Some(0),
        from_settings: true,
        ..kaguya_native::audio::AudioSettings::default()
    });
    assert!(!player.any_sound_playing());
    assert!((player.category_volume("bgm") - user_volume_to_gain(100, 40)).abs() < 1e-6);
    assert_eq!(player.category_volume("voice"), 0.0);

    let data = json!({"command": "bgm", "action": "play", "file_index": 1, "source": "test"});
    player.handle_audio_event(data.as_object().unwrap(), None);
    // The voice check covers ONLY one-shot voice-bank playback; looped BGM/first-bank
    // sounds do not count as playing.
    assert!(!player.any_sound_playing());
    let pcm = player.update(Some(1));
    let expected_bgm = (1000.0 * user_volume_to_gain(100, 40)).round_ties_even() as i16;
    assert_eq!(i16::from_le_bytes([pcm[0], pcm[1]]), expected_bgm);
    player.put_index_clip(
        3,
        kaguya_native::audio::PcmClip::new(vec![1000, 1000], 1, 8000, None).unwrap(),
    );
    let se = json!({"command": "se", "action": "play", "bank": "first", "slot": 0, "channel": 0, "file_index": 3, "name": "se.ogg"});
    player.handle_audio_event(se.as_object().unwrap(), None);
    assert!(!player.any_sound_playing());
    assert!(player
        .diagnostics
        .iter()
        .all(|d| d.code != "audio.loop_criterion_unknown"
            && d.code != "audio.active_any_flag"));
    player.put_voice_clip(
        "v.ogg",
        kaguya_native::audio::PcmClip::new(vec![1000, 1000], 1, 8000, None).unwrap(),
    );
    player.handle_voice_event(
        json!({"file": "v.ogg", "source": "test"})
            .as_object()
            .unwrap(),
        None,
    );
    assert!(player.any_sound_playing());
    assert!(!handle.borrow().chunks.is_empty());
    player.close();
}

#[test]
fn text_layout_container_structure_and_font_layout() {
    // Synthetic layout container: glyph count and bounds.
    let mut container = TextLayoutContainer::new(10, 20);
    assert_eq!(container.text_length(), 0);
    assert_eq!(container.draw_rect(), None);
    container.push_glyph(TextGlyphRect::new(1, 2, 11, 22));
    container.push_glyph(TextGlyphRect::new(5, -3, 8, 4));
    assert_eq!(container.text_length(), 2);
    let rect = container.draw_rect().unwrap();
    assert_eq!(
        (rect.left, rect.top, rect.right, rect.bottom),
        (11, 17, 21, 42)
    );
    assert_eq!((rect.width(), rect.height()), (10, 25));
    assert!(!rect.is_empty());

    // Real font layout from the bundled test font.
    let font_path = fixture_font("LiberationSans-Regular.ttf");
    let mut renderer = TextRenderer::load(&font_path, 16, None).unwrap();
    let layout = renderer.layout("AB", 10, 20, 1.0, None, false);
    assert_eq!(layout.text_length(), 2);
    assert_eq!((layout.base_x, layout.base_y), (10, 20));
    let rect_ab = layout.draw_rect().unwrap();
    assert!(rect_ab.width() > 0 && rect_ab.height() > 0);
    assert!(rect_ab.left >= 10 && rect_ab.top >= 20);
    assert!(layout.glyph_rects.len() == 2);

    let layout_shifted = renderer.layout("AB", 110, 70, 1.0, None, false);
    let rect_shifted = layout_shifted.draw_rect().unwrap();
    assert_eq!(rect_shifted.left, rect_ab.left + 100);
    assert_eq!(rect_shifted.top, rect_ab.top + 50);
    assert_eq!(rect_shifted.width(), rect_ab.width());

    let layout_lines = renderer.layout("A\nB", 0, 0, 1.0, None, false);
    assert_eq!(layout_lines.text_length(), 2);
    let rect_lines = layout_lines.draw_rect().unwrap();
    assert!(rect_lines.height() > rect_ab.height() || rect_lines.bottom > rect_lines.top);

    let wrap_width = renderer.measure("hello world", 1.0).0.max(1) / 2;
    let layout_wrapped = renderer.layout("hello world", 0, 0, 1.0, Some(wrap_width), true);
    // Wrapping may drop the break space, while every retained glyph gets a reference.
    assert!((10..=11).contains(&layout_wrapped.text_length()));
    let wrapped_rect = layout_wrapped.draw_rect().unwrap();
    assert!(wrapped_rect.height() > rect_lines.height() / 2);
    assert_eq!(
        renderer
            .layout("", 0, 0, 1.0, None, false)
            .text_length(),
        0
    );
}

#[test]
fn persistence_legacy_patterns_quick_auto_and_finfo_diagnostics() {
    assert_eq!(LEGACY_NORMAL_SLOT_PATTERN, "save%04d_??.dat");
    assert_eq!(LEGACY_QUICK_SLOT_PATTERN, "qsave%02d.dat");
    assert_eq!(LEGACY_AUTO_SLOT_PATTERN, "asave%02d.dat");
    assert_eq!(LEGACY_NORMAL_SLOT_INDEX_GUARD, 1001);
    assert_eq!(LEGACY_TIMESTAMP_FORMAT, "%02d/%02d/%02d %02d:%02d");
    assert_eq!(format_legacy_timestamp(7, 15, 2, 13, 5), "07/15/02 13:05");
    assert_eq!(legacy_normal_slot_base_prefix(3), "save0003_");
    assert_eq!(SlotFamily::Normal.original_pattern(), "save%04d_??.dat");
    assert_eq!(SlotFamily::Quick.original_pattern(), "qsave%02d.dat");
    assert_eq!(SlotFamily::Auto.original_pattern(), "asave%02d.dat");
    let summary = legacy_pattern_summary();
    assert_eq!(summary["normal_pattern"], "save%04d_??.dat");
    assert_eq!(
        summary["original_payload_encoding"],
        "unsupported"
    );

    let tmp = TempDir::new("r5_persist");
    let dir = text_game(&tmp, "game");
    let save_dir = tmp.path.join("Save");
    let store = SaveStore::new(&dir, Some(&save_dir));
    let mut runtime = make_runtime(&dir);
    runtime.run(2, None).unwrap(); // set var5 + first text command
    let meta_quick = store
        .save_runtime_slot_family(
            SlotFamily::Quick,
            &mut runtime,
            1,
            None,
            Some(&json!({"backlog": []})),
        )
        .unwrap();
    assert_eq!(meta_quick.slot, 1);
    assert!(save_dir.join("qslot_0001.json").is_file());
    assert!(!save_dir.join("slot_0001.json").exists());
    let meta_auto = store
        .save_runtime_slot_family(SlotFamily::Auto, &mut runtime, 2, None, None)
        .unwrap();
    assert_eq!(meta_auto.slot, 2);
    assert!(save_dir.join("aslot_0002.json").is_file());
    assert!(store.list_slots()[0].exists == false);
    assert!(store.list_slots_for_family(SlotFamily::Quick)[0].exists);
    assert!(store.list_slots_for_family(SlotFamily::Auto)[1].exists);
    assert_eq!(
        store
            .load_slot_family(SlotFamily::Quick, 1)
            .unwrap()
            .metadata
            .title,
        meta_quick.title
    );
    let mut resumed = make_runtime(&dir);
    store
        .load_runtime_slot_family(SlotFamily::Quick, &mut resumed, 1)
        .unwrap();
    assert_eq!(resumed.vm.vars.get(105).unwrap(), 42);
    assert!(store.load_slot_family(SlotFamily::Normal, 1).is_err());
    assert!(store.delete_slot_family(SlotFamily::Quick, 1).unwrap());
    assert!(!store.delete_slot_family(SlotFamily::Quick, 1).unwrap());

    // Timestamp metadata uses the five-field pattern.
    let meta = metadata_from_runtime(&mut runtime, 3);
    assert!(meta.date.contains('/') && meta.date.contains(':'));

    // Legacy file families and finfo.ini are reported but never parsed.
    fs::create_dir_all(&save_dir).unwrap();
    for name in [
        "save0001_00.dat",
        "save0001_01.dat",
        "qsave01.dat",
        "asave01.dat",
        "finfo.ini",
        "env.ini",
        "global.ini",
        "secret.ini",
        "unread.ini",
    ] {
        fs::write(save_dir.join(name), b"opaque").unwrap();
    }
    assert!(store.finfo_ini_present());
    let diagnostics = store.collect_legacy_diagnostics();
    let codes = diag_codes(&diagnostics);
    for code in [
        "persistence.legacy_normal_slots_unparsed",
        "persistence.legacy_quick_auto_slots_unparsed",
        "persistence.finfo_ini_unreadable",
        "persistence.legacy_config_note",
    ] {
        assert!(codes.contains(&code), "missing {code}: {codes:?}");
    }
    let normal_diag = diagnostics
        .iter()
        .find(|d| d.code == "persistence.legacy_normal_slots_unparsed")
        .unwrap();
    assert!(normal_diag.message.contains("save%04d_??.dat"));
    assert!(normal_diag.message.contains("were not parsed"));
    // Native own slot still works alongside legacy files.
    let saved = store
        .save_runtime_slot(&mut runtime, 1, None, None)
        .unwrap();
    assert_eq!(saved.slot, 1);
    assert!(store.slot_path(1).unwrap().is_file());
    assert_eq!(store.list_slots()[0].metadata.as_ref().unwrap().slot, 1);

    // App absorbs legacy diagnostics into the runtime diagnostics stream.
    let app_dir = text_game(&tmp, "legacy_app");
    let legacy_save = app_dir.join("Save");
    fs::create_dir_all(&legacy_save).unwrap();
    fs::write(legacy_save.join("finfo.ini"), b"opaque").unwrap();
    fs::write(legacy_save.join("save0002_00.dat"), b"opaque").unwrap();
    let app = make_app(
        &app_dir,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
    );
    let app_codes = diag_codes(app.runtime.diagnostics());
    assert!(app_codes.contains(&"persistence.finfo_ini_unreadable"));
    assert!(app_codes.contains(&"persistence.legacy_normal_slots_unparsed"));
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
fn cli_click_option_and_updated_help() {
    let tmp = TempDir::new("r5_cli");
    let dir = text_game(&tmp, "game");
    let game_path = dir.to_str().unwrap();
    let (code, stdout, stderr) = run_native_cli(&["play", "--help"]);
    assert_eq!(code, 0, "{stderr}");
    for needle in [
        "fixed 51-slot key table",
        "Ctrl=6",
        "PgUp/PgDn=9/10",
        "F1..F4=14..17",
        "F5/F6=18/19",
        "--mouse-click",
        "save%04d_??.dat",
        "finfo.ini",
        "Enter/Space/left click",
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
        "--mouse-click",
        "load:left",
        "--mouse-click",
        "skip:right",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["state"]["click_assignments"]["load"], 2);
    assert_eq!(data["state"]["click_assignments"]["skip"], 1);
    assert_eq!(data["state"]["click_assignments"]["auto"], 0);

    // Unknown words and numbers are rejected.
    for (option, value) in [
        ("--mouse-click", "erase:right"),
        ("--mouse-click", "load:2"),
        ("--mouse-click", "load"),
    ] {
        let (code, _, stderr) = run_native_cli(&[
            "play",
            game_path,
            "--backend",
            "synthetic",
            option,
            value,
        ]);
        assert_eq!(code, 2, "{option} {value}");
        assert!(stderr.contains(option), "{stderr}");
    }
}
