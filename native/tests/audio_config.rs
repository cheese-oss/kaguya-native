//! Audio playback, effect loops, ducking, voices and volume tests, using
//! synthetic data only.
#[path = "common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::audio::{
    AudioPlayer, AudioSettings, ChannelKey, FakeAudioBackend, PcmClip, value_to_decibels,
    extract_audio_settings, user_volume_to_gain,
};
use kaguya_native::game::Game;
use kaguya_native::params::parse_params;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::scr::parse_script;
use kaguya_native::sdl3::{InputEvent, SDLK_LCTRL, SDLK_RIGHT, Sdl, SyntheticSDL3};
use kaguya_native::vm::VM;
use serde_json::{Map, Value, json};

fn leaf(name: &str, values: &[(&str, &str)]) -> SettingSpec {
    SettingSpec {
        name: name.into(),
        values: values
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        children: vec![],
    }
}

fn master_settings(loop_master: Option<SettingSpec>) -> SettingSpec {
    let mut children = vec![
        leaf("BGM", &[("Value", "40")]),
        leaf("効果音", &[("Value", "70")]),
        leaf("音声", &[("Value", "80")]),
    ];
    if let Some(loop_master) = loop_master {
        children.push(loop_master);
    }
    SettingSpec {
        name: "マスター音量".into(),
        values: vec![],
        children,
    }
}

fn character(name: &str, volume: &str, master: &str, keys: &[&str]) -> SettingSpec {
    let key_nodes = keys
        .iter()
        .map(|key| {
            leaf(
                "キー",
                &[("Value", key), ("Ext", "ogg"), ("File", "voice")],
            )
        })
        .collect();
    SettingSpec {
        name: "キャラクタ".into(),
        values: vec![
            ("Name".into(), name.into()),
            ("Display".into(), "1".into()),
        ],
        children: vec![SettingSpec {
            name: "登録".into(),
            values: vec![
                ("Name".into(), name.into()),
                ("Volume".into(), volume.into()),
                ("Master".into(), master.into()),
                ("Using".into(), "1".into()),
            ],
            children: vec![SettingSpec {
                name: "ファイル".into(),
                values: vec![("File".into(), "voice".into())],
                children: key_nodes,
            }],
        }],
    }
}

fn effect_type(name: &str, volume: &str, keys: &[&str]) -> SettingSpec {
    let key_nodes = keys
        .iter()
        .map(|key| {
            leaf(
                "キー",
                &[("Value", key), ("Ext", "ogg"), ("File", "sed")],
            )
        })
        .collect();
    SettingSpec {
        name: "タイプ".into(),
        values: vec![
            ("Name".into(), name.into()),
            ("Volume".into(), volume.into()),
        ],
        children: vec![SettingSpec {
            name: "ファイル".into(),
            values: vec![("File".into(), "sed".into())],
            children: key_nodes,
        }],
    }
}

fn sound_tree(
    characters: Vec<(String, SettingSpec)>,
    effects: Vec<SettingSpec>,
    loop_master: Option<SettingSpec>,
) -> SettingSpec {
    let mut children = vec![master_settings(loop_master)];
    if !characters.is_empty() {
        children.push(SettingSpec {
            name: "キャラクタ別".into(),
            values: vec![("Enabled".into(), "1".into()), ("Using".into(), "1".into())],
            children: characters.into_iter().map(|(_, c)| c).collect(),
        });
    }
    if !effects.is_empty() {
        children.push(SettingSpec {
            name: "タイプ別効果音".into(),
            values: vec![("Master".into(), "効果音".into())],
            children: effects,
        });
    }
    SettingSpec {
        name: "サウンド設定".into(),
        values: vec![],
        children,
    }
}

fn params_with(settings: SettingSpec, voice_count: i32) -> ParamsSpec {
    let mut p = ParamsSpec::new((5, 7));
    p.screen = (320, 240);
    p.one_shot_channels = 3; // one-shot count
    p.effect_loop_channels = 3; // effect-loop count
    p.voice_channels = voice_count;
    p.character_loop_channels = 2; // character-loop count
    p.sound_tree = Some(settings);
    p
}

struct SoundAsset<'a> {
    file_name: &'a str,
    archive: &'a str,
    entry: &'a str,
    data: &'a [u8],
    flags: u16,
}

impl<'a> SoundAsset<'a> {
    fn new(file_name: &'a str, archive: &'a str, entry: &'a str, data: &'a [u8]) -> Self {
        Self {
            file_name,
            archive,
            entry,
            data,
            flags: 0,
        }
    }
}

fn write_audio_game(
    root: &Path,
    mut params: ParamsSpec,
    message: &MessageBuilder,
    script: &[u8],
    sounds: &[SoundAsset<'_>],
) -> PathBuf {
    let mut files = vec![FileSpec::Plain("main.scr".into())];
    for sound in sounds {
        files.push(FileSpec::Plain(sound.file_name.into()));
    }
    let mut assets = vec![AssetSpec::new("scr", "main.scr", script)];
    let mut archives: Vec<String> = vec!["scr".into()];
    for sound in sounds {
        let mut asset = AssetSpec::new(sound.archive, sound.entry, sound.data);
        asset.flags = sound.flags;
        assets.push(asset);
        if !archives.iter().any(|a| a == sound.archive) {
            archives.push(sound.archive.into());
        }
    }
    params.file_table = files;
    params.archives = archives
        .into_iter()
        .map(|name| (format!("{name}.arc"), "DVD-ROM".into()))
        .collect();
    write_game_dir(root, &params, message, &assets);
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

fn layer_group0() -> Vec<Vec<Vec<u8>>> {
    vec![vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]]
}

fn words_payload(words: &[i32]) -> Vec<u8> {
    let mut out = Vec::new();
    for word in words {
        out.extend_from_slice(&i32le(*word));
    }
    out
}

fn text_words(command_index: i32, bgm: i32, first: &[i32], second: &[i32], line: i32) -> Vec<u8> {
    let mut words = vec![command_index, 0, bgm];
    words.extend_from_slice(first);
    words.extend_from_slice(second);
    words.push(-1);
    words.push(line);
    words_payload(&words)
}

fn wav_voice(samples: usize, sample_rate: u32) -> Vec<u8> {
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
    wav.extend_from_slice(&u16le(1));
    wav.extend_from_slice(&u16le(1));
    wav.extend_from_slice(&u32le(sample_rate));
    wav.extend_from_slice(&u32le(sample_rate * 2));
    wav.extend_from_slice(&u16le(2));
    wav.extend_from_slice(&u16le(16));
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&u32le(raw.len() as u32));
    wav.extend_from_slice(&raw);
    wav
}

fn map_of(value: Value) -> Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn audio_events(vm: &VM) -> Vec<&kaguya_native::vm::Event> {
    vm.events.iter().filter(|e| e.kind == "audio").collect()
}

