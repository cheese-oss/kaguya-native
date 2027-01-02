#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{
    BacklogEntry, COMMAND_STRIP_LABELS, InteractiveApp, PlayOptions, SystemPage,
};
use kaguya_native::binary::Diagnostic;
use kaguya_native::persistence::{
    CONFIG_FORMAT, CONFIG_VERSION, GameConfig, SaveStore, SlotFamily,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_BACKSPACE, SDLK_DELETE, SDLK_DOWN, SDLK_ESCAPE, SDLK_PAGEDOWN,
    SDLK_PAGEUP, SDLK_RIGHT, SDLK_RETURN, SDLK_TAB, SDLK_UP, Sdl, SyntheticSDL3,
};
use kaguya_native::system::{
    HeldRepeat, HELD_REPEAT_INITIAL_DELAY_FRAMES, HELD_REPEAT_INTERVAL_FRAMES,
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

fn text_game(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path.join(name);
    let script = build_script(
        &[
            set_inst(105, 42),
            instruction(0x07, &text_payload(0, 1)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut p = ParamsSpec::new((5, 7));
    p.screen = (320, 240);
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Alice")];
    m.messages = vec![MessageItem::text("Line one")];
    m.commands = vec![(0, vec![0])];
    write_game_dir(&dir, &p, &m, &[AssetSpec::new("scr", "main.scr", &script)]);
    dir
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

fn app_for(dir: &Path, save_dir: Option<&Path>, show_title: bool) -> InteractiveApp {
    let runtime = runtime_for(dir);
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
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

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn event_count(app: &InteractiveApp, kind: &str) -> usize {
    app.runtime.events().iter().filter(|e| e.kind == kind).count()
}

#[test]
fn save_load_delete_requires_confirmation_and_preserves_tab_page() {
    let tmp = TempDir::new("r28_delete");
    let dir = text_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&dir, Some(&save_dir), false);
    app.logic_tick();
    assert!(app.waiting_text);
    assert!(app.save_slot(1));
    assert!(app.save_slot(2));
    assert!(app.save_slot(7));
    app.open_system_page(SystemPage::Save, 0);
    // Move to a non-first tab/page to verify prompt return preserves them.
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, kaguya_native::system::SaveLoadTab::Normal);
    app.save_load_page.set_page(1);
    app.save_load_state.page_selector.set_page(1);
    app.save_load_tab = kaguya_native::system::SaveLoadTab::Quick;
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    // Fresh open with normal tab/page selection via PgDn.
    app.open_system_page(SystemPage::Save, 0);
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_selected_index, 0);
    assert_eq!(app.save_load_page.page(), 1);
    assert!(app.system_menu_options()[0].contains("Slot 07"));
    // Delete opens confirmation; slot file still exists until explicit Yes.
    app.handle_event(&InputEvent::keydown(SDLK_DELETE));
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteSlot);
    assert_eq!(app.system_menu_options()[0], "Delete Slot 7");
    assert!(save_dir.join("slot_0007.json").is_file());
    assert!(save_dir.join("slot_0001.json").is_file());
    // Cancel returns to Save page preserving tab/page/selection.
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    assert_eq!(app.save_load_tab, kaguya_native::system::SaveLoadTab::Normal);
    assert_eq!(app.save_load_page.page(), 1);
    assert_eq!(app.system_selected_index, 0);
    assert!(event_count(&app, "slot_deleted") == 0);
    // Return to page 1 and delete slot 1 via Backspace fallback -> confirm.
    app.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
    assert_eq!(app.save_load_page.page(), 0);
    assert_eq!(app.system_selected_index, 0);
    app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteSlot);
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"input.backspace_note"));
    assert!(save_dir.join("slot_0001.json").is_file());
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(!save_dir.join("slot_0001.json").exists());
    assert_eq!(app.system_message.as_deref(), Some("Slot 1 was deleted."));
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.slot_deleted"));
    // Delete-all prompt behavior remains intact.
    app.request_delete_all();
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteAll);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(!save_dir.join("slot_0002.json").exists());
    assert!(save_dir.join("slot_0007.json").is_file(), "another page's save");
    app.close();
}

