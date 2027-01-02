#[path = "common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{
    InteractiveApp, PlayOptions, SystemPage, generic_confirm_overlay_layout,
};
use kaguya_native::audio::FakeAudioBackend;
use kaguya_native::binary::Diagnostic;
use kaguya_native::persistence::{SaveStore, SlotFamily};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_DELETE, SDLK_DOWN, SDLK_ESCAPE,
    SDLK_HOME, SDLK_LEFT, SDLK_PAGEDOWN, SDLK_RETURN, SDLK_RIGHT, SDLK_S, SDLK_TAB, SDLK_UP, Sdl,
    SyntheticSDL3,
};
use kaguya_native::ui::{LIKABILITY_GEOMETRY, TRANSPARENCY_POPUP, scaled_rect};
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

fn rect_contains(outer: kaguya_native::ui::Rect, inner: kaguya_native::ui::Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.right() <= outer.right()
        && inner.bottom() <= outer.bottom()
}

#[allow(dead_code)]
fn rects_overlap(a: kaguya_native::ui::Rect, b: kaguya_native::ui::Rect) -> bool {
    a.x < b.right() && b.x < a.right() && a.y < b.bottom() && b.y < a.bottom()
}

#[allow(dead_code)]
fn assert_clean_likability_regions(app: &InteractiveApp) {
    let forbidden = [
        "title data unknown",
        "placeholder",
        "likability_geometry",
        "details visible",
        "affection: [",
    ];
    for region in &app.last_likability_text_regions {
        assert!(
            rect_contains(region.bounds, region.content),
            "region {} text {:?} content {:?} escapes bounds {:?}",
            region.role,
            region.text,
            region.content,
            region.bounds
        );
        let lower = region.text.to_lowercase();
        for token in forbidden {
            assert!(
                !lower.contains(token),
                "debug/placeholder copy {token:?} leaked on screen in region {}: {:?}",
                region.role,
                region.text
            );
        }
    }
    for index in 0..app.last_likability_hits.len() {
        let role = format!("button_{index}");
        let region = app
            .last_likability_text_regions
            .iter()
            .find(|region| region.role == role)
            .unwrap_or_else(|| panic!("missing likability text region {role}"));
        let hit = &app.last_likability_hits[index];
        assert_eq!(region.bounds, hit.rect);
        assert!(
            rect_contains(hit.rect, region.content),
            "{role} text {:?} content {:?} escapes hit rect {:?}",
            region.text,
            region.content,
            hit.rect
        );
        assert!(!region.text.is_empty(), "{role} must have fitted label text");
    }
    for region in app
        .last_likability_text_regions
        .iter()
        .filter(|region| region.role != "button_7" && region.role != "button_5"
            && region.role != "button_6" && region.role != "button_8")
    {
        if region.role.starts_with("button_") {
            continue;
        }
        for hit in &app.last_likability_hits {
            assert!(
                !rects_overlap(region.content, hit.rect),
                "text {:?} content {:?} overlaps interactive hit {:?}",
                region.text,
                region.content,
                hit.rect
            );
        }
    }
}

fn wav_voice(samples: usize) -> Vec<u8> {
    let mut raw = Vec::new();
    for _ in 0..samples {
        raw.extend_from_slice(&500i16.to_le_bytes());
    }
    let mut wav = b"RIFF".to_vec();
    let file_size = 4 + (8 + 16) + (8 + raw.len());
    wav.extend_from_slice(&u32le(file_size as u32));
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&u32le(16));
    wav.extend_from_slice(&u16le(1)); // PCM
    wav.extend_from_slice(&u16le(1)); // mono
    wav.extend_from_slice(&u32le(8000));
    wav.extend_from_slice(&u32le(16000));
    wav.extend_from_slice(&u16le(2));
    wav.extend_from_slice(&u16le(16));
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&u32le(raw.len() as u32));
    wav.extend_from_slice(&raw);
    wav
}