#[test]
fn sound_command_routes_channel_to_second_effect_loop_slot() {
    let tmp = TempDir::new("ac1");
    let settings = sound_tree(
        vec![],
        vec![effect_type("雨", "100", &["amb_rain"])],
        None,
    );
    let params = params_with(settings, 1);
    let script = build_script(
        &[instruction(0x09, &concat(&[vec![3], i32le(1)]))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let data = b"OggS-synthetic";
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[SoundAsset::new("amb_rain_02.sed", "sed", "amb_rain_02.ogg", data)],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 0);
    let entry = vm
        .audio_state
        .se_second_bank
        .get(&1)
        .expect("channel 3 on 2+3+3 counts -> second effect-loop slot 1");
    assert_eq!(entry["looped"], json!(true));
    assert_eq!(entry["resolved_name"], json!("amb_rain_02.ogg"));
}

#[test]
fn stop_all_effects_preserves_music_and_voice() {
    let tmp = TempDir::new("ac2");
    let script = build_script(
        &[instruction(0x09, &concat(&[vec![0xFF], i32le(-1)]))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params_with(sound_tree(vec![], vec![], None), 1),
        &MessageBuilder::default(),
        &script,
        &[],
    );
    let mut vm = load_vm(&dir, &script);
    vm.audio_state.bgm = Some(json!({"stub": "bgm"}));
    vm.audio_state.voice = Some(json!({"stub": "voice"}));
    vm.audio_state.voice_bank.insert(0, json!({"stub": "voice"}));
    vm.audio_state.se_first_bank.insert(0, json!({"stub": "first"}));
    vm.audio_state.se_second_bank.insert(0, json!({"stub": "second"}));
    vm.audio_state.se_third_bank.insert(0, json!({"stub": "third"}));
    assert_eq!(vm.step().status, 0);
    assert!(vm.audio_state.se_first_bank.is_empty());
    assert!(vm.audio_state.se_second_bank.is_empty());
    assert!(vm.audio_state.se_third_bank.is_empty());
    assert!(vm.audio_state.bgm.is_some());
    assert!(vm.audio_state.voice.is_some());
    assert!(vm.audio_state.voice_bank.contains_key(&0));
}

#[test]
fn music_same_name_does_not_restart() {
    let tmp = TempDir::new("ac3");
    let settings = sound_tree(vec![], vec![], None);
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(0x0A, &i32le(1)),
            instruction(0x0A, &i32le(1)),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[SoundAsset::new("track.bgm", "bgm", "track.ogg", b"OggS-track")],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 0);
    assert_eq!(audio_events(&vm).last().unwrap().data["action"], json!("play"));
    assert_eq!(vm.step().status, 0);
    assert_eq!(audio_events(&vm).last().unwrap().data["action"], json!("noop"));

    // Player position is preserved across the same-name command.
    let backend = FakeAudioBackend::new(true, false);
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    player.open();
    player.put_index_clip(
        1,
        PcmClip::new(vec![100, 200, 300, 400], 1, 8_000, None).unwrap(),
    );
    let event = map_of(json!({
        "command": "bgm", "action": "play", "file_index": 1, "name": "track.ogg"
    }));
    player.handle_audio_event(&event, None);
    let first = player.mix(1, 1.0);
    assert_eq!(i16::from_le_bytes([first[0], first[1]]), 100);
    player.handle_audio_event(&event, None);
    let second = player.mix(1, 1.0);
    assert_eq!(i16::from_le_bytes([second[0], second[1]]), 200);
}

#[test]
fn format_by_magic_and_open_failure_preserves_slot() {
    let tmp = TempDir::new("ac4");
    let settings = sound_tree(vec![], vec![], None);
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(0x0A, &i32le(1)),
            instruction(0x0A, &i32le(2)),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[
            SoundAsset::new("sed:\\x.wav", "sed", "x.wav", b"OggS-not-wav"),
            SoundAsset::new("sed:\\bad.wav", "sed", "bad.wav", b"ID3-bad"),
        ],
    );
    let game = Game::load(&dir).unwrap();
    assert_eq!(game.audio_info(1, None).format.as_deref(), Some("ogg"));
    assert_eq!(game.audio_info(2, None).format.as_deref(), Some("unknown"));
    let mut vm = VM::new_default(game).unwrap();
    vm.load_script(
        parse_script(&script).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().status, 0);
    assert_eq!(vm.audio_state.bgm.as_ref().unwrap()["format"], json!("ogg"));
    let before = vm.audio_state.bgm.clone();
    assert_eq!(vm.step().status, 0);
    assert_eq!(vm.audio_state.bgm, before, "bad magic must keep old slot state");
    assert_eq!(vm.audio_state.bgm.as_ref().unwrap()["volume"], json!(40));
}

#[test]
fn effect_loop_volume_and_unmatched_name() {
    let tmp = TempDir::new("ac56");
    let settings = sound_tree(
        vec![],
        vec![effect_type("雨", "90", &["amb_rain"])],
        None,
    );
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(0x09, &concat(&[vec![2], i32le(1)])),
            instruction(0x09, &concat(&[vec![2], i32le(2)])),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[
            SoundAsset::new("amb_rain_02.sed", "sed", "amb_rain_02.ogg", b"OggS-rain"),
            SoundAsset::new("other.sed", "sed", "other.ogg", b"OggS-other"),
        ],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 0);
    let old = vm.audio_state.se_second_bank.get(&0).cloned().unwrap();
    assert_eq!(old["volume"], json!(63)); // floor(90 * 70 / 100)
    assert_eq!(vm.step().status, 0);
    assert_eq!(vm.audio_state.se_second_bank.get(&0), Some(&old));
    assert!(!vm.diagnostics.iter().any(|d| d.level == "error"));
}

#[test]
fn loop_effect_master_plays_any_name_at_its_value() {
    let tmp = TempDir::new("ac7");
    let loop_master = leaf("ループ効果音", &[("Value", "33")]);
    let settings = sound_tree(
        vec![],
        vec![effect_type("雨", "90", &["amb_rain"])],
        Some(loop_master),
    );
    let params = params_with(settings, 1);
    let script = build_script(
        &[instruction(0x09, &concat(&[vec![2], i32le(1)]))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[SoundAsset::new("other.sed", "sed", "other.ogg", b"OggS-other")],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 0);
    assert_eq!(vm.audio_state.se_second_bank.get(&0).unwrap()["volume"], json!(33));
}

#[test]
fn muted_loop_effect_master_keeps_existing_sound() {
    let tmp = TempDir::new("ac8");
    let loop_master = leaf("ループ効果音", &[("Value", "33")]);
    let settings = sound_tree(
        vec![],
        vec![effect_type("雨", "90", &["amb_rain"])],
        Some(loop_master),
    );
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(0x09, &concat(&[vec![2], i32le(1)])),
            instruction(0x09, &concat(&[vec![2], i32le(2)])),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[
            SoundAsset::new("amb_rain_01.sed", "sed", "amb_rain_01.ogg", b"OggS-one"),
            SoundAsset::new("amb_rain_02.sed", "sed", "amb_rain_02.ogg", b"OggS-two"),
        ],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 0);
    let old = vm.audio_state.se_second_bank.get(&0).cloned().unwrap();
    vm.audio_settings.loop_se_muted = true;
    assert_eq!(vm.step().status, 0);
    assert_eq!(vm.audio_state.se_second_bank.get(&0), Some(&old));
    assert_eq!(old["resolved_name"], json!("amb_rain_01.ogg"));

    let muted_spec = sound_tree(
        vec![],
        vec![effect_type("雨", "90", &["amb_rain"])],
        Some(leaf(
            "ループ効果音",
            &[("Value", "33"), ("Mute", "1")],
        )),
    );
    let mut muted_params = ParamsSpec::new((5, 7));
    muted_params.sound_tree = Some(muted_spec);
    let extracted = extract_audio_settings(&parse_params(&muted_params.build()).unwrap());
    assert!(extracted.loop_se_present);
    assert!(extracted.loop_se_muted);
}

