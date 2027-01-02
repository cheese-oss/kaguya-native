#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::audio::{
    AudioPlayer, ChannelKey, FakeAudioBackend, FirstBankDuckEntry, PcmClip,
    SOUND_VOLUME_MUTE, SoundConfig, apply_ducking_after_voice_start,
    value_to_decibels_with_floor, decibels_to_value_with_floor, extract_audio_settings,
    restore_ducking_after_voice, user_volume_to_gain, user_volume_to_gain_with_floor,
};
use kaguya_native::binary::Diagnostic;
use kaguya_native::game::Game;
use kaguya_native::params::parse_params;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::scr::parse_script;
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use kaguya_native::vm::{Event, VM};
use serde_json::{Map, Value, json};

fn map_of(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn event_from(kind: &str, data: Value) -> Event {
    Event {
        kind: kind.into(),
        tick: 0,
        time: 0.0,
        script_index: None,
        pc: None,
        data: map_of(data),
    }
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn layer_group0() -> Vec<Vec<Vec<u8>>> {
    vec![vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]]
}

fn layout_message() -> MessageBuilder {
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.choices = vec![cp932("A"), cp932("B"), cp932("C")];
    message.messages = vec![
        MessageItem::text("One"),
        MessageItem::text("Two"),
        MessageItem::text("Prompt"),
    ];
    message.commands = vec![(0, vec![0]), (-1, vec![1]), (-1, vec![2])];
    message
}

fn voice_message() -> MessageBuilder {
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![
        MessageItem::text("One").voices(&["v1.ogg"]),
        MessageItem::text("Two").voices(&["v1.ogg", "v2.ogg"]),
    ];
    message.commands = vec![(0, vec![0]), (-1, vec![1])];
    message
}

fn master_sound_tree() -> SettingSpec {
    SettingSpec {
        name: "サウンド設定".into(),
        values: vec![],
        children: vec![SettingSpec {
            name: "マスター音量".into(),
            values: vec![],
            children: vec![
                SettingSpec::leaf("BGM", &[("Value", "40")]),
                SettingSpec::leaf("効果音", &[("Value", "70")]),
                SettingSpec::leaf("音声", &[("Value", "80")]),
            ],
        }],
    }
}

fn rich_sound_tree(loop_se: Option<SettingSpec>) -> SettingSpec {
    let mut master_children = vec![
        SettingSpec::leaf("BGM", &[("Value", "40")]),
        SettingSpec::leaf("効果音", &[("Value", "70")]),
        SettingSpec::leaf("音声", &[("Value", "83")]),
    ];
    if let Some(loop_se) = loop_se {
        master_children.push(loop_se);
    }
    SettingSpec {
        name: "サウンド設定".into(),
        values: vec![],
        children: vec![
            SettingSpec {
                name: "マスター音量".into(),
                values: vec![],
                children: master_children,
            },
            SettingSpec {
                name: "キャラクタ別".into(),
                values: vec![
                    ("Enabled".into(), "True".into()),
                    ("Using".into(), "True".into()),
                ],
                children: vec![SettingSpec {
                    name: "キャラクタ".into(),
                    values: vec![
                        ("Name".into(), "Alice".into()),
                        ("Display".into(), "True".into()),
                    ],
                    children: vec![SettingSpec {
                        name: "登録".into(),
                        values: vec![
                            ("Name".into(), "Alice".into()),
                            ("Volume".into(), "95".into()),
                            ("Master".into(), "音声".into()),
                            ("Using".into(), "True".into()),
                        ],
                        children: vec![SettingSpec {
                            name: "ファイル".into(),
                            values: vec![("File".into(), "voice.arc".into())],
                            children: vec![SettingSpec::leaf(
                                "キー",
                                &[
                                    ("Value", "alice01"),
                                    ("Ext", "ogg"),
                                    ("File", "voice.arc"),
                                ],
                            )],
                        }],
                    }],
                }],
            },
            SettingSpec {
                name: "タイプ別効果音".into(),
                values: vec![("Master".into(), "効果音".into())],
                children: vec![
                    SettingSpec {
                        name: "タイプ".into(),
                        values: vec![("Name".into(), "Hit".into()), ("Volume".into(), "80".into())],
                        children: vec![SettingSpec {
                            name: "ファイル".into(),
                            values: vec![("File".into(), "se.arc".into())],
                            children: vec![SettingSpec::leaf(
                                "キー",
                                &[
                                    ("Value", "hit01"),
                                    ("Ext", "ogg"),
                                    ("File", "se.arc"),
                                ],
                            )],
                        }],
                    },
                    SettingSpec {
                        name: "タイプ".into(),
                        values: vec![("Name".into(), "Bash".into()), ("Volume".into(), "50".into())],
                        children: vec![SettingSpec {
                            name: "ファイル".into(),
                            values: vec![("File".into(), "se.arc".into())],
                            children: vec![SettingSpec::leaf(
                                "キー",
                                &[
                                    ("Value", "bash01"),
                                    ("Ext", "ogg"),
                                    ("File", "se.arc"),
                                ],
                            )],
                        }],
                    },
                ],
            },
        ],
    }
}

fn simple_params(version: (u8, u8)) -> ParamsSpec {
    let mut p = ParamsSpec::new(version);
    p.screen = (160, 120);
    p.picture_key = vec![0x11; 64];
    p
}

fn write_audio_game(
    root: &Path,
    version: (u8, u8),
    script: &[u8],
    params: ParamsSpec,
    message: MessageBuilder,
    audio_assets: &[(&str, &str, &[u8])],
) -> PathBuf {
    let mut params = params;
    let mut files = vec![FileSpec::Plain("main.scr".into())];
    let mut assets = vec![AssetSpec::new("scr", "main.scr", script)];
    for (file_name, archive, bytes) in audio_assets {
        files.push(FileSpec::Plain((*file_name).into()));
        assets.push(AssetSpec::new(archive, file_name, bytes));
    }
    let mut archives: Vec<String> = Vec::new();
    for asset in &assets {
        let arc = format!("{}.arc", asset.archive);
        if !archives.contains(&arc) {
            archives.push(arc);
        }
    }
    params.file_table = files;
    if params.archives.is_empty() {
        params.archives = archives
            .into_iter()
            .map(|name| (name, "DVD-ROM".into()))
            .collect();
    }
    let _ = version;
    write_game_dir(root, &params, &message, &assets);
    root.to_path_buf()
}

fn load_vm(dir: &Path, script_bytes: &[u8]) -> VM {
    let game = Game::load(dir).unwrap();
    let mut vm = VM::new_default(game).unwrap();
    vm.load_script(
        parse_script(script_bytes).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    vm
}

fn words_payload(words: &[i32]) -> Vec<u8> {
    let mut out = Vec::new();
    for word in words {
        out.extend_from_slice(&i32le(*word));
    }
    out
}

fn menu_payload(flags: u8, choices: &[i32], rest: &[i32]) -> Vec<u8> {
    let mut out = vec![flags, choices.len() as u8];
    for value in choices.iter().chain(rest.iter()) {
        out.extend_from_slice(&i32le(*value));
    }
    out
}

fn pcm_samples(pcm: &[u8]) -> Vec<i16> {
    pcm.chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect()
}

#[test]
fn text_menu_layouts_v57_v58_t1_and_flags() {
    let tmp = TempDir::new("r23_layout");
    // v5.7 text instruction: 3 header + 2 character-loop + 3 effect-loop + T1 + line = 10 words.
    let text57 = words_payload(&[0, 0, -1, -1, -1, -1, -1, -1, -1, 17]);
    // v5.8 text instruction: 3 header + 3 character-loop + 3 effect-loop + T1 + line = 11 words.
    let text58 = words_payload(&[0, 0, -1, 1, 2, 3, -1, -1, -1, -1, 23]);
    let mut params57 = simple_params((5, 7));
    params57.sound_tree = Some(master_sound_tree());
    let script_left = build_script(
        &[instruction(0x07, &text57)],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let dir57 = tmp.path.join("layout57");
    write_audio_game(
        &dir57,
        (5, 7),
        &script_left,
        params57,
        layout_message(),
        &[
            ("se.sed", "sed", b"OggS-se"),
            ("se2.sed", "sed", b"OggS-se2"),
            ("se3.sed", "sed", b"OggS-se3"),
        ],
    );
    let mut vm = load_vm(&dir57, &script_left);
    let text = vm.step().text.unwrap();
    assert_eq!(text["first_bank"], json!([-1, -1]));
    assert_eq!(text["second_bank"], json!([-1, -1, -1]));
    assert_eq!(text["trailing_word"], json!(-1));
    assert_eq!(text["line_number"], json!(17));

    let mut params58 = simple_params((5, 8));
    params58.sound_tree = Some(master_sound_tree());
    let script58 = build_script(
        &[instruction(0x07, &text58)],
        3,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let dir58 = tmp.path.join("layout58");
    write_audio_game(
        &dir58,
        (5, 8),
        &script58,
        params58,
        layout_message(),
        &[
            ("se.sed", "sed", b"OggS-se"),
            ("se2.sed", "sed", b"OggS-se2"),
            ("se3.sed", "sed", b"OggS-se3"),
        ],
    );
    let mut vm58 = load_vm(&dir58, &script58);
    vm58.scene.restoring = true;
    let text58_result = vm58.step().text.unwrap();
    assert_eq!(text58_result["first_bank"], json!([1, 2, 3]));
    assert_eq!(text58_result["second_bank"], json!([-1, -1, -1]));
    assert_eq!(text58_result["audio_slots"], json!([1, 2, 3, -1, -1, -1]));
    assert_eq!(text58_result["trailing_word"], json!(-1));
    assert_eq!(text58_result["line_number"], json!(23));
    let first_bank_files: Vec<i64> = vm58
        .events
        .iter()
        .filter(|e| e.kind == "audio" && e.data.get("bank") == Some(&json!("first")))
        .filter(|e| e.data.get("action") == Some(&json!("play")))
        .filter_map(|e| e.data.get("file_index").and_then(Value::as_i64))
        .collect();
    assert_eq!(first_bank_files, vec![1, 2, 3]);

    // v5.7 choice instruction with N=3 and signed flags 0xFF (-1 default path).
    let rest = [2i32, 0, -1, -1, -1, -1, -1, -1, -1, 42];
    let menu57 = menu_payload(0xFF, &[0, 1, 2], &rest);
    let script_menu = build_script(
        &[instruction(0x08, &menu57)],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let dir_menu = tmp.path.join("menu57");
    let mut params57m = simple_params((5, 7));
    params57m.sound_tree = Some(master_sound_tree());
    write_audio_game(
        &dir_menu,
        (5, 7),
        &script_menu,
        params57m,
        layout_message(),
        &[],
    );
    let parsed = parse_script(&script_menu).unwrap();
    let decoded = &parsed.instructions[0].decoded;
    assert_eq!(decoded["flags"], json!(-1));
    assert_eq!(decoded["flags_byte"], json!(255));
    assert_eq!(decoded["flags_path"], json!("default"));
    assert_eq!(decoded["line_number"], json!(42));
    let mut vm_menu = load_vm(&dir_menu, &script_menu);
    let menu = vm_menu.step().menu.unwrap();
    assert_eq!(menu["flags"], json!(-1));
    assert_eq!(menu["flags_path"], json!("default"));
    assert_eq!(menu["option_count"], json!(3));
    assert_eq!(menu["options"], json!(["A", "B", "C"]));
    assert_eq!(menu["first_bank"], json!([-1, -1]));
    assert_eq!(menu["second_bank"], json!([-1, -1, -1]));
    assert_eq!(menu["trailing_word"], json!(-1));
    assert_eq!(menu["line_number"], json!(42));
    vm_menu.complete_menu(2).unwrap();
    assert_eq!(vm_menu.variable(ScriptVariable::MenuChoice).unwrap(), 2);

    // Wrong word counts are rejected on both v5.7 and v5.8 layouts.
    let bad57 = build_script(
        &[instruction(0x07, &words_payload(&[0, 0, -1, -1, -1, -1, -1, -1, -1, 1, 2]))],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let parsed_bad = parse_script(&bad57).unwrap();
    assert!(diag_codes(&parsed_bad.instructions[0].diagnostics).contains(&"scr.dialogue_length"));
}

#[test]
fn sound_bank_topology_sound_effect_routing_and_stop_bounds() {
    let tmp = TempDir::new("r23_topology");
    let script = build_script(
        &[
            instruction(0x09, &concat(&[vec![0], i32le(1)])),
            instruction(0x09, &concat(&[vec![3], i32le(2)])),
            instruction(0x09, &concat(&[vec![6], i32le(3)])),
            instruction(0x09, &concat(&[vec![1], i32le(-1)])),
            instruction(0x09, &concat(&[vec![4], i32le(-1)])),
            instruction(0x09, &concat(&[vec![7], i32le(-1)])),
            instruction(0x09, &concat(&[vec![0xFF], i32le(-1)])),
        ],
        3,
        Some(vec![]),
        &[],
        b"",
    );
    let mut params = simple_params((5, 8));
    params.sound_tree = Some(master_sound_tree());
    let dir = tmp.path.join("topology");
    write_audio_game(
        &dir,
        (5, 8),
        &script,
        params,
        MessageBuilder::default(),
        &[
            ("se.sed", "sed", b"OggS-se"),
            ("se2.sed", "sed", b"OggS-se2"),
            ("se3.sed", "sed", b"OggS-se3"),
        ],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 0);
    let first = vm.events.last().unwrap();
    assert_eq!(first.data["bank"], json!("first"));
    assert_eq!(first.data["slot"], json!(0));
    assert_eq!(first.data["global_slot"], json!(2));
    assert_eq!(first.data["loop_flag"], json!(true));
    assert_eq!(first.data["looped"], json!(true));
    assert_eq!(first.data["volume"], json!(70)); // SE master fallback
    assert!(vm.audio_state.se_first_bank.contains_key(&0));
    assert_eq!(
        vm.audio_state.first_bank_map.get(&0).unwrap()["duck_volume"],
        json!(0)
    );
    assert_eq!(
        vm.audio_state.first_bank_map.get(&0).unwrap()["normal_volume"],
        json!(70)
    );

    assert_eq!(vm.step().status, 0);
    let second = vm.events.last().unwrap();
    assert_eq!(second.data["bank"], json!("second"));
    assert_eq!(second.data["slot"], json!(0));
    assert_eq!(second.data["global_slot"], json!(5));
    assert_eq!(second.data["loop_flag"], json!(true));
    assert_eq!(second.data["volume"], json!(70));
    assert!(vm.audio_state.se_second_bank.contains_key(&0));

    assert_eq!(vm.step().status, 0);
    let third = vm.events.last().unwrap();
    assert_eq!(third.data["bank"], json!("third"));
    assert_eq!(third.data["slot"], json!(0));
    assert_eq!(third.data["global_slot"], json!(8));
    assert_eq!(third.data["loop_flag"], json!(false));
    assert_eq!(third.data["one_shot"], json!(true));
    assert_eq!(third.data["check_flag"], json!(true));
    assert_eq!(third.data["fallback_volume"], json!(70));
    assert_eq!(third.data["volume"], json!(70));
    assert!(vm.audio_state.se_third_bank.contains_key(&0));

    for (bank, slot) in [
        ("first", 1),
        ("second", 1),
        ("third", 1),
    ] {
        assert_eq!(vm.step().status, 0);
        let event = vm.events.last().unwrap();
        assert_eq!(event.data["action"], json!("stop"));
        assert_eq!(event.data["bank"], json!(bank));
        assert_eq!(event.data["slot"], json!(slot));
    }

    // Stop-all stops the three SE banks only; BGM and voice survive.
    vm.audio_state.bgm = Some(json!({"stub": "bgm"}));
    vm.audio_state.voice = Some(json!({"stub": "voice"}));
    vm.audio_state.voice_bank.insert(0, json!({"stub": "voice"}));
    assert_eq!(vm.step().status, 0);
    let stop_all = vm.events.last().unwrap();
    assert_eq!(stop_all.data["action"], json!("stop_all"));
    assert_eq!(stop_all.data["channel"], json!(255));
    assert_eq!(
        stop_all.data["cleared_banks"],
        json!(["first", "second", "third"])
    );
    assert!(vm.audio_state.se_first_bank.is_empty());
    assert!(vm.audio_state.se_second_bank.is_empty());
    assert!(vm.audio_state.se_third_bank.is_empty());
    assert!(vm.audio_state.bgm.is_some());
    assert!(vm.audio_state.voice.is_some());
    assert!(vm.audio_state.voice_bank.contains_key(&0));

    // Sound effect instruction negative start errors remain script errors;
    // channels past the last one-shot slot are ignored and logged, not errors.
    for (channel, index) in [(0xFFu8, 1i32), (9, 1), (9, -1), (3, -1), (6, 1)] {
        let error_script = build_script(
            &[instruction(0x09, &concat(&[vec![channel], i32le(index)]))],
            3,
            Some(vec![]),
            &[],
            b"",
        );
        let error_dir = tmp.path.join(format!("err_{channel}_{index}"));
        let mut p = simple_params((5, 8));
        p.sound_tree = Some(master_sound_tree());
        write_audio_game(
            &error_dir,
            (5, 8),
            &error_script,
            p,
            MessageBuilder::default(),
            &[("se.sed", "sed", b"OggS-se")],
        );
        let mut evm = load_vm(&error_dir, &error_script);
        let res = evm.step();
        if channel == 3 && index == -1 {
            // Valid second-bank stop is not an error case.
            assert_eq!(res.status, 0);
            continue;
        }
        if channel == 6 && index == 1 {
            // Archive entry "se.ogg" resolves fine against file index 1.
            assert_eq!(res.status, 0);
            continue;
        }
        if channel == 9 {
            assert_eq!(res.status, 0, "channel 9 is past the last one-shot slot");
            assert!(evm.events.iter().any(|e| {
                e.kind == "audio"
                    && e.data.get("action") == Some(&json!("ignored"))
                    && e.data.get("reason") == Some(&json!("channel_out_of_range"))
            }));
            assert!(diag_codes(&evm.diagnostics).contains(&"vm.sound_effect_ignored"));
            assert!(!diag_codes(&evm.diagnostics).contains(&"vm.sound_effect_error"));
            continue;
        }
        assert_eq!(res.status, 2, "channel {channel} index {index}");
        assert!(diag_codes(&evm.diagnostics).contains(&"vm.sound_effect_error"));
    }
}

#[test]
fn script_voice_timing_limits_suppression_and_gate_transitions() {
    let tmp = TempDir::new("r23_voice");
    let text0 = words_payload(&[0, 0, -1, -1, -1, -1, -1, -1, -1, 1]);
    let text1 = words_payload(&[1, 0, -1, -1, -1, -1, -1, -1, -1, 2]);
    let script = build_script(
        &[
            instruction(0x07, &text0),
            instruction(0x1B, &concat(&[vec![0]])),
            instruction(0x1B, &concat(&[vec![1], u32le(1)])),
            instruction(0x1B, &concat(&[vec![1], u32le(2)])),
            instruction(0x1B, &concat(&[vec![2], u32le(1), u32le(2)])),
            instruction(0x07, &text0),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![
        MessageItem::text("One").voices(&["v1.ogg"]),
        MessageItem::text("Two").voices(&["v1.ogg", "v2.ogg"]),
    ];
    message.commands = vec![(0, vec![0]), (-1, vec![1])];
    let mut params = simple_params((5, 7));
    params.sound_tree = Some(master_sound_tree());
    let dir = tmp.path.join("voice");
    write_audio_game(
        &dir,
        (5, 7),
        &script,
        params,
        voice_message(),
        &[
            ("v1.ogg", "ogg", b"OggS-v1"),
            ("v2.ogg", "ogg", b"OggS-v2"),
        ],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 5);
    // text instruction execution does NOT emit voice playback yet.
    assert!(!vm
        .events
        .iter()
        .any(|e| e.kind == "voice" && e.data.get("action") == Some(&json!("play"))));
    assert!(vm.audio_state.voice_bank.is_empty());
    assert!(vm.present_text_voice_frame());
    assert!(!vm.present_text_voice_frame());
    let play_events: Vec<_> = vm
        .events
        .iter()
        .filter(|e| e.kind == "voice" && e.data.get("action") == Some(&json!("play")))
        .collect();
    assert_eq!(play_events.len(), 1);
    assert_eq!(play_events[0].data["file"], json!("v1.ogg"));
    assert_eq!(play_events[0].data["one_shot"], json!(true));
    assert_eq!(play_events[0].data["looped"], json!(false));
    assert_eq!(play_events[0].data["volume"], json!(80));
    assert_eq!(play_events[0].data["slot"], json!(0));
    assert!(vm.audio_state.voice_bank.contains_key(&0));
    assert!(vm.events.iter().any(|e| {
        e.kind == "audio_ducking"
            && e.data.get("mode") == Some(&json!(2))
    }));

    // voice instruction with count 0 stops/clears only the voice bank.
    vm.audio_state.bgm = Some(json!({"stub": "bgm"}));
    assert_eq!(vm.step().status, 0);
    let stop0 = vm.events.last().unwrap();
    assert_eq!(stop0.kind, "audio");
    assert_eq!(stop0.data["command"], json!("voice"));
    assert!(vm.audio_state.voice_bank.is_empty());
    assert!(vm.audio_state.voice.is_none());
    assert!(vm.audio_state.bgm.is_some());

    // voice instruction count=1 prepares/starts a one-shot voice, replacing previous.
    assert_eq!(vm.step().status, 0);
    let first = vm
        .events
        .iter()
        .rev()
        .find(|e| e.kind == "voice")
        .unwrap();
    assert_eq!(first.data["source"], json!("script_voice"));
    assert_eq!(first.data["file"], json!("v1.ogg"));
    assert_eq!(first.data["slot"], json!(0));
    assert_eq!(vm.audio_state.script_voices.len(), 1);
    assert_eq!(vm.step().status, 0);
    let second = vm
        .events
        .iter()
        .rev()
        .find(|e| e.kind == "voice")
        .unwrap();
    assert_eq!(second.data["file"], json!("v2.ogg"));
    assert_eq!(vm.audio_state.voice_bank.len(), 1);
    assert_eq!(
        vm.audio_state.voice_bank.get(&0).unwrap()["file"],
        json!("v2.ogg")
    );

    // A count > voice channels=1 is rejected (status 2 + error path).
    let overflow = vm.step();
    assert_eq!(overflow.status, 2);
    assert!(diag_codes(&vm.diagnostics).contains(&"vm.script_voice_error"));
    assert!(vm
        .events
        .iter()
        .any(|e| e.kind == "voice" && e.data.get("action") == Some(&json!("error_path"))));
    assert!(vm.events.iter().any(|e| {
        e.kind == "error" && e.data.get("code") == Some(&json!("vm.script_voice_error"))
    }));
    // Rejected list leaves the previous voice bank state intact.
    assert_eq!(
        vm.audio_state.voice_bank.get(&0).unwrap()["file"],
        json!("v2.ogg")
    );
    assert_eq!(vm.audio_state.script_voices.len(), 2);

    // Message with two voices exceeds voice channels and reports the error path.
    let multi_script = build_script(
        &[instruction(0x07, &text1)],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let multi_dir = tmp.path.join("voice_multi");
    let mut params = simple_params((5, 7));
    params.sound_tree = Some(master_sound_tree());
    write_audio_game(
        &multi_dir,
        (5, 7),
        &multi_script,
        params,
        voice_message(),
        &[
            ("v1.ogg", "ogg", b"OggS-v1"),
            ("v2.ogg", "ogg", b"OggS-v2"),
        ],
    );
    let mut vm_multi = load_vm(&multi_dir, &multi_script);
    assert_eq!(vm_multi.step().status, 5);
    assert!(!vm_multi.present_text_voice_frame());
    assert!(diag_codes(&vm_multi.diagnostics).contains(&"vm.voice_error"));
    assert!(vm_multi.events.iter().any(|e| {
        e.kind == "voice" && e.data.get("action") == Some(&json!("error_path"))
    }));

    // Gate + option bit 0x02 suppresses message voice trigger.
    let suppress_dir = tmp.path.join("voice_suppress");
    let mut params = simple_params((5, 7));
    params.sound_tree = Some(master_sound_tree());
    write_audio_game(
        &suppress_dir,
        (5, 7),
        &script,
        params,
        voice_message(),
        &[
            ("v1.ogg", "ogg", b"OggS-v1"),
            ("v2.ogg", "ogg", b"OggS-v2"),
        ],
    );
    let mut vm_gate = load_vm(&suppress_dir, &script);
    vm_gate.runtime_skip_flags = 0x03;
    vm_gate.shared_option_bits = 0x02;
    assert_eq!(vm_gate.step().status, 5);
    assert!(!vm_gate.present_text_voice_frame());
    assert!(vm_gate
        .events
        .iter()
        .any(|e| e.kind == "voice"
            && e.data.get("action") == Some(&json!("suppressed"))
            && e.data.get("suppressed") == Some(&json!(true))));

    // Audio gate: option bit 0x01 requires the gate lock to be 0; ctrl held forces true.
    vm_gate.shared_option_bits = 0x01;
    vm_gate.skip_gate_lock = 1;
    assert!(!vm_gate.audio_gate_open());
    vm_gate.skip_gate_lock = 0;
    assert!(vm_gate.audio_gate_open());
    vm_gate.runtime_skip_flags = 0;
    assert!(!vm_gate.audio_gate_open());
    vm_gate.gate_ctrl_held = true;
    assert!(vm_gate.audio_gate_open());
    vm_gate.gate_ctrl_held = false;

    // Gate transition stops voices (bit 0x02) and SE banks (bit 0x20) but
    // preserves BGM; repeated same-gate calls do not re-emit transitions.
    let mut vm_transition = load_vm(&dir, &script);
    assert_eq!(vm_transition.step().status, 5);
    assert_eq!(vm_transition.step().status, 0); // voice instruction with count 0
    assert_eq!(vm_transition.step().status, 0); // voice instruction count 1
    vm_transition.audio_state.bgm = Some(json!({"stub": "bgm"}));
    vm_transition
        .audio_state
        .se_first_bank
        .insert(0, json!({"stub": "se"}));
    vm_transition.shared_option_bits = 0x22;
    vm_transition.runtime_skip_flags = 0x03;
    assert!(!vm_transition.audio_gate_active);
    vm_transition.update_audio_gate(false);
    assert!(vm_transition.audio_gate_active);
    let gate_events: Vec<_> = vm_transition
        .events
        .iter()
        .filter(|e| e.kind == "audio_gate")
        .collect();
    assert_eq!(gate_events.len(), 1);
    assert_eq!(gate_events[0].data["stopped_voice"], json!(true));
    assert_eq!(gate_events[0].data["stopped_se"], json!(true));
    assert!(vm_transition.audio_state.voice_bank.is_empty());
    assert!(vm_transition.audio_state.se_first_bank.is_empty());
    assert!(vm_transition.audio_state.bgm.is_some());
    vm_transition.update_audio_gate(false);
    assert_eq!(
        vm_transition
            .events
            .iter()
            .filter(|e| e.kind == "audio_gate")
            .count(),
        1
    );

    // Option bits 0x08 / 0x10 emit explicit unknown-meaning diagnostics.
    let mut vm_bits = load_vm(&dir, &script);
    vm_bits.shared_option_bits = 0x18;
    vm_bits.update_audio_gate(false);
    let codes = diag_codes(&vm_bits.diagnostics);
    assert!(codes.contains(&"audio.option_bit_0x10_note"));
    assert!(codes.contains(&"audio.option_bit_0x08_note"));
}

#[test]
fn audio_bgm_repeat_noop_and_player_loop_predicates() {
    let tmp = TempDir::new("r23_player");
    let script = build_script(
        &[
            instruction(0x0A, &i32le(1)),
            instruction(0x0A, &i32le(1)),
            instruction(0x0A, &i32le(-1)),
        ],
        3,
        Some(vec![]),
        &[],
        b"",
    );
    let mut params = simple_params((5, 8));
    params.sound_tree = Some(master_sound_tree());
    let dir = tmp.path.join("bgm");
    write_audio_game(
        &dir,
        (5, 8),
        &script,
        params,
        MessageBuilder::default(),
        &[("bgm.bgm", "bgm", b"OggS-bgm")],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 0);
    let play = vm.events.last().unwrap();
    assert_eq!(play.data["action"], json!("play"));
    assert_eq!(play.data["routing"], json!("bgm_loop"));
    assert_eq!(play.data["volume"], json!(40));
    assert_eq!(vm.step().status, 0);
    let noop = vm.events.last().unwrap();
    assert_eq!(noop.data["action"], json!("noop"));
    assert_eq!(noop.data["reason"], json!("same_filename"));
    assert_eq!(vm.step().status, 0);
    let stop = vm.events.last().unwrap();
    assert_eq!(stop.data["action"], json!("stop"));
    assert!(vm.audio_state.bgm.is_none());

    // Player loop/predicate nuances and stop-bank isolation.
    let backend = FakeAudioBackend::new(true, false);
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    player.open();
    let clip = |samples: Vec<i16>| PcmClip::new(samples, 1, 8_000, None).unwrap();
    player.put_index_clip(1, clip(vec![10, 20, 30, 40]));
    player.put_index_clip(2, clip(vec![100, 200, 300, 400]));
    player.put_index_clip(3, clip(vec![1000, 2000]));
    player.put_index_clip(4, clip(vec![0; 8000]));
    player.put_voice_clip("v1.ogg", clip(vec![400, 500]));

    // BGM and first/second banks are looped and remain playing until stopped.
    player.handle_audio_event(
        &map_of(json!({"command":"bgm","action":"play","file_index":1,"name":"bgm.ogg"})),
        None,
    );
    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"first","slot":0,"file_index":2,"name":"se.ogg"})),
        None,
    );
    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"second","slot":1,"file_index":2,"name":"se.ogg"})),
        None,
    );
    assert!(player.is_playing(&ChannelKey::Bgm));
    assert!(player.is_playing(&ChannelKey::Se("first".into(), 0)));
    assert!(player.is_playing(&ChannelKey::Se("second".into(), 1)));
    assert!(!player.any_sound_playing());
    assert!(player.pause_channel(&ChannelKey::Bgm));
    assert!(player.resume_channel(&ChannelKey::Bgm));
    assert_eq!(pcm_samples(&player.mix(2, 1.0)), vec![210, 420]);

    // Same stored filename first/second no-op preserves position.
    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"first","slot":0,"file_index":2,"name":"se.ogg"})),
        None,
    );
    assert_eq!(pcm_samples(&player.mix(1, 1.0))[0], 630);
    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"first","slot":0,"file_index":1,"name":"other.ogg"})),
        None,
    );
    assert_eq!(pcm_samples(&player.mix(1, 1.0))[0], 450);

    // Third bank is one-shot; repeated call restarts, predicate true.
    player.stop_all_tracked_sounds();
    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"third","slot":2,"file_index":3,"name":"se3.ogg"})),
        None,
    );
    assert!(player.is_playing(&ChannelKey::Se("third".into(), 2)));
    assert!(player.third_bank_playing(2));
    assert!(!player.any_sound_playing());
    let third_gain = user_volume_to_gain(100, 70);
    assert_eq!(
        pcm_samples(&player.mix(1, 1.0))[0],
        (1000.0 * third_gain).round_ties_even() as i16
    );
    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"third","slot":2,"file_index":3,"name":"se3.ogg"})),
        None,
    );
    assert_eq!(
        pcm_samples(&player.mix(1, 1.0))[0],
        (1000.0 * third_gain).round_ties_even() as i16
    );
    assert!(player.stop_third_bank(2));
    assert!(!player.third_bank_playing(2));
    assert!(player.active_key_labels().is_empty());

    // Voice one-shot: playing is true, pause requires it, stop_voice_bank only.
    player.handle_audio_event(
        &map_of(json!({"command":"bgm","action":"play","file_index":1,"name":"bgm.ogg"})),
        None,
    );
    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"first","slot":0,"file_index":2,"name":"se.ogg"})),
        None,
    );
    player.handle_event(
        &event_from("voice", json!({"file":"v1.ogg","source":"test"})),
        None,
    );
    assert!(player.any_sound_playing());
    assert!(player.is_playing(&ChannelKey::Voice));
    assert!(player.pause_channel(&ChannelKey::Voice));
    assert_eq!(pcm_samples(&player.mix(1, 1.0))[0], 110); // BGM 10 + first 100; voice paused
    assert!(player.resume_channel(&ChannelKey::Voice));
    assert!(player.stop_voice_bank().contains(&"voice".into()));
    assert!(!player.any_sound_playing());
    assert!(player.active_key_labels().contains(&"bgm".into()));
    assert!(player.active_key_labels().contains(&"se:first:0".into()));

    // Stops all SE banks only (BGM preserved); voice remains untouched.
    player.handle_event(
        &event_from("voice", json!({"file":"v1.ogg","source":"test"})),
        None,
    );
    let stopped = player.stop_se_banks();
    assert!(stopped.iter().all(|label| label.starts_with("se:")));
    assert_eq!(player.active_key_labels(), vec!["bgm", "voice"]);
    assert!(player.is_playing(&ChannelKey::Voice));
    player.handle_audio_event(
        &map_of(json!({"command":"voice","action":"stop_all"})),
        None,
    );
    assert!(!player.any_sound_playing());
    player.stop_all_tracked_sounds();
    assert!(player.active_key_labels().is_empty());

    // Active-voice reuse flag + legacy synthetic ducking path.
    let backend = FakeAudioBackend::new(true, false);
    let mut duck_player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    duck_player.open();
    duck_player.put_index_clip(1, clip(vec![10; 800]));
    duck_player.put_index_clip(2, clip(vec![20; 800]));
    duck_player.put_voice_clip("v1.ogg", clip(vec![30; 800]));
    duck_player.set_duck_mode(2);
    duck_player.handle_event(
        &event_from("voice", json!({"file":"v1.ogg","source":"test"})),
        None,
    );
    duck_player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"first","slot":0,"file_index":1,"name":"se1.ogg"})),
        None,
    );
    let first_key = ChannelKey::Se("first".into(), 0);
    assert_eq!(duck_player.channel_volume(&first_key), Some(100));
    // A second first-bank filename in the same slot while voice is active
    // reuses map +4 (initialized 0) as initial volume.
    duck_player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"first","slot":0,"file_index":2,"name":"se2.ogg"})),
        None,
    );
    assert_eq!(duck_player.channel_volume(&first_key), Some(0));
    assert_eq!(duck_player.channel_normal_volume(&first_key), Some(100));
    // Without a params character table, legacy synthetic ducking skips loops.
    assert!(duck_player.apply_voice_ducking().is_empty());
    assert_eq!(duck_player.channel_mapped_character(&first_key), None);
    assert_eq!(duck_player.channel_slot(&first_key), Some(0));
    assert_eq!(duck_player.channel_looped(&first_key), Some(true));
}

