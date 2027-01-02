#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{BacklogEntry, InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::binary::Diagnostic;
use kaguya_native::controller::{
    resolve_controller_status, screens_for_profile,
};
use kaguya_native::input::{
    InputState, MouseSnapshot, ClickAssignments, ClickAction, VK_CONTROL, VK_DOWN,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_BACKSPACE, SDLK_DOWN,
    SDLK_ESCAPE, SDLK_F10, SDLK_F5, SDLK_F6, SDLK_PAGEDOWN, SDLK_PAGEUP, SDLK_RETURN, SDLK_LEFT, SDLK_RIGHT,
    SDLK_TAB, SDLK_UP, Sdl, SyntheticSDL3,
};
use kaguya_native::system::{
    BacklogComposition, BacklogModalLifecycle, CommandStripAction, CommandStripState,
    GalleryPageController, ScribblePageState, HeldRepeat, PostLoadState, MapLocation,
    MapScreenState, MusicButtonStripState, PageDirection, SelectionMenuState,
    CLICK_PRESETS, SAVE_LOAD_REPEAT_DELAY_FRAMES, SCROLL_REPEAT_ITEM_STEP,
    SCROLL_REPEAT_THRESHOLD_FRAMES, SaveLoadMode, SaveLoadPrompt, SaveLoadScreenState, SaveLoadTab,
    ScrollbarRepeat, TITLE_STATE_COUNT, ThreePageSelector, TitleScreenState, TitleStateAction,
    MenuCommand, command_strip_action, click_preset_row,
    title_action_scene_key, title_state_action,
};
use serde_json::{Value, json};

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

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn simple_params(version: (u8, u8)) -> ParamsSpec {
    let mut p = ParamsSpec::new(version);
    p.screen = (320, 240);
    p
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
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
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut p = simple_params((5, 7));
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Alice")];
    m.messages = vec![MessageItem::text("Line one"), MessageItem::text("Line two")];
    m.commands = vec![(0, vec![0]), (0, vec![1])];
    write_game_dir(&dir, &p, &m, &[AssetSpec::new("scr", "main.scr", &script)]);
    dir
}

fn program_game(
    tmp: &TempDir,
    name: &str,
    version: (u8, u8),
    scripts: &[Vec<u8>],
) -> PathBuf {
    let dir = tmp.path.join(name);
    let mut p = simple_params(version);
    let mut assets = Vec::new();
    for (index, script) in scripts.iter().enumerate() {
        let file = if index == 0 {
            "main.scr".to_string()
        } else {
            format!("extra{index}.scr")
        };
        p.file_table.push(FileSpec::Plain(file.clone()));
        assets.push(AssetSpec::new("scr", &file, script));
    }
    write_game_dir(&dir, &p, &MessageBuilder::default(), &assets);
    dir
}

fn runtime_for(dir: &Path, profile: Option<&str>) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: profile.map(|s| s.to_string()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn app_for(
    dir: &Path,
    save_dir: Option<&Path>,
    profile: Option<&str>,
    show_title: bool,
) -> InteractiveApp {
    let runtime = runtime_for(dir, profile);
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
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn event_has(app: &InteractiveApp, kind: &str, key: &str, value: Value) -> bool {
    app.runtime
        .events()
        .iter()
        .any(|event| event.kind == kind && event.data.get(key) == Some(&value))
}

#[test]
fn click_presets_default_window_erase_and_overrides() {
    assert_eq!(CLICK_PRESETS.len(), 6);
    for preset in 0..=5u8 {
        let fields = click_preset_row(preset).unwrap();
        let expected_marker = if preset == 0 { 1 } else { 0 };
        assert_eq!(fields[0], expected_marker, "preset {preset} marker");
        let assignments = ClickAssignments::for_preset(preset).unwrap();
        assert_eq!(assignments.preset, preset);
        assert_eq!(assignments.preset_marker, fields[0]);
        assert_eq!(
            assignments.fields().map(|(_, mode)| mode),
            [fields[1], fields[2], fields[3], fields[4], fields[5]]
        );
    }
    let default = ClickAssignments::default();
    assert_eq!(default.preset, 1);
    assert_eq!(default.erase, 1); // right = window erase
    assert_eq!(
        [default.save, default.load, default.skip, default.auto],
        [0, 0, 0, 0]
    );
    assert!(ClickAssignments::for_preset(6).is_none());

    let tmp = TempDir::new("r26_click");
    let dir = text_game(&tmp, "game");
    let mut runtime = runtime_for(&dir, None);
    assert_eq!(runtime.mouse_preset, 1);
    assert_eq!(runtime.click_assignments.preset, 1);
    for preset in 0..=5u8 {
        assert!(runtime.select_click_preset(preset));
        assert_eq!(runtime.mouse_preset, preset);
        assert_eq!(runtime.click_assignments.preset, preset);
    }
    assert!(!runtime.select_click_preset(9));
    assert!(runtime
        .events()
        .iter()
        .any(|e| e.kind == "click_preset" && e.data.get("preset") == Some(&json!(5))));
    assert_eq!(runtime.click_assignments.auto, 1);

    let mut app = app_for(&dir, None, None, false);
    app.logic_tick();
    assert!(app.waiting_text);
    // Default preset 1: right-click = ウィンドウ消去 / message-window clear.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        20.0,
        20.0,
        None,
    ));
    assert!(app.message_window_erased);
    assert!(!app.system_active);
    assert!(event_has(&app, "click_assignment", "assignment", json!("window_erase")));
    assert!(event_has(&app, "click_assignment", "action", json!("window_erase")));
    assert!(event_has(&app, "window_erase", "queued_label", json!("ウィンドウ消去")));
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"input.click_presets"));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_RIGHT,
        20.0,
        20.0,
        None,
    ));
    // Left click restores the erased window without advancing text.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        20.0,
        20.0,
        None,
    ));
    assert!(!app.message_window_erased);
    assert!(app.waiting_text);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        20.0,
        20.0,
        None,
    ));
    // Escape still accesses the system menu; F10 opens and closes it too.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(app.system_active);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    app.handle_event(&InputEvent::keydown(SDLK_F10));
    assert!(app.system_active);
    app.handle_event(&InputEvent::keyup(SDLK_F10));
    app.handle_event(&InputEvent::keydown(SDLK_F10));
    assert!(!app.system_active);
    app.handle_event(&InputEvent::keyup(SDLK_F10));

    // Overrides: disable erase and map left-click to the load screen.
    app.runtime.click_assignments.set(ClickAction::WindowErase, 0);
    app.runtime.click_assignments.set(ClickAction::Load, 2);
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        20.0,
        20.0,
        None,
    ));
    // With the erase mapping disabled, right-click action 1 still
    // hides the message window and does not open the system menu.
    assert!(app.message_window_erased);
    assert!(!app.system_active);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_RIGHT,
        20.0,
        20.0,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        20.0,
        20.0,
        None,
    ));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    assert!(event_has(&app, "click_assignment", "assignment", json!("load")));
    app.close();
}

