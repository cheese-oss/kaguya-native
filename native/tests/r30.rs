#[path = "common/mod.rs"]
mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::audio::{
    character_voice_mapping_keys, localize_character_names, voice_filename_matches_key,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{InputEvent, SDL_BUTTON_LEFT, Sdl, SyntheticSDL3};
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

fn character_settings(
    japanese_name: &str,
    voice_key: &str,
    loop_key: Option<&str>,
) -> SettingSpec {
    let mut key_nodes = vec![SettingSpec::leaf(
        "キー",
        &[("Value", voice_key), ("Ext", "ogg"), ("File", "voice.arc")],
    )];
    if let Some(loop_key) = loop_key {
        key_nodes.push(SettingSpec::leaf(
            "キー",
            &[("Value", loop_key), ("Ext", "wav"), ("File", "sed.arc")],
        ));
    }
    SettingSpec {
        name: "キャラクタ".into(),
        values: vec![("Name".into(), japanese_name.into())],
        children: vec![SettingSpec {
            name: "登録".into(),
            values: vec![
                ("Name".into(), japanese_name.into()),
                ("Volume".into(), "95".into()),
                ("Master".into(), "音声".into()),
                ("Using".into(), "True".into()),
            ],
            children: vec![SettingSpec {
                name: "ファイル".into(),
                values: vec![("File".into(), "voice.arc".into())],
                children: key_nodes,
            }],
        }],
    }
}

fn synthetic_sound_tree() -> SettingSpec {
    SettingSpec {
        name: "サウンド設定".into(),
        values: vec![],
        children: vec![
            SettingSpec {
                name: "マスター音量".into(),
                values: vec![],
                children: vec![
                    SettingSpec::leaf("BGM", &[("Value", "40")]),
                    SettingSpec::leaf("効果音", &[("Value", "70")]),
                    SettingSpec::leaf("音声", &[("Value", "80")]),
                ],
            },
            SettingSpec {
                name: "キャラクタ別".into(),
                values: vec![("Enabled".into(), "True".into()), ("Using".into(), "True".into())],
                children: vec![
                    character_settings("アリス", "alice", Some("bgf_alice")),
                    character_settings("ボブ", "bob", None),
                    character_settings("キャラ", "carol", Some("bgf_carol")),
                    character_settings("無効", "dave", None),
                ],
            },
        ],
    }
}

fn localized_message() -> MessageBuilder {
    let mut message = MessageBuilder::default();
    message.names = vec![
        cp932("Alice Localized"),
        cp932("Alice Rare"),
        cp932("Bob Localized"),
        cp932("Loop Wrong"),
    ];
    message.messages = vec![
        MessageItem::text("one").voices(&["alice01.ogg"]),
        MessageItem::text("two").voices(&["voice_alice02.ogg"]),
        MessageItem::text("three").voices(&["bob01.ogg"]),
        MessageItem::text("unreferenced").voices(&["carol01.ogg"]),
        MessageItem::text("invalid-name").voices(&["dave01.ogg"]),
        MessageItem::text("rare").voices(&["alice03.ogg"]),
        MessageItem::text("loop1").voices(&["bgf_alice.wav"]),
        MessageItem::text("loop2").voices(&["bgf_alice.wav"]),
        MessageItem::text("loop3").voices(&["bgf_alice.wav"]),
    ];
    message.commands = vec![
        (0, vec![0]), // Alice Localized
        (0, vec![1]), // Alice Localized (separated token match)
        (1, vec![5]), // Alice Rare (minority)
        (2, vec![2]), // Bob Localized
        (-1, vec![4]), // invalid name_index: dave must not localize
        (3, vec![6]), // bgf_ loop key must be ignored
        (3, vec![7]),
        (3, vec![8]),
    ];
    message
}

fn large_localized_message(message_count: usize) -> MessageBuilder {
    let mut message = MessageBuilder::default();
    message.names = vec![
        cp932("Alice Prime"),
        cp932("Bob Prime"),
        cp932("Alice Rare"),
    ];
    let mut messages = Vec::with_capacity(message_count);
    let mut commands = Vec::with_capacity(message_count);
    for index in 0..message_count {
        let (name_index, voice) = match index % 100 {
            0 => (0, format!("alice_{index:05}.ogg")),
            1 => (1, format!("bob_{index:05}.ogg")),
            2 => (2, format!("alice_rare_{index:05}.ogg")),
            _ => (1, format!("other_{index:05}.ogg")),
        };
        messages.push(
            MessageItem::text(&format!("large line {index}"))
                .voices(&[voice.as_str()]),
        );
        commands.push((name_index, vec![index as i32]));
    }
    message.messages = messages;
    message.commands = commands;
    message
}

fn write_message_game(root: &Path, sound_tree: Option<SettingSpec>, message: MessageBuilder) {
    write_message_game_with_screen(root, sound_tree, message, (320, 240));
}

fn write_message_game_with_screen(
    root: &Path,
    sound_tree: Option<SettingSpec>,
    message: MessageBuilder,
    screen: (u32, u32),
) {
    let script = build_script(
        &[
            set_inst(105, 42),
            instruction(0x07, &text_payload(0, 1)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = screen;
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.sound_tree = sound_tree;
    write_game_dir(
        root,
        &params,
        &message,
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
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
    app_for_size(dir, 320, 240)
}

fn app_for_size(dir: &Path, width: i32, height: i32) -> InteractiveApp {
    let runtime = runtime_for(dir);
    let sdl = Sdl::new(SyntheticSDL3::new((width, height)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((width, height)),
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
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
fn normalized_detail_text(app: &InteractiveApp) -> String {
    app.last_likability_text_regions
        .iter()
        .filter(|region| region.role == "detail")
        .map(|region| region.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn assert_likability_regions_fit_and_clean(app: &InteractiveApp) {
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
                "debug/placeholder text {token:?} leaked on screen in {:?}",
                region.text
            );
        }
        assert!(!region.text.is_empty(), "empty likability label region {}", region.role);
    }
}

#[test]
fn localized_names_correlate_sound_tree_mapping_keys_and_message_names() {
    // Generic filename matching helpers: exact/prefix/token and bgf separation.
    assert!(voice_filename_matches_key("alice01.ogg", "alice"));
    assert!(voice_filename_matches_key("voice_alice02.ogg", "alice"));
    assert!(voice_filename_matches_key("ALICE03.OGG", "alice"));
    assert!(!voice_filename_matches_key("bob01.ogg", "alice"));
    assert!(!voice_filename_matches_key("alice01.ogg", ""));

    let tmp = TempDir::new("r30_localize");
    let dir = tmp.path.join("game");
    write_message_game(&dir, Some(synthetic_sound_tree()), localized_message());
    let runtime = runtime_for(&dir);
    assert_eq!(runtime.audio_settings.characters.len(), 4);
    let alice = &runtime.audio_settings.characters[0];
    assert_eq!(alice.name, "アリス");
    let keys = character_voice_mapping_keys(alice);
    assert_eq!(keys, vec!["alice".to_string()], "bgf_ loop key ignored");

    let localized = localize_character_names(
        &runtime.audio_settings,
        &runtime.vm.game.messages,
    );
    assert_eq!(
        localized,
        vec!["Alice Localized", "Bob Localized", "キャラ", "無効"]
    );

    // If message.dat has no valid localized correlation, fallback to
    // sound tree character names.
    let mut empty_message = MessageBuilder::default();
    empty_message.names = vec![cp932("Localized Unused")];
    empty_message.messages = vec![MessageItem::text("one").voices(&["alice01.ogg"])];
    empty_message.commands = vec![(-1, vec![0])]; // no valid name_index
    let fallback_dir = tmp.path.join("fallback");
    write_message_game(
        &fallback_dir,
        Some(synthetic_sound_tree()),
        empty_message,
    );
    let fallback_runtime = runtime_for(&fallback_dir);
    let fallback = localize_character_names(
        &fallback_runtime.audio_settings,
        &fallback_runtime.vm.game.messages,
    );
    assert_eq!(fallback, vec!["アリス", "ボブ", "キャラ", "無効"]);

    // A valid name_index whose localized name is blank also falls back.
    let mut blank_message = MessageBuilder::default();
    blank_message.names = vec![cp932("   ")];
    blank_message.messages = vec![MessageItem::text("one").voices(&["alice01.ogg"])];
    blank_message.commands = vec![(0, vec![0])];
    let blank_dir = tmp.path.join("blank");
    write_message_game(
        &blank_dir,
        Some(synthetic_sound_tree()),
        blank_message,
    );
    let blank_runtime = runtime_for(&blank_dir);
    let blank = localize_character_names(
        &blank_runtime.audio_settings,
        &blank_runtime.vm.game.messages,
    );
    assert_eq!(blank, vec!["アリス", "ボブ", "キャラ", "無効"]);

    // No sound tree characters -> empty list, app supplies clean-room labels.
    let plain_dir = tmp.path.join("plain");
    write_message_game(&plain_dir, None, MessageBuilder::default());
    let plain_runtime = runtime_for(&plain_dir);
    assert!(plain_runtime.audio_settings.characters.is_empty());
    assert!(localize_character_names(
        &plain_runtime.audio_settings,
        &plain_runtime.vm.game.messages
    )
    .is_empty());
}

#[test]
fn likability_overlay_uses_localized_names_with_fallback_labels() {
    let tmp = TempDir::new("r30_likability_names");
    let dir = tmp.path.join("game");
    write_message_game(
        &dir,
        Some(synthetic_sound_tree()),
        localized_message(),
    );
    let mut app = app_for(&dir);
    app.logic_tick();
    assert_eq!(
        app.likability_character_names(),
        vec![
            "Alice Localized",
            "Bob Localized",
            "キャラ",
            "無効",
            "Character 5"
        ]
    );
    app.open_likability_screen();
    assert!(app.likability_active);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "likability_open"
            && e.data.get("characters")
                == Some(&json!([
                    "Alice Localized",
                    "Bob Localized",
                    "キャラ",
                    "無効",
                    "Character 5"
                ]))
    }));
    let diag = app
        .runtime
        .diagnostics()
        .iter()
        .find(|d| d.code == "app.likability_fallback")
        .unwrap();
    assert!(diag.message.contains("Alice Localized"));
    assert!(diag.message.contains("Bob Localized"));
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "diagnostic"
            && e.data.get("code") == Some(&json!("app.likability_fallback"))
            && e.data.get("characters")
                == Some(&json!([
                    "Alice Localized",
                    "Bob Localized",
                    "キャラ",
                    "無効",
                    "Character 5"
                ]))
    }));
    app.present_frame().unwrap();
    assert_eq!(app.last_likability_hits[0].label, "Alice Localized");
    assert_eq!(app.last_likability_hits[1].label, "Bob Localized");
    assert_eq!(app.last_likability_hits[2].label, "キャラ");
    assert_eq!(app.last_likability_hits[3].label, "無効");
    assert_eq!(app.last_likability_hits[4].label, "Character 5");
    // Navigation still operates on localized names (Right -> page 1 -> tab 0).
    app.handle_event(&InputEvent::keydown(0x4000_004F)); // Right
    assert_eq!(app.likability_page, 1);
    assert_eq!(app.likability_selected, 0);
    // Move to page 2 (Bob Localized) via its tab hit.
    app.present_frame().unwrap();
    let tab_rect = app.last_likability_hits[2].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (tab_rect.x + tab_rect.width / 2) as f32,
        (tab_rect.y + tab_rect.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        (tab_rect.x + tab_rect.width / 2) as f32,
        (tab_rect.y + tab_rect.height / 2) as f32,
        None,
    ));
    assert_eq!(app.likability_selected, 1);
    app.present_frame().unwrap();
    app.close_likability_screen();
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "likability_close"
            && e.data.get("selected_name") == Some(&json!("Bob Localized"))
    }));
    app.close();

    // Fallback: Japanese sound tree names remain when no localized match.
    let fallback_dir = tmp.path.join("fallback_app");
    let mut empty_message = MessageBuilder::default();
    empty_message.names = vec![cp932("Localized Unused")];
    empty_message.messages = vec![MessageItem::text("one").voices(&["alice01.ogg"])];
    empty_message.commands = vec![(-1, vec![0])];
    write_message_game(
        &fallback_dir,
        Some(synthetic_sound_tree()),
        empty_message,
    );
    let mut fallback_app = app_for(&fallback_dir);
    fallback_app.open_likability_screen();
    fallback_app.present_frame().unwrap();
    assert_eq!(fallback_app.last_likability_hits[0].label, "アリス");
    assert_eq!(fallback_app.last_likability_hits[1].label, "ボブ");
    fallback_app.close();
}