#[test]
fn sound_tree_extraction_mappings_loops_and_player_application() {
    let _tmp = TempDir::new("r23_settings");
    let mut spec = ParamsSpec::new((5, 8));
    spec.sound_tree = Some(rich_sound_tree(None));
    let parsed = parse_params(&spec.build()).unwrap();
    let settings = extract_audio_settings(&parsed);
    assert_eq!(
        (
            settings.bgm_volume,
            settings.se_volume,
            settings.voice_volume
        ),
        (Some(40), Some(70), Some(83))
    );
    assert_eq!(settings.source_node.as_deref(), Some("マスター音量"));
    assert_eq!(settings.character_group_enabled, Some(true));
    assert_eq!(settings.character_group_using, Some(true));
    assert!(!settings.loop_se_present);
    assert_eq!(settings.effect_master.as_deref(), Some("効果音"));
    assert_eq!(settings.characters.len(), 1);
    assert_eq!(settings.characters[0].name, "Alice");
    assert!(settings.characters[0].matches_filename("alice01.ogg"));
    assert!(!settings.characters[0].matches_filename("other.ogg"));
    assert_eq!(settings.effect_types.len(), 2);
    assert_eq!(settings.effect_types[0].master.as_deref(), Some("効果音"));
    assert!(settings.effect_types[0].matches_filename("hit01.ogg"));

    let first = settings.first_bank_evaluation("alice01.ogg").unwrap();
    assert_eq!(first.volume, 78); // floor(95 * 83 / 100)
    assert_eq!(first.normal_volume, 78);
    assert_eq!(first.mapped_character, "Alice");
    assert!(settings.first_bank_evaluation("other.ogg").is_none());
    assert_eq!(
        settings.second_bank_evaluation("hit01.ogg"),
        Some(56) // floor(80 * 70 / 100)
    );
    assert_eq!(settings.second_bank_evaluation("other.ogg"), None);
    assert_eq!(
        settings.third_bank_evaluation("hit01.ogg", 70),
        Some(56)
    );
    assert_eq!(settings.third_bank_evaluation("other.ogg", 70), None);
    assert_eq!(settings.voice_volume_for_filename("alice01.ogg"), Some(78));
    assert_eq!(settings.voice_volume_for_filename("other.ogg"), Some(83));
    assert_eq!(settings.bgm_volume_for_playback(), Some(40));

    // Loop-SE master category presence/mute/value changes second bank.
    let mut spec_loop = ParamsSpec::new((5, 8));
    spec_loop.sound_tree = Some(rich_sound_tree(Some(SettingSpec::leaf(
        "ループ効果音",
        &[("Value", "33")],
    ))));
    let loop_settings =
        extract_audio_settings(&parse_params(&spec_loop.build()).unwrap());
    assert!(loop_settings.loop_se_present);
    assert_eq!(loop_settings.loop_se_volume, Some(33));
    assert!(!loop_settings.loop_se_muted);
    assert_eq!(loop_settings.second_bank_evaluation("unused.ogg"), Some(33));
    let mut muted = loop_settings.clone();
    muted.loop_se_muted = true;
    assert_eq!(muted.second_bank_evaluation("hit01.ogg"), None);
    let mut spec_muted = ParamsSpec::new((5, 8));
    spec_muted.sound_tree = Some(rich_sound_tree(Some(SettingSpec::leaf(
        "ループ効果音",
        &[("Value", "33"), ("Mute", "True")],
    ))));
    let muted_extracted = extract_audio_settings(&parse_params(&spec_muted.build()).unwrap());
    assert!(muted_extracted.loop_se_present);
    assert!(muted_extracted.loop_se_muted);

    // Player evaluates per-bank volumes and skips unmapped files.
    let backend = FakeAudioBackend::new(true, false);
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    player.set_audio_settings(settings.clone());
    player.open();
    let unit = PcmClip::new(vec![1000, 1000], 1, 8_000, None).unwrap();
    for index in 1..=5 {
        player.put_index_clip(index, unit.clone());
    }
    player.put_voice_clip("alice01.ogg", unit.clone());
    let sample = |pcm: &[u8]| pcm_samples(pcm)[0];

    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"first","slot":0,"file_index":1,"name":"other.ogg"})),
        None,
    );
    assert!(player.active_key_labels().is_empty());
    player.handle_audio_event(
        &map_of(json!({"command":"bgm","action":"play","file_index":2,"name":"bgm.ogg"})),
        None,
    );
    assert_eq!(
        sample(&player.mix(1, 1.0)),
        (1000.0 * user_volume_to_gain(100, 40)).round_ties_even() as i16
    );
    player.handle_audio_event(
        &map_of(json!({"command":"bgm","action":"stop","file_index":-1})),
        None,
    );
    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"first","slot":0,"file_index":1,"name":"alice01.ogg"})),
        None,
    );
    assert_eq!(
        sample(&player.mix(1, 1.0)),
        (1000.0 * user_volume_to_gain(100, 78)).round_ties_even() as i16
    );
    player.stop_se_banks();
    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"second","slot":0,"file_index":2,"name":"hit01.ogg"})),
        None,
    );
    assert_eq!(
        sample(&player.mix(1, 1.0)),
        (1000.0 * user_volume_to_gain(100, 56)).round_ties_even() as i16
    );
    player.stop_se_banks();
    player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"third","slot":0,"file_index":2,"name":"hit01.ogg"})),
        None,
    );
    assert_eq!(
        sample(&player.mix(1, 1.0)),
        (1000.0 * user_volume_to_gain(100, 56)).round_ties_even() as i16
    );
    player.stop_se_banks();
    player.handle_event(
        &event_from("voice", json!({"file":"alice01.ogg","source":"test"})),
        None,
    );
    assert_eq!(
        sample(&player.mix(1, 1.0)),
        (1000.0 * user_volume_to_gain(100, 78)).round_ties_even() as i16
    );
    player.stop_voice_bank();

    // Muted/disabled categories skip or mute through params.
    let mut disabled = settings.clone();
    disabled.character_group_enabled = Some(false);
    assert!(disabled.first_bank_evaluation("alice01.ogg").is_none());
    let mut muted_bgm = settings.clone();
    muted_bgm.bgm_muted = Some(true);
    assert_eq!(muted_bgm.bgm_volume_for_playback(), None);
    let mut loop_settings = loop_settings;
    loop_settings.loop_se_volume = Some(55);
    let backend = FakeAudioBackend::new(true, false);
    let mut loop_player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    loop_player.set_audio_settings(loop_settings);
    loop_player.open();
    loop_player.put_index_clip(1, unit);
    loop_player.handle_audio_event(
        &map_of(json!({"command":"se","action":"play","bank":"second","slot":0,"file_index":1,"name":"unmapped.ogg"})),
        None,
    );
    assert_eq!(
        sample(&loop_player.mix(1, 1.0)),
        (1000.0 * user_volume_to_gain(100, 55)).round_ties_even() as i16
    );
}