fn voice_game(tmp: &TempDir, name: &str) -> PathBuf {
    let dir = tmp.path.join(name);
    let words = [0i32, 0, -1, -1, -1, -1, -1, -1, -1, 1];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    let script = build_script(
        &[
            instruction(0x07, &payload),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Hello").voices(&["v1.ogg"])];
    message.commands = vec![(0, vec![0])];
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("v1.ogg".into()),
    ];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("voice.arc".into(), "DVD-ROM".into()),
    ];
    let wav = wav_voice(8000);
    write_game_dir(
        &dir,
        &params,
        &message,
        &[
            AssetSpec::new("scr", "main.scr", &script),
            AssetSpec::new("voice", "v1.ogg", &wav),
        ],
    );
    dir
}

#[test]
fn save_load_true_pagination_maps_actions_and_title_continue_page() {
    let tmp = TempDir::new("r29_pages");
    let dir = text_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");
    let store = SaveStore::new(&dir, Some(&save_dir));
    let mut runtime = runtime_for(&dir);
    runtime.run(2, None).unwrap();
    for (slot, title) in [
        (1u32, "NormalOne"),
        (6, "NormalSix"),
        (7, "NormalSeven"),
        (8, "NormalEight"),
        (12, "NormalTwelve"),
    ] {
        // The lists show the comment, so make each slot's message tell it apart.
        runtime.vm.current_text.as_mut().unwrap()["text"] = json!(title);
        runtime.vm.save_metadata = json!({"title": title, "point_value": null});
        store
            .save_runtime_slot(&mut runtime, slot, None, None)
            .unwrap();
    }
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
    assert!(app.system_menu_title().starts_with("SAVE [NORMAL] — page 0001"));
    let page1 = app.system_menu_options();
    assert_eq!(page1.len(), 6);
    assert!(page1[0].contains("Slot 01") && page1[0].contains("NormalOne"));
    assert!(page1[5].contains("Slot 06") && page1[5].contains("NormalSix"));
    assert!(!page1.iter().any(|line| line.contains("Slot 07")));
    assert!(!page1.iter().any(|line| line.contains("Slot 12")));

    // Arrows stop at the grid's edge and do not change the page.
    for _ in 0..12 {
        app.handle_event(&InputEvent::keydown(SDLK_DOWN));
        app.handle_event(&InputEvent::keyup(SDLK_DOWN));
        app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
        app.handle_event(&InputEvent::keyup(SDLK_RIGHT));
    }
    assert_eq!(app.system_selected_index, 5);
    assert!(app.system_menu_title().starts_with("SAVE [NORMAL] — page 0001"));

    // PgDn switches to page 2, slots 7-12, preserving cell 5 -> slot 12.
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.save_load_page.page(), 1);
    assert_eq!(app.system_selected_index, 5);
    assert!(app.system_menu_title().starts_with("SAVE [NORMAL] — page 0002"));
    let page2 = app.system_menu_options();
    assert_eq!(page2.len(), 6);
    assert!(page2[0].contains("Slot 07") && page2[0].contains("NormalSeven"));
    assert!(page2[5].contains("Slot 12") && page2[5].contains("NormalTwelve"));
    assert!(!page2.iter().any(|line| line.contains("Slot 01")));

    // Save action on page 2 row 0 maps to real slot 7 overwrite prompt.
    app.system_selected_index = 0;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    assert_eq!(app.system_menu_options()[0], "Overwrite Slot 7");
    // Cancel preserves page 2 and row 0.
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    assert_eq!(app.save_load_page.page(), 1);
    assert_eq!(app.system_selected_index, 0);
    assert!(app.system_menu_title().contains("page 0002"));

    // Delete prompt on page 2 row 1 maps to Slot 8 and returns there on cancel.
    app.system_selected_index = 1;
    app.handle_event(&InputEvent::keydown(SDLK_DELETE));
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteSlot);
    assert_eq!(app.system_menu_options()[0], "Delete Slot 8");
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    assert_eq!(app.save_load_page.page(), 1);
    assert_eq!(app.system_selected_index, 1);

    // Delete page 2 row 0 -> real slot 7 only; page 1 slot 1 stays.
    app.system_selected_index = 0;
    app.handle_event(&InputEvent::keydown(SDLK_DELETE));
    assert_eq!(app.system_menu_options()[0], "Delete Slot 7");
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::Save);
    assert_eq!(app.save_load_page.page(), 1);
    assert!(!save_dir.join("slot_0007.json").exists());
    assert!(save_dir.join("slot_0001.json").is_file());

    // Quick and auto are one-page categories of the Load screen.
    app.open_system_page(SystemPage::Load, 0);
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, kaguya_native::system::SaveLoadTab::Quick);
    assert_eq!(app.save_load_page.page(), 0);
    assert!(app.system_menu_title().starts_with("LOAD [QUICK] — page 0001"));
    let quick = app.system_menu_options();
    assert_eq!(quick.len(), 6);
    assert!(quick[0].contains("クイックセーブ01"));
    app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(app.save_load_page.page(), 0);
    assert_eq!(app.system_selected_index, 0);
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, kaguya_native::system::SaveLoadTab::Auto);
    assert!(app.system_menu_title().starts_with("LOAD [AUTO] — page 0001"));
    let auto_opts = app.system_menu_options();
    assert_eq!(auto_opts.len(), 6);
    assert!(auto_opts[0].contains("オートセーブ01"));
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert_eq!(app.save_load_tab, kaguya_native::system::SaveLoadTab::Normal);
    assert_eq!(app.save_load_page.page(), 0);
    app.close();

    // Load action on page 2 row 1 maps to real slot 8 and loads its payload.
    let mut load_app = app_for(&dir, Some(&save_dir), false);
    load_app.logic_tick();
    load_app.open_system_page(SystemPage::Load, 0);
    load_app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(load_app.save_load_page.page(), 1);
    load_app.system_selected_index = 1; // real slot 8
    load_app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(load_app.system_page, SystemPage::ConfirmLoad);
    load_app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!load_app.system_active);
    assert!(load_app.waiting_text);
    assert!(load_app.runtime.events().iter().any(|e| {
        e.kind == "load_slot" && e.data.get("slot") == Some(&json!(8))
    }));
    assert!(load_app.logs.iter().any(|line| line.contains("NormalEight")));
    load_app.close();

    // Title Continue always opens the load screen at page 1 row 1 without
    // auto-selecting an existing save; the player navigates to page 2 row 1.
    store.delete_slot(1).unwrap();
    store.delete_slot(7).unwrap();
    let mut title_app = app_for(&dir, Some(&save_dir), true);
    title_app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    title_app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(title_app.system_page, SystemPage::Load);
    assert_eq!(title_app.save_load_page.page(), 0);
    assert_eq!(title_app.system_selected_index, 0);
    title_app.handle_event(&InputEvent::keydown(SDLK_PAGEDOWN));
    assert_eq!(title_app.save_load_page.page(), 1);
    title_app.system_selected_index = 1;
    assert!(title_app.system_menu_title().starts_with("LOAD [NORMAL] — page 0002"));
    assert!(title_app.system_menu_options()[1].contains("Slot 08"));
    title_app.close();
}