#[test]
fn large_message_likability_names_are_cached_and_fast_after_first_scan() {
    let tmp = TempDir::new("r30_likability_cache");
    let dir = tmp.path.join("large");
    write_message_game(
        &dir,
        Some(synthetic_sound_tree()),
        large_localized_message(20_000),
    );
    let runtime = runtime_for(&dir);
    assert!(runtime.vm.game.messages.messages.len() >= 20_000);
    assert!(runtime.vm.game.messages.commands.len() >= 20_000);
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();

    let expected = vec![
        "Alice Prime",
        "Bob Prime",
        "キャラ",
        "無効",
        "Character 5",
    ];
    assert_eq!(app.likability_names_cache_builds(), 0);
    let first_started = Instant::now();
    assert_eq!(app.likability_character_names(), expected);
    let first_elapsed = first_started.elapsed();
    assert_eq!(app.likability_names_cache_builds(), 1);
    assert!(
        first_elapsed < Duration::from_secs(5),
        "single large-message localization scan took {first_elapsed:?}"
    );

    // Repeated cached lookups must not rescan message.dat and stay cheap.
    let cached_started = Instant::now();
    for _ in 0..1_000 {
        assert_eq!(app.likability_character_names(), expected);
    }
    let cached_elapsed = cached_started.elapsed();
    assert_eq!(app.likability_names_cache_builds(), 1);
    assert!(
        cached_elapsed < Duration::from_secs(2),
        "1000 cached name lookups took {cached_elapsed:?}"
    );

    // Repeated open/render/mouse/hit/close cycles reuse the same cache.
    let interaction_started = Instant::now();
    for round in 0..40usize {
        app.open_likability_screen();
        app.present_frame().unwrap();
        assert_eq!(app.likability_names_cache_builds(), 1);
        assert_eq!(app.last_likability_hits[0].label, "Alice Prime");
        assert_eq!(app.last_likability_hits[1].label, "Bob Prime");
        assert_eq!(app.last_likability_hits[2].label, "キャラ");
        assert_eq!(app.last_likability_hits[3].label, "無効");
        assert_eq!(app.last_likability_hits[4].label, "Character 5");
        let rect = app.last_likability_hits[round % 5].rect;
        let x = (rect.x + rect.width / 2) as f32;
        let y = (rect.y + rect.height / 2) as f32;
        app.handle_event(&InputEvent::mouse_motion(x, y, 1.0, 1.0, None));
        assert_eq!(app.likability_selected, 0);
        app.handle_event(&InputEvent::mouse_button(
            true,
            SDL_BUTTON_LEFT,
            x,
            y,
            None,
        ));
        app.handle_event(&InputEvent::mouse_button(
            false,
            SDL_BUTTON_LEFT,
            x,
            y,
            None,
        ));
        assert_eq!(app.likability_selected, round % 5);
        app.close_likability_screen();
    }
    let interaction_elapsed = interaction_started.elapsed();
    assert_eq!(app.likability_names_cache_builds(), 1);
    assert!(
        interaction_elapsed < Duration::from_secs(5),
        "40 cached likability interaction/render cycles took {interaction_elapsed:?}"
    );

    // Volume updates and even backing-data mutation do not trigger rescans.
    let mut updated_settings = app.runtime.audio_settings.clone();
    updated_settings.bgm_volume = Some(17);
    updated_settings.voice_volume = Some(53);
    app.runtime.set_audio_settings(updated_settings);
    app.runtime.vm.game.messages.names[0] = "Mutated Name".to_string();
    app.runtime.audio_settings.characters[0].name = "Changed Fallback".to_string();
    assert_eq!(app.likability_character_names(), expected);
    assert_eq!(app.likability_names_cache_builds(), 1);
    app.close();

    // Existing fallback path remains cached and correct.
    let fallback_dir = tmp.path.join("fallback_cache");
    let mut fallback_message = MessageBuilder::default();
    fallback_message.names = vec![cp932("Localized Unused")];
    fallback_message.messages = vec![MessageItem::text("one").voices(&["alice01.ogg"])];
    fallback_message.commands = vec![(-1, vec![0])];
    write_message_game(
        &fallback_dir,
        Some(synthetic_sound_tree()),
        fallback_message,
    );
    let mut fallback_app = app_for(&fallback_dir);
    assert_eq!(fallback_app.likability_names_cache_builds(), 0);
    fallback_app.open_likability_screen();
    fallback_app.present_frame().unwrap();
    for _ in 0..10 {
        assert_eq!(fallback_app.last_likability_hits[0].label, "アリス");
        assert_eq!(fallback_app.likability_character_names()[0], "アリス");
    }
    assert_eq!(fallback_app.likability_names_cache_builds(), 1);
    fallback_app.close();
}