#[test]
fn ducking_modes_restore_and_is_playing_nuance() {
    let mut entry = FirstBankDuckEntry {
        global_slot: 2,
        mapped_character: "Alice".into(),
        duck_volume: 0,
        normal_volume: 80,
        current_volume: 80,
        playing: true,
    };
    let matched = vec!["Alice".to_string()];
    let unmatched = vec!["Bob".to_string()];
    let mut mode0 = vec![entry.clone()];
    assert!(apply_ducking_after_voice_start(&mut mode0, 0, true, &matched).contains(&2));
    assert_eq!(mode0[0].current_volume, 0); // matched -> entry +4 (0)
    let mut mode0_unmatched = vec![entry.clone()];
    assert!(apply_ducking_after_voice_start(&mut mode0_unmatched, 0, true, &unmatched).is_empty());
    assert_eq!(mode0_unmatched[0].current_volume, 80);

    let mut mode2_unmatched = vec![entry.clone()];
    assert!(apply_ducking_after_voice_start(&mut mode2_unmatched, 2, true, &unmatched).contains(&2));
    assert_eq!(mode2_unmatched[0].current_volume, 40); // entry+8 >> 1
    let mut mode2_matched = vec![entry.clone()];
    apply_ducking_after_voice_start(&mut mode2_matched, 2, true, &matched);
    assert_eq!(mode2_matched[0].current_volume, 0);

    let mut mode1 = vec![entry.clone()];
    assert!(apply_ducking_after_voice_start(&mut mode1, 1, true, &unmatched).contains(&2));
    assert_eq!(mode1[0].current_volume, 0);
    let mut mode1_none = vec![entry.clone()];
    assert!(apply_ducking_after_voice_start(&mut mode1_none, 1, false, &[]).is_empty());

    // Restores normal volume when no voice plays.
    assert!(restore_ducking_after_voice(&mut mode1, 1, false, &[]).contains(&2));
    assert_eq!(mode1[0].current_volume, 80);
    // Mode2 with a playing voice halves only unmatched entries; matched keeps
    // previously applied +4.
    let mut restore_mix = vec![
        FirstBankDuckEntry {
            current_volume: 0,
            ..entry.clone()
        },
        FirstBankDuckEntry {
            mapped_character: "Bob".into(),
            current_volume: 80,
            ..entry.clone()
        },
    ];
    let changed = restore_ducking_after_voice(&mut restore_mix, 2, true, &matched);
    assert_eq!(changed, vec![2]);
    assert_eq!(restore_mix[0].current_volume, 0);
    assert_eq!(restore_mix[1].current_volume, 40);

    // Non-playing entries (looped first-bank handles under is-playing
    // nuance) are never modified.
    entry.playing = false;
    let mut non_playing = vec![entry];
    assert!(apply_ducking_after_voice_start(&mut non_playing, 2, true, &matched).is_empty());
    assert_eq!(non_playing[0].current_volume, 80);
}