#[test]
fn volume_composition_and_loudness() {
    let tmp = TempDir::new("ac910");
    let settings = sound_tree(
        vec![(
            "Alice".into(),
            character("Alice", "55", "音声", &["alice"]),
        )],
        vec![],
        None,
    );
    let params = params_with(settings, 1);
    let script = build_script(
        &[instruction(
            0x07,
            &text_words(0, -1, &[-1, -1], &[-1, -1, -1], 1),
        )],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Hello").voices(&["alice01.ogg"])];
    message.commands = vec![(0, vec![0])];
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &message,
        &script,
        &[SoundAsset::new(
            "alice01.sed",
            "voice",
            "alice01.ogg",
            b"OggS-voice",
        )],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 5);
    assert!(vm.present_text_voice_frame());
    let voice = vm
        .events
        .iter()
        .rev()
        .find(|e| e.kind == "voice" && e.data["action"] == json!("play"))
        .unwrap();
    assert_eq!(voice.data["volume"], json!(44)); // floor(55*80/100)
    let centibels = value_to_decibels(100, 44);
    assert_eq!(centibels, -2240);
    assert!((centibels as f64 / 100.0 - (-22.4)).abs() < 1e-9);
    let gain = user_volume_to_gain(100, 44);
    assert!((gain - 0.075857).abs() < 0.0005);

    assert_eq!(value_to_decibels(100, 70), -1200); // -12 dB
    assert_eq!(value_to_decibels(100, 40), -2400); // -24 dB
    assert!((user_volume_to_gain(100, 70) - 0.2511886).abs() < 1e-4);
    assert!((user_volume_to_gain(100, 40) - 0.0630957).abs() < 1e-4);
    assert_eq!(value_to_decibels(100, 0), -10000);
    assert_eq!(user_volume_to_gain(100, 0), 0.0);
}

fn ducking_player(mode: u8) -> AudioPlayer {
    let settings_spec = sound_tree(
        vec![
            (
                "A".into(),
                character("A", "100", "音声", &["aloop", "avoice"]),
            ),
            ("B".into(), character("B", "57", "音声", &["bloop"])),
        ],
        vec![],
        None,
    );
    let mut p = ParamsSpec::new((5, 7));
    p.sound_tree = Some(settings_spec);
    let settings = extract_audio_settings(&parse_params(&p.build()).unwrap());
    assert_eq!(settings.characters.len(), 2);
    let backend = FakeAudioBackend::new(true, false);
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    player.open();
    player.set_audio_settings(settings);
    player.set_duck_mode(mode);
    player.put_index_clip(
        1,
        PcmClip::new(vec![100i16; 8_000], 1, 8_000, None).unwrap(),
    );
    player.put_index_clip(
        2,
        PcmClip::new(vec![100i16; 8_000], 1, 8_000, None).unwrap(),
    );
    player.put_voice_clip(
        "avoice01.ogg",
        PcmClip::new(vec![50, 50], 1, 8_000, None).unwrap(),
    );
    player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "first", "slot": 0,
            "file_index": 1, "name": "aloop01.ogg"
        })),
        None,
    );
    player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "first", "slot": 1,
            "file_index": 2, "name": "bloop01.ogg"
        })),
        None,
    );
    assert_eq!(player.channel_volume(&ChannelKey::Se("first".into(), 0)), Some(80));
    assert_eq!(player.channel_volume(&ChannelKey::Se("first".into(), 1)), Some(45));
    player.handle_event(
        &kaguya_native::vm::Event {
            kind: "voice".into(),
            tick: 0,
            time: 0.0,
            script_index: None,
            pc: None,
            data: map_of(json!({
                "action": "play", "file": "avoice01.ogg", "slot": 0
            })),
        },
        None,
    );
    player
}

#[test]
fn ducking_modes_and_restore() {
    for (mode, expected_a, expected_b) in [(2, 0, 22), (1, 0, 0), (0, 0, 45)] {
        let mut player = ducking_player(mode);
        let a = ChannelKey::Se("first".into(), 0);
        let b = ChannelKey::Se("first".into(), 1);
        assert_eq!(player.channel_volume(&a), Some(expected_a), "mode {mode} A");
        assert_eq!(player.channel_volume(&b), Some(expected_b), "mode {mode} B");
        // Consume the voice clip to completion; loops stay playing and restore.
        player.mix(4, 0.0);
        assert_eq!(player.channel_volume(&a), Some(80));
        assert_eq!(player.channel_volume(&b), Some(45));
        assert!(player.is_playing(&a));
        assert!(player.is_playing(&b));
    }
}

fn mono_sample(pcm: &[u8]) -> i16 {
    i16::from_le_bytes([pcm[0], pcm[1]])
}

fn mixed_sample(sample: i16, volume: i32) -> i16 {
    (f64::from(sample) * f64::from(user_volume_to_gain(100, volume))).round_ties_even()
        as i16
}

