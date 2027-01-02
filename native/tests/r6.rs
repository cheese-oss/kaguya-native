#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use kaguya_native::binary::{Diagnostic, KaguyaError};
use kaguya_native::game::Game;
use kaguya_native::message::{
    EncodingErrorPolicy, TextDecodeConfig, decode_message_text, decode_message_text_report,
    decode_text_report, parse_message_file, parse_message_file_with_policy,
};
use kaguya_native::persistence::MAX_STATE_FILE_BYTES;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::scr::{parse_script, parse_script_with_text_config};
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

fn menu_payload(command_index: i32) -> Vec<u8> {
    let flat = [0i32, 1, command_index, 0, -1, -1, -1, -1, -1, -1, -1, 1];
    let mut payload = vec![0x01, 2];
    for value in flat {
        payload.extend_from_slice(&i32le(value));
    }
    payload
}

fn write_game(root: &Path, params: &ParamsSpec, message: &MessageBuilder, assets: &[AssetSpec]) {
    write_game_dir(root, params, message, assets);
}

fn menu_game(tmp: &TempDir, name: &str, script: &[u8]) -> PathBuf {
    let dir = tmp.path.join(name);
    let mut p = simple_params();
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut m = MessageBuilder::default();
    m.choices = vec![cp932("Yes"), cp932("No")];
    m.messages = vec![MessageItem::text("Prompt")];
    m.commands = vec![(0, vec![0]), (-1, vec![0])];
    write_game(&dir, &p, &m, &[AssetSpec::new("scr", "main.scr", script)]);
    dir
}