#[test]
fn sound_dll_config_volume_math_primary_pause_and_no_crossfade() {
    assert_eq!(
        value_to_decibels_with_floor(100, 50, -2000),
        -1000
    );
    assert_eq!(
        decibels_to_value_with_floor(100, -1000, -2000),
        50
    );
    assert_eq!(value_to_decibels_with_floor(100, 0, -2000), -10000);
    assert_eq!(decibels_to_value_with_floor(100, -10000, -2000), 0);
    assert_eq!(
        user_volume_to_gain_with_floor(100, 50, -2000),
        10.0_f32.powf(-1000.0 / 2000.0)
    );
    let mut config = SoundConfig::default();
    assert_eq!(config.lowest_volume, -4000);
    assert_eq!(config.set_lowest_volume(-12_345), SOUND_VOLUME_MUTE);
    assert_eq!(config.set_lowest_volume(77), 0);
    assert_eq!(config.set_lowest_volume(-2000), -2000);
    assert_eq!(config.value_to_decibels(100, 50), -1000);
    assert_eq!(config.decibels_to_value(100, -1000), 50);
    assert_eq!(config.set_device_volume(100, 50), -1000);
    assert_eq!(config.get_device_volume(100), 50);
    assert!((config.primary_gain() - 10.0_f32.powf(-0.5)).abs() < 1e-6);
    config.set_background_playback(true);
    assert!(config.is_background_playback());
    config.set_balance_adjustable(false);

    let backend = FakeAudioBackend::new(true, false);
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    player.open();
    player.put_index_clip(
        1,
        PcmClip::new(vec![1000, 1000], 1, 8_000, None).unwrap(),
    );
    player.handle_audio_event(
        &map_of(json!({"command":"bgm","action":"play","file_index":1,"name":"bgm.ogg"})),
        None,
    );
    // Default floor value=100 -> 0 dB full gain.
    assert_eq!(pcm_samples(&player.mix(1, 1.0))[0], 1000);
    player.set_device_volume(100, 100);
    player.set_device_volume(100, 50);
    assert_eq!(player.device_volume(100), 50);
    // Default floor -4000: value 50 -> -2000 centibels (~0.1 gain).
    assert_eq!(player.device_volume(100), 50);
    let expected = (1000.0 * 10.0_f32.powf(-1.0)).round_ties_even() as i16;
    assert_eq!(pcm_samples(&player.mix(1, 1.0))[0], expected);
    player.set_device_volume(100, 0);
    assert_eq!(pcm_samples(&player.mix(1, 1.0))[0], 0);
    player.set_device_volume(100, 100);

    // Same resolved filename at a different Files index is a BGM no-op;
    // different filename replaces immediately with no crossfade tail.
    let backend = FakeAudioBackend::new(true, false);
    let mut bgm_player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    bgm_player.open();
    bgm_player.put_index_clip(
        1,
        PcmClip::new(vec![100, 200, 300, 400], 1, 8_000, None).unwrap(),
    );
    bgm_player.put_index_clip(
        2,
        PcmClip::new(vec![900, 800, 700, 600], 1, 8_000, None).unwrap(),
    );
    bgm_player.handle_audio_event(
        &map_of(json!({"command":"bgm","action":"play","file_index":1,"name":"same.ogg"})),
        None,
    );
    assert_eq!(pcm_samples(&bgm_player.mix(1, 1.0))[0], 100);
    bgm_player.handle_audio_event(
        &map_of(json!({"command":"bgm","action":"play","file_index":2,"name":"same.ogg"})),
        None,
    );
    // Still the first track (position advanced), not the new index's clip.
    assert_eq!(pcm_samples(&bgm_player.mix(1, 1.0))[0], 200);
    bgm_player.handle_audio_event(
        &map_of(json!({"command":"bgm","action":"play","file_index":2,"name":"other.ogg"})),
        None,
    );
    assert_eq!(pcm_samples(&bgm_player.mix(1, 1.0))[0], 900);
    bgm_player.handle_audio_event(
        &map_of(json!({"command":"bgm","action":"stop","file_index":-1})),
        None,
    );
    assert!(bgm_player.active_key_labels().is_empty());
}

