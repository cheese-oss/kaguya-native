#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::persistence::SaveStore;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{InputEvent, Sdl, SyntheticSDL3};

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn make_game(root: &Path) -> PathBuf {
    let script = build_script(
        &[set_inst(5, 1), set_inst(7, 1), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(
        root,
        &params,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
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

fn app_for(dir: &Path, save_dir: &Path) -> InteractiveApp {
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
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

#[test]
fn slot_options_and_title_continue_use_cached_metadata_until_refresh() {
    let tmp = TempDir::new("r21_cache");
    let dir = make_game(&tmp.path.join("game"));
    let save_dir = tmp.path.join("saves");
    let store = SaveStore::new(&dir, Some(&save_dir));
    let mut saver_runtime = runtime_for(&dir);
    let metadata = store
        .save_runtime_slot(&mut saver_runtime, 1, None, None)
        .unwrap();

    let mut app = app_for(&dir, &save_dir);
    app.open_system_page(SystemPage::Save, 0);
    let first = app.system_menu_options();
    assert!(first[0].contains("Slot 01"));
    assert!(first[0].contains(&metadata.title));
    assert!(app.title_menu_has_saves());

    // Remove the slot directly on disk after the cache is populated. Queries
    // must keep using cached metadata (no per-frame/per-event disk re-read).
    for entry in store.list_slots() {
        if entry.exists {
            let path = store.slot_path(entry.slot).unwrap();
            fs::remove_file(path).unwrap();
        }
    }
    for _ in 0..100 {
        let options = app.system_menu_options();
        assert_eq!(options, first);
        assert!(app.title_menu_has_saves());
    }
    app.present_frame().unwrap();
    assert_eq!(app.last_system_options, first);

    // Opening the page again refreshes once from disk and sees the empty slot.
    app.open_system_page(SystemPage::Save, 0);
    let refreshed = app.system_menu_options();
    assert!(refreshed[0].contains("[empty]"));
    assert!(!app.title_menu_has_saves());
    app.present_frame().unwrap();
    assert_eq!(app.last_system_options, refreshed);

    // Explicit refresh helper also forces a re-read.
    store
        .save_runtime_slot(&mut saver_runtime, 2, None, None)
        .unwrap();
    // Still cached until refresh.
    assert!(!app.title_menu_has_saves());
    app.refresh_slot_entries_cache();
    assert!(app.title_menu_has_saves());
    let refreshed2 = app.system_menu_options();
    assert!(refreshed2[1].contains("Slot 02"));
    assert!(refreshed2[1].contains(&metadata.title));
    app.close();
}

#[test]
fn save_delete_and_title_open_refresh_slot_cache() {
    let tmp = TempDir::new("r21_invalidate");
    let dir = make_game(&tmp.path.join("game"));
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&dir, &save_dir);
    assert!(!app.title_menu_has_saves());

    // Save via app action; cache invalidated/refreshed and title sees it.
    app.open_system_page(SystemPage::Save, 0);
    assert!(app.system_menu_options()[0].contains("[empty]"));
    assert!(app.save_slot(1));
    assert!(app.system_menu_options()[0].contains("Slot 01"));
    // This game sets no title and shows no message: both strings are empty.
    assert!(!app.system_menu_options()[0].contains("[empty]"));
    assert!(app.title_menu_has_saves());

    // Saving slot 2 while cache populated is reflected immediately.
    assert!(app.save_slot(2));
    let options = app.system_menu_options();
    assert!(options[1].contains("Slot 02"));
    assert!(!options[1].contains("[empty]"));

    // Delete refreshes the cache and updates Continue availability.
    assert!(app.delete_slot(1));
    assert!(app.system_menu_options()[0].contains("[empty]"));
    assert!(app.title_menu_has_saves());
    assert!(app.delete_slot(2));
    assert!(app.system_menu_options()[1].contains("[empty]"));
    assert!(!app.title_menu_has_saves());

    // External disk change is picked up when title menu is (re)opened.
    let store = SaveStore::new(&dir, Some(&save_dir));
    let mut runtime = runtime_for(&dir);
    store
        .save_runtime_slot(&mut runtime, 3, None, None)
        .unwrap();
    assert!(!app.title_menu_has_saves()); // still cached
    app.open_title_menu();
    assert!(app.title_menu_active);
    assert!(app.title_menu_has_saves());
    app.close();
}

#[test]
fn many_cached_slots_do_not_reparse_on_repeated_option_queries() {
    let tmp = TempDir::new("r21_many");
    let dir = make_game(&tmp.path.join("game"));
    let save_dir = tmp.path.join("saves");
    let store = SaveStore::new(&dir, Some(&save_dir));
    let mut runtime = runtime_for(&dir);
    for slot in 1..=12u32 {
        store
            .save_runtime_slot(&mut runtime, slot, None, None)
            .unwrap();
    }
    let mut app = app_for(&dir, &save_dir);
    app.open_system_page(SystemPage::Save, 0);
    let baseline = app.system_menu_options();
    assert_eq!(baseline.len(), 6);
    assert!(baseline[0].contains("Slot 01"));
    assert!(baseline[5].contains("Slot 06"));
    assert!(baseline
        .iter()
        .all(|line| line.contains("Slot ") && !line.contains("[empty]")));

    // Corrupt/remove every slot file after the cache is filled. If option
    // generation touched disk/parsed slots per call, output would change or
    // error; cached queries must remain stable and fast.
    for slot in 1..=12u32 {
        let path = store.slot_path(slot).unwrap();
        fs::write(path, b"{not valid json").unwrap();
    }
    for _ in 0..200 {
        assert_eq!(app.system_menu_options(), baseline);
    }
    app.present_frame().unwrap();
    assert_eq!(app.last_system_options, baseline);

    app.open_system_page(SystemPage::Save, 0);
    let reread = app.system_menu_options();
    // Damaged slots read as empty.
    assert!(reread
        .iter()
        .all(|line| line.contains("[empty]")));
    // Page 2 shows slots 7-12, which were saved then corrupted.
    app.handle_event(&InputEvent::keydown(kaguya_native::sdl3::SDLK_PAGEDOWN));
    let page2 = app.system_menu_options();
    assert_eq!(page2.len(), 6);
    assert!(page2[0].contains("Slot 07") && page2[0].contains("[empty]"));
    assert!(page2[1].contains("Slot 08") && page2[1].contains("[empty]"));
    assert!(page2[2].contains("Slot 09") && page2[2].contains("[empty]"));
    app.close();
}