fn sequential_menu_script() -> Vec<u8> {
    build_script(
        &[
            instruction(0x08, &menu_payload(1)),
            instruction(0x08, &menu_payload(1)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        None,
        &[vec![]],
        b"",
    )
}

fn runtime_for(dir: &Path, options: RuntimeOptions) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        options,
    )
    .unwrap()
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn patched_message_builder() -> MessageBuilder {
    let mut mixed = b"Hello ".to_vec();
    mixed.extend_from_slice(&[0x81, 0x01]);
    mixed.extend_from_slice(&cp932("世界"));
    mixed.push(0x81); // truncated trailing lead byte
    let mut m = MessageBuilder::default();
    m.names = vec![b"Hero".to_vec(), b"Bad \x81\x01 Name".to_vec()];
    m.choices = vec![b"Yes".to_vec(), b"Choice \x81\x02".to_vec()];
    m.messages = vec![
        MessageItem::raw(&mixed).voices(&["voice_日本語.ogg"]),
        MessageItem::raw(b"Line\x81"),
    ];
    m.commands = vec![(1, vec![0]), (-1, vec![1])];
    m
}

fn patched_script() -> Vec<u8> {
    build_script(
        &[
            instruction(
                0x15,
                &concat(&[vec![4], b"A".to_vec(), vec![0x81, 0x01], vec![0x81]]),
            ),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![]],
        b"",
    )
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
fn tolerant_text_decoding_policies_and_issue_offsets() {
    let raw = patched_message_builder().messages[0].text.clone();

    let strict = decode_message_text(&raw, "cp932", "strict", true).unwrap_err();
    assert!(matches!(strict, KaguyaError::Format(_)), "{strict:?}");
    let replace =
        decode_message_text_report(&raw, "cp932", EncodingErrorPolicy::Replace, true).unwrap();
    assert_eq!(replace.text, "Hello \u{FFFD}世界\u{FFFD}");
    assert_eq!(replace.error_count, 2);
    assert_eq!(replace.issues.len(), 2);
    assert_eq!(replace.issues[0].offset, 6);
    assert_eq!(replace.issues[0].bytes, vec![0x81, 0x01]);
    assert_eq!(replace.issues[1].offset, 12);
    assert_eq!(replace.issues[1].bytes, vec![0x81]);
    let ignore =
        decode_message_text_report(&raw, "cp932", EncodingErrorPolicy::Ignore, true).unwrap();
    assert_eq!(ignore.text, "Hello 世界");
    assert_eq!(ignore.error_count, 2);
    assert!(!ignore.text.contains('\u{0001}'));

    // Placeholders are preserved around invalid pairs and CRLF is normalised.
    let placeholder_raw = b"X\xF0\x40\r\nY\xF0\x41\x81\x01";
    let placeholder =
        decode_message_text_report(placeholder_raw, "cp932", EncodingErrorPolicy::Replace, true)
            .unwrap();
    assert_eq!(placeholder.text, "X{FN}\nY{LN}\u{FFFD}");
    assert_eq!(placeholder.error_count, 1);
    assert_eq!(placeholder.issues[0].offset, 8);
    assert_eq!(placeholder.issues[0].bytes, vec![0x81, 0x01]);

    // GBK/UTF-8 labels remain supported.
    let (gbk, _, _) = encoding_rs::GBK.encode("测试");
    assert_eq!(
        decode_message_text(&gbk, "gbk", "strict", true).unwrap(),
        "测试"
    );
    let (utf8, _, _) = encoding_rs::UTF_8.encode("café");
    assert_eq!(
        decode_message_text(&utf8, "utf-8", "strict", true).unwrap(),
        "café"
    );
    assert!(decode_text_report(b"\x81\x01", "cp932", EncodingErrorPolicy::Strict, false).is_err());
}

#[test]
fn message_parser_tolerant_tables_raw_bytes_voices_and_bounded_diagnostics() {
    let bytes = patched_message_builder().build();
    let strict = parse_message_file(&bytes, "cp932", "strict", true).unwrap_err();
    assert!(matches!(strict, KaguyaError::Format(_)), "{strict:?}");

    let parsed =
        parse_message_file_with_policy(&bytes, "cp932", EncodingErrorPolicy::Replace, true)
            .unwrap();
    assert_eq!(parsed.encoding, "cp932");
    assert_eq!(parsed.error_policy, EncodingErrorPolicy::Replace);
    assert_eq!(parsed.names[0], "Hero");
    assert_eq!(parsed.names[1], "Bad \u{FFFD} Name");
    assert_eq!(parsed.name_raw[1], b"Bad \x81\x01 Name");
    assert_eq!(parsed.choices[1], "Choice \u{FFFD}");
    assert_eq!(parsed.choice_raw[1], b"Choice \x81\x02");
    assert_eq!(parsed.messages[0].text, "Hello \u{FFFD}世界\u{FFFD}");
    assert_eq!(
        parsed.messages[0].text_raw,
        patched_message_builder().messages[0].text
    );
    assert_eq!(parsed.messages[0].voices, vec!["voice_日本語.ogg"]);
    assert!(!parsed.messages[0].voice_raw[0].is_empty());
    assert_eq!(parsed.messages[1].text, "Line\u{FFFD}");
    assert_eq!(parsed.encoding_error_count, 5);
    assert_eq!(parsed.encoding_issues.len(), 5);
    assert_eq!(parsed.encoding_issues[0].field, "name[1]");
    assert_eq!(parsed.encoding_issues[0].bytes, vec![0x81, 0x01]);
    assert!(parsed.encoding_issues[0].file_offset > 0);
    assert_eq!(
        parsed
            .encoding_issues
            .iter()
            .filter(|i| i.field == "message[0]")
            .count(),
        2
    );
    let encoding_diag = parsed
        .diagnostics
        .iter()
        .find(|d| d.code == "message.encoding_errors")
        .expect("encoding diagnostic");
    assert!(encoding_diag.message.contains("policy=replace"));
    assert!(encoding_diag.message.contains("name[1]"));
    assert!(encoding_diag.message.contains("8101"));
    assert!(encoding_diag.offset.is_some());
    // State/JSON remains valid UTF-8 with replacement characters.
    let encoded = serde_json::to_string(&parsed.messages[0].text).unwrap();
    assert!(encoded.contains('\u{FFFD}'));
    assert!(serde_json::from_str::<String>(&encoded).is_ok());

    let ignored =
        parse_message_file_with_policy(&bytes, "cp932", EncodingErrorPolicy::Ignore, true).unwrap();
    assert_eq!(ignored.names[1], "Bad  Name");
    assert_eq!(ignored.messages[0].text, "Hello 世界");
    assert!(!ignored.messages[0].text.contains('\u{FFFD}'));
    let ignored_diag = ignored
        .diagnostics
        .iter()
        .find(|d| d.code == "message.encoding_errors")
        .unwrap();
    assert!(ignored_diag.message.contains("policy=ignore"));

    // Bounded issue summary on a heavily damaged file: total count remains
    // exact while samples are capped.
    let mut damaged = MessageBuilder::default();
    let mut many = Vec::new();
    for _ in 0..30 {
        many.extend_from_slice(&[0x81, 0x01]);
    }
    damaged.messages = vec![MessageItem::raw(&many)];
    damaged.commands = vec![(-1, vec![0])];
    let parsed_many = parse_message_file_with_policy(
        &damaged.build(),
        "cp932",
        EncodingErrorPolicy::Replace,
        true,
    )
    .unwrap();
    assert_eq!(parsed_many.encoding_error_count, 30);
    assert_eq!(parsed_many.encoding_issues.len(), 16);
    let diag = parsed_many
        .diagnostics
        .iter()
        .find(|d| d.code == "message.encoding_errors")
        .unwrap();
    assert!(diag.message.contains("30 invalid"));
    assert!(diag.message.contains("additional occurrence"));
}

#[test]
fn script_save_title_and_game_loader_respect_encoding_policy() {
    let raw_script = patched_script();
    let default_script = parse_script(&raw_script).unwrap();
    let title = default_script.instructions[0]
        .decoded
        .get("title")
        .and_then(Value::as_str)
        .unwrap();
    assert_eq!(title, "A\u{FFFD}\u{FFFD}");
    assert_eq!(
        default_script.instructions[0]
            .decoded
            .get("title_raw")
            .and_then(Value::as_str),
        Some("41810181")
    );
    assert_eq!(
        default_script.instructions[0]
            .decoded
            .get("encoding_error_count")
            .and_then(Value::as_i64),
        Some(2)
    );
    assert!(
        diag_codes(&default_script.instructions[0].diagnostics)
            .contains(&"scr.save_title_encoding")
    );

    let strict_config = TextDecodeConfig::new("cp932", EncodingErrorPolicy::Strict).unwrap();
    let strict = parse_script_with_text_config(&raw_script, &strict_config).unwrap_err();
    assert!(matches!(strict, KaguyaError::Format(_)), "{strict:?}");
    let ignore_config = TextDecodeConfig::new("cp932", EncodingErrorPolicy::Ignore).unwrap();
    let ignored = parse_script_with_text_config(&raw_script, &ignore_config).unwrap();
    assert_eq!(
        ignored.instructions[0]
            .decoded
            .get("title")
            .and_then(Value::as_str),
        Some("A")
    );

    // Game loader: tolerant default works; strict rejects; ignore removes bytes.
    let tmp = TempDir::new("r6_game_loader");
    let dir = tmp.path.join("game");
    let mut p = simple_params();
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    let m = patched_message_builder();
    write_game(
        &dir,
        &p,
        &m,
        &[AssetSpec::new("scr", "main.scr", &raw_script)],
    );
    let replace = TextDecodeConfig::new("cp932", EncodingErrorPolicy::Replace).unwrap();
    let game = Game::load_with_text_options(&dir, None, None, &replace).unwrap();
    assert_eq!(game.messages.names[1], "Bad \u{FFFD} Name");
    assert!(diag_codes(&game.diagnostics).contains(&"message.encoding_errors"));
    assert_eq!(game.text_config.error_policy, EncodingErrorPolicy::Replace);
    assert!(Game::load_with_text_options(&dir, None, None, &strict_config).is_err());
    let ignore_game = Game::load_with_text_options(&dir, None, None, &ignore_config).unwrap();
    assert_eq!(ignore_game.messages.names[1], "Bad  Name");

    // Runtime surfaces message encoding diagnostics from the game loader.
    let runtime = runtime_for(
        &dir,
        RuntimeOptions {
            message_encoding: "cp932".into(),
            encoding_error_policy: EncodingErrorPolicy::Replace,
            ..RuntimeOptions::default()
        },
    );
    assert!(diag_codes(runtime.diagnostics()).contains(&"message.encoding_errors"));
    assert!(diag_codes(runtime.diagnostics()).contains(&"scr.save_title_encoding"));
    assert_eq!(
        runtime.vm.game.messages.messages[0].text,
        "Hello \u{FFFD}世界\u{FFFD}"
    );
}

#[test]
fn cli_encoding_options_message_run_play_and_preview_boundary() {
    let tmp = TempDir::new("r6_cli_encoding");
    let bad_bytes = patched_message_builder().build();
    let msg_path = tmp.path.join("message.dat");
    fs::write(&msg_path, &bad_bytes).unwrap();

    // Patch-policy default is tolerant replace.
    let (code, stdout, stderr) = run_native_cli(&["message", msg_path.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["encoding"], "cp932");
    assert_eq!(data["encoding_errors"], "replace");
    assert_eq!(data["names"][1], "Bad \u{FFFD} Name");
    assert_eq!(data["names_raw"][1], "426164208101204e616d65");
    assert_eq!(data["encoding_error_count"], 5);
    assert!(data["encoding_issues"].as_array().unwrap().len() <= 16);
    assert!(
        data["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "message.encoding_errors")
    );

    let (code, _, stderr) = run_native_cli(&[
        "message",
        msg_path.to_str().unwrap(),
        "--encoding-errors",
        "strict",
        "--json",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("invalid byte sequence"));
    let (code, stdout, stderr) = run_native_cli(&[
        "message",
        msg_path.to_str().unwrap(),
        "--encoding-errors",
        "ignore",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["encoding_errors"], "ignore");
    assert_eq!(data["names"][1], "Bad  Name");

    // GBK label still supported.
    let mut gbk_builder = MessageBuilder::default();
    let (gbk, _, _) = encoding_rs::GBK.encode("测试");
    gbk_builder.names = vec![gbk.to_vec()];
    gbk_builder.messages = vec![MessageItem::raw(&gbk)];
    gbk_builder.commands = vec![(0, vec![0])];
    let gbk_path = tmp.path.join("gbk_message.dat");
    fs::write(&gbk_path, gbk_builder.build()).unwrap();
    let (code, stdout, stderr) = run_native_cli(&[
        "message",
        gbk_path.to_str().unwrap(),
        "--encoding",
        "gbk",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["names"][0], "测试");

    // Long multibyte preview must truncate on a char boundary, not panic.
    let mut long_utf8 = MessageBuilder::default();
    let long_text = "長いメッセージ".repeat(20);
    long_utf8.messages = vec![MessageItem::text(&long_text)];
    long_utf8.commands = vec![(-1, vec![0])];
    let long_path = tmp.path.join("long_message.dat");
    fs::write(&long_path, long_utf8.build()).unwrap();
    let (code, stdout, stderr) = run_native_cli(&["message", long_path.to_str().unwrap()]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("..."));
    assert!(stdout.contains("message[0]"));

    // CLI run/play encoding policy propagation.
    let dir = tmp.path.join("game");
    let mut p = simple_params();
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    let script = build_script(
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
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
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
    assert_eq!(data["run"]["reason"], "scene_end");
    assert_eq!(data["state"]["message_encoding"], "cp932");
    assert_eq!(data["state"]["encoding_error_policy"], "replace");
    assert_eq!(data["state"]["message_encoding_error_count"], 5);
    assert!(
        data["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "message.encoding_errors")
    );

    let (code, _, stderr) = run_native_cli(&[
        "run",
        dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--encoding-errors",
        "strict",
    ]);
    assert_eq!(code, 2);
    assert!(
        stderr.contains("invalid byte sequence") || stderr.contains("failed to parse message.dat")
    );
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--encoding-errors",
        "ignore",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["state"]["encoding_error_policy"], "ignore");

    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--backend",
        "synthetic",
        "--frames",
        "1",
        "--no-audio",
        "--no-font",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["state"]["message_encoding"], "cp932");
    let (code, _, stderr) = run_native_cli(&[
        "play",
        dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--encoding-errors",
        "strict",
        "--backend",
        "synthetic",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("error:"));

    let (code, _, stderr) =
        run_native_cli(&["run", dir.to_str().unwrap(), "--encoding", "no-such-codec"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("unknown encoding"));
    // Direct script CLI uses the same redundant encoding options.
    let script_path = tmp.path.join("bad_title.scr");
    fs::write(&script_path, patched_script()).unwrap();
    let (code, stdout, stderr) =
        run_native_cli(&["script", script_path.to_str().unwrap(), "--json"]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(
        data["instructions"][0]["decoded"]["title"],
        "A\u{FFFD}\u{FFFD}"
    );
    assert!(
        data["instructions"][0]["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .any(|d| d["code"] == "scr.save_title_encoding")
    );
    let (code, _, stderr) = run_native_cli(&[
        "script",
        script_path.to_str().unwrap(),
        "--encoding-errors",
        "strict",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("save title decode failed"));
    let (code, stdout, stderr) = run_native_cli(&[
        "script",
        script_path.to_str().unwrap(),
        "--encoding-errors",
        "ignore",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["instructions"][0]["decoded"]["title"], "A");

    let (code, _, stderr) = run_native_cli(&["run", dir.to_str().unwrap(), "--time-limit", "NaN"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("finite"));

    let (code, stdout, _) = run_native_cli(&["run", "--help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("--encoding"));
    assert!(stdout.contains("--encoding-errors"));
    let (code, stdout, _) = run_native_cli(&["play", "--help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("--encoding"));
    assert!(stdout.contains("--encoding-errors"));
}

#[test]
fn runtime_auto_choice_sequences_missing_choice_repeated_menu_and_state_midrun() {
    let tmp = TempDir::new("r6_auto");
    let script = sequential_menu_script();
    let dir = menu_game(&tmp, "seq", &script);

    // Explicit choice sequence drives two sequential menus.
    let mut seq_runtime = runtime_for(
        &dir,
        RuntimeOptions {
            menu_inputs: vec![1, 0],
            auto_menu_choice: None,
            ..RuntimeOptions::default()
        },
    );
    let result = seq_runtime.run(100, None).unwrap();
    assert_eq!(result.reason, "scene_end");
    assert_eq!(seq_runtime.vm.vars.get(7).unwrap(), 1);
    let choices: Vec<i64> = seq_runtime
        .events()
        .iter()
        .filter(|e| e.kind == "choice")
        .filter_map(|e| e.data.get("selected_index").and_then(Value::as_i64))
        .collect();
    assert_eq!(choices, vec![1, 0]);

    // Auto-choice default fills missing entries after the explicit sequence.
    let mut auto_runtime = runtime_for(
        &dir,
        RuntimeOptions {
            auto_menu_choice: Some(1),
            ..RuntimeOptions::default()
        },
    );
    let result = auto_runtime.run(100, None).unwrap();
    assert_eq!(result.reason, "scene_end");
    let auto_choices: Vec<i64> = auto_runtime
        .events()
        .iter()
        .filter(|e| e.kind == "choice")
        .filter_map(|e| e.data.get("selected_index").and_then(Value::as_i64))
        .collect();
    assert_eq!(auto_choices, vec![1, 1]);
    assert!(
        auto_runtime
            .diagnostics()
            .iter()
            .filter(|d| d.code == "runtime.menu_auto_selected")
            .count()
            >= 2
    );

    // Missing choice pauses cleanly and resumes from the saved menu state.
    let mut missing = runtime_for(&dir, RuntimeOptions::default());
    let paused = missing.run(100, None).unwrap();
    assert_eq!(paused.reason, "menu_input_required");
    assert!(!paused.ended);
    assert!(missing.vm.current_menu.is_some());
    missing.menu_inputs = vec![0, 1];
    let resumed = missing.run(100, None).unwrap();
    assert_eq!(resumed.reason, "scene_end");
    assert_eq!(resumed.steps, 4);

    // Repeated auto-selected menu loop terminates via step budget.
    let repeated = build_script(
        &[
            instruction(0x08, &menu_payload(1)),
            instruction(0x0B, &u32le(0x10)),
        ],
        2,
        Some(vec![]),
        &[vec![]],
        b"",
    );
    let loop_dir = menu_game(&tmp, "loop", &repeated);
    let mut loop_runtime = runtime_for(
        &loop_dir,
        RuntimeOptions {
            auto_menu_choice: Some(0),
            ..RuntimeOptions::default()
        },
    );
    let loop_result = loop_runtime.run(40, None).unwrap();
    assert_eq!(loop_result.reason, "step_budget");
    assert_eq!(loop_result.steps, 40);
    assert!(!loop_result.ended);
    let loop_json = loop_result.as_json();
    assert_eq!(loop_json["reason"], "step_budget");
    assert_eq!(loop_json["steps"], 40);
    assert!(loop_json.get("ticks").is_some());
    assert!(
        loop_runtime
            .events()
            .iter()
            .filter(|e| e.kind == "choice")
            .count()
            >= 10
    );

    // Save/load mid-run: pending menu_inputs and auto_menu_choice survive.
    let mut first_half = runtime_for(
        &dir,
        RuntimeOptions {
            menu_inputs: vec![1, 0],
            auto_menu_choice: Some(0),
            ..RuntimeOptions::default()
        },
    );
    let partial = first_half.run(1, None).unwrap();
    assert_eq!(partial.reason, "step_budget");
    assert_eq!(first_half.vm.vars.get(0).unwrap(), 1);
    assert_eq!(first_half.menu_inputs, vec![0]);
    let state_path = tmp.path.join("midrun_state.json");
    first_half.save_state(&state_path).unwrap();
    let saved: Value = serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    assert_eq!(saved["runtime"]["menu_inputs"], json!([0]));
    assert_eq!(saved["runtime"]["auto_menu_choice"], 0);

    let mut second_half = runtime_for(&dir, RuntimeOptions::default());
    second_half.load_state(&state_path).unwrap();
    assert_eq!(second_half.menu_inputs, vec![0]);
    assert_eq!(second_half.auto_menu_choice, Some(0));
    let completed = second_half.run(100, None).unwrap();
    assert_eq!(completed.reason, "scene_end");
    assert_eq!(second_half.vm.vars.get(0).unwrap(), 0);
    let resumed_choices: Vec<i64> = second_half
        .events()
        .iter()
        .filter(|e| e.kind == "choice")
        .filter_map(|e| e.data.get("selected_index").and_then(Value::as_i64))
        .collect();
    assert_eq!(resumed_choices, vec![0]);

    // Invalid saved-state shapes and oversized files fail cleanly.
    let bad_state = tmp.path.join("bad_state.json");
    fs::write(
        &bad_state,
        r#"{"format":"kaguya-headless-state-v1","pc":9999999999999}"#,
    )
    .unwrap();
    assert!(second_half.load_state(&bad_state).is_err());
    let huge_state = tmp.path.join("huge_state.json");
    let file = fs::File::create(&huge_state).unwrap();
    file.set_len(MAX_STATE_FILE_BYTES + 1).unwrap();
    assert!(second_half.load_state(&huge_state).is_err());
}

#[test]
fn cli_repeated_menu_and_midrun_state_report_structured_json() {
    let tmp = TempDir::new("r6_cli_state");
    let repeated = build_script(
        &[
            instruction(0x08, &menu_payload(1)),
            instruction(0x0B, &u32le(0x10)),
        ],
        2,
        Some(vec![]),
        &[vec![]],
        b"",
    );
    let loop_dir = menu_game(&tmp, "loop", &repeated);
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        loop_dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--steps",
        "30",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "step_budget");
    assert_eq!(data["run"]["steps"], 30);
    assert!(
        data["events"]
            .as_array()
            .unwrap()
            .iter()
            .any(|e| e["kind"] == "choice")
    );

    // Missing choices through CLI.
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        loop_dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--no-auto-choice",
        "--steps",
        "30",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "menu_input_required");

    // Save/load mid-run via CLI with choice sequence.
    let seq_dir = menu_game(&tmp, "seq", &sequential_menu_script());
    let state_path = tmp.path.join("cli_midrun_state.json");
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        seq_dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--choices",
        "1,0",
        "--steps",
        "1",
        "--save-state",
        state_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "step_budget");
    assert_eq!(data["run"]["steps"], 1);
    assert!(state_path.is_file());
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        seq_dir.to_str().unwrap(),
        "--load-state",
        state_path.to_str().unwrap(),
        "--steps",
        "100",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "scene_end");
    let choices: Vec<i64> = data["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "choice")
        .filter_map(|e| e["data"]["selected_index"].as_i64())
        .collect();
    assert_eq!(choices, vec![0]);
    assert_eq!(data["state"]["variables"]["values"][7], 1);
}