#[test]
fn likability_fallback_layout_regions_and_navigation() {
    let tmp = TempDir::new("r30_likability_ui");
    let dir = tmp.path.join("game_1280");
    write_message_game_with_screen(
        &dir,
        Some(synthetic_sound_tree()),
        localized_message(),
        (1280, 720),
    );
    let mut app = app_for_size(&dir, 1280, 720);
    app.logic_tick();
    app.open_likability_screen();
    app.present_frame().unwrap();
    assert_likability_regions_fit_and_clean(&app);
    assert_eq!(app.last_likability_hits.len(), 6);
    assert_eq!(app.likability_page, 0);
    for (index, id) in [2, 3, 4, 5, 6, 7].into_iter().enumerate() {
        assert_eq!(app.last_likability_hits[index].index, id);
    }
    assert_eq!(app.last_likability_hits[0].label, "Alice Localized");
    assert_eq!(app.last_likability_hits[5].label, "Close");
    let tab_rect = app.last_likability_hits[1].rect;
    let tab_x = tab_rect.x + tab_rect.width / 2;
    let tab_y = tab_rect.y + tab_rect.height / 2;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        tab_x as f32,
        tab_y as f32,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        tab_x as f32,
        tab_y as f32,
        None,
    ));
    assert_eq!(app.likability_page, 2);
    assert_eq!(app.likability_selected, 1);
    app.present_frame().unwrap();
    assert_likability_regions_fit_and_clean(&app);
    assert_eq!(app.last_likability_hits.len(), 7);
    let return_rect = app.last_likability_hits[0].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (return_rect.x + return_rect.width / 2) as f32,
        (return_rect.y + return_rect.height / 2) as f32,
        None,
    ));
    assert_eq!(app.likability_page, 0);
    app.close_likability_screen();
    app.present_frame().unwrap();
    assert!(app.last_likability_hits.is_empty());
    assert!(app.last_likability_text_regions.is_empty());
    app.close();
}