#[test]
fn live_category_volume_changes_update_playing_channels_and_future_starts() {
    let backend = FakeAudioBackend::new(true, false);
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    let base = AudioSettings {
        bgm_volume: Some(40),
        se_volume: Some(70),
        voice_volume: Some(80),
        from_settings: true,
        ..AudioSettings::default()
    };
    player.set_audio_settings(base.clone());
    player.open();

    // BGM: changing the volume updates the playing channel without restarting
    // its position, so the second clip sample is heard at the new loudness.
    player.put_index_clip(
        1,
        PcmClip::new(vec![1000, 2000, 3000, 4000], 1, 8_000, None).unwrap(),
    );
    player.handle_audio_event(
        &map_of(json!({
            "command": "bgm", "action": "play", "file_index": 1, "name": "bgm.ogg"
        })),
        None,
    );
    assert_eq!(
        mono_sample(&player.mix(1, 1.0)),
        mixed_sample(1000, 40)
    );
    let mut bgm90 = base.clone();
    bgm90.bgm_volume = Some(90);
    player.set_audio_settings(bgm90);
    assert_eq!(player.channel_volume(&ChannelKey::Bgm), Some(90));
    assert_eq!(
        mono_sample(&player.mix(1, 1.0)),
        mixed_sample(2000, 90),
        "live BGM volume change keeps playback position and updates loudness"
    );
    player.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "stop"})),
        None,
    );
    let mut bgm25 = base.clone();
    bgm25.bgm_volume = Some(25);
    player.set_audio_settings(bgm25);
    player.handle_audio_event(
        &map_of(json!({
            "command": "bgm", "action": "play", "file_index": 1, "name": "bgm.ogg"
        })),
        None,
    );
    assert_eq!(
        mono_sample(&player.mix(1, 1.0)),
        mixed_sample(1000, 25),
        "future BGM starts use the new value"
    );
    player.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "stop"})),
        None,
    );

    // Effect-loop and one-shot channels also change while playing and use the
    // new value on later starts.
    player.put_index_clip(
        2,
        PcmClip::new(vec![1000; 8], 1, 8_000, None).unwrap(),
    );
    player.set_audio_settings(base.clone());
    player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "second", "slot": 0,
            "file_index": 2, "name": "rain.ogg"
        })),
        None,
    );
    assert_eq!(mono_sample(&player.mix(1, 1.0)), mixed_sample(1000, 70));
    let mut se20 = base.clone();
    se20.se_volume = Some(20);
    player.set_audio_settings(se20);
    let second_key = ChannelKey::Se("second".into(), 0);
    assert_eq!(player.channel_volume(&second_key), Some(20));
    assert_eq!(mono_sample(&player.mix(1, 1.0)), mixed_sample(1000, 20));
    player.stop_se_banks();

    let mut se60 = base.clone();
    se60.se_volume = Some(60);
    player.set_audio_settings(se60);
    player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "third", "slot": 0,
            "file_index": 2, "name": "hit.ogg"
        })),
        None,
    );
    assert_eq!(mono_sample(&player.mix(1, 1.0)), mixed_sample(1000, 60));
    let mut se35 = base.clone();
    se35.se_volume = Some(35);
    player.set_audio_settings(se35);
    let third_key = ChannelKey::Se("third".into(), 0);
    assert_eq!(player.channel_volume(&third_key), Some(35));
    assert_eq!(mono_sample(&player.mix(1, 1.0)), mixed_sample(1000, 35));
    player.stop_se_banks();

    // Voice channel changes live too.
    player.put_voice_clip(
        "live_voice.ogg",
        PcmClip::new(vec![1000; 8], 1, 8_000, None).unwrap(),
    );
    player.set_audio_settings(base);
    player.handle_voice_event(
        &map_of(json!({"action": "play", "file": "live_voice.ogg", "slot": 0})),
        None,
    );
    assert_eq!(mono_sample(&player.mix(1, 1.0)), mixed_sample(1000, 80));
    let voice30 = AudioSettings {
        bgm_volume: Some(40),
        se_volume: Some(70),
        voice_volume: Some(30),
        from_settings: true,
        ..AudioSettings::default()
    };
    player.set_audio_settings(voice30);
    assert_eq!(player.channel_volume(&ChannelKey::Voice), Some(30));
    assert_eq!(mono_sample(&player.mix(1, 1.0)), mixed_sample(1000, 30));
}

#[test]
fn live_volume_change_preserves_character_loop_ducking_and_new_normal() {
    let settings_spec = sound_tree(
        vec![
            (
                "A".into(),
                character("A", "100", "音声", &["aloop", "avoice"]),
            ),
            ("B".into(), character("B", "57", "音声", &["bloop"])),
        ],
        vec![],
        None,
    );
    let mut params = ParamsSpec::new((5, 7));
    params.sound_tree = Some(settings_spec);
    let settings = extract_audio_settings(&parse_params(&params.build()).unwrap());
    let mut player = AudioPlayer::new(
        Some(Box::new(FakeAudioBackend::new(true, false))),
        8_000,
        1,
        1.0,
    )
    .unwrap();
    player.set_audio_settings(settings.clone());
    player.set_duck_mode(2);
    player.open();
    player.put_index_clip(
        1,
        PcmClip::new(vec![1000; 100], 1, 8_000, None).unwrap(),
    );
    player.put_index_clip(
        2,
        PcmClip::new(vec![1000; 100], 1, 8_000, None).unwrap(),
    );
    player.put_voice_clip(
        "avoice01.ogg",
        PcmClip::new(vec![500; 2], 1, 8_000, None).unwrap(),
    );
    player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "first", "slot": 0,
            "file_index": 1, "name": "aloop01.ogg"
        })),
        None,
    );
    player.handle_audio_event(
        &map_of(json!({
            "command": "se", "action": "play", "bank": "first", "slot": 1,
            "file_index": 2, "name": "bloop01.ogg"
        })),
        None,
    );
    let key_a = ChannelKey::Se("first".into(), 0);
    let key_b = ChannelKey::Se("first".into(), 1);
    assert_eq!(player.channel_normal_volume(&key_a), Some(80));
    assert_eq!(player.channel_normal_volume(&key_b), Some(45));

    player.handle_voice_event(
        &map_of(json!({"action": "play", "file": "avoice01.ogg", "slot": 0})),
        None,
    );
    assert_eq!(player.channel_volume(&key_a), Some(0));
    assert_eq!(player.channel_volume(&key_b), Some(22));

    // Voice/master change 80 -> 50: A normal 50, B normal 28. Ducking stays
    // active (A matched -> 0, B unmatched -> 14) and normal state updates.
    let mut updated = settings;
    updated.voice_volume = Some(50);
    player.set_audio_settings(updated);
    assert_eq!(player.channel_normal_volume(&key_a), Some(50));
    assert_eq!(player.channel_normal_volume(&key_b), Some(28));
    assert_eq!(player.channel_volume(&key_a), Some(0));
    assert_eq!(player.channel_volume(&key_b), Some(14));

    // Let the short voice clip finish; restoration uses the updated normal
    // volumes rather than the pre-change values.
    player.mix(4, 0.0);
    assert!(!player.voice_bank_playing());
    assert_eq!(player.channel_volume(&key_a), Some(50));
    assert_eq!(player.channel_volume(&key_b), Some(28));
}