#[test]
fn command_strip_skip_toggles_voice_replays_and_vetoes() {
    let tmp = TempDir::new("r29_voice_skip");
    let dir = voice_game(&tmp, "voice");
    let runtime = runtime_for(&dir);
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: true,
            audio_sample_rate: 8000,
            font: false,
            window_size: Some((320, 240)),
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    app.setup_display();
    app.logic_tick();
    assert!(app.waiting_text);
    // Second tick presents the message voice list and starts playback.
    app.logic_tick();
    app.runtime.sync_last_voice_event();
    assert!(app.runtime.last_voice_event.is_some());
    assert!(app
        .audio_player
        .as_ref()
        .unwrap()
        .active_key_labels()
        .contains(&"voice".into()));
    // Consume the 1-second 8k synthetic WAV so the voice channel finishes.
    app.update_audio(Some(8000));
    assert!(!app
        .audio_player
        .as_ref()
        .unwrap()
        .active_key_labels()
        .contains(&"voice".into()));

    // Voice command replays the last clip from the start on the voice channel.
    app.command_strip_activate(6);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "voice_replay"
            && e.data.get("skipped") == Some(&json!(false))
            && e.data.get("replayed") == Some(&json!(true))
    }));
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.voice_replay"));
    let player = app.audio_player.as_ref().unwrap();
    assert!(player.active_key_labels().contains(&"voice".into()));
    assert_eq!(player.voice_channel_position(), Some(0.0));
    app.update_audio(Some(100));
    assert!(app
        .audio_player
        .as_ref()
        .unwrap()
        .voice_channel_position()
        .unwrap()
        > 0.0);
    app.command_strip_activate(6);
    assert_eq!(
        app.audio_player
            .as_ref()
            .unwrap()
            .voice_channel_position(),
        Some(0.0),
        "replay restarts from timestamp 0"
    );

    // Auto-mode bit 2 vetoes replay.
    app.runtime.auto_flags |= 0x02;
    app.auto_mode = true;
    let before = app
        .runtime
        .events()
        .iter()
        .filter(|e| e.kind == "voice_replay")
        .count();
    app.command_strip_activate(6);
    let veto = app
        .runtime
        .events()
        .iter()
        .filter(|e| e.kind == "voice_replay")
        .last()
        .unwrap();
    assert_eq!(veto.data.get("skipped"), Some(&json!(true)));
    assert_eq!(
        veto.data.get("reason"),
        Some(&json!("auto_mode_bit2_set"))
    );
    assert_eq!(
        app.runtime
            .events()
            .iter()
            .filter(|e| e.kind == "voice_replay")
            .count(),
        before + 1
    );
    app.runtime.auto_flags &= !0x02;
    app.auto_mode = false;
    // With no line ready, replay is refused.
    app.runtime.line_ready = 0;
    app.command_strip_activate(6);
    assert!(app.runtime.events().iter().rev().any(|e| {
        e.kind == "voice_replay"
            && e.data.get("skipped") == Some(&json!(true))
            && e.data.get("reason") == Some(&json!("no_line_ready"))
    }));
    app.runtime.line_ready = 1;

    // Skip command toggles the shared skip helper (same as S key).
    app.runtime.vm.shared_option_bits = 0x04;
    app.runtime.vm.audio_state.voice = Some(json!({"file": "v.ogg"}));
    app.command_strip_activate(5);
    assert!(app.skip_mode);
    assert_eq!(app.runtime.skip_flags & 0x02, 0x02);
    assert_eq!(app.runtime.vm.shared_skip_flags & 0x02, 0x02);
    let stop_events = app
        .runtime
        .events()
        .iter()
        .filter(|e| e.kind == "skip_stop_sounds")
        .count();
    assert!(stop_events >= 1);
    assert!(app.runtime.vm.audio_state.voice.is_none());
    app.command_strip_activate(5);
    assert!(!app.skip_mode);
    assert_eq!(app.runtime.skip_flags & 0x02, 0);
    assert_eq!(app.runtime.vm.shared_skip_flags & 0x02, 0);
    assert_eq!(
        app.runtime
            .events()
            .iter()
            .filter(|e| e.kind == "skip_stop_sounds")
            .count(),
        stop_events,
        "disabling skip does not trigger stop side effects again"
    );
    // S key uses same toggle helper.
    app.handle_event(&InputEvent::keydown(SDLK_S));
    assert!(app.skip_mode);
    app.handle_event(&InputEvent::keydown(SDLK_S));
    assert!(!app.skip_mode);
    app.close();

    // No voice clip / no audio player path reports clear diagnostic, no crash.
    let dir2 = text_game(&tmp, "plain");
    let mut plain = app_for(&dir2, None, false);
    plain.logic_tick();
    plain.command_strip_activate(6);
    assert!(plain.runtime.events().iter().any(|e| {
        e.kind == "voice_replay"
            && e.data.get("skipped") == Some(&json!(true))
            && e.data.get("reason") == Some(&json!("no_voice_available"))
    }));
    assert!(diag_codes(plain.runtime.diagnostics())
        .contains(&"app.voice_replay_unavailable"));
    plain.close();
}