#[test]
fn app_voice_starts_first_presentation_frame_and_gates_auto_skip() {
    let tmp = TempDir::new("r23_app_voice");
    let words = words_payload(&[0, 0, -1, -1, -1, -1, -1, -1, -1, 1]);
    let script = build_script(
        &[
            instruction(0x07, &words),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Hello").voices(&["v1.ogg"])];
    message.commands = vec![(0, vec![0])];
    // Synthetic long WAV voice (8000 mono samples at 8 kHz = 1 second).
    let mut raw = Vec::new();
    for _ in 0..8000 {
        raw.extend_from_slice(&500i16.to_le_bytes());
    }
    let mut wav = b"RIFF".to_vec();
    let file_size = 4 + (8 + 16) + (8 + raw.len());
    wav.extend_from_slice(&u32le(file_size as u32));
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&u32le(16));
    wav.extend_from_slice(&u16le(1));
    wav.extend_from_slice(&u16le(1));
    wav.extend_from_slice(&u32le(8000));
    wav.extend_from_slice(&u32le(16000));
    wav.extend_from_slice(&u16le(2));
    wav.extend_from_slice(&u16le(16));
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&u32le(raw.len() as u32));
    wav.extend_from_slice(&raw);
    let params = simple_params((5, 7));
    let dir = tmp.path.join("game");
    write_audio_game(
        &dir,
        (5, 7),
        &script,
        params,
        message,
        &[("v1.ogg", "voice", &wav)],
    );
    let runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((160, 120)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: true,
            audio_sample_rate: 8000,
            font: false,
            window_size: Some((160, 120)),
            auto_mode: true,
            auto_delay_frames: 0,
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    app.setup_display();
    assert!(app.logic_tick());
    assert!(app.waiting_text);
    assert!(!app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "voice" && e.data.get("action") == Some(&json!("play"))));
    assert!(app.update_audio(Some(1)).len() >= 2);
    assert!(app.waiting_text);
    // Second logic tick is the first text-presentation frame: voice starts.
    app.logic_tick();
    assert!(app.waiting_text);
    let voice_events: Vec<_> = app
        .runtime
        .events()
        .iter()
        .filter(|e| e.kind == "voice" && e.data.get("action") == Some(&json!("play")))
        .collect();
    assert_eq!(voice_events.len(), 1);
    assert!(app
        .audio_player
        .as_ref()
        .unwrap()
        .active_key_labels()
        .contains(&"voice".into()));
    // Auto-advance waits while voice-bank playback is active.
    app.logic_tick();
    assert!(app.waiting_text);
    app.update_audio(Some(8000));
    assert!(!app
        .audio_player
        .as_ref()
        .unwrap()
        .any_sound_playing());
    // Let the line finish appearing.
    while app.text_revealing() {
        app.logic_tick();
    }
    app.logic_tick();
    assert!(!app.waiting_text);
    assert_eq!(
        app.runtime
            .events()
            .iter()
            .filter(|e| e.kind == "voice" && e.data.get("action") == Some(&json!("play")))
            .count(),
        1
    );
    app.close();

    // Skip mode does not wait for the voice.
    let runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((160, 120)));
    let mut skip_app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: true,
            audio_sample_rate: 8000,
            font: false,
            window_size: Some((160, 120)),
            skip_mode: true,
            skip_delay_frames: 0,
            // Bit 1 clear so skip mode advances this unread voiced line.
            options_bitmask: 0,
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    skip_app.setup_display();
    skip_app.logic_tick();
    assert!(skip_app.waiting_text);
    skip_app.logic_tick();
    assert!(!skip_app.waiting_text);
    skip_app.close();
}