#[test]
fn config_screen_bgm_volume_change_updates_playing_bgm_loudness() {
    let tmp = TempDir::new("ac_live_config_bgm");
    let settings = sound_tree(vec![], vec![], None);
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(0x0A, &i32le(1)),
            instruction(
                0x07,
                &text_words(0, 1, &[-1, -1], &[-1, -1, -1], 1),
            ),
            instruction(0x1C, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Hello")];
    message.commands = vec![(0, vec![0])];
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &message,
        &script,
        &[SoundAsset::new(
            "track.bgm",
            "bgm",
            "track.ogg",
            &wav_voice(8_000, 8_000),
        )],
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
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: true,
            audio_sample_rate: 8_000,
            font: false,
            window_size: Some((320, 240)),
            config_enabled: false,
            options_bitmask: 1,
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    app.setup_display();
    app.logic_tick();
    app.logic_tick();
    assert_eq!(
        app.audio_player
            .as_ref()
            .unwrap()
            .channel_volume(&ChannelKey::Bgm),
        Some(40)
    );
    let before = mono_sample(&app.update_audio(Some(1)));
    assert_eq!(before, mixed_sample(500, 40));

    app.open_system_page(SystemPage::Config, 0);
    app.system_selected_index = 2; // BGM Volume row
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.runtime.audio_settings.bgm_volume, Some(45));
    assert_eq!(
        app.audio_player
            .as_ref()
            .unwrap()
            .channel_volume(&ChannelKey::Bgm),
        Some(45)
    );
    let after = mono_sample(&app.update_audio(Some(1)));
    assert_eq!(after, mixed_sample(500, 45));
    app.close();
}

#[test]
fn voice_list_overflow_keeps_old_voice() {
    let tmp = TempDir::new("ac13");
    let settings = sound_tree(
        vec![(
            "Alice".into(),
            character("Alice", "100", "音声", &["alice"]),
        )],
        vec![],
        None,
    );
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(0x1B, &concat(&[vec![1], i32le(1)])),
            instruction(0x1B, &concat(&[vec![2], i32le(1), i32le(2)])),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[
            SoundAsset::new("voice:\\alice01.ogg", "voice", "alice01.ogg", b"OggS-a1"),
            SoundAsset::new("voice:\\alice02.ogg", "voice", "alice02.ogg", b"OggS-a2"),
        ],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 0);
    let old = vm.audio_state.voice_bank.get(&0).cloned().unwrap();
    assert_eq!(old["file"], json!("alice01.ogg"));
    assert_eq!(vm.step().status, 2);
    assert_eq!(vm.audio_state.voice_bank.get(&0), Some(&old));
}

#[test]
fn three_voice_slots_skip_unmatched_and_play_matched() {
    let tmp = TempDir::new("ac14");
    let settings = sound_tree(
        vec![(
            "Alice".into(),
            character("Alice", "100", "音声", &["alice"]),
        )],
        vec![],
        None,
    );
    let params = params_with(settings, 3);
    let script = build_script(
        &[instruction(
            0x07,
            &text_words(0, -1, &[-1, -1], &[-1, -1, -1], 1),
        )],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages =
        vec![MessageItem::text("Two").voices(&["alice01.ogg", "unknown01.ogg"])];
    message.commands = vec![(0, vec![0])];
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &message,
        &script,
        &[SoundAsset::new(
            "alice01.sed",
            "voice",
            "alice01.ogg",
            b"OggS-a1",
        )],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 5);
    assert!(vm.present_text_voice_frame());
    assert_eq!(vm.audio_state.voice_bank.len(), 1);
    assert!(vm.audio_state.voice_bank.contains_key(&0));
    let entry = vm.audio_state.voice_bank.get(&0).unwrap();
    assert_eq!(entry["file"], json!("alice01.ogg"));
    assert_eq!(entry["volume"], json!(80));
    assert!(!vm.diagnostics.iter().any(|d| d.level == "error"));
}

#[test]
fn one_shot_restarts_every_request() {
    let tmp = TempDir::new("ac15");
    let settings = sound_tree(
        vec![],
        vec![effect_type("Hit", "100", &["hit"])],
        None,
    );
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(0x09, &concat(&[vec![5], i32le(1)])),
            instruction(0x09, &concat(&[vec![5], i32le(1)])),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[SoundAsset::new("hit01.sed", "sed", "hit01.ogg", b"OggS-hit")],
    );
    let mut vm = load_vm(&dir, &script);
    assert_eq!(vm.step().status, 0);
    assert_eq!(audio_events(&vm).last().unwrap().data["action"], json!("play"));
    assert_eq!(vm.step().status, 0);
    {
        let events = audio_events(&vm);
        let last = events.last().unwrap();
        assert_eq!(last.data["bank"], json!("third"));
        assert_eq!(last.data["action"], json!("play"));
    }

    let backend = FakeAudioBackend::new(true, false);
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    player.open();
    player.put_index_clip(
        1,
        PcmClip::new(vec![1000, 2000, 3000, 4000], 1, 8_000, None).unwrap(),
    );
    let event = map_of(json!({
        "command": "se", "action": "play", "bank": "third", "slot": 0,
        "file_index": 1, "name": "hit01.ogg", "volume": 100
    }));
    player.handle_audio_event(&event, None);
    let first = player.mix(1, 1.0);
    assert_eq!(i16::from_le_bytes([first[0], first[1]]), 1000);
    player.handle_audio_event(&event, None);
    let restarted = player.mix(1, 1.0);
    assert_eq!(i16::from_le_bytes([restarted[0], restarted[1]]), 1000);
}

#[test]
fn looping_sound_stays_playing_after_three_repetitions() {
    let backend = FakeAudioBackend::new(true, false);
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8_000, 1, 1.0).unwrap();
    player.open();
    player.put_index_clip(
        1,
        PcmClip::new(vec![100, 200, 300, 400], 1, 8_000, None).unwrap(),
    );
    player.handle_audio_event(
        &map_of(json!({
            "command": "bgm", "action": "play", "file_index": 1, "name": "loop.ogg"
        })),
        None,
    );
    let pcm = player.mix(12, 1.0);
    let samples: Vec<i16> = pcm
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(samples[0..4], [100, 200, 300, 400]);
    assert_eq!(samples[8..12], [100, 200, 300, 400]);
    assert!(player.is_playing(&ChannelKey::Bgm));
    assert!(player.active_key_labels().contains(&"bgm".into()));
    let next = player.mix(1, 1.0);
    assert_eq!(i16::from_le_bytes([next[0], next[1]]), 100);
}

fn voice_app(tmp: &TempDir, name: &str, options_bitmask: u32) -> InteractiveApp {
    let dir = tmp.path.join(name);
    let settings = sound_tree(vec![], vec![], None);
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(
                0x07,
                &text_words(0, -1, &[-1, -1], &[-1, -1, -1], 1),
            ),
            instruction(0x1C, b""),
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
    let wav = wav_voice(8_000, 8_000);
    write_audio_game(
        &dir,
        params,
        &message,
        &script,
        &[SoundAsset::new("v1.sed", "voice", "v1.ogg", &wav)],
    );
    app_for_dir(&dir, options_bitmask, true)
}

fn app_for_dir(dir: &Path, options_bitmask: u32, skip_mode: bool) -> InteractiveApp {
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
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: true,
            audio_sample_rate: 8_000,
            font: false,
            window_size: Some((320, 240)),
            config_enabled: false,
            auto_mode: false,
            auto_delay_frames: 0,
            skip_mode,
            skip_delay_frames: 0,
            options_bitmask,
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    app.setup_display();
    app
}