#[test]
fn mouse_lock_writes_and_suppression_windows() {
    let mut snapshot = MouseSnapshot::new();
    let mut event = kaguya_native::input::MouseEventHandler::new();
    snapshot.write_pre_text_transition_lock(false);
    assert_eq!(snapshot.lock_counter, 5);
    assert!(!snapshot.write_pre_text_transition_lock(true));
    assert_eq!(snapshot.lock_counter, 5);
    event.handle_button(kaguya_native::input::MouseButton::Left, true);
    snapshot.update(&mut event, 10, 10);
    assert_eq!(snapshot.lock_counter, 4);
    assert!(!snapshot.left_click());
    for remaining in (0..4).rev() {
        event.handle_button(kaguya_native::input::MouseButton::Left, false);
        snapshot.update(&mut event, 10, 10);
        assert_eq!(snapshot.lock_counter, remaining);
    }
    event.handle_button(kaguya_native::input::MouseButton::Left, true);
    snapshot.update(&mut event, 10, 10);
    assert_eq!(snapshot.lock_counter, 0);
    assert!(snapshot.left_click());

    snapshot.write_transition_complete_lock();
    assert_eq!(snapshot.lock_counter, 0);
    snapshot.write_ui_close_lock();
    assert_eq!(snapshot.lock_counter, 1);
    event.handle_button(kaguya_native::input::MouseButton::Left, false);
    snapshot.update(&mut event, 10, 10);
    assert_eq!(snapshot.lock_counter, 0);
    snapshot.write_pre_text_transition_lock(true);
    assert_eq!(snapshot.lock_counter, 0);

    let tmp = TempDir::new("r26_mouse_lock");
    let dir = text_game(&tmp, "game");
    let mut app = app_for(&dir, None, None, false);
    app.logic_tick();
    assert!(app.waiting_text);
    // An active key binding blocks the pre-transition mouse lock.
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert!(app.input.any_binding_held());
    assert!(!app.write_pre_text_transition_mouse_lock("test_blocked"));
    assert_eq!(app.input.mouse.lock_counter, 0);
    app.handle_event(&InputEvent::keyup(SDLK_DOWN));
    assert!(app.write_pre_text_transition_mouse_lock("test_transition"));
    assert_eq!(app.input.mouse.lock_counter, 5);
    assert!(event_has(&app, "mouse_lock", "write", json!(5)));
    // Locked snapshot clicks are suppressed in gameplay.
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        20.0,
        20.0,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        20.0,
        20.0,
        None,
    ));
    assert!(app.waiting_text, "left click suppressed while lock counter nonzero");
    app.write_transition_complete_mouse_lock("test_complete");
    assert_eq!(app.input.mouse.lock_counter, 0);
    app.write_ui_close_mouse_lock("test_ui_close");
    assert_eq!(app.input.mouse.lock_counter, 1);
    app.open_system_menu();
    app.close_system_menu();
    assert_eq!(app.input.mouse.lock_counter, 1);
    app.close();
}

#[test]
fn held_repeat_timing_page_selector_and_backlog_scroll() {
    let mut repeat = HeldRepeat::save_load(1);
    assert_eq!(repeat.delay, SAVE_LOAD_REPEAT_DELAY_FRAMES);
    assert!(repeat.edge(true));
    assert_eq!(repeat.remaining, 30);
    for _ in 0..29 {
        assert!(!repeat.tick(true));
    }
    assert!(repeat.tick(true));
    assert_eq!(repeat.remaining, 30);
    assert!(!repeat.tick(false));
    assert!(!repeat.active);

    let mut scrollbar = ScrollbarRepeat::new(10);
    assert_eq!(scrollbar.threshold, SCROLL_REPEAT_THRESHOLD_FRAMES);
    for _ in 0..14 {
        assert_eq!(scrollbar.tick(true, 40), None);
    }
    assert_eq!(scrollbar.tick(true, 40), Some(-SCROLL_REPEAT_ITEM_STEP));
    assert_eq!(scrollbar.accumulator, 0);
    assert_eq!(scrollbar.threshold, SCROLL_REPEAT_THRESHOLD_FRAMES);
    // counter <= old threshold reloads threshold 0 (setle).
    for _ in 0..14 {
        assert_eq!(scrollbar.tick(true, 10), None);
    }
    assert_eq!(scrollbar.tick(true, 10), Some(-10));
    assert_eq!(scrollbar.threshold, 0);
    assert_eq!(ScrollbarRepeat::apply_step(4, -10), 0);
    assert_eq!(ScrollbarRepeat::apply_step(14, -10), 4);

    let mut selector = ThreePageSelector::new();
    assert!(selector.on_arrow_edge(PageDirection::Right));
    assert!(!selector.on_arrow_edge(PageDirection::Right));
    assert_eq!(selector.page(), 0);
    assert_eq!(selector.on_arrow_release(PageDirection::Right), Some(1));
    assert_eq!(selector.armed(), None);
    assert_eq!(selector.on_arrow_release(PageDirection::Right), None);
    selector.on_arrow_edge(PageDirection::Left);
    assert_eq!(selector.on_arrow_release(PageDirection::Left), Some(0));
    selector.on_arrow_edge(PageDirection::Down);
    assert_eq!(selector.on_arrow_release(PageDirection::Down), Some(1));
    selector.on_arrow_edge(PageDirection::Up);
    assert_eq!(selector.on_arrow_release(PageDirection::Up), Some(0));
    selector.on_arrow_edge(PageDirection::Left);
    assert_eq!(selector.on_arrow_release(PageDirection::Left), Some(2));
    assert_eq!(selector.large_step(3), 2);
    assert_eq!(selector.large_step(-3), 2);
    selector.page_mode = Some(-1);
    assert_eq!(selector.page_mode, Some(-1));

    let tmp = TempDir::new("r26_repeat");
    let dir = text_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&dir, Some(&save_dir), None, false);
    app.logic_tick();
    assert!(app.waiting_text);
    assert!(app.save_slot(1));
    assert!(app.save_slot(7));
    app.open_system_page(SystemPage::Save, 0);
    // 30-frame held repeat for arrow navigation in save/load lists.
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.system_selected_index, 1);
    for _ in 0..29 {
        app.logic_tick();
    }
    assert_eq!(app.system_selected_index, 1);
    app.logic_tick();
    assert_eq!(app.system_selected_index, 2);
    app.handle_event(&InputEvent::keyup(SDLK_RIGHT));
    // PgDn switches to page 2 (slots 7-12), preserving cell 2 (slot 9).
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_selected_index, 2);
    assert_eq!(app.save_load_page.page(), 1);
    let page2 = app.system_menu_options();
    assert!(page2[0].contains("Slot 07"));
    assert!(page2[2].contains("Slot 09"));
    app.handle_event(&InputEvent::keyup(SDLK_PAGEDOWN));
    // Arrows only move within the current page; they do not change page.
    app.handle_event(&InputEvent::keydown(SDLK_LEFT));
    assert_eq!(app.save_load_page.page(), 1);
    assert_eq!(app.system_selected_index, 1);
    app.handle_event(&InputEvent::keyup(SDLK_LEFT));
    for _ in 0..20 {
        app.handle_event(&InputEvent::keydown(SDLK_DOWN));
        app.handle_event(&InputEvent::keyup(SDLK_DOWN));
    }
    assert_eq!(app.system_selected_index, 4, "arrows clamp inside page");
    assert_eq!(app.save_load_page.page(), 1);
    assert!(event_has(&app, "save_load_state", "action", json!("page_jump")));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));

    // Backlog PgDn moves four rows and does not repeat while held.
    let entries: Vec<BacklogEntry> = (0..25)
        .map(|index| BacklogEntry {
            tick: index,
            speaker: Some("A".into()),
            text: format!("Line {index}"),
            signature: format!("{index}|A|Line {index}"),
        })
        .collect();
    app.backlog = entries;
    app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert_eq!(app.system_page, SystemPage::Backlog);
    app.system_selected_index = 0;
    app.system_scroll = 0;
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_scroll, 4);
    for _ in 0..40 {
        app.logic_tick();
    }
    assert_eq!(app.system_scroll, 4);
    app.handle_event(&InputEvent::keyup(SDLK_PAGEDOWN));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    app.close();
}

