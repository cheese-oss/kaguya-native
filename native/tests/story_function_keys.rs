//! Story-scene F5-F9 keys, F10/F11 behaviour and silent quick-save feedback,
//! using synthetic data only.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDLK_ESCAPE, SDLK_F1, SDLK_F10, SDLK_F11, SDLK_F12, SDLK_F2, SDLK_F3, SDLK_F4,
    SDLK_F5, SDLK_F6, SDLK_F7, SDLK_F8, SDLK_F9, SDLK_LCTRL, SDLK_TAB, Sdl, SyntheticSDL3,
};
use kaguya_native::ui_pack::UiPack;
use serde_json::{Value, json};

struct Fixture {
    _tmp: TempDir,
    dir: PathBuf,
    save_dir: PathBuf,
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let mut payload = Vec::new();
    for word in [
        command_index, 0, -1, -1, -1, -1, -1, -1, -1, line,
    ] {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn write_game(name: &str, script: Vec<u8>, with_choices: bool) -> Fixture {
    let tmp = TempDir::new(name);
    let dir = tmp.path.join("game");
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Narrator")];
    message.messages = vec![MessageItem::text("A story line")];
    if with_choices {
        message.choices = vec![cp932("Yes"), cp932("No")];
        message.commands = vec![(0, vec![0])];
    } else {
        message.commands = vec![(0, vec![0])];
    }
    write_game_dir(
        &dir,
        &params,
        &message,
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    let save_dir = tmp.path.join("saves");
    Fixture {
        _tmp: tmp,
        dir,
        save_dir,
    }
}

fn text_fixture(name: &str) -> Fixture {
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
    write_game(name, script, false)
}

fn menu_fixture(name: &str) -> Fixture {
    let mut payload = vec![0xFF, 2];
    for value in [0, 1, 0, 0, -1, -1, -1, -1, -1, -1, -1, 1] {
        payload.extend_from_slice(&i32le(value));
    }
    let script = build_script(
        &[instruction(0x08, &payload)],
        2,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    write_game(name, script, true)
}

fn app_for(f: &Fixture, ui_pack: Option<Value>) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        &f.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("A".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let mut app = InteractiveApp::new(
        runtime,
        Sdl::new(SyntheticSDL3::new((1280, 720))),
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(f.save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            ui_pack: ui_pack.map(|value| UiPack::from_value(&value).unwrap()),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    app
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

fn press(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown(key));
    app.handle_event(&InputEvent::keyup(key));
    settle(app);
}

fn quick_files(f: &Fixture) -> Vec<String> {
    let Ok(entries) = fs::read_dir(&f.save_dir) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .filter(|name| name.starts_with("qsave") && name.ends_with(".dat"))
        .collect();
    names.sort();
    names
}

#[test]
fn f5_and_f6_open_save_and_load_from_story_text_and_choice() {
    let f = text_fixture("story_f5_f6");
    let mut app = app_for(&f, None);
    assert!(app.waiting_text);
    press(&mut app, SDLK_F5);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(app.runtime.queued_scenes.iter().any(|key| key == "save screen"));
    assert!(app.waiting_text, "the story line stays waiting");
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.system_active);
    press(&mut app, SDLK_F6);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    assert!(app.runtime.queued_scenes.iter().any(|key| key == "load screen"));
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.system_active);
    assert!(app.waiting_text);

    // The same keys work while a script choice menu is waiting.
    let f = menu_fixture("story_f5_f6_menu");
    let mut app = app_for(&f, None);
    assert!(app.runtime.vm.current_menu.is_some());
    press(&mut app, SDLK_F5);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Save);
    press(&mut app, SDLK_ESCAPE);
    press(&mut app, SDLK_F6);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    press(&mut app, SDLK_ESCAPE);
    assert!(app.runtime.vm.current_menu.is_some());
}

#[test]
fn f7_f8_quick_save_and_load_and_silent_feedback() {
    let f = text_fixture("story_f7_f8");
    let mut app = app_for(&f, None);
    assert!(app.waiting_text);
    let snapshot_before = app.runtime.snapshot();
    let frame_before = app.present_frame().unwrap();

    press(&mut app, SDLK_F7);
    assert_eq!(quick_files(&f), vec!["qsave01.dat"]);
    assert_eq!(app.quick_load_cursor, Some(0));
    assert!(app.runtime.queued_scenes.iter().any(|key| key == "quick save"));
    // Silent and invisible: no message, box, overlay or changed picture.
    assert!(app.system_message.is_none());
    assert!(app.open_message().is_none());
    assert!(!app.system_active);
    assert!(!app.pause_active);
    assert!(app.waiting_text);
    assert_eq!(app.runtime.snapshot(), snapshot_before);
    let frame_after = app.present_frame().unwrap();
    assert_eq!(frame_before.rgba, frame_after.rgba, "the screen stays as it was");

    // Change a variable, then F8 loads the saved state (var 105 is 42 again).
    app.runtime.vm.vars.set(105, 99).unwrap();
    press(&mut app, SDLK_F8);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 42);
    app.logic_tick();
    assert!(app.waiting_text || app.runtime.vm.current_menu.is_some());
    assert!(app.system_message.is_none());
    assert!(app.open_message().is_none());
    app.close();
}

#[test]
fn choice_menu_stays_waiting_after_f7() {
    let f = menu_fixture("story_f7_menu");
    let mut app = app_for(&f, None);
    assert!(app.runtime.vm.current_menu.is_some());
    let before = app.runtime.vm.current_menu.clone();
    press(&mut app, SDLK_F7);
    assert_eq!(quick_files(&f), vec!["qsave01.dat"]);
    assert_eq!(app.runtime.vm.current_menu, before, "no option was chosen");
    assert!(app.system_message.is_none());
    assert!(!app.system_active);
    app.close();
}

#[test]
fn holding_f7_saves_once_per_rising_edge_and_ctrl_is_ignored() {
    let f = text_fixture("story_f7_hold");
    let mut app = app_for(&f, None);
    app.handle_event(&InputEvent::keydown(SDLK_F7));
    for _ in 0..12 {
        app.handle_event(&InputEvent::keydown_full(SDLK_F7, 0, true, 0));
        app.logic_tick();
    }
    // Even a synthetic non-repeat keydown while the key is still held is not
    // a new press.
    app.handle_event(&InputEvent::keydown(SDLK_F7));
    assert_eq!(quick_files(&f), vec!["qsave01.dat"]);
    assert_eq!(app.quick_load_cursor, Some(0));
    app.handle_event(&InputEvent::keyup(SDLK_F7));
    app.handle_event(&InputEvent::keydown(SDLK_F7));
    app.handle_event(&InputEvent::keyup(SDLK_F7));
    assert_eq!(quick_files(&f), vec!["qsave01.dat", "qsave02.dat"]);
    assert_eq!(app.quick_load_cursor, Some(1));
    app.close();

    let f = text_fixture("story_f7_ctrl");
    let mut app = app_for(&f, None);
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    press(&mut app, SDLK_F7);
    app.handle_event(&InputEvent::keyup(SDLK_LCTRL));
    assert!(quick_files(&f).is_empty());
    assert_eq!(app.quick_load_cursor, None);
    // Releasing Ctrl allows F7 again.
    press(&mut app, SDLK_F7);
    assert_eq!(quick_files(&f), vec!["qsave01.dat"]);
    app.close();
}

#[test]
fn f9_opens_likability_only_when_enabled() {
    let f = text_fixture("story_f9_enabled");
    let enabled_pack = json!({
        "schema_version": 1,
        "display_labels": {"likability": {"overview_heading": "Status"}}
    });
    let mut app = app_for(&f, Some(enabled_pack));
    assert!(app.waiting_text);
    press(&mut app, SDLK_F9);
    assert!(app.likability_active);
    assert!(app.runtime.queued_scenes.iter().any(|key| key == "likability screen"));
    press(&mut app, SDLK_ESCAPE);
    assert!(!app.likability_active);
    assert!(app.waiting_text);
    app.close();

    let f = text_fixture("story_f9_disabled");
    let mut app = app_for(&f, None);
    let events_before = app.runtime.events().len();
    press(&mut app, SDLK_F9);
    assert!(!app.likability_active);
    assert!(app.waiting_text);
    assert!(!app
        .runtime
        .events()
        .iter()
        .skip(events_before)
        .any(|event| event.kind == "likability_open"));
    press(&mut app, SDLK_F5);
    assert!(app.system_active);
    press(&mut app, SDLK_ESCAPE);
    app.close();
}

#[test]
fn other_function_keys_do_nothing_in_story() {
    let f = text_fixture("story_other_keys");
    let mut app = app_for(&f, None);
    assert!(app.waiting_text);
    for key in [SDLK_F1, SDLK_F2, SDLK_F3, SDLK_F4, SDLK_F12] {
        let snapshot = app.runtime.snapshot();
        press(&mut app, key);
        assert_eq!(app.runtime.snapshot(), snapshot, "key {key:#x}");
        assert!(!app.system_active, "key {key:#x}");
        assert!(!app.music_mode_active, "key {key:#x}");
        assert!(!app.pause_active, "key {key:#x}");
        assert!(app.waiting_text, "key {key:#x}");
        assert!(app.system_message.is_none(), "key {key:#x}");
        assert!(quick_files(&f).is_empty(), "key {key:#x}");
    }
    app.close();
}

#[test]
fn overlays_own_the_input_and_ignore_story_function_keys() {
    let f = text_fixture("story_overlay_keys");
    let mut app = app_for(&f, None);
    press(&mut app, SDLK_ESCAPE); // story system-menu overlay
    assert!(app.system_active);
    press(&mut app, SDLK_F7);
    assert!(quick_files(&f).is_empty());
    assert_eq!(app.quick_load_cursor, None);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Main);
    app.close();
}

fn full_screen(app: &InteractiveApp) -> bool {
    app.sdl.is_fullscreen()
}

#[test]
fn f11_twice_in_a_story_changes_only_the_display_mode() {
    let f = text_fixture("story_f11");
    let mut app = app_for(&f, None);
    let snapshot = app.runtime.snapshot();
    press(&mut app, SDLK_F11);
    assert!(full_screen(&app));
    press(&mut app, SDLK_F11);
    assert!(!full_screen(&app));
    assert_eq!(app.runtime.snapshot(), snapshot);
    assert!(app.waiting_text && !app.system_active);
    app.close();
}

#[test]
fn f11_leaves_menus_and_confirmations_as_they_are() {
    let f = menu_fixture("menu_f11");
    let mut app = app_for(&f, None);
    let snapshot = app.runtime.snapshot();
    press(&mut app, SDLK_F11);
    assert!(full_screen(&app));
    assert_eq!(app.runtime.snapshot(), snapshot);

    // In the system menu and on one of its pages.
    press(&mut app, SDLK_ESCAPE);
    let page = app.system_page;
    press(&mut app, SDLK_F11);
    assert!(!full_screen(&app));
    assert!(app.system_active);
    assert_eq!(app.system_page, page);
    press(&mut app, SDLK_ESCAPE);

    // An open confirmation stays unanswered.
    press(&mut app, SDLK_F5);
    press(&mut app, SDLK_F6);
    assert!(app.system_active);
    let page = app.system_page;
    press(&mut app, SDLK_F11);
    assert!(full_screen(&app));
    assert!(app.system_active);
    assert_eq!(app.system_page, page);
    app.close();
}

#[test]
fn f10_opens_and_closes_the_system_menu() {
    for f in [text_fixture("story_f10"), menu_fixture("menu_f10")] {
        let mut app = app_for(&f, None);
        let snapshot = app.runtime.snapshot();
        press(&mut app, SDLK_F10);
        assert!(app.system_active);
        assert_eq!(app.system_page, SystemPage::Main);
        press(&mut app, SDLK_F10);
        assert!(!app.system_active);
        assert_eq!(app.runtime.snapshot(), snapshot);
        app.close();
    }
}

#[test]
fn f10_closes_the_menu_tab_opened() {
    let f = text_fixture("story_tab_f10");
    let mut app = app_for(&f, None);
    press(&mut app, SDLK_TAB);
    assert!(app.system_active);
    press(&mut app, SDLK_F10);
    assert!(!app.system_active);
    app.close();
}

#[test]
fn ctrl_suppresses_f10_and_f11() {
    let f = text_fixture("story_ctrl_f10");
    let mut app = app_for(&f, None);
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    press(&mut app, SDLK_F10);
    press(&mut app, SDLK_F11);
    assert!(!app.system_active);
    assert!(!full_screen(&app));
    app.handle_event(&InputEvent::keyup(SDLK_LCTRL));
    app.close();
}

#[test]
fn holding_f11_or_f10_switches_once() {
    let f = text_fixture("story_held_f10");
    let mut app = app_for(&f, None);
    for key in [SDLK_F11, SDLK_F10] {
        app.handle_event(&InputEvent::keydown(key));
        for _ in 0..120 {
            let mut repeat = InputEvent::keydown(key);
            repeat.repeat = true;
            app.handle_event(&repeat);
            app.logic_tick();
        }
        app.handle_event(&InputEvent::keyup(key));
    }
    assert!(full_screen(&app));
    assert!(app.system_active);
    app.close();
}

#[test]
fn f5_and_f6_do_nothing_on_the_save_and_load_screens() {
    let f = text_fixture("story_f5_on_save_screen");
    let mut app = app_for(&f, None);
    for (open, page) in [(SDLK_F5, SystemPage::Save), (SDLK_F6, SystemPage::Load)] {
        press(&mut app, open);
        assert_eq!(app.system_page, page);
        let snapshot = app.runtime.snapshot();
        let selected = app.system_selected_index;
        for key in [SDLK_F5, SDLK_F6] {
            press(&mut app, key);
            assert!(app.system_active);
            assert_eq!(app.system_page, page);
            assert_eq!(app.system_selected_index, selected);
            assert_eq!(app.runtime.snapshot(), snapshot);
        }
        // F10 has no menu to open or close here.
        press(&mut app, SDLK_F10);
        assert!(app.system_active);
        assert_eq!(app.system_page, page);
        press(&mut app, SDLK_F11);
        assert_eq!(app.system_page, page);
        press(&mut app, SDLK_ESCAPE);
    }
    app.close();
}

#[test]
fn f11_on_the_title_screen_and_in_a_gallery() {
    let f = text_fixture("story_f11_title");
    let mut app = app_for(&f, None);
    app.handle_menu_command(kaguya_native::system::MenuCommand::Title);
    assert!(app.title_menu_active);
    press(&mut app, SDLK_F11);
    assert!(full_screen(&app));
    assert!(app.title_menu_active && !app.system_active);

    press(&mut app, SDLK_F1); // the title's music gallery
    assert!(app.music_gallery_active);
    press(&mut app, SDLK_F11);
    assert!(!full_screen(&app));
    assert!(app.music_gallery_active);
    app.close();
}