#[test]
fn auto_mode_ignores_character_loop_playing() {
    let tmp = TempDir::new("ac17");
    let dir = tmp.path.join("game");
    let settings = sound_tree(vec![], vec![], None);
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(
                0x07,
                &text_words(0, -1, &[-1, -1], &[-1, -1, -1], 1),
            ),
            instruction(0x1C, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Hello")];
    message.commands = vec![(0, vec![0])];
    write_audio_game(&dir, params, &message, &script, &[]);
    let runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: true,
            audio_sample_rate: 8_000,
            font: false,
            window_size: Some((320, 240)),
            config_enabled: false,
            auto_mode: true,
            auto_delay_frames: 0,
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    app.setup_display();
    app.logic_tick();
    assert!(app.waiting_text);
    app.update_audio(Some(0));
    {
        let player = app.audio_player.as_mut().unwrap();
        player.put_index_clip(
            1,
            PcmClip::new(vec![100i16; 8_000], 1, 8_000, None).unwrap(),
        );
        player.handle_audio_event(
            &map_of(json!({
                "command": "se", "action": "play", "bank": "first", "slot": 0,
                "file_index": 1, "name": "loop.ogg", "volume": 100
            })),
            None,
        );
    }
    // Let the line finish appearing.
    while app.text_revealing() {
        app.logic_tick();
    }
    app.logic_tick();
    assert!(!app.waiting_text, "character loop must not hold back auto mode");
    assert!(app
        .audio_player
        .as_ref()
        .unwrap()
        .active_key_labels()
        .iter()
        .any(|k| k.starts_with("se:first")));
    app.close();
}

#[test]
fn unread_skip_line_still_plays_voice() {
    let tmp = TempDir::new("ac18");
    let mut app = voice_app(&tmp, "game", 3);
    app.logic_tick();
    assert!(app.waiting_text);
    app.logic_tick();
    let play_events = app
        .runtime
        .events()
        .iter()
        .filter(|e| e.kind == "voice" && e.data.get("action") == Some(&json!("play")))
        .count();
    assert_eq!(play_events, 1, "voice must play when not fast-forwarding");
    let player = app.audio_player.as_ref().unwrap();
    assert!(player.voice_bank_playing());
    app.close();
}

#[test]
fn read_skip_line_suppresses_voice() {
    let tmp = TempDir::new("ac19");
    let mut app = voice_app(&tmp, "game", 3);
    // Read before it is presented.
    app.read_signatures.insert("row|0".into());
    app.logic_tick();
    assert!(app.waiting_text);
    app.logic_tick();
    let play_events = app
        .runtime
        .events()
        .iter()
        .filter(|e| e.kind == "voice" && e.data.get("action") == Some(&json!("play")))
        .count();
    assert_eq!(play_events, 0, "voice must be suppressed while fast-forwarding");
    let player = app.audio_player.as_ref().unwrap();
    assert!(!player.voice_bank_playing());
    app.close();
}

#[test]
fn format_detection_short_and_flagged_entries_fail_without_changing_slot() {
    let tmp = TempDir::new("acfmt");
    let settings = sound_tree(vec![], vec![], None);
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(0x0A, &i32le(1)),
            instruction(0x0A, &i32le(2)),
            instruction(0x0A, &i32le(3)),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut flagged = SoundAsset::new("sed:\\enc.wav", "sed", "enc.wav", b"OggS-enc");
    flagged.flags = 0x4;
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[
            SoundAsset::new("sed:\\good.wav", "sed", "good.wav", b"RIFF-good"),
            SoundAsset::new("sed:\\short.wav", "sed", "short.wav", b"Ogg"),
            flagged,
        ],
    );
    let game = Game::load(&dir).unwrap();
    assert_eq!(game.audio_info(1, None).format.as_deref(), Some("wav"));
    assert_eq!(game.audio_info(2, None).format.as_deref(), Some("unknown"));
    assert_eq!(game.audio_info(3, None).format, None);
    let mut vm = VM::new_default(game).unwrap();
    vm.load_script(
        parse_script(&script).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().status, 0);
    let good = vm.audio_state.bgm.clone().unwrap();
    assert_eq!(good["format"], json!("wav"));
    assert_eq!(vm.step().status, 0);
    assert_eq!(vm.audio_state.bgm, Some(good.clone()));
    assert_eq!(vm.step().status, 0);
    assert_eq!(vm.audio_state.bgm, Some(good));
}

#[test]
fn text_and_menu_sound_words_start_and_stop_independently() {
    let tmp = TempDir::new("acwords");
    let settings = sound_tree(
        vec![],
        vec![effect_type("Rain", "100", &["rain"])],
        None,
    );
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(
                0x07,
                &text_words(0, 1, &[2, -1], &[3, -1, -1], 1),
            ),
            instruction(
                0x07,
                &text_words(0, -1, &[-1, -1], &[-1, -1, -1], 2),
            ),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("One"), MessageItem::text("Two")];
    message.commands = vec![(0, vec![0]), (0, vec![1])];
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &message,
        &script,
        &[
            SoundAsset::new("bgm.bgm", "bgm", "bgm.ogg", b"OggS-bgm"),
            SoundAsset::new("alice.sed", "sed", "alice.ogg", b"OggS-a"),
            SoundAsset::new("rain.sed", "sed", "rain.ogg", b"OggS-r"),
        ],
    );
    let mut vm = load_vm(&dir, &script);
    // The words act while a save is being restored.
    vm.scene.restoring = true;
    assert_eq!(vm.step().status, 5);
    assert!(vm.audio_state.bgm.is_some());
    assert!(vm.audio_state.se_second_bank.contains_key(&0));
    assert!(vm.audio_state.se_first_bank.contains_key(&0));
    vm.scene.restoring = true;
    assert_eq!(vm.step().status, 5);
    assert!(vm.audio_state.bgm.is_none());
    assert!(vm.audio_state.se_second_bank.is_empty());
}

#[test]
fn option_bit4_stops_voice_on_advance_and_bit8_choice_behavior() {
    let tmp = TempDir::new("acopts");
    let mut app = voice_app(&tmp, "game", 1 | 4);
    app.logic_tick();
    app.logic_tick();
    assert!(app
        .audio_player
        .as_ref()
        .unwrap()
        .voice_bank_playing());
    app.advance_text();
    assert!(!app
        .audio_player
        .as_ref()
        .unwrap()
        .voice_bank_playing());
    app.close();

    // Bit 8 keeps skip mode after a choice; without it skip mode clears.
    for (mask, expected_skip) in [(1 | 8, true), (1, false)] {
        let dir = tmp.path.join(format!("menu_{mask}"));
        let settings = sound_tree(vec![], vec![], None);
        let params = params_with(settings, 1);
        let script = build_script(
            &[instruction(
                0x08,
                &{
                    // Ordinary menu (flags -1) so the choice is displayed.
                    let mut payload = vec![0xFFu8, 2u8];
                    for value in [0, 1, 0, 0, -1, -1, -1, -1, -1, -1, -1, 1] {
                        payload.extend_from_slice(&i32le(value));
                    }
                    payload
                },
            )],
            2,
            Some(vec![]),
            &layer_group0(),
            b"",
        );
        let mut message = MessageBuilder::default();
        message.names = vec![cp932("Alice")];
        message.messages = vec![MessageItem::text("Prompt")];
        message.choices = vec![cp932("A"), cp932("B")];
        message.commands = vec![(0, vec![0])];
        write_audio_game(&dir, params, &message, &script, &[]);
        let mut app = app_for_dir(&dir, mask, true);
        app.logic_tick();
        assert!(app.runtime.vm.current_menu.is_some());
        app.confirm_menu(Some(0));
        assert_eq!(app.runtime.skip_mode_flag(), expected_skip, "mask {mask}");
        app.close();
    }
}