#[test]
fn save_load_tab_page_labels_family_entries_and_page_jumps() {
    let tmp = TempDir::new("r28_tabs");
    let dir = text_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");
    let store = SaveStore::new(&dir, Some(&save_dir));
    let mut runtime = runtime_for(&dir);
    runtime.vm.save_metadata = json!({"title": "NormalOne", "point_value": null});
    store
        .save_runtime_slot_family(SlotFamily::Normal, &mut runtime, 1, None, None)
        .unwrap();
    store
        .save_runtime_slot_family(SlotFamily::Normal, &mut runtime, 7, None, None)
        .unwrap();
    runtime.vm.save_metadata = json!({"title": "QuickOne", "point_value": null});
    store
        .save_runtime_slot_family(SlotFamily::Quick, &mut runtime, 1, None, None)
        .unwrap();
    runtime.vm.save_metadata = json!({"title": "AutoOne", "point_value": null});
    store
        .save_runtime_slot_family(SlotFamily::Auto, &mut runtime, 1, None, None)
        .unwrap();

    let mut app = app_for(&dir, Some(&save_dir), false);
    app.logic_tick();
    app.open_system_page(SystemPage::Save, 0);
    let title = app.system_menu_title();
    assert!(title.starts_with("SAVE [NORMAL] — page 0001"), "{title}");
    let hint = app.system_menu_footer_hint();
    assert!(hint.contains("Tab: category"), "{hint}");
    assert!(hint.contains("PgUp/PgDn: page"), "{hint}");
    let normal_options = app.system_menu_options();
    assert!(normal_options[0].contains("NormalOne"));
    assert!(!normal_options[0].contains("クイックセーブ01"));

    // Page 1 shows slots 1-6; PgDn jumps to page 2, slots 7-12.
    assert_eq!(normal_options.len(), 6);
    assert!(normal_options[0].contains("Slot 01"));
    assert!(normal_options[5].contains("Slot 06"));
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.system_selected_index, 1);
    assert!(app.system_menu_title().starts_with("SAVE [NORMAL] — page 0001"));
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_selected_index, 1, "row offset preserved across page");
    assert_eq!(app.system_scroll, 0);
    assert_eq!(app.save_load_page.page(), 1);
    assert!(app.system_menu_title().contains("page 0002"));
    let page2 = app.system_menu_options();
    assert_eq!(page2.len(), 6);
    assert!(page2[0].contains("Slot 07"));
    assert!(page2[1].contains("Slot 08"));
    assert!(page2[5].contains("Slot 12"));
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_selected_index, 1);
    assert_eq!(app.save_load_page.page(), 1);
    app.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
    assert_eq!(app.system_selected_index, 1);
    assert_eq!(app.save_load_page.page(), 0);
    assert!(app.system_menu_title().contains("page 0001"));
    app.handle_event(&InputEvent::keydown(SDLK_PAGEUP));
    assert_eq!(app.system_selected_index, 1);
    assert_eq!(app.save_load_page.page(), 0);
    // Arrow navigation clamps within the current page and never changes page.
    for _ in 0..20 {
        app.handle_event(&InputEvent::keydown(SDLK_DOWN));
        app.handle_event(&InputEvent::keyup(SDLK_DOWN));
        app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
        app.handle_event(&InputEvent::keyup(SDLK_RIGHT));
    }
    assert_eq!(app.system_selected_index, 5);
    assert!(app.system_menu_title().contains("page 0001"));

    // Quick/Auto are one-page categories of the Load screen.
    app.open_system_page(SystemPage::Load, 0);
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, kaguya_native::system::SaveLoadTab::Quick);
    assert!(app.system_menu_title().starts_with("LOAD [QUICK]"));
    assert_eq!(app.system_selected_index, 0);
    let quick_options = app.system_menu_options();
    assert_eq!(quick_options.len(), 6);
    assert!(quick_options[0].contains("クイックセーブ01"));
    assert!(!quick_options[0].contains("NormalOne"));
    assert!(app.system_menu_title().contains("page 0001"));
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_selected_index, 0);
    assert_eq!(app.save_load_page.page(), 0);
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, kaguya_native::system::SaveLoadTab::Auto);
    assert!(app.system_menu_title().starts_with("LOAD [AUTO]"));
    let auto_options = app.system_menu_options();
    assert_eq!(auto_options.len(), 6);
    assert!(auto_options[0].contains("オートセーブ01"));
    assert!(!auto_options[0].contains("クイックセーブ01"));
    assert!(app.system_menu_title().contains("page 0001"));
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.system_selected_index, 0);
    // Load page title uses LOAD tab/family indicator too.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.open_system_page(SystemPage::Load, 0);
    assert!(app.system_menu_title().starts_with("LOAD [NORMAL]"));
    assert!(app.system_menu_footer_hint().contains("PgUp/PgDn: page"));
    app.close();
}