#[test]
fn command_strip_slot_actions_hover_and_counter_semantics() {
    let expected = [
        (0, CommandStripAction::QuickLoad, Some("quick load")),
        (1, CommandStripAction::QuickSave, Some("quick save")),
        (2, CommandStripAction::Load, Some("load screen")),
        (3, CommandStripAction::Save, Some("save screen")),
        (4, CommandStripAction::Auto, None),
        (5, CommandStripAction::Skip, None),
        (6, CommandStripAction::Voice, None),
        (7, CommandStripAction::Transparency, None),
        (8, CommandStripAction::Likability, Some("likability screen")),
        (9, CommandStripAction::StopTitle, Some("return to title")),
        (10, CommandStripAction::HideEvent, None),
        (11, CommandStripAction::CloseSentinel, None),
    ];
    for (slot, action, scene) in expected {
        assert_eq!(command_strip_action(slot), action);
        assert_eq!(action.scene_key(), scene);
    }
    let mut strip = CommandStripState::new();
    strip.hover(Some(4));
    assert_eq!(strip.hovered_slot, Some(4));
    assert_eq!(strip.activate(4), CommandStripAction::Auto);
    assert_eq!(strip.active_slot, Some(4));
    assert_eq!(strip.refresh(), Some(4));
    assert_eq!(strip.activate(11), CommandStripAction::CloseSentinel);
    assert_eq!(strip.active_slot, Some(11));
    assert!(strip.is_closed());

    let tmp = TempDir::new("r26_strip");
    let dir = text_game(&tmp, "game");
    let mut app = app_for(&dir, None, None, false);
    app.logic_tick();
    assert!(app.waiting_text);
    // Hover and click the scaled command-strip auto slot via mouse.
    app.present_frame().unwrap();
    assert_eq!(app.last_command_strip_hits.len(), 11);
    let auto_rect = app
        .last_command_strip_hits
        .iter()
        .find(|hit| hit.index == 4)
        .unwrap()
        .rect;
    let cx = (auto_rect.x + auto_rect.width / 2).max(1) as f32;
    let cy = (auto_rect.y + auto_rect.height / 2).max(1) as f32;
    app.handle_event(&InputEvent::mouse_motion(cx, cy, 0.0, 0.0, None));
    assert_eq!(app.command_strip.hovered_slot, Some(4));
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, cx, cy, None));
    assert!(app.auto_mode);
    assert!(event_has(&app, "command_strip_action", "slot", json!(4)));
    assert!(event_has(&app, "command_strip_action", "action", json!("toggle_auto")));
    assert!(event_has(&app, "command_strip_refresh", "source", json!("slot_auto")));
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, cx, cy, None));

    // Skip slot sets the skip flag, refreshes the strip and stops the voice bank
    // only when the stop-sounds option is set.
    app.runtime.vm.shared_option_bits = 0x04;
    app.runtime.vm.audio_state.voice = Some(json!({"file": "v.ogg"}));
    app.command_strip_activate(5);
    assert!(app.skip_mode);
    assert_eq!(app.runtime.skip_flags & 0x02, 0x02);
    assert!(app.runtime.vm.audio_state.voice.is_none());
    assert!(event_has(&app, "skip_stop_sounds", "action", json!("stop_voice_bank")));

    // Voice slot is refused under the auto flag or with no line ready.
    app.command_strip_activate(6);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "voice_replay"
            && e.data.get("skipped") == Some(&json!(true))
            && e.data.get("reason") == Some(&json!("auto_mode_bit2_set"))
    }));
    app.runtime.auto_flags &= !0x02;
    app.runtime.line_ready = 0;
    app.command_strip_activate(6);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "voice_replay"
            && e.data.get("reason") == Some(&json!("no_line_ready"))
    }));
    app.runtime.line_ready = 1;
    app.command_strip_activate(6);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "voice_replay"
            && e.data.get("skipped") == Some(&json!(true))
            && e.data.get("reason") == Some(&json!("no_voice_available"))
    }));

    // Transparency saves/clears/restores overlay visibility around the popup.
    app.runtime.overlay_visible = 7;
    app.command_strip_activate(7);
    assert!(app.transparency_popup_active);
    assert_eq!(app.runtime.overlay_visible, 0);
    app.close_transparency_popup();
    assert!(!app.transparency_popup_active);
    assert_eq!(app.runtime.overlay_visible, 7);

    // Hide/window event, likability/title queue events.
    app.command_strip_activate(10);
    assert!(app.message_window_erased);
    assert!(event_has(&app, "gui_event_dispatch", "label", json!("ウィンドウ消去")));
    app.command_strip_activate(8);
    assert!(event_has(&app, "scene_queue", "screen_name", json!("likability screen")));
    app.command_strip_activate(9);
    assert!(event_has(&app, "scene_queue", "screen_name", json!("return to title")));
    assert!(event_has(&app, "title_confirm_prompt", "source", json!("command_strip_stop_title")));

    // Slot 2/3 queue and open load/save system pages.
    app.command_strip_activate(2);
    assert_eq!(app.system_page, SystemPage::Load);
    assert!(event_has(&app, "scene_queue", "screen_name", json!("load screen")));
    app.close_system_menu();
    app.command_strip_activate(3);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(event_has(&app, "scene_queue", "screen_name", json!("save screen")));
    app.close();
}