#[test]
fn option_bit16_hides_window_only_while_voice_plays() {
    let tmp = TempDir::new("ac16");
    let mut app = voice_app(&tmp, "game", 1 | 16);
    assert!(!app.runtime.voice_window_hidden());
    app.logic_tick();
    app.logic_tick();
    assert!(app.runtime.voice_window_hidden());
    // Consume the 1 second / 8 kHz voice clip.
    app.update_audio(Some(8_000));
    assert!(!app.runtime.voice_window_hidden());
    app.close();
}

#[test]
fn voice_repeat_restarts_current_line_voice_after_it_ends() {
    let tmp = TempDir::new("acrepeat");
    let mut app = voice_app(&tmp, "game", 1);
    app.runtime.set_voice_repeat(true);
    app.logic_tick();
    app.logic_tick();
    let player = app.audio_player.as_ref().unwrap();
    assert!(player.voice_bank_playing());
    app.update_audio(Some(8_000));
    assert!(!app
        .audio_player
        .as_ref()
        .unwrap()
        .voice_bank_playing());
    app.logic_tick();
    assert!(app
        .audio_player
        .as_ref()
        .unwrap()
        .voice_bank_playing());
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "voice_replay" && e.data.get("source") == Some(&json!("voice_repeat"))
    }));
    app.close();
}