#[test]
fn command_strip_overlay_visibility_hover_click_and_quick_actions() {
    let tmp = TempDir::new("r28_strip");
    let dir = text_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&dir, Some(&save_dir), false);
    app.logic_tick();
    assert!(app.waiting_text);
    assert!(app.command_strip_visible());
    app.present_frame().unwrap();
    assert_eq!(app.last_command_strip_hits.len(), 11);
    let labels: Vec<&str> = app
        .last_command_strip_hits
        .iter()
        .map(|hit| hit.label.as_str())
        .collect();
    assert_eq!(labels, COMMAND_STRIP_LABELS.to_vec());
    assert!(diag_codes(app.runtime.diagnostics())
        .contains(&"app.command_strip_visuals"));

    // Hover and click Quick Save; empty quick slot writes immediately.
    let quick_save_rect = app.last_command_strip_hits[1].rect;
    let sx = (quick_save_rect.x + quick_save_rect.width / 2) as f32;
    let sy = (quick_save_rect.y + quick_save_rect.height / 2) as f32;
    app.handle_event(&InputEvent::mouse_motion(sx, sy, 0.0, 0.0, None));
    assert_eq!(app.command_strip.hovered_slot, Some(1));
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, sx, sy, None));
    assert!(save_dir.join("qslot_0001.json").is_file());
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "command_strip_action" && e.data.get("slot") == Some(&json!(1))));
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, sx, sy, None));
    assert!(app.command_strip_visible());

    // Default quick-save confirmation is off: Quick Save overwrites the
    // existing slot immediately and the command strip stays visible.
    app.present_frame().unwrap();
    let quick_save_rect = app.last_command_strip_hits[1].rect;
    let sx = (quick_save_rect.x + quick_save_rect.width / 2) as f32;
    let sy = (quick_save_rect.y + quick_save_rect.height / 2) as f32;
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, sx, sy, None));
    assert!(!app.system_active);
    assert!(app.waiting_text);
    assert!(app.command_strip_visible());
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, sx, sy, None));
    app.present_frame().unwrap();
    assert_eq!(app.last_command_strip_hits.len(), 11);

    // Default quick-load confirmation is off: Quick Load loads directly.
    app.runtime.vm.vars.set(105, 999).unwrap();
    let quick_load_rect = app.last_command_strip_hits[0].rect;
    let lx = (quick_load_rect.x + quick_load_rect.width / 2) as f32;
    let ly = (quick_load_rect.y + quick_load_rect.height / 2) as f32;
    app.handle_event(&InputEvent::mouse_motion(lx, ly, 0.0, 0.0, None));
    assert_eq!(app.command_strip.hovered_slot, Some(0));
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, lx, ly, None));
    assert!(!app.system_active);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 42);
    app.logic_tick();
    assert!(app.command_strip_visible());
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, lx, ly, None));

    // Hidden on title/system/backlog/menu modal/no-text states.
    app.open_system_page(SystemPage::Main, 0);
    assert!(!app.command_strip_visible());
    app.present_frame().unwrap();
    assert!(app.last_command_strip_hits.is_empty());
    app.close_system_menu();
    assert!(app.command_strip_visible());
    app.open_backlog_from_backspace();
    assert_eq!(app.system_page, SystemPage::Backlog);
    assert!(!app.command_strip_visible());
    app.present_frame().unwrap();
    assert!(app.last_command_strip_hits.is_empty());
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    assert!(app.command_strip_visible());
    app.runtime.vm.current_menu = Some(json!({
        "options": ["Yes", "No"],
        "prompt": "Choose",
        "selected_index": 0,
        "hits": []
    }));
    assert!(!app.command_strip_visible());
    app.present_frame().unwrap();
    assert!(app.last_command_strip_hits.is_empty());
    app.runtime.vm.current_menu = None;
    app.advance_text();
    assert!(!app.waiting_text);
    assert!(!app.command_strip_visible());
    app.present_frame().unwrap();
    assert!(app.last_command_strip_hits.is_empty());
    // Clicking the hidden strip area does not trigger command-strip actions.
    let before = event_count(&app, "command_strip_action");
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, lx, ly, None));
    assert_eq!(event_count(&app, "command_strip_action"), before);
    app.close();

    // Title screen hides command strip too.
    let mut title_app = app_for(&dir, Some(&save_dir), true);
    assert!(title_app.title_menu_active);
    assert!(!title_app.command_strip_visible());
    title_app.present_frame().unwrap();
    assert!(title_app.last_command_strip_hits.is_empty());
    title_app.close();
}