#[test]
fn transparency_popup_visible_adjusts_closes_and_hide_restores() {
    let tmp = TempDir::new("r29_transparency");
    let dir = text_game(&tmp, "game");
    let mut app = app_for(&dir, None, false);
    app.logic_tick();
    assert!(app.waiting_text);
    app.runtime.overlay_visible = 7;
    let original_transparency = app.runtime.ui_theme.main_transparency;
    let original_raw =
        kaguya_native::ui::stored_transparency_alpha(original_transparency);
    app.command_strip_activate(7);
    assert!(app.transparency_popup_active);
    assert_eq!(app.runtime.overlay_visible, 0);
    assert!(!app.command_strip_visible());
    assert_eq!(app.transparency_popup_value, original_raw);
    app.present_frame().unwrap();
    assert_eq!(app.last_transparency_hits.len(), 1);
    assert_eq!(
        app.last_transparency_hits[0].rect,
        scaled_rect(TRANSPARENCY_POPUP, 320, 240)
    );
    assert!(app.last_transparency_hits[0].label.contains("Transparency"));
    // Left/Right/Up/Down step the raw 0..255 slider value by 1.
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.transparency_popup_value, original_raw + 1);
    assert_eq!(
        app.runtime.ui_theme.main_transparency_stored,
        Some(original_raw + 1)
    );
    app.handle_event(&InputEvent::keydown(SDLK_LEFT));
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert_eq!(app.transparency_popup_value, original_raw - 1);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.transparency_popup_value, original_raw);
    assert_eq!(
        app.runtime.ui_theme.main_transparency,
        original_transparency
    );
    app.present_frame().unwrap();
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "transparency_popup"
            && e.data.get("state") == Some(&json!("adjust"))));
    // Enter closes popup, restores overlay visibility, and returns command strip.
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.transparency_popup_active);
    assert_eq!(app.runtime.overlay_visible, 7);
    assert!(app.command_strip_visible());
    app.present_frame().unwrap();
    assert!(app.last_transparency_hits.is_empty());
    assert_eq!(app.last_command_strip_hits.len(), 11);

    // Reopen and close with Esc.
    app.command_strip_activate(7);
    app.present_frame().unwrap();
    assert_eq!(app.last_transparency_hits.len(), 1);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.transparency_popup_active);
    assert_eq!(app.runtime.overlay_visible, 7);
    assert!(app.waiting_text);
    assert!(app.command_strip_visible());

    // Reopen: left click inside popup background keeps it open; right-click closes.
    app.command_strip_activate(7);
    app.present_frame().unwrap();
    let rect = app.last_transparency_hits[0].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (rect.x + rect.width / 2) as f32,
        (rect.y + rect.height / 2) as f32,
        None,
    ));
    assert!(app.transparency_popup_active);
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        (rect.x + rect.width / 2) as f32,
        (rect.y + rect.height / 2) as f32,
        None,
    ));
    assert!(!app.transparency_popup_active);
    assert_eq!(app.runtime.overlay_visible, 7);
    assert!(app.command_strip_visible());

    // Hide button erases window and next left click restores without advancing.
    app.command_strip_activate(10);
    assert!(app.message_window_erased);
    assert!(!app.command_strip_visible());
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        20.0,
        20.0,
        None,
    ));
    assert!(!app.message_window_erased);
    assert!(app.waiting_text, "restore click must not advance text");
    assert!(app.command_strip_visible());
    app.close();
}