#[test]
fn sound_settings_use_only_documented_literal_paths_and_ignore_lookalikes() {
    let key = |value: &str| {
        SettingSpec::leaf(
            "キー",
            &[("Value", value), ("Ext", "ogg"), ("File", "test.arc")],
        )
    };
    let mut spec = ParamsSpec::new((5, 8));
    spec.sound_tree = Some(SettingSpec {
        name: "サウンド設定".into(),
        values: vec![],
        children: vec![
            // Look-alike master container with three labelled children; ignored.
            SettingSpec {
                name: "別マスター".into(),
                values: vec![],
                children: vec![
                    SettingSpec::leaf("BGM", &[("Value", "11")]),
                    SettingSpec::leaf("効果音", &[("Value", "22")]),
                    SettingSpec::leaf("音声", &[("Value", "33")]),
                ],
            },
            // Look-alike with three unlabelled numeric children; ignored.
            SettingSpec {
                name: "音量3つ".into(),
                values: vec![],
                children: vec![
                    SettingSpec::leaf("A", &[("Value", "44")]),
                    SettingSpec::leaf("B", &[("Value", "74")]),
                    SettingSpec::leaf("C", &[("Value", "84")]),
                ],
            },
            SettingSpec {
                name: "マスター音量".into(),
                values: vec![],
                children: vec![
                    SettingSpec::leaf("BGM", &[("Value", "40")]),
                    SettingSpec::leaf("効果音", &[("Value", "70")]),
                    SettingSpec::leaf("音声", &[("Value", "80")]),
                    // Wrong exact name is not a master child.
                    SettingSpec::leaf("BGM ", &[("Value", "1")]),
                ],
            },
            // Look-alike character group recognised only by Enabled/Using keys.
            SettingSpec {
                name: "偽キャラ別".into(),
                values: vec![
                    ("Enabled".into(), "True".into()),
                    ("Using".into(), "True".into()),
                ],
                children: vec![SettingSpec {
                    name: "キャラクタ".into(),
                    values: vec![("Name".into(), "Fake".into())],
                    children: vec![SettingSpec {
                        name: "登録".into(),
                        values: vec![
                            ("Name".into(), "Fake".into()),
                            ("Volume".into(), "10".into()),
                            ("Master".into(), "音声".into()),
                            ("Using".into(), "True".into()),
                        ],
                        children: vec![SettingSpec {
                            name: "ファイル".into(),
                            values: vec![("File".into(), "fake.arc".into())],
                            children: vec![key("fake")],
                        }],
                    }],
                }],
            },
            SettingSpec {
                name: "キャラクタ別".into(),
                values: vec![
                    ("Enabled".into(), "True".into()),
                    ("Using".into(), "True".into()),
                ],
                children: vec![
                    // Child node must be literally named キャラクタ.
                    SettingSpec {
                        name: "Alice".into(),
                        values: vec![("Name".into(), "Wrong".into())],
                        children: vec![SettingSpec {
                            name: "登録".into(),
                            values: vec![
                                ("Name".into(), "Wrong".into()),
                                ("Volume".into(), "90".into()),
                                ("Master".into(), "音声".into()),
                                ("Using".into(), "True".into()),
                            ],
                            children: vec![],
                        }],
                    },
                    SettingSpec {
                        name: "キャラクタ".into(),
                        values: vec![("Name".into(), "Real".into())],
                        children: vec![
                            // Mapping outside 登録 / ファイル / キー is ignored.
                            SettingSpec {
                                name: "ファイル".into(),
                                values: vec![("File".into(), "badchar.arc".into())],
                                children: vec![key("badchar")],
                            },
                            SettingSpec {
                                name: "登録".into(),
                                values: vec![
                                    ("Name".into(), "RealReg".into()),
                                    ("Volume".into(), "80".into()),
                                    ("Master".into(), "音声".into()),
                                    ("Using".into(), "True".into()),
                                ],
                                children: vec![
                                    key("badreg"),
                                    SettingSpec {
                                        name: "ファイル".into(),
                                        values: vec![("File".into(), "voice.arc".into())],
                                        children: vec![key("real")],
                                    },
                                ],
                            },
                        ],
                    },
                ],
            },
            // Look-alike effect group recognised only by a Master key.
            SettingSpec {
                name: "偽タイプ別".into(),
                values: vec![("Master".into(), "効果音".into())],
                children: vec![SettingSpec {
                    name: "タイプ".into(),
                    values: vec![("Name".into(), "FakeFx".into()), ("Volume".into(), "10".into())],
                    children: vec![SettingSpec {
                        name: "ファイル".into(),
                        values: vec![("File".into(), "fake.arc".into())],
                        children: vec![key("fakefx")],
                    }],
                }],
            },
            SettingSpec {
                name: "タイプ別効果音".into(),
                values: vec![("Master".into(), "効果音".into())],
                children: vec![
                    // Child node must be literally named タイプ.
                    SettingSpec {
                        name: "雨".into(),
                        values: vec![("Name".into(), "WrongFx".into()), ("Volume".into(), "90".into())],
                        children: vec![SettingSpec {
                            name: "ファイル".into(),
                            values: vec![("File".into(), "bad.arc".into())],
                            children: vec![key("wrongfx")],
                        }],
                    },
                    SettingSpec {
                        name: "タイプ".into(),
                        values: vec![("Name".into(), "RealFx".into()), ("Volume".into(), "50".into())],
                        children: vec![
                            key("badtype"),
                            SettingSpec {
                                name: "ファイル".into(),
                                values: vec![("File".into(), "sed.arc".into())],
                                children: vec![key("realfx")],
                            },
                        ],
                    },
                ],
            },
        ],
    });
    let parsed = parse_params(&spec.build()).unwrap();
    let settings = extract_audio_settings(&parsed);
    assert_eq!(
        (settings.bgm_volume, settings.se_volume, settings.voice_volume),
        (Some(40), Some(70), Some(80))
    );
    assert_eq!(settings.source_node.as_deref(), Some("マスター音量"));
    assert!(!settings.loop_se_present);
    assert_eq!(settings.effect_master.as_deref(), Some("効果音"));

    assert_eq!(settings.characters.len(), 1);
    let character = &settings.characters[0];
    assert_eq!(character.name, "Real");
    assert_eq!(character.registration_name.as_deref(), Some("RealReg"));
    assert_eq!(character.volume, Some(80));
    assert_eq!(character.master.as_deref(), Some("音声"));
    assert!(character.matches_filename("real01.ogg"));
    assert!(!character.matches_filename("badchar01.ogg"));
    assert!(!character.matches_filename("badreg01.ogg"));
    assert!(!character.matches_filename("fake01.ogg"));
    assert_eq!(character.mappings.len(), 1);

    assert_eq!(settings.effect_types.len(), 1);
    let effect = &settings.effect_types[0];
    assert_eq!(effect.name, "RealFx");
    assert_eq!(effect.volume, Some(50));
    assert_eq!(effect.master.as_deref(), Some("効果音"));
    assert!(effect.matches_filename("realfx01.ogg"));
    assert!(!effect.matches_filename("badtype01.ogg"));
    assert!(!effect.matches_filename("wrongfx01.ogg"));
    assert!(!effect.matches_filename("fakefx01.ogg"));
    assert_eq!(effect.mappings.len(), 1);

    // Three volume children alone are not a master container.
    let mut shape_only = ParamsSpec::new((5, 8));
    shape_only.sound_tree = Some(SettingSpec {
        name: "サウンド設定".into(),
        values: vec![],
        children: vec![SettingSpec {
            name: "音量3つ".into(),
            values: vec![],
            children: vec![
                SettingSpec::leaf("A", &[("Value", "44")]),
                SettingSpec::leaf("B", &[("Value", "74")]),
                SettingSpec::leaf("C", &[("Value", "84")]),
            ],
        }],
    });
    let shape_settings =
        extract_audio_settings(&parse_params(&shape_only.build()).unwrap());
    assert_eq!(
        (
            shape_settings.bgm_volume,
            shape_settings.se_volume,
            shape_settings.voice_volume
        ),
        (None, None, None)
    );
    assert!(!shape_settings.from_settings);
    assert_eq!(shape_settings.source_node, None);

    // Correct children under a non-literal root are ignored entirely.
    let mut wrong_root = ParamsSpec::new((5, 8));
    wrong_root.sound_tree = Some(SettingSpec {
        name: "Sound".into(),
        values: vec![],
        children: vec![SettingSpec {
            name: "マスター音量".into(),
            values: vec![],
            children: vec![
                SettingSpec::leaf("BGM", &[("Value", "40")]),
                SettingSpec::leaf("効果音", &[("Value", "70")]),
                SettingSpec::leaf("音声", &[("Value", "80")]),
            ],
        }],
    });
    let wrong_root_settings =
        extract_audio_settings(&parse_params(&wrong_root.build()).unwrap());
    assert_eq!(wrong_root_settings.bgm_volume, None);
    assert_eq!(wrong_root_settings.se_volume, None);
    assert_eq!(wrong_root_settings.voice_volume, None);
    assert!(!wrong_root_settings.from_settings);
}