#[test]
fn backlog_held_repeat_uses_30_initial_then_15_interval_and_resets() {
    assert_eq!(HELD_REPEAT_INITIAL_DELAY_FRAMES, 30);
    assert_eq!(HELD_REPEAT_INTERVAL_FRAMES, 15);
    let mut repeat = HeldRepeat::backlog(2);
    assert_eq!(repeat.delay, 30);
    assert_eq!(repeat.repeat_interval, 15);
    assert!(repeat.edge(true));
    for _ in 0..29 {
        assert!(!repeat.tick(true));
    }
    assert!(repeat.tick(true));
    assert_eq!(repeat.remaining, 15);
    for _ in 0..14 {
        assert!(!repeat.tick(true));
    }
    assert!(repeat.tick(true));
    assert_eq!(repeat.remaining, 15);
    repeat.reset();
    assert!(!repeat.tick(true));

    let tmp = TempDir::new("r28_repeat");
    let dir = text_game(&tmp, "game");
    let mut app = app_for(&dir, None, false);
    app.logic_tick();
    assert!(app.waiting_text);
    app.backlog = (0..25)
        .map(|index| BacklogEntry {
            tick: index,
            speaker: Some("A".into()),
            text: format!("Entry {index}"),
            signature: format!("{index}|A|Entry {index}"),
        })
        .collect();
    app.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    assert_eq!(app.system_page, SystemPage::Backlog);
    app.system_scroll = 10;
    // Up edge steps immediately, then 30-frame initial delay, then 15-frame interval.
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert_eq!(app.system_scroll, 9);
    for _ in 0..29 {
        app.logic_tick();
    }
    assert_eq!(app.system_scroll, 9);
    app.logic_tick();
    assert_eq!(app.system_scroll, 8);
    for _ in 0..14 {
        app.logic_tick();
    }
    assert_eq!(app.system_scroll, 8);
    app.logic_tick();
    assert_eq!(app.system_scroll, 7);
    // Release resets so next press acts immediately and restarts the delay.
    app.handle_event(&InputEvent::keyup(SDLK_UP));
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.system_scroll, 8);
    for _ in 0..29 {
        app.logic_tick();
    }
    assert_eq!(app.system_scroll, 8);
    app.logic_tick();
    assert_eq!(app.system_scroll, 9);
    for _ in 0..14 {
        app.logic_tick();
    }
    assert_eq!(app.system_scroll, 9);
    app.logic_tick();
    assert_eq!(app.system_scroll, 10);
    // Closing the modal resets held-repeat state; further ticks do not scroll.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    let actions_before = event_count(&app, "input_action");
    for _ in 0..40 {
        app.logic_tick();
    }
    assert_eq!(app.system_scroll, 10);
    assert!(event_count(&app, "input_action") >= actions_before);
    app.handle_event(&InputEvent::keyup(SDLK_DOWN));
    app.close();

    // Save/load slot lists also use held repeat: 30 initial then 15 repeat.
    let mut app = app_for(&dir, None, false);
    app.logic_tick();
    app.open_system_page(SystemPage::Save, 0);
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.system_selected_index, 1);
    for _ in 0..29 {
        app.logic_tick();
    }
    assert_eq!(app.system_selected_index, 1);
    app.logic_tick();
    assert_eq!(app.system_selected_index, 2);
    // The row ends here, so the later repeats show only as input actions.
    let fired = event_count(&app, "input_action");
    for _ in 0..14 {
        app.logic_tick();
    }
    assert_eq!(event_count(&app, "input_action"), fired);
    app.logic_tick();
    assert_eq!(event_count(&app, "input_action"), fired + 1);
    assert_eq!(app.system_selected_index, 2);
    app.handle_event(&InputEvent::keyup(SDLK_RIGHT));
    app.close();
}

#[test]
fn a_config_with_only_a_frame_delay_loads_with_the_default_wait_setting() {
    // No override by default: the delay follows the line and the wait setting.
    assert_eq!(PlayOptions::default().auto_delay_frames, -1);
    assert_eq!(GameConfig::default().config_version, CONFIG_VERSION);

    let legacy = GameConfig::from_json(&json!({
        "format": CONFIG_FORMAT,
        "auto_delay_frames": 30
    }))
    .unwrap();
    assert_eq!(legacy.auto_wait, None);
    assert_eq!(legacy.config_version, CONFIG_VERSION);
    let serialized = GameConfig::default().to_json();
    assert_eq!(serialized["config_version"], json!(CONFIG_VERSION));
    assert!(serialized.get("auto_delay_frames").is_none());

    let tmp = TempDir::new("r28_auto_migrate");
    let dir = text_game(&tmp, "game");
    let old_path = tmp.path.join("old_config.json");
    fs::write(
        &old_path,
        serde_json::to_string_pretty(&json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "auto_delay_frames": 45,
            "audio": false,
            "font": false
        }))
        .unwrap(),
    )
    .unwrap();
    let runtime = runtime_for(&dir);
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            config_path: Some(old_path.to_string_lossy().into_owned()),
            config_enabled: true,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    assert_eq!(app.auto_delay_frames, -1);
    assert_eq!(app.auto_wait, 1);
    app.open_system_page(SystemPage::Config, 0);
    assert!(app
        .system_menu_options()
        .iter()
        .any(|option| option == "Auto Wait: 1"));
    app.close();
}