#[test]
fn likability_screen_geometry_input_and_close() {
    let tmp = TempDir::new("r29_likability");
    let dir = text_game(&tmp, "game");
    let mut app = app_for(&dir, None, false);
    app.logic_tick();
    assert!(app.waiting_text);
    app.command_strip_activate(8);
    assert!(app.likability_active);
    assert!(app.runtime.events().iter().any(|e| e.kind == "likability_open"));
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.likability_fallback"));
    assert!(!app.command_strip_visible());
    app.present_frame().unwrap();
    // Page 0 overview: return ID1 hidden; hits are frame tabs IDs 2..6 + close ID7.
    assert_eq!(app.last_likability_hits.len(), 6);
    let ids: Vec<i32> = app.last_likability_hits.iter().map(|h| h.index).collect();
    assert_eq!(ids, vec![2, 3, 4, 5, 6, 7]);
    for index in 0..5 {
        assert_eq!(
            app.last_likability_hits[index].rect,
            scaled_rect(LIKABILITY_GEOMETRY.memo_tabs[index], 320, 240)
        );
    }
    assert_eq!(
        app.last_likability_hits[5].rect,
        scaled_rect(LIKABILITY_GEOMETRY.close_button, 320, 240)
    );
    assert_eq!(app.last_likability_hits[0].label, "Character 1");
    assert!(app.last_likability_hits[1].label.starts_with("Character "));
    assert_eq!(app.last_likability_hits[5].label, "Close");
    // Fallback layout renders localized labels without old debug/placeholder copy.
    let forbidden = [
        "title data unknown",
        "placeholder",
        "likability_geometry",
        "details visible",
        "affection: [",
    ];
    for region in &app.last_likability_text_regions {
        assert!(rect_contains(region.bounds, region.content));
        let lower = region.text.to_lowercase();
        for token in forbidden {
            assert!(!lower.contains(token), "leaked debug copy {token:?}");
        }
    }
    assert!(!app.logic_tick());
    // Keyboard page navigation: Right/Left/Up/Down cyclic over pages 0..5,
    // Home page 0, Enter toggles overview <-> last non-overview page.
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.likability_page, 1);
    assert_eq!(app.likability_selected, 0);
    assert!(app.likability_detail);
    app.present_frame().unwrap();
    assert_eq!(app.last_likability_hits.len(), 7);
    let ids: Vec<i32> = app.last_likability_hits.iter().map(|h| h.index).collect();
    assert_eq!(ids, vec![1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(
        app.last_likability_hits[0].rect,
        scaled_rect(LIKABILITY_GEOMETRY.return_button, 320, 240)
    );
    app.handle_event(&InputEvent::keydown(SDLK_HOME));
    assert_eq!(app.likability_page, 0);
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert_eq!(app.likability_page, 5);
    assert_eq!(app.likability_selected, 4);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.likability_page, 0);
    // Enter toggles overview <-> last visited non-overview page (page 5).
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.likability_page, 5);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.likability_page, 0);
    app.present_frame().unwrap();
    // Click a memo tab (ID3 -> page 2), return (ID1 -> page 0), close (ID7).
    let tab_rect = app.last_likability_hits[1].rect;
    let click = |app: &mut InteractiveApp, rect: kaguya_native::ui::Rect| {
        app.handle_event(&InputEvent::mouse_button(
            true,
            SDL_BUTTON_LEFT,
            (rect.x + rect.width / 2) as f32,
            (rect.y + rect.height / 2) as f32,
            None,
        ));
    };
    click(&mut app, tab_rect);
    assert_eq!(app.likability_page, 2);
    app.present_frame().unwrap();
    let return_rect = app.last_likability_hits[0].rect;
    click(&mut app, return_rect);
    assert_eq!(app.likability_page, 0);
    app.present_frame().unwrap();
    let close_rect = app.last_likability_hits[5].rect;
    // Clicking hidden return area on page 0 does nothing.
    let hidden_return = scaled_rect(LIKABILITY_GEOMETRY.return_button, 320, 240);
    click(&mut app, hidden_return);
    assert!(app.likability_active);
    click(&mut app, close_rect);
    assert!(!app.likability_active);
    assert!(app.waiting_text);
    assert!(app.command_strip_visible());
    assert!(app.runtime.events().iter().any(|e| e.kind == "likability_close"));
    app.present_frame().unwrap();
    assert!(app.last_likability_hits.is_empty());
    assert!(app.last_likability_text_regions.is_empty());
    assert_eq!(app.last_command_strip_hits.len(), 11);
    app.close();
}