#[test]
fn auto_held_key_veto_callback_skip_and_voice_interactions() {
    let tmp = TempDir::new("r26_auto");
    let dir = text_game(&tmp, "game");
    let mut runtime = runtime_for(&dir, None);
    runtime.set_auto_mode_flag(true);
    runtime.skip_flags = 0;
    runtime.auto_hold = 0;
    runtime.line_ready = 1;
    let idle = InputState::new();
    assert!(runtime.auto_advance_ready(&idle, false));
    assert!(!runtime.auto_advance_ready(&idle, true));

    let mut held = InputState::new();
    held.keydown(VK_DOWN, false, false);
    held.poll();
    assert!(held.any_binding_held());
    // Only Ctrl vetoes auto advance.
    assert!(runtime.auto_advance_ready(&held, false));
    let mut ctrl = InputState::new();
    ctrl.keydown(VK_CONTROL, false, false);
    ctrl.poll();
    assert!(!runtime.auto_advance_ready(&ctrl, false));

    fn callback(value: i32) -> bool {
        value == 7
    }
    runtime.set_auto_callback(Some(callback));
    runtime.line_ready = 1;
    assert!(!runtime.auto_advance_ready(&idle, false));
    runtime.line_ready = 7;
    assert!(runtime.auto_advance_ready(&idle, false));
    runtime.set_auto_callback(None);
    runtime.line_ready = 1;

    runtime.skip_flags = 0x03;
    assert!(!runtime.auto_advance_ready(&idle, false));
    runtime.skip_flags = 0x02;
    assert!(runtime.auto_advance_ready(&idle, false));
    runtime.auto_hold = 1;
    assert!(!runtime.auto_advance_ready(&idle, false));
    runtime.auto_hold = 0;
    runtime.line_ready = 0;
    assert!(!runtime.auto_advance_ready(&idle, false));
    runtime.line_ready = 1;
    runtime.set_auto_mode_flag(false);
    assert!(!runtime.auto_advance_ready(&idle, false));

    let wait_input = InputState::new();
    assert_eq!(wait_input.wait_skip_source(0x02), Some("skip_flag"));
    assert_eq!(wait_input.wait_skip_source(0x00), None);

    // The app's auto timer runs on while a key other than Ctrl is held.
    let mut app = app_for(
        &dir,
        None,
        None,
        false,
    );
    // Recreate with an active auto mode and 3-frame delay.
    app.close();
    let runtime = runtime_for(&dir, None);
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            auto_mode: true,
            auto_delay_frames: 3,
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    assert!(app.waiting_text);
    // Let the line finish appearing.
    while app.text_revealing() {
        app.logic_tick();
    }
    assert_eq!(app.auto_wait_counter, 3);
    // A held key other than Ctrl does not stop the countdown.
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.logic_tick();
    assert_eq!(app.auto_wait_counter, 2);
    app.logic_tick();
    assert_eq!(app.auto_wait_counter, 1);
    app.logic_tick();
    assert!(!app.waiting_text, "auto timer advanced after 3 updates");
    app.close();
}

#[test]
fn backlog_backspace_modal_lifecycle_scroll_and_restore() {
    let composition = BacklogComposition::from_count(4);
    assert!(composition.whole_set_call);
    assert_eq!((composition.range_start, composition.range_end), (0, 4));
    let large = BacklogComposition::from_count(9);
    assert!(!large.whole_set_call);
    assert_eq!((large.range_start, large.range_end), (0, 5));
    assert_eq!(large.scroll_offset, 5);
    let mut lifecycle = BacklogModalLifecycle::new();
    let (saved_visible, flag_a, flag_b) = lifecycle.open(7, 3, 1);
    assert_eq!((saved_visible, flag_a, flag_b), (0, 0, 0));
    assert!(lifecycle.active);
    assert_eq!(lifecycle.state, 0);
    assert!(!lifecycle.poll(true));
    assert_eq!(lifecycle.state, 1);
    assert!(lifecycle.poll(false));
    assert_eq!(lifecycle.state, 2);
    assert_eq!(lifecycle.restore(), (7, 3, 1));
    assert_eq!(lifecycle.state, 3);
    assert!(!lifecycle.active);

    let tmp = TempDir::new("r26_backlog");
    let dir = text_game(&tmp, "game");
    let mut app = app_for(&dir, None, None, false);
    app.logic_tick();
    assert!(app.waiting_text);
    app.backlog = (0..6)
        .map(|index| BacklogEntry {
            tick: index,
            speaker: Some("Alice".into()),
            text: format!("Entry {index}"),
            signature: format!("{index}|Alice|Entry {index}"),
        })
        .collect();
    app.runtime.overlay_visible = 7;
    app.runtime.overlay_flag_a = 5;
    app.runtime.overlay_flag_b = 1;
    // Backspace hides the overlay and opens the modal backlog.
    app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Backlog);
    assert!(app.runtime.backlog_modal.active);
    assert_eq!(app.runtime.backlog_modal.state, 1);
    assert_eq!(app.runtime.overlay_visible, 0);
    assert_eq!(app.runtime.overlay_flag_a, 0);
    assert_eq!(app.runtime.overlay_flag_b, 0);
    assert_eq!(app.system_scroll, 2);
    assert!(!app.backlog_composition.whole_set_call);
    assert!(event_has(&app, "backlog_open", "source", json!("backspace")));
    assert!(event_has(&app, "scene_queue", "screen_name", json!("history log")));
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"input.backlog_backspace"));

    // Arrow, wheel, PgUp/PgDn scroll; Backspace/Esc close and restore context.
    app.system_selected_index = 2;
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert_eq!(app.system_selected_index, 1);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.system_selected_index, 2);
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_selected_index, 2, "already at the last four");
    app.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
    assert_eq!(app.system_selected_index, 0);
    app.handle_event(&InputEvent::mouse_wheel(0.0, 0.0, 0.0, -40.0));
    assert!(app.system_selected_index > 0);
    app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert!(!app.system_active);
    assert!(!app.runtime.backlog_modal.active);
    assert_eq!(app.runtime.overlay_visible, 0);
    assert_eq!(app.runtime.overlay_flag_a, 5);
    assert_eq!(app.runtime.overlay_flag_b, 1);
    assert!(app.waiting_text);

    // Opening from the system menu preserves and restores a visible overlay.
    app.runtime.overlay_visible = 9;
    app.runtime.overlay_flag_a = 4;
    app.runtime.overlay_flag_b = 0;
    app.open_backlog_from_system();
    assert_eq!(app.system_page, SystemPage::Backlog);
    assert_eq!(app.runtime.overlay_visible, 0);
    assert_eq!(app.runtime.overlay_flag_a, 0);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert_eq!(app.system_page, SystemPage::Main);
    assert_eq!(app.runtime.overlay_visible, 9);
    assert_eq!(app.runtime.overlay_flag_a, 4);
    assert_eq!(app.runtime.overlay_flag_b, 0);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    app.close();
}

