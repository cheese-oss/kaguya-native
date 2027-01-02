#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::audio::{FakeAudioBackend, PcmClip};
use kaguya_native::binary::Diagnostic;
use kaguya_native::game::Game;
use kaguya_native::input::{InputState, VK_CONTROL};
use kaguya_native::message::{
    EncodingErrorPolicy, SJIS_EXT_FILENAME, TextDecodeConfig,
    decode_message_text_report_with_extension, parse_message_file_with_text_config,
};
use kaguya_native::persistence::{
    FinfoLayout, GameConfig, SaveStore, parse_env_ini, parse_finfo_ini, parse_secret_ini,
    parse_unread_ini, unread_read_signatures,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::scr::parse_script_with_text_config;
use kaguya_native::sdl3::{InputEvent, SDLK_A, SDLK_S, Sdl, SyntheticSDL3};
use kaguya_native::ui::{
    COMMAND_BUTTONS, CONFIRMATION_FULL_V57, CONFIRMATION_FULL_V58, GALLERY_GEOMETRY,
    LIKABILITY_GEOMETRY, LOG_GEOMETRY, Rect, SAVE_LOAD_V57, SAVE_LOAD_V58, SETTINGS_GEOMETRY_V57,
    SETTINGS_GEOMETRY_V58, TITLE_GEOMETRY, TOP_MENU_BUTTONS, TRANSPARENCY_POPUP, ui_geometry,
    ui_geometry_for_version, ui_geometry_map_for_version,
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

fn write_game(root: &Path, params: &ParamsSpec, message: &MessageBuilder, assets: &[AssetSpec]) {
    write_game_dir(root, params, message, assets);
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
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

fn sjis_ext_bytes() -> Vec<u8> {
    let units = [0x2014u16, 0x00E9, 0x593A, 0x6218, 0x5E9F];
    let mut out = Vec::new();
    for unit in units {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn mapped_units() -> String {
    [0x2014u32, 0x00E9, 0x593A, 0x6218, 0x5E9F]
        .iter()
        .map(|unit| char::from_u32(*unit).unwrap())
        .collect()
}

fn mixed_patched_text() -> Vec<u8> {
    let mut raw = b"Hello ".to_vec();
    raw.extend_from_slice(&[0x81, 0x01]);
    raw.extend_from_slice(&cp932("「世界」"));
    raw.extend_from_slice(&[0x81, 0x02, 0x81, 0x03, 0x81, 0x04, 0x81, 0x05]);
    raw.extend_from_slice(&[0x81, 0x06]); // unknown extension pair
    raw.push(0x81); // truncated lead byte
    raw
}

fn patched_message_builder() -> MessageBuilder {
    let raw = mixed_patched_text();
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Alice")];
    m.choices = vec![cp932("Yes")];
    m.messages = vec![MessageItem::raw(&raw)];
    m.commands = vec![(0, vec![0])];
    m
}

fn game_with_script(tmp: &TempDir, name: &str, script: &[u8], message: &MessageBuilder) -> PathBuf {
    let dir = tmp.path.join(name);
    let mut p = simple_params();
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game(
        &dir,
        &p,
        message,
        &[AssetSpec::new("scr", "main.scr", script)],
    );
    dir
}

fn app_for(dir: &Path, options: PlayOptions) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    InteractiveApp::new(runtime, sdl, options).unwrap()
}

// ---------------------------------------------------------------------------
// 1. Patched text extension table

#[test]
fn sjis_ext_mapping_mixed_text_game_auto_load_cli_and_unmapped_fallback() {
    let table = parse_sjis_extension_tables_test(&sjis_ext_bytes());
    let mapped = mapped_units();
    let config = TextDecodeConfig::new("cp932", EncodingErrorPolicy::Replace)
        .unwrap()
        .with_extension_table(table.clone());
    let raw = mixed_patched_text();
    let message_bytes = patched_message_builder().build();
    let parsed = parse_message_file_with_text_config(&message_bytes, &config, true).unwrap();
    let expected = format!(
        "Hello {}「世界」{}{}{}{}{}\u{FFFD}\u{FFFD}",
        mapped.chars().nth(0).unwrap(),
        mapped.chars().nth(1).unwrap(),
        mapped.chars().nth(2).unwrap(),
        mapped.chars().nth(3).unwrap(),
        mapped.chars().nth(4).unwrap(),
        ""
    );
    assert_eq!(parsed.messages[0].text, expected);
    assert_eq!(parsed.messages[0].text_raw, raw);
    assert_eq!(parsed.extension_table_entries, 5);
    assert_eq!(parsed.encoding_error_count, 2);
    assert_eq!(parsed.encoding_issues[0].bytes, vec![0x81, 0x06]);
    assert_eq!(parsed.encoding_issues[1].bytes, vec![0x81]);
    let diag = parsed
        .diagnostics
        .iter()
        .find(|d| d.code == "message.encoding_errors")
        .unwrap();
    assert!(diag.message.contains("8106"));
    assert!(!diag.message.contains("8101"));

    // Clean mixed ASCII + valid CP932 punctuation/CJK + all five mapped pairs
    // succeeds even under strict policy using the extension table.
    let mut clean = b"ASCII ".to_vec();
    clean.extend_from_slice(&cp932("「テスト」"));
    for i in 0..5u8 {
        clean.extend_from_slice(&[0x81, 0x01 + i]);
    }
    let mut clean_builder = MessageBuilder::default();
    clean_builder.messages = vec![MessageItem::raw(&clean)];
    clean_builder.commands = vec![(-1, vec![0])];
    let strict_config = TextDecodeConfig::new("cp932", EncodingErrorPolicy::Strict)
        .unwrap()
        .with_extension_table(table.clone());
    let strict_parsed =
        parse_message_file_with_text_config(&clean_builder.build(), &strict_config, true).unwrap();
    assert_eq!(
        strict_parsed.messages[0].text,
        format!("ASCII 「テスト」{mapped}")
    );
    assert_eq!(strict_parsed.encoding_error_count, 0);

    // Unknown pair remains invalid under strict even with the table.
    let strict_unknown = parse_message_file_with_text_config(
        &patched_message_builder().build(),
        &strict_config,
        true,
    )
    .unwrap_err();
    assert!(strict_unknown.to_string().contains("81"));

    // Direct decoder supports extension table and keeps placeholder handling.
    let direct = decode_message_text_report_with_extension(
        b"\x81\x01X\xF0\x40\x81\x02\x81\x06",
        "cp932",
        EncodingErrorPolicy::Replace,
        true,
        &table,
    )
    .unwrap();
    assert_eq!(
        direct.text,
        format!(
            "{}X{{FN}}{}\u{FFFD}",
            mapped.chars().nth(0).unwrap(),
            mapped.chars().nth(1).unwrap()
        )
    );
    assert_eq!(direct.error_count, 1);

    // Script 0x15 save title shares the extension mapping.
    let script = build_script(
        &[instruction(
            0x15,
            &concat(&[vec![4], vec![0x81, 0x01], vec![0x81, 0x02]]),
        )],
        2,
        Some(vec![]),
        &[vec![]],
        b"",
    );
    let parsed_script = parse_script_with_text_config(&script, &config).unwrap();
    assert_eq!(
        parsed_script.instructions[0]
            .decoded
            .get("title")
            .and_then(Value::as_str),
        Some(
            format!(
                "{}{}",
                mapped.chars().nth(0).unwrap(),
                mapped.chars().nth(1).unwrap()
            )
            .as_str()
        )
    );

    // Game directory auto-loads optional sjis_ext.bin.
    let tmp = TempDir::new("r7_ext_game");
    let dir = tmp.path.join("game");
    let mut p = simple_params();
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    let simple_script = build_script(
        &[set_inst(7, 1), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[vec![]],
        b"",
    );
    write_game(
        &dir,
        &p,
        &patched_message_builder(),
        &[AssetSpec::new("scr", "main.scr", &simple_script)],
    );
    fs::write(dir.join(SJIS_EXT_FILENAME), sjis_ext_bytes()).unwrap();
    let game = Game::load(&dir).unwrap();
    assert_eq!(game.text_config.extension_table.len(), 5);
    assert_eq!(game.messages.extension_table_entries, 5);
    assert_eq!(game.messages.messages[0].text, expected);
    let codes = diag_codes(&game.diagnostics);
    assert!(codes.contains(&"message.extension_table_loaded"));
    assert!(codes.contains(&"message.encoding_errors"));
    let runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    assert_eq!(runtime.game().text_config.extension_table.len(), 5);
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--steps",
        "20",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["state"]["extension_table_entries"], 5);
    assert!(
        data["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "message.extension_table_loaded")
    );

    // Invalid odd-length table is diagnosed and ignored, falling back to
    // tolerant CP932 placeholder replacement instead of failing the game.
    let bad_dir = tmp.path.join("bad_table");
    write_game(
        &bad_dir,
        &p,
        &patched_message_builder(),
        &[AssetSpec::new("scr", "main.scr", &simple_script)],
    );
    fs::write(bad_dir.join(SJIS_EXT_FILENAME), [0x14, 0x20, 0xE9]).unwrap();
    let bad_game = Game::load(&bad_dir).unwrap();
    assert!(bad_game.text_config.extension_table.is_empty());
    assert!(diag_codes(&bad_game.diagnostics).contains(&"message.extension_table_invalid"));
    assert!(bad_game.messages.messages[0].text.contains('\u{FFFD}'));

    // CLI message auto-loads sibling sjis_ext.bin and explicit table applied.
    let cli_dir = tmp.path.join("cli_ext");
    fs::create_dir_all(&cli_dir).unwrap();
    let msg_path = cli_dir.join("message.dat");
    fs::write(&msg_path, patched_message_builder().build()).unwrap();
    fs::write(cli_dir.join(SJIS_EXT_FILENAME), sjis_ext_bytes()).unwrap();
    let (code, stdout, stderr) = run_native_cli(&["message", msg_path.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["extension_table_entries"], 5);
    assert_eq!(data["extension_table"][0]["unicode"], "U+2014");
    assert_eq!(data["messages"][0]["text"], expected);
    assert!(
        data["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "message.extension_table_loaded")
    );

    let explicit_path = tmp.path.join("explicit_ext.bin");
    fs::write(&explicit_path, sjis_ext_bytes()).unwrap();
    let no_sibling_dir = tmp.path.join("cli_explicit");
    fs::create_dir_all(&no_sibling_dir).unwrap();
    let msg_path2 = no_sibling_dir.join("message.dat");
    fs::write(&msg_path2, clean_builder.build()).unwrap();
    let (code, stdout, stderr) = run_native_cli(&[
        "message",
        msg_path2.to_str().unwrap(),
        "--extension-table",
        explicit_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(
        data["messages"][0]["text"],
        format!("ASCII 「テスト」{mapped}")
    );
}

fn parse_sjis_extension_tables_test(data: &[u8]) -> Vec<u16> {
    let mut out = Vec::new();
    for chunk in data.chunks_exact(2) {
        out.push(u16::from_le_bytes([chunk[0], chunk[1]]));
    }
    out
}

// ---------------------------------------------------------------------------
// 2. Wait-skip and auto/skip semantics

#[test]
fn wait_skip_predicate_skipped_wait_auto_readiness_and_skip_stop_sounds() {
    let mut input = InputState::new();
    assert_eq!(input.wait_skip_source(0), None);
    assert_eq!(input.wait_skip_source(0x02), Some("skip_flag"));
    input.keydown(VK_CONTROL, false, false);
    input.poll();
    assert!(input.ctrl_edge());
    assert_eq!(input.wait_skip_source(0), Some("ctrl_held"));
    input.keyup(VK_CONTROL);
    input.poll();

    let tmp = TempDir::new("r7_modes");
    let wait_script = build_script(
        &[
            instruction(0x05, &concat(&[vec![0], u16le(20)])),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![]],
        b"",
    );
    let wait_dir = game_with_script(&tmp, "wait", &wait_script, &MessageBuilder::default());
    let options = PlayOptions {
        audio: false,
        font: false,
        window_size: Some((320, 240)),
        ..PlayOptions::default()
    };
    let mut app = app_for(&wait_dir, options.clone());
    app.setup_display();
    app.logic_tick();
    assert_eq!(app.runtime.wait_frames, 20);
    app.logic_tick();
    assert_eq!(app.runtime.wait_frames, 19);
    assert_eq!(app.runtime.vm.variable(ScriptVariable::SkippedWait).unwrap(), 0);
    app.runtime.skip_flags = 0x02;
    app.logic_tick();
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);
    assert!(!app.quit_requested);
    assert!(app.runtime.ended);
    assert_eq!(app.runtime.vm.variable(ScriptVariable::SkippedWait).unwrap(), 1);
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "wait_skip" && e.data.get("source") == Some(&json!("skip_flag"))
    }));
    app.close();

    // Runtime auto readiness predicate.
    let text_script = build_script(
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
    let mut text_message = MessageBuilder::default();
    text_message.names = vec![cp932("Alice")];
    text_message.messages = vec![MessageItem::text("Line one")];
    text_message.commands = vec![(0, vec![0])];
    let text_dir = game_with_script(&tmp, "text", &text_script, &text_message);
    let mut runtime = HeadlessRuntime::from_game_dir(
        &text_dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    runtime.set_auto_mode_flag(true);
    runtime.skip_flags = 0;
    runtime.auto_hold = 0;
    runtime.line_ready = 1;
    let idle = InputState::new();
    assert!(runtime.auto_advance_ready(&idle, false));
    assert!(!runtime.auto_advance_ready(&idle, true)); // active sound blocks
    let mut ctrl_edge = InputState::new();
    ctrl_edge.keydown(VK_CONTROL, false, false);
    ctrl_edge.poll();
    assert!(ctrl_edge.ctrl_edge());
    assert!(!runtime.auto_advance_ready(&ctrl_edge, false));
    runtime.skip_flags = 0x03; // skip bit + bit0 => &3 == 3 blocks auto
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

    // Interactive app gates auto advance on readiness fields and no sound.
    let auto_options = PlayOptions {
        auto_mode: true,
        auto_delay_frames: 0,
        ..options.clone()
    };
    let mut auto_app = app_for(&text_dir, auto_options);
    auto_app.setup_display();
    assert!(auto_app.auto_mode);
    assert!(auto_app.runtime.auto_mode_flag());
    assert_eq!(auto_app.runtime.auto_flags & 0x02, 0x02);
    auto_app.logic_tick();
    assert!(auto_app.waiting_text);
    auto_app.runtime.line_ready = 0;
    auto_app.logic_tick();
    assert!(auto_app.waiting_text);
    auto_app.runtime.line_ready = 1;
    auto_app.runtime.auto_hold = 1;
    auto_app.logic_tick();
    assert!(auto_app.waiting_text);
    auto_app.runtime.auto_hold = 0;
    // Let the line finish appearing.
    while auto_app.text_revealing() {
        auto_app.logic_tick();
    }
    auto_app.logic_tick();
    assert!(!auto_app.waiting_text);
    auto_app.close();

    // Skip toggle syncs the skip flag and stops all sounds when the stop-sounds
    // bit 0x04 is set.
    runtime.vm.shared_option_bits = 0x04;
    runtime.vm.audio_state.bgm = Some(json!({"command": "bgm"}));
    runtime.vm.audio_state.voice = Some(json!({"file": "v.ogg"}));
    assert!(runtime.apply_skip_stop_sounds());
    assert!(runtime.vm.audio_state.bgm.is_some());
    assert!(runtime.vm.audio_state.voice.is_none());
    assert!(
        runtime
            .events()
            .iter()
            .any(|e| e.kind == "skip_stop_sounds")
    );
    assert!(diag_codes(runtime.diagnostics()).contains(&"runtime.skip_stop_sounds"));
    runtime.vm.shared_option_bits = 0;
    runtime.vm.audio_state.bgm = Some(json!({"command": "bgm"}));
    assert!(!runtime.apply_skip_stop_sounds());
    assert!(runtime.vm.audio_state.bgm.is_some());

    let audio_options = PlayOptions {
        audio: true,
        font: false,
        window_size: Some((320, 240)),
        config_enabled: false,
        ..PlayOptions::default()
    };
    let mut audio_app = app_for(&text_dir, audio_options);
    audio_app = audio_app.with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    audio_app.setup_display();
    assert!(audio_app.audio_player.is_some());
    {
        let player = audio_app.audio_player.as_mut().unwrap();
        player.put_index_clip(1, PcmClip::new(vec![1000, 1000], 1, 8000, None).unwrap());
        player.handle_audio_event(
            json!({"command": "bgm", "action": "play", "file_index": 1})
                .as_object()
                .unwrap(),
            None,
        );
        assert!(!player.active_key_labels().is_empty());
    }
    audio_app.runtime.vm.shared_option_bits = 0x04;
    audio_app.handle_event(&InputEvent::keydown(SDLK_S));
    assert!(audio_app.skip_mode);
    assert!(audio_app.runtime.skip_mode_flag());
    assert_eq!(audio_app.runtime.skip_flags & 0x02, 0x02);
    assert_eq!(
        audio_app
            .audio_player
            .as_ref()
            .unwrap()
            .active_key_labels(),
        vec!["bgm"]
    );
    assert!(diag_codes(audio_app.runtime.diagnostics()).contains(&"app.skip_stop_sounds"));
    audio_app.handle_event(&InputEvent::keyup(SDLK_S));
    audio_app.handle_event(&InputEvent::keydown(SDLK_S));
    assert!(!audio_app.skip_mode);
    assert!(!audio_app.runtime.skip_mode_flag());
    audio_app.close();

    // Auto key toggle syncs the auto flag.
    let mut key_app = app_for(
        &text_dir,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            config_enabled: false,
            ..PlayOptions::default()
        },
    );
    key_app.setup_display();
    key_app.handle_event(&InputEvent::keydown(SDLK_A));
    assert!(key_app.auto_mode);
    assert_eq!(key_app.runtime.auto_flags & 0x02, 0x02);
    key_app.handle_event(&InputEvent::keyup(SDLK_A));
    key_app.close();
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

// ---------------------------------------------------------------------------
// 3. UI geometry

#[test]
fn ui_geometry_constants_and_version_selection() {
    assert_eq!(TOP_MENU_BUTTONS.len(), 4);
    assert_eq!(TOP_MENU_BUTTONS[0].rect, Rect::new(468, 5, 205, 42));
    assert_eq!(TOP_MENU_BUTTONS[1].rect, Rect::new(704, 5, 263, 42));
    assert_eq!(TOP_MENU_BUTTONS[2].rect, Rect::new(977, 5, 133, 42));
    assert_eq!(TOP_MENU_BUTTONS[3].rect, Rect::new(1122, 5, 147, 42));
    assert_eq!(COMMAND_BUTTONS.len(), 11);
    assert_eq!(
        COMMAND_BUTTONS.iter().map(|b| b.name).collect::<Vec<_>>(),
        vec![
            "quick_load",
            "quick_save",
            "load",
            "save",
            "auto",
            "skip",
            "voice",
            "transparency",
            "likability",
            "stop_title",
            "hide"
        ]
    );
    assert_eq!(COMMAND_BUTTONS[0].rect, Rect::new(37, 690, 111, 30));
    assert_eq!(COMMAND_BUTTONS[4].rect, Rect::new(491, 690, 121, 30));
    assert_eq!(COMMAND_BUTTONS[10].rect, Rect::new(1241, 690, 28, 30));
    assert_eq!(TRANSPARENCY_POPUP, Rect::new(778, 652, 282, 68));

    let v57 = ui_geometry_for_version((5, 7));
    let v58 = ui_geometry_for_version((5, 8));
    assert_eq!(v57.version_family, "A/B v5.7");
    assert_eq!(v58.version_family, "C/D v5.8");
    assert_eq!(v57.message_window, Rect::new(0, 475, 1280, 245));
    assert_eq!(v57.choice_strip, Rect::new(0, 0, 962, 68));
    assert_eq!(v57.menu_bar, Rect::new(446, 0, 834, 59));
    assert_eq!(v57.confirmation, CONFIRMATION_FULL_V57);
    assert_eq!(v58.confirmation, CONFIRMATION_FULL_V58);
    assert_eq!(v57.confirmation.small_prompt, Rect::new(407, 316, 475, 105));
    assert_eq!(v58.confirmation.small_prompt, Rect::new(399, 298, 491, 122));
    assert_eq!(v57.confirmation.large_prompt, Rect::new(289, 264, 711, 157));
    assert_eq!(v58.confirmation.large_prompt, Rect::new(289, 253, 701, 173));
    assert_eq!(v57.confirmation.yes_button, Rect::new(524, 365, 63, 29));
    assert_eq!(v57.confirmation.no_button, Rect::new(684, 364, 94, 30));
    assert_eq!(v58.confirmation.yes_button, Rect::new(473, 360, 153, 48));
    assert_eq!(v58.confirmation.no_button, Rect::new(654, 360, 153, 48));
    assert_eq!(v57.confirmation.ok_button, Rect::new(579, 369, 131, 38));
    assert_eq!(v57.confirmation.separator, Rect::new(626, 364, 17, 31));

    assert_eq!(v57.save_load, SAVE_LOAD_V57);
    assert_eq!(v58.save_load, SAVE_LOAD_V58);
    assert_eq!(v57.save_load.normal_tab, Rect::new(16, 128, 125, 125));
    assert_eq!(v57.save_load.quick_tab, Some(Rect::new(16, 278, 125, 125)));
    assert_eq!(v57.save_load.auto_tab, Rect::new(16, 428, 125, 125));
    assert_eq!(v57.save_load.switch_button, Rect::new(7, 567, 140, 140));
    assert_eq!(
        v57.save_load.delete_all,
        Some(Rect::new(1131, 98, 140, 140))
    );
    assert_eq!(v58.save_load.normal_tab, Rect::new(0, 166, 131, 105));
    assert_eq!(v58.save_load.auto_tab, Rect::new(0, 412, 131, 105));
    assert_eq!(v58.save_load.switch_button, Rect::new(12, 634, 263, 77));
    for geometry in [v57.save_load, v58.save_load] {
        assert_eq!(geometry.save_confirm, Rect::new(377, 113, 556, 416));
        assert_eq!(geometry.load_confirm, Rect::new(377, 115, 556, 414));
        assert_eq!(geometry.accept_button, Rect::new(429, 455, 208, 53));
        assert_eq!(geometry.cancel_button, Rect::new(663, 455, 208, 53));
    }

    assert_eq!(v57.settings, SETTINGS_GEOMETRY_V57);
    assert_eq!(v58.settings.page2, SETTINGS_GEOMETRY_V58.page2);
    assert_eq!(v57.settings.page2, Rect::new(68, 125, 1191, 502));
    assert_eq!(v58.settings.page2, Rect::new(67, 125, 1192, 502));
    assert_eq!(v57.settings.page1, Rect::new(65, 126, 1149, 520));
    assert_eq!(v57.settings.page3, Rect::new(65, 165, 1187, 484));
    assert_eq!(v57.settings.top_tabs[0], Rect::new(313, 10, 135, 60));
    assert_eq!(v57.settings.top_tabs[3], Rect::new(755, 10, 135, 60));
    assert_eq!(v57.settings.exit_button, Rect::new(1013, 7, 260, 54));
    assert_eq!(v57.settings.reset_button, Rect::new(1029, 71, 249, 102));
    assert_eq!(v57.settings.cancel_button, Rect::new(1075, 653, 202, 64));
    assert_eq!(v57.settings.cancel_target, Rect::new(1072, 651, 207, 68));

    assert_eq!(v57.log, LOG_GEOMETRY);
    assert_eq!(LOG_GEOMETRY.text_frame, Rect::new(0, 0, 831, 151));
    assert_eq!(LOG_GEOMETRY.scroll_up, Rect::new(1120, 38, 45, 38));
    assert_eq!(LOG_GEOMETRY.scroll_down, Rect::new(1120, 642, 45, 38));
    assert_eq!(v57.title, TITLE_GEOMETRY);
    assert_eq!(TITLE_GEOMETRY.menu_buttons[0], Rect::new(0, 262, 277, 59));
    assert_eq!(
        TITLE_GEOMETRY.initial_settings_panel,
        Rect::new(260, 212, 748, 291)
    );
    assert_eq!(v57.gallery, GALLERY_GEOMETRY);
    assert_eq!(
        GALLERY_GEOMETRY.music_title_panel,
        Rect::new(111, 156, 794, 441)
    );
    assert_eq!(
        GALLERY_GEOMETRY.music_playback_toggle,
        Rect::new(409, 10, 33, 27)
    );
    assert_eq!(
        GALLERY_GEOMETRY.cg_side_frame,
        Rect::new(1011, 107, 238, 533)
    );
    assert_eq!(v57.likability, LIKABILITY_GEOMETRY);
    assert_eq!(LIKABILITY_GEOMETRY.base, Rect::new(0, 0, 1280, 720));
    assert_eq!(
        LIKABILITY_GEOMETRY.overview_overlay,
        Rect::new(27, 15, 1228, 705)
    );
    assert_eq!(
        LIKABILITY_GEOMETRY.detail_bases,
        [
            Rect::new(0, 36, 1255, 684),
            Rect::new(12, 36, 1243, 684),
            Rect::new(5, 36, 1250, 684),
            Rect::new(12, 16, 1243, 704),
        ]
    );
    assert_eq!(LIKABILITY_GEOMETRY.other_base, Rect::new(4, 25, 1251, 695));
    assert_eq!(
        LIKABILITY_GEOMETRY.memo_tabs,
        [
            Rect::new(1047, 330, 213, 53),
            Rect::new(1047, 383, 213, 53),
            Rect::new(1047, 436, 213, 53),
            Rect::new(1047, 489, 213, 53),
            Rect::new(1047, 542, 213, 53),
        ]
    );
    assert_eq!(
        LIKABILITY_GEOMETRY.return_button,
        Rect::new(1056, 146, 194, 109)
    );
    assert_eq!(
        LIKABILITY_GEOMETRY.close_button,
        Rect::new(1095, 619, 122, 45)
    );
    assert_eq!(
        LIKABILITY_GEOMETRY.item_icon,
        Rect::new(1119, 153, 69, 83)
    );
    assert_eq!(
        LIKABILITY_GEOMETRY.important_rows,
        [
            Rect::new(475, 439, 426, 22),
            Rect::new(475, 489, 506, 22),
            Rect::new(474, 537, 362, 45),
            Rect::new(475, 599, 400, 45),
        ]
    );
    assert_eq!(
        LIKABILITY_GEOMETRY.important_labels,
        [
            Rect::new(669, 441, 47, 20),
            Rect::new(669, 491, 47, 20),
            Rect::new(669, 550, 47, 20),
            Rect::new(669, 612, 47, 20),
        ]
    );
    assert_eq!(LIKABILITY_GEOMETRY.gauge_digit_size, (32, 38));

    let map57 = ui_geometry_map_for_version((5, 7));
    let map58 = ui_geometry_map_for_version((5, 8));
    assert_eq!(
        map57.get("confirmation_small"),
        map57.get("confirmation_small")
    );
    assert_eq!(
        map58.get("settings_page2"),
        Some(&Rect::new(67, 125, 1192, 502))
    );
    assert!(ui_geometry().contains_key("music_title_panel"));
}

// ---------------------------------------------------------------------------
// 4. Persistence/config parsers and read-only import helpers

fn build_finfo_old() -> Vec<u8> {
    let entries = [
        ("bg.bmp", 0x100u32, 0x1234u32, 0u16),
        ("bg2.bmp", 0x200u32, 0x10u32, 3u16),
    ];
    let mut region = Vec::new();
    for (name, offset, size, flags) in entries {
        let raw = cp932(name);
        region.extend_from_slice(&u16le(raw.len() as u16));
        region.extend_from_slice(&raw);
        region.extend_from_slice(&u32le(offset));
        region.extend_from_slice(&u32le(size));
        region.extend_from_slice(&u16le(flags));
    }
    let mut out = u32le(entries.len() as u32);
    out.push(7);
    out.extend_from_slice(b"bgd.arc");
    out.push(3);
    out.extend_from_slice(b"bgd");
    out.extend_from_slice(&u32le(region.len() as u32));
    out.extend_from_slice(&u32le(entries.len() as u32));
    out.extend_from_slice(&123456789u64.to_le_bytes());
    out.extend_from_slice(&u32le(0x5678));
    out.extend_from_slice(&u32le(6));
    out.extend_from_slice(&region);
    out
}

fn build_finfo_new() -> Vec<u8> {
    let entries = [("bg.bmp", 0x100u32, 0x1234u32, 1u16)];
    let mut region = Vec::new();
    for (name, offset, size, flags) in entries {
        let raw = cp932(name);
        region.push(1);
        region.extend_from_slice(&u16le(raw.len() as u16));
        region.extend_from_slice(&raw);
        region.extend_from_slice(&u32le(offset));
        region.extend_from_slice(&u32le(0));
        region.extend_from_slice(&u32le(size));
        region.extend_from_slice(&u16le(flags));
    }
    let mut out = u32le(entries.len() as u32);
    out.push(7);
    out.extend_from_slice(b"bgd.arc");
    out.extend_from_slice(&987654321u64.to_le_bytes());
    out.extend_from_slice(&0x1_0000_0000u64.to_le_bytes());
    out.extend_from_slice(&u32le(6));
    out.extend_from_slice(&u32le(entries.len() as u32));
    out.extend_from_slice(&u32le(region.len() as u32));
    out.extend_from_slice(&region);
    out
}

fn build_env_ini() -> Vec<u8> {
    let mut out = vec![
        0x00, 0x01, 0x71, 0x02, 0x01, 0, 0, 0, 0x01, 0, 0, 0, 0, 0, 0, 0,
    ];
    out.extend_from_slice(&u32le(3));
    for (label, volume) in [("BGM", 40), ("SE", 70), ("Voice", 80)] {
        out.extend_from_slice(&cp932(label));
        out.push(0);
        out.push(0);
        out.extend_from_slice(&i32le(volume));
    }
    out.push(1);
    out.extend_from_slice(&u32le(1));
    out.push(1);
    out.extend_from_slice(&cp932("Alice"));
    out.push(0);
    out.push(1);
    out.extend_from_slice(&u32le(1));
    out.extend_from_slice(&cp932("Volume"));
    out.push(0);
    out.push(0);
    out.extend_from_slice(&i32le(100));
    out.extend_from_slice(&u32le(1));
    out.extend_from_slice(&cp932("Effect"));
    out.push(0);
    out.push(0);
    out.extend_from_slice(&i32le(100));
    // Structured tail: 3 u32 head words, u8, two NUL-terminated strings,
    // pair blocks, 12-byte typed block, raw option bytes, and trailing values.
    out.extend_from_slice(&u32le(2));
    out.extend_from_slice(&u32le(1));
    out.extend_from_slice(&u32le(1));
    out.push(0);
    out.extend_from_slice(&cp932("Hero"));
    out.push(0);
    out.extend_from_slice(&cp932("Heroine"));
    out.push(0);
    out.extend_from_slice(&i32le(-1));
    out.extend_from_slice(&i32le(166));
    out.extend_from_slice(&i32le(-1));
    out.extend_from_slice(&i32le(102));
    out.extend_from_slice(&u16le(0x0101));
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&u32le(0x00FF_FFFF));
    out.extend_from_slice(&u32le(0x0063_FFF5));
    out.extend_from_slice(&[1, 1, 1, 1]);
    out.extend_from_slice(&i32le(2));
    out.push(0);
    out.extend_from_slice(&[1, 1, 1]);
    out.extend_from_slice(&[1, 1, 0, 0, 1, 1, 1, 1, 1, 1]);
    out.push(0);
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&i32le(50));
    out.extend_from_slice(&i32le(1));
    out
}

#[test]
fn persistence_schema_parsers_read_only_import_and_diagnostics() {
    // finfo.ini both layouts.
    let old = parse_finfo_ini(&build_finfo_old()).unwrap();
    assert_eq!(old.layout, FinfoLayout::V57Old);
    assert_eq!(old.total_entry_count, 2);
    assert_eq!(old.archives.len(), 1);
    assert_eq!(old.archives[0].archive_label, "bgd.arc");
    assert_eq!(old.archives[0].key.as_deref(), Some("bgd"));
    assert_eq!(old.archives[0].archive_mtime, 123456789);
    assert_eq!(old.archives[0].archive_size, 0x5678);
    assert_eq!(old.archives[0].entries[0].name, "bg.bmp");
    assert_eq!(old.archives[0].entries[0].data_offset, 0x100);
    assert_eq!(old.archives[0].entries[0].payload_size, 0x1234);
    let new = parse_finfo_ini(&build_finfo_new()).unwrap();
    assert_eq!(new.layout, FinfoLayout::V58New);
    assert_eq!(new.archives[0].key, None);
    assert_eq!(new.archives[0].archive_size, 0x1_0000_0000);
    assert_eq!(new.archives[0].entries[0].marker, Some(1));
    assert_eq!(new.archives[0].entries[0].reserved, Some(0));
    let mut bad_finfo = build_finfo_old();
    bad_finfo[0..4].copy_from_slice(&u32le(99));
    assert!(parse_finfo_ini(&bad_finfo).is_err());

    // unread.ini exact three-section flags.
    let mut unread_bytes = Vec::new();
    unread_bytes.extend_from_slice(&u32le(3));
    unread_bytes.extend_from_slice(&[1, 0, 1]);
    unread_bytes.extend_from_slice(&u32le(2));
    unread_bytes.extend_from_slice(&[0, 1]);
    unread_bytes.extend_from_slice(&u32le(4));
    unread_bytes.extend_from_slice(&[1, 1, 0, 0]);
    let unread = parse_unread_ini(&unread_bytes).unwrap();
    assert_eq!(unread.command_count(), 3);
    assert_eq!(unread.choice_count(), 2);
    assert_eq!(unread.message_count(), 4);
    assert!(unread.command_is_read(0));
    assert!(!unread.command_is_read(1));
    let mut bad_unread = unread_bytes.clone();
    bad_unread[4] = 2;
    assert!(parse_unread_ini(&bad_unread).is_err());
    let mut trailing_unread = unread_bytes.clone();
    trailing_unread.push(0);
    assert!(parse_unread_ini(&trailing_unread).is_err());

    // secret.ini exact two arrays.
    let mut secret_bytes = Vec::new();
    secret_bytes.extend_from_slice(&u32le(5));
    secret_bytes.extend_from_slice(&[0, 0, 1, 0, 0]);
    secret_bytes.extend_from_slice(&u32le(2));
    secret_bytes.extend_from_slice(&[0, 0]);
    let secret = parse_secret_ini(&secret_bytes).unwrap();
    assert_eq!(secret.array1, vec![0, 0, 1, 0, 0]);
    assert_eq!(secret.array2, vec![0, 0]);
    let mut bad_secret = secret_bytes.clone();
    bad_secret.push(9);
    assert!(parse_secret_ini(&bad_secret).is_err());

    // env.ini full grammar (header/records/sound tree/structured tail).
    let env_bytes = build_env_ini();
    let env = parse_env_ini(&env_bytes).unwrap();
    assert_eq!(env.header[0], 0x00);
    assert_eq!(env.header[2], 0x71);
    assert_eq!(env.masters.len(), 3);
    assert_eq!(env.master_volumes(), (Some(40), Some(70), Some(80)));
    assert_eq!(env.character_section_flag, 1);
    assert_eq!(env.character_groups.len(), 1);
    assert_eq!(env.character_groups[0].name, "Alice");
    assert_eq!(env.character_groups[0].subentries[0].value, 100);
    assert_eq!(env.effects[0].name, "Effect");
    assert_eq!(env.effects[0].value, 100);
    assert!(env.tail_contains_string("Hero"));
    assert!(env.tail_contains_string("Heroine"));
    assert!(parse_env_ini(&env_bytes[..20]).is_err());

    // GameConfig import defaults and precedence over native config values.
    let mut config = GameConfig::default();
    assert!(config.apply_legacy_env_defaults(&env));
    assert_eq!(config.bgm_volume, Some(40));
    assert_eq!(config.se_volume, Some(70));
    assert_eq!(config.voice_volume, Some(80));
    let mut native = GameConfig::default();
    native.bgm_volume = Some(12);
    assert!(native.apply_legacy_env_defaults(&env));
    assert_eq!(native.bgm_volume, Some(12));
    assert_eq!(native.se_volume, Some(70));

    // SaveStore inspection parses valid helpers, reports global.ini needs the
    // params.dat picture key, and preserves diagnostic codes for original slots.
    let tmp = TempDir::new("r7_persist");
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    fs::write(save_dir.join("finfo.ini"), build_finfo_new()).unwrap();
    fs::write(save_dir.join("env.ini"), build_env_ini()).unwrap();
    fs::write(save_dir.join("unread.ini"), &unread_bytes).unwrap();
    fs::write(save_dir.join("secret.ini"), &secret_bytes).unwrap();
    fs::write(save_dir.join("global.ini"), [0x5Au8; 64]).unwrap();
    fs::write(save_dir.join("save0001_00.dat"), b"opaque").unwrap();
    fs::write(save_dir.join("qsave01.dat"), b"opaque").unwrap();
    let store = SaveStore::new(&tmp.path, Some(&save_dir));
    let inspection = store.inspect_legacy_files();
    assert!(inspection.finfo.is_some());
    assert!(inspection.env.is_some());
    assert!(inspection.unread.is_some());
    assert!(inspection.secret.is_some());
    assert!(inspection.global_present);
    assert_eq!(inspection.global_size, Some(64));
    let codes = diag_codes(&inspection.diagnostics);
    for expected in [
        "persistence.finfo_ini_parsed",
        "persistence.env_ini_parsed",
        "persistence.unread_ini_parsed",
        "persistence.secret_ini_parsed",
        "persistence.global_ini_key_unavailable",
        "persistence.legacy_config_note",
        "persistence.legacy_normal_slots_unparsed",
        "persistence.legacy_quick_auto_slots_unparsed",
    ] {
        assert!(codes.contains(&expected), "missing {expected}: {codes:?}");
    }
    let json_value = inspection.to_json();
    assert_eq!(json_value["finfo"]["layout"], "v58_new");
    assert_eq!(json_value["env"]["masters"][0]["label"], "BGM");
    assert_eq!(json_value["unread"]["command_count"], 3);
    assert_eq!(json_value["secret"]["count1"], 5);
    assert_eq!(
        store.collect_legacy_diagnostics().len(),
        inspection.diagnostics.len()
    );

    // Read-only unread.ini import helper and InteractiveApp seeding.
    let script = build_script(
        &[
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
    let mut msg = MessageBuilder::default();
    msg.names = vec![cp932("Alice")];
    msg.messages = vec![
        MessageItem::raw(b"Line one \xF0\x40"),
        MessageItem::raw(b"Literal {FN}"),
    ];
    msg.commands = vec![(0, vec![0]), (0, vec![1])];
    let game_dir = game_with_script(&tmp, "game", &script, &msg);
    let game = Game::load(&game_dir).unwrap();
    let mut flags = parse_unread_ini(&unread_bytes).unwrap();
    flags.command_read = vec![1, 0];
    let signatures: BTreeSet<String> = unread_read_signatures(&game, &flags);
    assert!(signatures.contains("0|Alice|Line one PlayerFirst"));
    assert!(!signatures.iter().any(|s| s.contains("Literal PlayerFirst")));
    assert!(!signatures.iter().any(|s| s.starts_with("1|")));

    let app_save = tmp.path.join("app_save");
    fs::create_dir_all(&app_save).unwrap();
    let mut import_env = build_env_ini();
    // Change master values to prove env.ini defaults are imported read-only.
    let pos_bgm = import_env
        .windows(4)
        .position(|w| w == 40i32.to_le_bytes())
        .unwrap();
    import_env[pos_bgm..pos_bgm + 4].copy_from_slice(&55i32.to_le_bytes());
    fs::write(app_save.join("env.ini"), import_env).unwrap();
    let mut app_unread = Vec::new();
    app_unread.extend_from_slice(&u32le(2));
    app_unread.extend_from_slice(&[1, 0]);
    app_unread.extend_from_slice(&u32le(1));
    app_unread.extend_from_slice(&[0]);
    app_unread.extend_from_slice(&u32le(2));
    app_unread.extend_from_slice(&[0, 0]);
    fs::write(app_save.join("unread.ini"), app_unread).unwrap();
    let runtime = HeadlessRuntime::from_game_dir(
        &game_dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            save_dir: Some(app_save.to_string_lossy().into_owned()),
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    assert_eq!(app.runtime.audio_settings.bgm_volume, Some(55));
    assert_eq!(app.runtime.audio_settings.se_volume, Some(70));
    assert_eq!(app.runtime.audio_settings.voice_volume, Some(80));
    // env.ini names now replace the params default.
    assert!(app.read_signatures.contains("0|Alice|Line one Hero"));
    let app_codes = diag_codes(app.runtime.diagnostics());
    assert!(app_codes.contains(&"app.legacy_env_imported"));
    assert!(app_codes.contains(&"app.unread_ini_seeded"));
}