#[test]
fn title_return_confirmation_branches_mouse_keyboard_and_quick_missing() {
    let tmp = TempDir::new("r29_confirm");
    let dir = text_game(&tmp, "game");
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&dir, Some(&save_dir), false);
    app.logic_tick();
    assert!(app.waiting_text);
    // Stop/Title opens a visible confirmation dialog.
    app.command_strip_activate(9);
    assert!(app.title_return_confirm_active);
    assert!(!app.command_strip_visible());
    app.present_frame().unwrap();
    assert_eq!(app.last_title_return_hits.len(), 2);
    assert_eq!(app.last_title_return_hits[0].label, "Yes");
    assert_eq!(app.last_title_return_hits[1].label, "Cancel");
    let expected = generic_confirm_overlay_layout(320, 240, Some("title"), false);
    assert_eq!(app.last_title_return_hits[0].rect, expected.yes);
    assert_eq!(app.last_title_return_hits[1].rect, expected.no);
    // Cancel keyboard path restores game.
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.title_return_confirm_selected, 1);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.title_return_confirm_active);
    assert!(!app.title_menu_active);
    assert!(app.waiting_text);
    assert!(app.command_strip_visible());
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "title_return_confirm" && e.data.get("confirmed") == Some(&json!(false))
    }));
    // Esc cancels too.
    app.command_strip_activate(9);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.title_return_confirm_active);
    assert!(!app.title_menu_active);
    assert!(app.waiting_text);
    // Mouse Cancel path.
    app.command_strip_activate(9);
    app.present_frame().unwrap();
    let cancel_rect = app.last_title_return_hits[1].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (cancel_rect.x + cancel_rect.width / 2) as f32,
        (cancel_rect.y + cancel_rect.height / 2) as f32,
        None,
    ));
    assert!(!app.title_return_confirm_active);
    assert!(!app.title_menu_active);
    assert!(app.waiting_text);
    // Yes returns to title via existing scene-end/title return path.
    app.command_strip_activate(9);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.title_return_confirm_active);
    assert!(app.title_menu_active);
    assert!(!app.waiting_text);
    assert!(!app.command_strip_visible());
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "title_return_confirm" && e.data.get("confirmed") == Some(&json!(true))
    }));
    assert!(app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "scene_end_to_title"));
    app.close();

    // Quick Load missing slot/path shows the modal no-quick-save error and
    // stays in the game after OK.
    let mut quick_app = app_for(&dir, Some(&save_dir), false);
    quick_app.logic_tick();
    assert!(quick_app.command_strip_visible());
    quick_app.command_strip_activate(0);
    assert!(quick_app.system_active);
    assert_eq!(quick_app.system_page, SystemPage::SaveLoadError);
    assert_eq!(quick_app.system_message.as_deref(), Some("There is no quick save yet."));
    assert!(quick_app.runtime.events().iter().any(|e| {
        e.kind == "quick_load" && e.data.get("action") == Some(&json!("missing"))
    }));
    assert!(diag_codes(quick_app.runtime.diagnostics()).contains(&"app.quick_load_missing"));
    quick_app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!quick_app.system_active);
    // Quick Save creates qsave01.dat plus its native sidecar, then default
    // quick-load (confirmation off) loads the cursor slot directly.
    quick_app.command_strip_activate(1);
    assert!(save_dir.join("qsave01.dat").is_file());
    assert!(save_dir.join("qslot_0001.json").is_file());
    assert!(quick_app.runtime.events().iter().any(|e| {
        e.kind == "quick_save" && e.data.get("action") == Some(&json!("saved"))
    }));
    quick_app.command_strip_activate(0);
    assert!(!quick_app.system_active);
    assert!(quick_app.runtime.events().iter().any(|e| {
        e.kind == "quick_load" && e.data.get("action") == Some(&json!("loaded"))
    }));
    quick_app.logic_tick();
    assert!(quick_app.waiting_text);
    quick_app.close();
}