#[test]
fn build_variants_status13_selection_menu_status16_and_map_contracts() {
    // Build-dependent screen/status mappings.
    let old = screens_for_profile(Some("A"));
    assert!(old.contains("title"));
    assert!(!old.contains("selection screen"));
    assert!(!old.contains("scribble page"));
    let new_c = screens_for_profile(Some("C"));
    assert!(new_c.contains("selection screen"));
    assert!(new_c.contains("scribble page"));
    let new_d = screens_for_profile(Some("D"));
    assert!(new_d.contains("selection screen"));
    assert!(!new_d.contains("scribble page"));
    let info13_c = resolve_controller_status(13, Some("C")).unwrap();
    assert_eq!(info13_c.screen_name.as_deref(), Some("selection screen"));
    assert!(info13_c.has_screen);
    let info13_a = resolve_controller_status(13, Some("A")).unwrap();
    assert_eq!(info13_a.screen_name.as_deref(), Some("character selection"));
    assert!(!info13_a.has_screen);
    let info16_c = resolve_controller_status(16, Some("C")).unwrap();
    assert!(info16_c.has_screen);
    let info16_d = resolve_controller_status(16, Some("D")).unwrap();
    assert_eq!(info16_d.kind, "noop");
    assert!(!info16_d.has_screen);
    assert!(resolve_controller_status(16, Some("A")).is_none());

    // SelectionMenuState lifecycle: enter masks/clears, exit restores/sets.
    let mut ps = SelectionMenuState::new();
    assert_eq!(ps.handle_action("bogus"), None);
    let (skip_flags, overlay_visible) = ps.enter(3, 5, 0x08);
    assert_eq!((skip_flags, overlay_visible), (2, 0));
    assert_eq!(ps.state, 12);
    assert_eq!(ps.handle_action("load screen").as_deref(), Some("load screen"));
    assert_eq!(ps.handle_action("load screen"), None); // already queued guard
    assert_eq!(ps.handle_action("quick load").as_deref(), Some("after load"));
    assert_eq!(ps.handle_action("save screen").as_deref(), Some("save screen"));
    assert_eq!(ps.save_chosen, 1);
    let (exit14, exit0c, exit18, exit04) = ps.exit(2, 0, 0x08);
    assert_eq!((exit14, exit0c, exit18, exit04), (3, 1, 1, 1));
    let (_, _) = ps.enter(3, 5, 0);
    let (exit14, _, _, _) = ps.exit(0, 0, 0);
    assert_eq!(exit14, 1);
    assert_eq!(ps.begin_exit_prompt(0), None);
    assert_eq!(ps.begin_exit_prompt(1), Some(kaguya_native::system::SelectionMenuPrompt::ExitConfirm));
    let command = ps.resolve_exit_prompt(6).unwrap();
    assert_eq!(command, kaguya_native::system::HostCommand::ReturnToTitle);
    ps.begin_exit_prompt(1);
    assert!(ps.resolve_exit_prompt(1).is_none());

    // ScribblePageState lifecycle.
    let mut page = ScribblePageState::construct(11);
    assert_eq!(page.background, "bg_black.bgd");
    assert_eq!(page.poll_dialog(true), 1);
    assert_eq!(page.poll_dialog(false), 2);
    assert!(!page.dialog_visible);
    assert_eq!(page.restore_handoff(), 11);

    // MapScreenState 13-state machine/asset contract.
    assert_eq!(kaguya_native::system::MAP_STATE_COUNT, 13);
    let mut map = MapScreenState::new();
    let normalized = map.enter(3, 7, 0x55);
    assert_eq!(normalized, (2, 2, 0, -1, 0));
    assert_eq!(map.state, 12);
    assert_eq!(map.shared_flags, 0x55);
    assert_eq!(map.page_place, -1);
    map.set_state(12);
    assert_eq!(map.state, 12);
    map.set_state(13);
    assert_eq!(map.state, 0);
    assert_eq!(map.update_time(0), (0, false));
    assert_eq!(map.update_time(1), (1, false));
    assert_eq!(map.update_time(2), (2, false));
    assert_eq!(map.update_time(-5), (0, true));
    assert_eq!(map.update_time(9), (2, true));
    assert_eq!(map.base_asset_name(), "map_time_2.bmp");
    let locked = MapLocation {
        id: 1,
        locked: true,
        ..MapLocation::new(1, "Locked")
    };
    map.add_location(locked);
    map.add_location(MapLocation::new(2, "Town"));
    assert!(map.select_location(1).is_err());
    assert!(map.select_location(2).is_ok());
    assert_eq!(map.selected_location, Some(2));
    let completion = map.complete_selection().unwrap();
    assert_eq!(completion.location_id, 2);
    assert!(completion.result_write_branch_unknown);
    assert_eq!(map.state, 3);
    assert_eq!(
        map.queue_system_command("quick_save").as_deref(),
        Some("quick save")
    );
    assert_eq!(map.queue_system_command("quick_save"), None);

    let tmp = TempDir::new("r26_screens");
    let dir = text_game(&tmp, "game");

    // Status 13 pass-through applies C/D record-flag lifecycle, preserves
    // call_result, and emits hooks.
    let mut runtime = runtime_for(&dir, Some("C"));
    runtime.skip_flags = 3;
    runtime.overlay_visible = 8;
    runtime.selection_options = 0x08;
    runtime.pass_through_controller_status13();
    assert_eq!(runtime.skip_flags, 3);
    assert_eq!(runtime.selection_input_flag, 1);
    assert_eq!(runtime.auto_flags & 1, 1);
    assert_eq!(runtime.overlay_visible, 1);
    assert!(runtime.events().iter().any(|e| e.kind == "selection_menu_enter"));
    assert!(runtime.events().iter().any(|e| e.kind == "selection_menu_exit"));
    let mut old_runtime = runtime_for(&dir, Some("A"));
    old_runtime.skip_flags = 3;
    old_runtime.overlay_visible = 8;
    old_runtime.pass_through_controller_status13();
    assert_eq!(old_runtime.skip_flags, 3);
    assert_eq!(old_runtime.overlay_visible, 8);

    // Runtime map contract methods.
    let mut runtime = runtime_for(&dir, None);
    runtime.skip_flags = 3;
    runtime.auto_flags = 3;
    let entered = runtime.enter_map_scene();
    assert_eq!(entered["state"], json!(12));
    assert_eq!(runtime.skip_flags, 2);
    assert_eq!(runtime.auto_flags, 2);
    assert_eq!(runtime.selection_input_flag, 0);
    assert_eq!(runtime.overlay_visible, 0);
    assert_eq!(runtime.map_update_time(-1), (0, true));
    assert!(diag_codes(runtime.diagnostics()).contains(&"app.map_time_out_of_range"));
    runtime.map_add_location(MapLocation::new(2, "Town"));
    runtime.map_add_location(MapLocation::new(3, "Locked").with_locked());
    assert!(runtime.map_select_location(3).is_err());
    runtime.map_select_location(2).unwrap();
    let completion = runtime.complete_map_scene().unwrap();
    assert_eq!(completion.location_id, 2);
    assert_eq!(
        runtime.map_queue_system_command("save").as_deref(),
        Some("save screen")
    );
    assert!(runtime.queued_scenes.iter().any(|key| key == "save screen"));
    assert!(runtime.events().iter().any(|e| e.kind == "map_complete"));

    // Status 16 build C page scene and build D no-op, in an older title (in a
    // newer one program 23 is the gauge popup).
    let script16 = build_script(
        &[program(23), set_inst(7, 1), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir_c = program_game(&tmp, "page_c", (5, 7), &[script16.clone()]);
    let mut app_c = app_for(&dir_c, None, Some("C"), false);
    app_c.runtime.overlay_visible = 9;
    assert!(app_c.logic_tick());
    assert!(app_c.controller_screen_active);
    assert_eq!(
        app_c.controller_screen_kind,
        Some(kaguya_native::controller::ControllerScreenKind::Page)
    );
    assert_eq!(app_c.runtime.overlay_visible, 0);
    assert_eq!(app_c.runtime.scribble_page.as_ref().unwrap().saved_handoff, 9);
    assert!(event_has(
        &app_c,
        "scribble_page",
        "action",
        json!("construct_attach")
    ));
    app_c.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app_c.controller_screen_active);
    assert_eq!(app_c.runtime.overlay_visible, 9);
    assert!(event_has(
        &app_c,
        "scribble_page",
        "action",
        json!("restore_finish")
    ));
    assert!(diag_codes(app_c.runtime.diagnostics()).contains(&"app.scribble_page_placeholder"));
    app_c.close();

    let dir_d = program_game(&tmp, "page_d", (5, 7), &[script16]);
    let mut app_d = app_for(&dir_d, None, Some("D"), false);
    assert!(app_d.logic_tick());
    assert!(app_d.title_menu_active);
    assert!(!app_d.controller_screen_active);
    assert!(diag_codes(app_d.runtime.diagnostics()).contains(&"runtime.controller_status_noop"));
    app_d.close();

    // Status 10/15 are no-op optional hooks unless a title hook is registered.
    let script_opt = build_script(
        &[program(3), program(20), set_inst(7, 1), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir_opt = program_game(&tmp, "optional", (5, 7), &[script_opt]);
    let mut runtime = HeadlessRuntime::from_game_dir(
        &dir_opt,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions {
            stub_status_frames: 1,
            ..RuntimeOptions::default()
        },
    )
    .unwrap();
    assert_eq!(runtime.run(100, None).unwrap().reason, "scene_end");
    assert!(!runtime.events().iter().any(|e| e.kind == "controller_stub"));
    assert_eq!(
        runtime
            .events()
            .iter()
            .filter(|e| {
                e.kind == "controller_optional_hook"
                    && e.data.get("registered") == Some(&json!(false))
            })
            .count(),
        2
    );
    let mut hooked = HeadlessRuntime::from_game_dir(
        &dir_opt,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions {
            stub_status_frames: 1,
            ..RuntimeOptions::default()
        },
    )
    .unwrap();
    hooked.register_screen_hook("date change");
    hooked.register_screen_hook("item pickup");
    assert_eq!(hooked.run(100, None).unwrap().reason, "scene_end");
    let stub_statuses: Vec<i64> = hooked
        .events()
        .iter()
        .filter(|e| e.kind == "controller_stub")
        .filter_map(|e| e.data.get("status").and_then(Value::as_i64))
        .collect();
    assert_eq!(stub_statuses, vec![10, 15]);
}

trait MapLocationExt {
    fn with_locked(self) -> Self;
}
impl MapLocationExt for MapLocation {
    fn with_locked(mut self) -> Self {
        self.locked = true;
        self
    }
}

#[test]
fn title_logo_gallery_and_menu_command_flows() {
    assert_eq!(TITLE_STATE_COUNT, 21);
    assert_eq!(title_state_action(6), Some(TitleStateAction::NewGame));
    assert_eq!(title_state_action(3), Some(TitleStateAction::SettingsReturn));
    assert_eq!(title_state_action(4), Some(TitleStateAction::SettingsReturn));
    assert_eq!(title_state_action(9), Some(TitleStateAction::CgMode));
    assert_eq!(title_state_action(12), Some(TitleStateAction::ReplayMode));
    assert_eq!(title_state_action(15), Some(TitleStateAction::MusicMode));
    assert_eq!(title_state_action(16), Some(TitleStateAction::ContinueLoad));
    for state in 17..=20 {
        assert_eq!(title_state_action(state), Some(TitleStateAction::PromptConfirm));
    }
    assert_eq!(title_state_action(0), None);
    assert_eq!(title_state_action(20), Some(TitleStateAction::PromptConfirm));
    assert_eq!(title_state_action(21), None);
    assert_eq!(title_action_scene_key(TitleStateAction::NewGame), Some("story"));
    assert_eq!(title_action_scene_key(TitleStateAction::CgMode), Some("picture gallery"));
    assert_eq!(title_action_scene_key(TitleStateAction::ReplayMode), Some("scene gallery"));
    assert_eq!(title_action_scene_key(TitleStateAction::MusicMode), Some("music gallery"));
    assert_eq!(title_action_scene_key(TitleStateAction::ContinueLoad), Some("load screen"));
    assert_eq!(title_action_scene_key(TitleStateAction::PromptConfirm), None);

    let mut title = TitleScreenState::new();
    assert_eq!(title.reset_for_entry(1), (1, 1, 0, 0, 1));
    assert!(title.replay_entry);
    assert_eq!(title.reset_for_entry(0), (1, 1, 0, 0, 1));
    assert!(!title.replay_entry);
    assert_eq!(title.enter_action(TitleStateAction::CgMode), 9);
    assert_eq!(title.state, 9);
    title.set_state(99);
    assert_eq!(title.state, 20);

    let tmp = TempDir::new("r26_flows");
    let dir = text_game(&tmp, "game");
    let mut runtime = runtime_for(&dir, None);
    runtime.session_flag = 1;
    runtime.enter_title_scene();
    assert_eq!(runtime.skip_flags, 1);
    assert_eq!(runtime.title_value_c, 1);
    assert_eq!(runtime.overlay_flag_a, 0);
    assert_eq!(runtime.overlay_flag_b, 1);
    let scene = runtime.apply_title_action(TitleStateAction::ContinueLoad);
    assert_eq!(scene.as_deref(), Some("load screen"));
    assert_eq!(runtime.title_screen.state, 16);
    assert_eq!(runtime.session_flag, 0);
    assert!(runtime.queued_scenes.iter().any(|key| key == "load screen"));
    runtime.apply_title_action(TitleStateAction::NewGame);
    assert_eq!(runtime.title_screen.state, 6);
    assert!(runtime.queued_scenes.iter().any(|key| key == "story"));
    assert!(runtime.events().iter().any(|e| {
        e.kind == "title_state_action" && e.data.get("state") == Some(&json!(6))
    }));

    // App title actions drive the 21-state map and scene queues.
    let mut app = app_for(&dir, None, None, true);
    assert_eq!(app.runtime.title_screen.state, 0);
    app.runtime.session_flag = 1;
    // Continue with no saves still applies state 16, clears the session flag and opens
    // the load screen.
    app.title_menu_selected = 1;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.runtime.title_screen.state, 16);
    assert_eq!(app.runtime.session_flag, 0);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    app.close_system_menu();
    app.title_menu_selected = 2;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.runtime.title_screen.state, 9);
    assert!(event_has(&app, "scene_queue", "screen_name", json!("picture gallery")));
    app.title_menu_selected = 3;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.runtime.title_screen.state, 12);
    assert!(event_has(&app, "scene_queue", "screen_name", json!("scene gallery")));
    app.title_menu_selected = 6;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.runtime.title_screen.state, 3);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Config);
    app.close();

    // Logo sequence base plays ロゴ and missing logo is a diagnostic.
    let script = build_script(
        &[set_inst(7, 1), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut p = simple_params((5, 8));
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    p.sequences = vec![SequenceSpec {
        name: "ロゴ".into(),
        commands: vec![(2, vec![0, 2, 0, 0, 0]), (0, vec![])],
    }];
    let logo_dir = tmp.path.join("logo");
    write_game_dir(
        &logo_dir,
        &p,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    let mut runtime = runtime_for(&logo_dir, None);
    assert!(runtime.start_logo_sequence());
    assert!(runtime.events().iter().any(|e| {
        e.kind == "sequence_start"
            && e.data.get("source") == Some(&json!("title_logo"))
            && e.data.get("name") == Some(&json!("ロゴ"))
    }));
    assert!(runtime.advance_ending_sequence_frames(10) >= 1);
    assert!(!runtime.ending_sequence_active());
    assert_eq!(
        runtime.last_ending_sequence.as_ref().unwrap()["reason"],
        json!("natural_end")
    );
    let mut no_logo = runtime_for(&dir, None);
    assert!(!no_logo.start_logo_sequence());
    assert!(diag_codes(no_logo.diagnostics()).contains(&"runtime.sequence_logo_missing"));

    // Gallery F5/F6 controller wrap and held repeat; music strip held/edge.
    let mut gallery = GalleryPageController::new(25, 12);
    assert_eq!(gallery.page_count(), 3);
    assert_eq!(gallery.on_f5_edge(), 2);
    assert_eq!(gallery.on_f6_edge(), 0);
    let mut repeated = false;
    for _ in 0..SAVE_LOAD_REPEAT_DELAY_FRAMES {
        if gallery.tick(false, true).is_some() {
            repeated = true;
            break;
        }
    }
    assert!(repeated);
    assert_eq!(gallery.page, 1);
    let mut strip = MusicButtonStripState::new();
    strip.update_held([false, true, false, false]);
    assert_eq!(strip.held_button, Some(1));
    assert_eq!(
        strip.edge_activation([false, false, true, false]),
        Some(2)
    );

    // App gallery paging on title + menu command dispatch.

    let mut app = app_for(&dir, None, None, true);
    for _ in 0..16 {
        app.logic_tick();
    }
    app.set_gallery_item_count(24, 8);
    app.handle_event(&InputEvent::keydown(SDLK_F5));
    assert_eq!(app.gallery_page.page, 2);
    assert!(event_has(&app, "gallery_page", "key", json!("F5")));
    app.handle_event(&InputEvent::keydown(SDLK_F6));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    app.close_system_menu();
    assert_eq!(app.handle_menu_command(kaguya_native::system::MenuCommand::ReplayMode), Some(MenuCommand::ReplayMode));
    assert!(app.runtime.queued_scenes.iter().any(|key| key == "scene gallery"));
    assert_eq!(app.handle_menu_command(kaguya_native::system::MenuCommand::WindowErase), Some(MenuCommand::WindowErase));
    assert!(app.message_window_erased);
    app.title_menu_active = false;
    app.handle_menu_command(kaguya_native::system::MenuCommand::MenuShow);
    assert!(app.system_active);
    app.handle_menu_command(kaguya_native::system::MenuCommand::Back);
    assert!(!app.system_active);
    app.close();
}

#[test]
fn save_load_15_state_quick_prompts_delete_all_and_load_after() {
    let mut scene = SaveLoadScreenState::new(SaveLoadMode::Save);
    assert_eq!(scene.mode.mode_flag(), 1);
    assert_eq!(SaveLoadMode::from_mode_flag(0).as_str(), "load");
    scene.init("01/02/03 04:05");
    assert_eq!(scene.state, 0);
    assert_eq!(scene.page_cursor, 0x3a);
    assert_eq!(scene.timestamp, "01/02/03 04:05");
    scene.set_state(14);
    assert_eq!(scene.state, 14);
    scene.set_state(15);
    assert_eq!(scene.state, 0);
    assert_eq!(scene.tab_edge(), SaveLoadTab::Quick);
    assert_eq!(scene.tab_edge(), SaveLoadTab::Auto);
    assert_eq!(scene.tab_edge(), SaveLoadTab::Normal);
    scene.request_save_confirm(2);
    assert_eq!(scene.prompt, Some(SaveLoadPrompt::SaveConfirm { slot: 2 }));
    scene.request_overwrite_confirm(2);
    assert_eq!(
        scene.prompt,
        Some(SaveLoadPrompt::OverwriteConfirm { slot: 2 })
    );
    scene.request_load_confirm(3);
    assert!(matches!(
        scene.resolve_prompt(1),
        Some(SaveLoadPrompt::LoadConfirm { slot: 3 })
    ));
    assert_eq!(scene.queued_scene.as_deref(), Some("after load"));
    scene.request_delete_slot_confirm(4);
    assert!(matches!(
        scene.resolve_prompt(0),
        Some(SaveLoadPrompt::Error { .. })
    ));
    scene.request_delete_all_confirm(SaveLoadTab::Auto);
    assert_eq!(
        scene.resolve_prompt(2),
        Some(SaveLoadPrompt::DeleteAllConfirm {
            tab: SaveLoadTab::Auto
        })
    );
    scene.request_error("disk full");
    assert_eq!(scene.state, 13);
    assert_eq!(scene.error_message.as_deref(), Some("disk full"));

    let mut after = PostLoadState::new("05:06");
    assert_eq!(after.counter, 0x39);
    assert_eq!(after.target, 0x400);
    let steps = after.complete();
    assert!(steps >= 4);
    assert_eq!(after.state, 4);
    assert_eq!(after.progress, 0x400);
    assert_eq!(after.cleanup_runs, 1);

    let tmp = TempDir::new("r26_saveload");
    let dir = text_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&dir, Some(&save_dir), None, false);
    app.logic_tick();
    assert!(app.waiting_text);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 42);

    // Quick-save empty slot writes quick qsave01.dat plus the native
    // sidecar slot.
    assert!(app.quick_save());
    assert!(save_dir.join("qsave01.dat").is_file());
    assert!(save_dir.join("qslot_0001.json").is_file());
    assert!(event_has(&app, "save_load_state", "family", json!("quick")));

    // Default quick-load confirmation is off: quick load happens directly and
    // restores state, running the post-load steps.
    app.runtime.vm.vars.set(105, 999).unwrap();
    assert!(app.quick_load());
    assert!(!app.system_active);
    app.logic_tick();
    assert!(app.waiting_text);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 42);
    let last_after = app.runtime.last_post_load.as_ref().unwrap();
    assert_eq!(last_after.state, 4);
    assert_eq!(last_after.cleanup_runs, 1);
    assert_eq!(last_after.progress, last_after.target);
    assert!(event_has(&app, "post_load_cleanup", "gui_cursor_refresh", json!(true)));

    // Default quick-save confirmation is off: rotation writes the next slot
    // immediately without opening the confirm page.
    app.runtime.vm.save_metadata = json!({"title": "Quick2", "point_value": null});
    assert!(app.quick_save());
    assert!(!app.system_active);
    assert!(save_dir.join("qsave02.dat").is_file());
    assert!(fs::read_to_string(save_dir.join("qslot_0002.json"))
        .unwrap()
        .contains("Quick2"));

    // Load page Tab switches normal -> quick -> auto -> normal and stays open.
    app.open_system_page(SystemPage::Load, 0);
    assert_eq!(app.save_load_tab, SaveLoadTab::Normal);
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, SaveLoadTab::Quick);
    assert!(app.system_active);
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, SaveLoadTab::Auto);
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, SaveLoadTab::Normal);
    assert!(event_has(&app, "save_load_state", "action", json!("tab_switch")));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));

    // Per-slot delete confirmation accept/cancel.
    assert!(app.save_slot(1));
    app.open_system_page(SystemPage::Save, 0);
    app.request_delete_slot(1);
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteSlot);
    assert_eq!(app.system_menu_options()[0], "Delete Slot 1");
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(!save_dir.join("slot_0001.json").exists());
    assert!(app.save_slot(2));
    app.request_delete_slot(2);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(save_dir.join("slot_0002.json").is_file());
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));

    // Delete-all prompt for quick family.
    app.open_system_page(SystemPage::Load, 0);
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, SaveLoadTab::Quick);
    app.request_delete_all();
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteAll);
    assert!(app.system_menu_options()[0].contains("Delete All quick"));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Load);
    assert!(!save_dir.join("qslot_0001.json").exists());
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));

    // Save error produces a labeled error prompt/event.
    assert!(!app.save_slot(0));
    assert!(app.save_load_error_prompt.as_deref().unwrap().contains("could not be saved"));
    assert!(app.logs.iter().any(|line| line.contains("failed to save")));
    assert!(matches!(
        app.save_load_state.prompt,
        Some(SaveLoadPrompt::Error { .. })
    ));
    assert!(app.system_message.as_deref().unwrap().contains("could not be saved"));
    assert!(event_has(&app, "save_load_error", "operation", json!("save")));
    app.close();
}