fn voiced_game_with_voice_name(
    dir: &Path,
    voice_name: &str,
    file_name: &str,
    archive: &str,
    entry: &str,
) {
    let settings = sound_tree(
        vec![(
            "Alice".into(),
            character("Alice", "100", "音声", &["hero"]),
        )],
        vec![],
        None,
    );
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(
                0x07,
                &text_words(0, -1, &[-1, -1], &[-1, -1, -1], 1),
            ),
            instruction(0x1C, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Hello").voices(&[voice_name])];
    message.commands = vec![(0, vec![0])];
    let wav = wav_voice(8_000, 8_000);
    write_audio_game(
        dir,
        params,
        &message,
        &script,
        &[SoundAsset::new(file_name, archive, entry, &wav)],
    );
}

fn voiced_repeat_app(
    dir: &Path,
    voice_repeat: bool,
    auto_mode: bool,
    auto_delay_frames: i32,
) -> InteractiveApp {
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
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: true,
            audio_sample_rate: 8_000,
            font: false,
            window_size: Some((320, 240)),
            config_enabled: false,
            auto_mode,
            auto_delay_frames,
            options_bitmask: 1,
            voice_repeat,
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    app.setup_display();
    app
}

fn voice_replay_repeat_events(app: &InteractiveApp) -> usize {
    app.runtime
        .events()
        .iter()
        .filter(|e| {
            e.kind == "voice_replay" && e.data.get("source") == Some(&json!("voice_repeat"))
        })
        .count()
}

#[test]
fn voice_repeat_replays_colon_and_dotted_voice_names_while_line_stays_up() {
    let tmp = TempDir::new("acrepeat_forms");
    for (label, voice_name, file_name, archive, entry) in [
        (
            "colon",
            "voice:\\hero_line01.ogg",
            "hero_line01.sed",
            "voice",
            "hero_line01.ogg",
        ),
        (
            "dotted",
            "hero_line02.voice",
            "hero_line02.sed",
            "voice",
            "hero_line02.ogg",
        ),
    ] {
        let dir = tmp.path.join(label);
        voiced_game_with_voice_name(&dir, voice_name, file_name, archive, entry);
        let mut app = voiced_repeat_app(&dir, true, false, 0);
        app.logic_tick();
        assert!(app.waiting_text, "{label}");
        app.logic_tick();
        assert!(
            app.audio_player.as_ref().unwrap().voice_bank_playing(),
            "{label}: first presentation should start the voice"
        );
        assert_eq!(voice_replay_repeat_events(&app), 0, "{label}");

        for repetition in 1..=2 {
            app.update_audio(Some(8_000));
            assert!(
                !app.audio_player.as_ref().unwrap().voice_bank_playing(),
                "{label}: voice should end before repeat {repetition}"
            );
            app.logic_tick();
            assert!(
                app.audio_player.as_ref().unwrap().voice_bank_playing(),
                "{label}: voice repeat {repetition} should restart the line voice"
            );
            assert_eq!(
                voice_replay_repeat_events(&app),
                repetition,
                "{label}: one repeated play per ended voice"
            );
            assert!(app.waiting_text, "{label}: line remains displayed");
        }
        app.close();
    }
}

#[test]
fn voice_repeat_off_and_auto_mode_do_not_replay_ended_line_voice() {
    let tmp = TempDir::new("acrepeat_cases");
    for (label, voice_repeat, auto_mode) in [
        ("off", false, false),
        ("auto", true, true),
    ] {
        let dir = tmp.path.join(label);
        voiced_game_with_voice_name(
            &dir,
            "voice:\\hero_line03.ogg",
            "hero_line03.sed",
            "voice",
            "hero_line03.ogg",
        );
        let mut app = voiced_repeat_app(&dir, voice_repeat, auto_mode, 100_000);
        app.logic_tick();
        assert!(app.waiting_text, "{label}");
        app.logic_tick();
        assert!(
            app.audio_player.as_ref().unwrap().voice_bank_playing(),
            "{label}: initial voice starts"
        );
        app.update_audio(Some(8_000));
        assert!(!app.audio_player.as_ref().unwrap().voice_bank_playing());
        app.auto_wait_counter = 100_000;
        app.logic_tick();
        assert!(
            !app.audio_player.as_ref().unwrap().voice_bank_playing(),
            "{label}: must not replay"
        );
        assert_eq!(voice_replay_repeat_events(&app), 0, "{label}");
        assert!(app.waiting_text, "{label}: line is still displayed");
        app.close();
    }
}

fn two_line_skip_game(tmp: &TempDir, name: &str) -> PathBuf {
    let settings = sound_tree(vec![], vec![], None);
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(
                0x07,
                &text_words(0, -1, &[-1, -1], &[-1, -1, -1], 1),
            ),
            instruction(
                0x07,
                &text_words(1, -1, &[-1, -1], &[-1, -1, -1], 2),
            ),
            instruction(0x1C, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Line one"), MessageItem::text("Line two")];
    message.commands = vec![(0, vec![0]), (0, vec![1])];
    write_audio_game(
        &tmp.path.join(name),
        params,
        &message,
        &script,
        &[],
    )
}

#[test]
fn skip_mode_bit1_unread_line_waits_and_keeps_skip_armed() {
    let tmp = TempDir::new("ac_skip_unread_bit1");
    let dir = two_line_skip_game(&tmp, "game");
    let mut app = app_for_dir(&dir, 1, true);
    app.logic_tick();
    assert!(app.waiting_text);
    let first_signature = app.current_text_signature.clone().unwrap();
    assert!(first_signature.contains("Line one"));
    for _ in 0..6 {
        app.logic_tick();
        assert!(app.waiting_text, "unread line must not auto-advance");
        assert_eq!(
            app.current_text_signature.as_deref(),
            Some(first_signature.as_str())
        );
        assert!(app.runtime.skip_mode_flag(), "skip mode stays armed");
    }
    app.close();
}

#[test]
fn skip_mode_bit1_already_read_line_advances_then_stops_on_unread() {
    let tmp = TempDir::new("ac_skip_read_bit1");
    let dir = two_line_skip_game(&tmp, "game");
    let mut app = app_for_dir(&dir, 1, true);
    // Mark the first line read before it is presented.
    app.read_signatures
        .insert("0|Alice|Line one".to_string());
    app.logic_tick();
    assert!(app.waiting_text);
    app.logic_tick();
    assert!(
        app.waiting_text,
        "already-read line advances under skip mode with bit 1 set"
    );
    let second_signature = app.current_text_signature.clone().unwrap();
    assert!(second_signature.contains("Line two"));
    app.logic_tick();
    assert!(app.waiting_text, "subsequent unread line waits");
    assert_eq!(
        app.current_text_signature.as_deref(),
        Some(second_signature.as_str())
    );
    assert!(app.runtime.skip_mode_flag());
    app.close();
}

#[test]
fn skip_mode_bit1_clear_advances_unread_lines() {
    let tmp = TempDir::new("ac_skip_unread_bit1_clear");
    let dir = two_line_skip_game(&tmp, "game");
    let mut app = app_for_dir(&dir, 0, true);
    app.logic_tick();
    assert!(app.waiting_text);
    app.logic_tick();
    assert!(app.waiting_text);
    assert!(app
        .current_text_signature
        .as_deref()
        .is_some_and(|s| s.contains("Line two")));
    app.logic_tick();
    assert!(
        !app
            .current_text_signature
            .as_deref()
            .is_some_and(|s| s.contains("Line two")),
        "bit 1 clear also advances the second unread line"
    );
    app.close();
}

#[test]
fn ctrl_held_fast_forwards_unread_line_with_bit1_set() {
    let tmp = TempDir::new("ac_skip_ctrl_unread");
    let dir = two_line_skip_game(&tmp, "game");
    let mut app = app_for_dir(&dir, 1, true);
    app.logic_tick();
    assert!(app.waiting_text);
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    // The first update completes the reveal, the next one advances.
    app.logic_tick();
    app.logic_tick();
    assert!(
        app.current_text_signature
            .as_deref()
            .is_some_and(|s| s.contains("Line two")),
        "Ctrl held fast-forwards an unread line regardless of bit 1"
    );
    assert!(app.runtime.skip_mode_flag());
    app.handle_event(&InputEvent::keyup(SDLK_LCTRL));
    app.logic_tick();
    assert!(app.waiting_text);
    assert!(app
        .current_text_signature
        .as_deref()
        .is_some_and(|s| s.contains("Line two")));
    app.logic_tick();
    assert!(
        app.waiting_text,
        "skip remains read-only after Ctrl is released"
    );
    app.close();
}

#[test]
fn option_bit32_suppresses_starts_and_stops_effects_on_fast_forward() {
    let tmp = TempDir::new("ac32");
    let settings = sound_tree(
        vec![],
        vec![effect_type("Rain", "100", &["rain"])],
        None,
    );
    let params = params_with(settings, 1);
    let script = build_script(
        &[instruction(0x09, &concat(&[vec![2], i32le(1)]))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[SoundAsset::new("rain01.sed", "sed", "rain01.ogg", b"OggS-r")],
    );
    let mut vm = load_vm(&dir, &script);
    vm.options_bitmask = 32;
    vm.shared_skip_flags = 2; // skip mode on, bit 1 clear -> fast-forward
    assert!(vm.is_fast_forwarding());
    assert_eq!(vm.step().status, 0);
    assert!(vm.audio_state.se_second_bank.is_empty());

    let mut runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    runtime.set_options_bitmask(32);
    runtime.vm.audio_state.bgm = Some(json!({"stub": "bgm"}));
    runtime
        .vm
        .audio_state
        .se_second_bank
        .insert(0, json!({"stub": "se"}));
    runtime.set_skip_mode_flag(true);
    runtime.text_already_read = true;
    runtime.update_fast_forwarding(true);
    assert!(runtime.vm.audio_state.se_second_bank.is_empty());
    assert!(runtime.vm.audio_state.bgm.is_some());
    runtime.set_skip_mode_flag(false);
    runtime.update_fast_forwarding(false);
    assert_eq!(runtime.vm.step().status, 0);
    assert!(runtime.vm.audio_state.se_second_bank.contains_key(&0));
}


#[test]
fn sound_channel_past_last_one_shot_slot_is_ignored_and_logged() {
    let tmp = TempDir::new("ac_oor_channel");
    let settings = sound_tree(vec![], vec![], None);
    // Default params counts: character 2 + effect-loop 3 + one-shot 3 = 8;
    // channel 8 is past the last one-shot slot.
    let params = params_with(settings, 1);
    let script = build_script(
        &[
            instruction(0x09, &concat(&[vec![8], i32le(1)])),
            instruction(0x09, &concat(&[vec![8], i32le(-1)])),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let dir = write_audio_game(
        &tmp.path.join("game"),
        params,
        &MessageBuilder::default(),
        &script,
        &[SoundAsset::new("amb.sed", "sed", "amb.ogg", b"OggS-synthetic")],
    );
    let mut vm = load_vm(&dir, &script);
    for _ in 0..2 {
        let step = vm.step();
        assert_eq!(step.status, 0);
        assert!(step.error.is_none());
        let events = audio_events(&vm);
        let event = events.last().unwrap();
        assert_eq!(event.data["action"], json!("ignored"));
        assert_eq!(event.data["reason"], json!("channel_out_of_range"));
        assert_eq!(event.data["ignored"], json!(true));
    }
    assert!(vm.audio_state.se_first_bank.is_empty());
    assert!(vm.audio_state.se_second_bank.is_empty());
    assert!(vm.audio_state.se_third_bank.is_empty());
    assert!(vm
        .diagnostics
        .iter()
        .any(|d| d.code == "vm.sound_effect_ignored"));
    assert!(!vm
        .diagnostics
        .iter()
        .any(|d| d.code == "vm.sound_effect_error"));
}
