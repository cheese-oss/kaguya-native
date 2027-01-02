#[path = "common/mod.rs"]
mod common;

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, letterbox_rect, pause_overlay_layout};
use kaguya_native::audio::{
    AudioBackend, AudioDecodeError, AudioPlayer, FakeAudioBackend, GameAudioLoader,
    SDL3AudioBackend, SilentAudioBackend, decode_audio, decode_ogg_vorbis, decode_wav,
    extract_audio_settings, user_volume_to_gain,
};
use kaguya_native::binary::Diagnostic;
use kaguya_native::fonts::{TextRenderer, create_text_renderer, find_font};
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::scr::parse_script;
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDL_EVENT_KEY_DOWN, SDL_EVENT_KEY_UP,
    SDL_EVENT_MOUSE_BUTTON_DOWN, SDL_EVENT_MOUSE_BUTTON_UP, SDL_EVENT_MOUSE_MOTION,
    SDL_EVENT_MOUSE_WHEEL, SDL_EVENT_QUIT, SDL_EVENT_WINDOW_CLOSE_REQUESTED,
    SDL_EVENT_WINDOW_DESTROYED, SDL_EVENT_WINDOW_FOCUS_GAINED, SDL_EVENT_WINDOW_RESIZED, SDL3,
    SDLK_DOWN, SDLK_ESCAPE, SDLK_F11, SDLK_RETURN, SDLK_SPACE, SDLK_UP, Sdl, SdlEvent,
    SdlKeyboardEvent, SdlMouseButtonEvent, SdlMouseMotionEvent, SdlMouseWheelEvent, SdlWindowEvent,
    SyntheticSDL3, translate_sdl_event,
};
use kaguya_native::vm::{Event, VM};
use serde_json::{Value, json};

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

fn simple_params() -> ParamsSpec {
    let mut p = ParamsSpec::new((5, 7));
    p.screen = (320, 240);
    p
}

fn write_game(
    root: &Path,
    params: &mut ParamsSpec,
    message: &MessageBuilder,
    files: Vec<FileSpec>,
    layer_group: Vec<Vec<i32>>,
    assets: Vec<AssetSpec>,
) {
    params.file_table = files;
    params.layer_group_table = layer_group;
    if params.archives.is_empty() {
        let mut names = Vec::new();
        for asset in &assets {
            let arc = format!("{}.arc", asset.archive);
            if !names.contains(&arc) {
                names.push(arc);
            }
        }
        params.archives = names
            .iter()
            .map(|name| (name.clone(), "DVD-ROM".into()))
            .collect();
    }
    write_game_dir(root, params, message, &assets);
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn event_from(kind: &str, data: Value) -> Event {
    Event {
        kind: kind.into(),
        tick: 0,
        time: 0.0,
        script_index: None,
        pc: None,
        data: data.as_object().cloned().unwrap_or_default(),
    }
}

fn map_of(value: Value) -> serde_json::Map<String, Value> {
    value.as_object().cloned().unwrap_or_default()
}

fn load_script_vm(game: Game, script: &[u8]) -> VM {
    let mut vm = VM::new_default(game).unwrap();
    vm.load_script(
        parse_script(script).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    vm
}

#[test]
fn vm_latest_programs_word_table_update_and_audio_settings() {
    let tmp = TempDir::new("r3_vm_modes");
    let script = build_script(
        &[
            // Program 1 writes program word 0 = 1.
            instruction(0x14, &concat(&[vec![1], u16le(1)])),
            // Program 13 writes call_result low16 to program word 2.
            set_inst(13, 2),
            set_inst(12, 0x12345),
            instruction(0x14, &concat(&[vec![1], u16le(13)])),
            // Program 12 reads program word 2 back (zero-extended u16) into call_result.
            set_inst(12, 0),
            instruction(0x14, &concat(&[vec![1], u16le(12)])),
            // Program 9 sets the shared skip flags to 1; program 10 reads the screen-effect setting.
            instruction(0x14, &concat(&[vec![1], u16le(9)])),
            instruction(0x14, &concat(&[vec![1], u16le(10)])),
            // Program 16/17 flag array write/read.
            set_inst(13, 4),
            set_inst(14, 1),
            instruction(0x14, &concat(&[vec![1], u16le(16)])),
            set_inst(12, 0),
            instruction(0x14, &concat(&[vec![1], u16le(17)])),
            // Program 4/5 toggles.
            instruction(0x14, &concat(&[vec![1], u16le(4)])),
            // Program 21 title gauge read.
            instruction(0x14, &concat(&[vec![1], u16le(21)])),
            // layer update instruction modes: 1, 1|0x10, 4 effect, 8 targets, 0 clear.
            instruction(
                0x06,
                &concat(&[u32le(0), i32le(-1), vec![1], u32le(0x1234)]),
            ),
            instruction(
                0x06,
                &concat(&[u32le(0), i32le(-1), vec![0x11], u32le(0x00AB_5678)]),
            ),
            instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![4], u32le(2)])),
            instruction(
                0x06,
                &concat(&[
                    u32le(0),
                    i32le(-1),
                    vec![8, 2, 1],
                    i16le(-11),
                    i16le(22),
                    vec![2],
                    i16le(33),
                    i16le(-44),
                ]),
            ),
            instruction(0x1C, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut p = simple_params();
    // Documented sound settings tree: literal root, master, character,
    // registration/mapping and effect-type paths.
    p.sound_tree = Some(SettingSpec {
        name: "サウンド設定".into(),
        values: vec![],
        children: vec![
            SettingSpec {
                name: "マスター音量".into(),
                values: vec![],
                children: vec![
                    SettingSpec::leaf("BGM", &[("Value", "41")]),
                    SettingSpec::leaf("効果音", &[("Value", "72")]),
                    SettingSpec::leaf("音声", &[("Value", "83")]),
                ],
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
                            values: vec![("File".into(), "voice01.arc".into())],
                            children: vec![SettingSpec::leaf(
                                "キー",
                                &[
                                    ("Value", "alice01"),
                                    ("Ext", "ogg"),
                                    ("File", "voice01.arc"),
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
                    SettingSpec::leaf("タイプ", &[("Name", "Hit"), ("Volume", "96")]),
                    SettingSpec::leaf("タイプ", &[("Name", "Slash"), ("Volume", "97")]),
                ],
            },
        ],
    });
    let mut m = MessageBuilder::default();
    m.messages = vec![MessageItem::text("x")];
    let files = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("unused.bgd".into()),
        FileSpec::Plain("fx.bgd".into()),
        FileSpec::Plain("other.bgd".into()),
    ];
    let asset = AssetSpec::new(
        "bgd",
        "fx.bmd",
        &build_bmp(1, 1, &vec![vec![[1, 2, 3, 255]]], 24, false, None, 0, b""),
    );
    write_game(
        &tmp.path,
        &mut p,
        &m,
        files,
        vec![],
        vec![AssetSpec::new("scr", "main.scr", &script), asset],
    );
    let parsed_params =
        kaguya_native::params::parse_params(&fs::read(tmp.path.join("params.dat")).unwrap())
            .unwrap();
    let settings = extract_audio_settings(&parsed_params);
    assert_eq!(settings.bgm_volume, Some(41));
    assert_eq!(settings.se_volume, Some(72));
    assert_eq!(settings.voice_volume, Some(83));
    assert_eq!(settings.source_node.as_deref(), Some("マスター音量"));
    assert!(settings.from_settings);
    assert!((settings.bgm_gain() - user_volume_to_gain(100, 41)).abs() < 1e-6);
    assert_eq!(settings.characters.len(), 1);
    assert_eq!(settings.characters[0].name, "Alice");
    assert_eq!(settings.characters[0].volume, Some(95));
    assert_eq!(settings.characters[0].master.as_deref(), Some("音声"));
    assert!(
        settings.characters[0]
            .mappings
            .iter()
            .any(|m| m.get("Value").map(String::as_str) == Some("alice01"))
    );
    assert_eq!(settings.effect_types.len(), 2);
    assert_eq!(settings.effect_types[0].name, "Hit");
    assert_eq!(settings.effect_types[0].volume, Some(96));
    let defaults = extract_audio_settings(
        &kaguya_native::params::parse_params(&simple_params().build()).unwrap(),
    );
    assert_eq!(
        (
            defaults.bgm_volume,
            defaults.se_volume,
            defaults.voice_volume
        ),
        (None, None, None)
    );
    assert!(!defaults.from_settings);
    assert!((defaults.bgm_gain() - 1.0).abs() < 1e-6);
    // An undocumented root and three unlabelled numeric children are ignored;
    // extraction uses only the documented literal paths.
    let mut lookalike_params = simple_params();
    lookalike_params.sound_tree = Some(SettingSpec {
        name: "SoundTree".into(),
        values: vec![],
        children: vec![SettingSpec {
            name: "Master".into(),
            values: vec![],
            children: vec![
                SettingSpec::leaf("A", &[("Value", "44")]),
                SettingSpec::leaf("B", &[("Value", "74")]),
                SettingSpec::leaf("C", &[("Value", "84")]),
            ],
        }],
    });
    let lookalike = extract_audio_settings(
        &kaguya_native::params::parse_params(&lookalike_params.build()).unwrap(),
    );
    assert_eq!(
        (
            lookalike.bgm_volume,
            lookalike.se_volume,
            lookalike.voice_volume
        ),
        (None, None, None)
    );
    assert!(!lookalike.from_settings);

    let game = Game::load(&tmp.path).unwrap();
    let mut vm = load_script_vm(game, &script);
    for _ in 0..20 {
        let result = vm.step();
        assert!(matches!(result.status, 0 | 3), "status {}", result.status);
    }
    // Program effects from latest table.
    assert_eq!(vm.program_table[0], 1);
    assert_eq!(vm.first_program_word, 1);
    assert_eq!(vm.program_table[2], 0x2345);
    assert_eq!(vm.vars.get(12).unwrap(), 1); // call_result after flag read
    assert_eq!(vm.shared_skip_flags, 1);
    assert_eq!(vm.flag_array.get(&4), Some(&true));
    assert!(vm.program_state_flags.contains_key("object_toggle_argument"));
    assert!(
        vm.events
            .iter()
            .any(|e| e.kind == "program_read" && e.data.get("program_id") == Some(&json!(21)))
    );
    // layer update instruction layer-state fields.
    let state0 = vm.layer_runtime_state.get(&0).unwrap();
    assert_eq!(state0.word, 0x8001);
    assert_eq!(state0.flags & 0x80, 0x80);
    // fx.bmd is not a screen-sized mask image, so the transition falls back to
    // a blend without a mask.
    assert_eq!(state0.resource, None);
    assert!(diag_codes(&vm.diagnostics).contains(&"vm.transition_mask_unavailable"));
    // mode 1|0x10 wrote word/low byte before mode 4 updated word/flags.
    assert_eq!(vm.layer_runtime_state.get(&1).unwrap().v1, Some(-11));
    assert_eq!(vm.layer_runtime_state.get(&1).unwrap().v2, Some(22));
    assert_eq!(vm.layer_runtime_state.get(&2).unwrap().v1, Some(33));
    assert_eq!(vm.layer_runtime_state.get(&2).unwrap().v2, Some(-44));
    assert_eq!(state0.byte3, 0x78);
    let update_events: Vec<_> = vm.events.iter().filter(|e| e.kind == "update").collect();
    assert_eq!(update_events.len(), 4);
    assert_eq!(
        update_events[2].data.get("resource"),
        Some(&json!("fx.bmd"))
    );

    // State export/import preserves the program word table, flags, and layer runtime state.
    let exported = vm.export_state();
    let mut vm2 = VM::new_default(Game::load(&tmp.path).unwrap()).unwrap();
    vm2.import_runtime_state(&exported, true).unwrap();
    assert_eq!(vm2.program_table[2], 0x2345);
    assert_eq!(vm2.first_program_word, 1);
    assert_eq!(vm2.flag_array.get(&4), Some(&true));
    assert_eq!(vm2.layer_runtime_state.get(&1).unwrap().v1, Some(-11));
    assert_eq!(vm2.layer_runtime_state.get(&1).unwrap().v2, Some(22));

    // Mode 1 low-byte semantics in isolation and variable-index mode 2.
    let mode_script = build_script(
        &[
            instruction(
                0x06,
                &concat(&[u32le(0), i32le(-1), vec![0x11], u32le(0x00AB_5678)]),
            ),
            set_inst(5, 2),
            instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![2], u32le(5)])),
            instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![0]])),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut vm3 = load_script_vm(Game::load(&tmp.path).unwrap(), &mode_script);
    vm3.step();
    assert_eq!(vm3.layer_runtime_state[&0].word, 0x5678);
    assert_eq!(vm3.layer_runtime_state[&0].byte3, 0x78);
    vm3.step();
    let res = vm3.step();
    assert_eq!(res.status, 3);
    assert_eq!(vm3.layer_runtime_state[&0].flags, 1 | 2);
    // The indexed file is not a usable mask, so no mask resource is kept.
    assert_eq!(vm3.layer_runtime_state[&0].resource, None);
    let res = vm3.step();
    assert_eq!(res.status, 3);
    assert_eq!(vm3.layer_runtime_state[&0].byte3, 0);

    // Malformed update payloads and invalid mode 8 target.
    let bad_modes = vec![
        concat(&[u32le(0), i32le(-1), vec![4]]), // missing extra u32
        concat(&[u32le(0), i32le(-1), vec![8, 1, 9], i16le(1), i16le(2)]), // target 9 out of range
        concat(&[u32le(0), i32le(-1), vec![0x20]]), // unknown no layout
    ];
    for payload in bad_modes {
        let bad_script = build_script(
            &[instruction(0x06, &payload)],
            2,
            Some(vec![]),
            &layer_group0(),
            b"",
        );
        let mut vm_bad = load_script_vm(Game::load(&tmp.path).unwrap(), &bad_script);
        let result = vm_bad.step();
        assert_eq!(result.status, 2);
    }

    // Program id edge cases: replay skip for id0, movie guard id8, table bounds.
    let p0 = build_script(
        &[
            set_inst(5, 1),
            instruction(0x14, &concat(&[vec![1], u16le(0)])),
            set_inst(5, 0),
            instruction(0x14, &concat(&[vec![1], u16le(0)])),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut vm_p0 = load_script_vm(Game::load(&tmp.path).unwrap(), &p0);
    assert_eq!(vm_p0.step().status, 0);
    assert_eq!(vm_p0.step().status, 0);
    assert_eq!(vm_p0.step().status, 0);
    assert_eq!(vm_p0.step().status, 8);

    let p8 = build_script(
        &[instruction(0x14, &concat(&[vec![1], u16le(8)]))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut vm_p8 = load_script_vm(Game::load(&tmp.path).unwrap(), &p8);
    assert_eq!(vm_p8.step().status, 11);
    let mut vm_p8b = load_script_vm(Game::load(&tmp.path).unwrap(), &p8);
    vm_p8b.shared_skip_movies = 1;
    assert_eq!(vm_p8b.step().status, 0);

    let p10 = build_script(
        &[instruction(0x14, &concat(&[vec![1], u16le(10)]))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut vm_p10 = load_script_vm(Game::load(&tmp.path).unwrap(), &p10);
    vm_p10.shared_setting_value = 0x7F;
    vm_p10.step();
    assert_eq!(vm_p10.vars.get(12).unwrap(), 1);

    for program_id in [12, 13] {
        let table_bad = build_script(
            &[
                set_inst(13, 32),
                instruction(0x14, &concat(&[vec![1], u16le(program_id)])),
            ],
            2,
            Some(vec![]),
            &[],
            b"",
        );
        let mut vm_t = load_script_vm(Game::load(&tmp.path).unwrap(), &table_bad);
        vm_t.step();
        let result = vm_t.step();
        assert_eq!(result.status, 2);
        assert!(diag_codes(&vm_t.diagnostics).contains(&"vm.program_table_index"));
    }
    // Program 7 deterministic RNG.
    let p7 = build_script(
        &[
            set_inst(12, 100),
            instruction(0x14, &concat(&[vec![1], u16le(7)])),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut vm_p7 = load_script_vm(Game::load(&tmp.path).unwrap(), &p7);
    vm_p7.step();
    vm_p7.step();
    assert!((0..100).contains(&vm_p7.vars.get(12).unwrap()));
}

// ---------------------------------------------------------------------------
// Audio tests

fn wav_raw(raw: &[u8], channels: u16, sample_rate: u32, width: u16) -> Vec<u8> {
    let mut out = b"RIFF".to_vec();
    let file_size = 4 + (8 + 16) + (8 + raw.len());
    out.extend_from_slice(&u32le(file_size as u32));
    out.extend_from_slice(b"WAVE");
    out.extend_from_slice(b"fmt ");
    out.extend_from_slice(&u32le(16));
    out.extend_from_slice(&u16le(1)); // PCM
    out.extend_from_slice(&u16le(channels));
    out.extend_from_slice(&u32le(sample_rate));
    out.extend_from_slice(&u32le(sample_rate * channels as u32 * width as u32));
    out.extend_from_slice(&u16le(channels * width));
    out.extend_from_slice(&u16le(width * 8));
    out.extend_from_slice(b"data");
    out.extend_from_slice(&u32le(raw.len() as u32));
    out.extend_from_slice(raw);
    out
}

fn wav_i16(samples: &[i16], channels: u16, sample_rate: u32) -> Vec<u8> {
    let mut raw = Vec::new();
    for sample in samples {
        raw.extend_from_slice(&sample.to_le_bytes());
    }
    wav_raw(&raw, channels, sample_rate, 2)
}

#[test]
fn audio_decode_mixer_backends_and_loader() {
    // WAV formats.
    let stereo = decode_wav(&wav_i16(&[100, -100, 200, -200], 2, 22050), None).unwrap();
    assert_eq!(
        (stereo.channels, stereo.sample_rate, stereo.frames()),
        (2, 22050, 2)
    );
    assert_eq!(stereo.samples, vec![100, -100, 200, -200]);
    assert!((stereo.duration() - 2.0 / 22050.0).abs() < 1e-9);
    let mono8 = decode_wav(&wav_raw(&[0, 128, 255], 1, 8000, 1), None).unwrap();
    assert_eq!(mono8.samples, vec![-32768, 0, 32512]);
    let mono24 = decode_wav(
        &wav_raw(&[0x00, 0x7F, 0x00, 0x00, 0x00, 0x80], 1, 8000, 3),
        None,
    )
    .unwrap();
    assert_eq!(mono24.samples, vec![127, -32768]);
    let mono32 = decode_wav(&wav_raw(&[0, 0, 1, 0, 0, 0, 0xFF, 0xFF], 1, 8000, 4), None).unwrap();
    assert_eq!(mono32.samples, vec![1, -1]);
    assert!(decode_wav(b"not a wav", None).is_err());
    let bad = wav_i16(&[1, 2, 3], 1, 8000);
    assert!(decode_wav(&bad[..20], None).is_err());
    assert!(decode_audio(b"unknown", None).is_err());
    assert!(decode_audio(b"RIFF\x00\x00\x00\x00WAVEjunk", None).is_err());
    // Invalid Ogg goes through the pure-Rust lewton path and fails gracefully.
    let ogg_err = decode_ogg_vorbis(b"OggS-not-a-vorbis-stream", None).unwrap_err();
    assert!(matches!(ogg_err, AudioDecodeError(_)));
    assert!(decode_audio(b"OggS", None).is_err());

    // AudioPlayer BGM loop/stop/volume.
    let bgm_clip =
        kaguya_native::audio::PcmClip::new(vec![1000, -1000, 2000, -2000], 2, 8000, None).unwrap();
    let backend = FakeAudioBackend::new(true, false);
    let handle = backend.handle.clone();
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8000, 2, 0.5).unwrap();
    assert!(player.open());
    assert_eq!(handle.borrow().gain, 0.5);
    assert_eq!(player.set_volume(0.25), 0.25);
    assert_eq!(handle.borrow().gain, 0.25);
    player.put_index_clip(1, bgm_clip);
    player.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "play", "file_index": 1, "source": "test"})),
        None,
    );
    assert_eq!(player.active_key_labels(), vec!["bgm"]);
    let pcm1 = player.update(Some(2));
    let expected: Vec<u8> = [1000i16, -1000, 2000, -2000]
        .iter()
        .flat_map(|s| s.to_le_bytes())
        .collect();
    assert_eq!(pcm1, expected);
    let pcm2 = player.update(Some(2));
    assert_eq!(pcm1, pcm2);
    player.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "stop", "file_index": -1})),
        None,
    );
    assert!(player.active_key_labels().is_empty());
    assert_eq!(player.update(Some(2)), vec![0u8; 8]);

    // SE banks, bgf loop, stop_all, voice replace/one-shot.
    let pid = std::process::id();
    let _ = pid;
    let backend = FakeAudioBackend::new(true, false);
    let handle = backend.handle.clone();
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8000, 2, 1.0).unwrap();
    player.open();
    player.put_index_clip(
        1,
        kaguya_native::audio::PcmClip::new(vec![1000, 2000], 1, 8000, None).unwrap(),
    );
    player.put_index_clip(
        2,
        kaguya_native::audio::PcmClip::new(vec![300, 300], 1, 8000, None).unwrap(),
    );
    let voice = kaguya_native::audio::PcmClip::new(vec![500, 500], 1, 8000, None).unwrap();
    player.put_index_clip(3, voice.clone());
    player.put_voice_clip("v1.ogg", voice);
    player.handle_audio_event(
        &map_of(json!({"command": "se", "action": "play", "bank": "first", "slot": 1, "channel": 1, "file_index": 1, "name": "se.ogg"})),
        None,
    );
    player.handle_audio_event(
        &map_of(json!({"command": "se", "action": "play", "bank": "first", "slot": 0, "file_index": 2, "name": "bgf_loop.ogg"})),
        None,
    );
    player.handle_audio_event(
        &map_of(json!({"command": "se", "action": "play", "bank": "second", "slot": 2, "file_index": 1, "name": "se2.ogg"})),
        None,
    );
    assert_eq!(player.active_keys().len(), 3);
    let pcm = player.update(Some(1));
    let samples: Vec<i16> = pcm
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(samples, vec![2300, 2300]);
    player.update(Some(2));
    assert_eq!(
        player.active_key_labels(),
        vec!["se:first:0", "se:first:1", "se:second:2"]
    );
    player.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "play", "file_index": 1})),
        None,
    );
    player.handle_audio_event(
        &map_of(json!({"command": "se", "action": "stop_all", "bank": "all"})),
        None,
    );
    assert_eq!(player.active_key_labels(), vec!["bgm"]);
    let ve = event_from("voice", json!({"file": "v1.ogg"}));
    player.handle_event(&ve, None);
    player.handle_event(&ve, None);
    assert_eq!(
        player
            .active_key_labels()
            .iter()
            .filter(|k| *k == "voice")
            .count(),
        1
    );
    player.update(Some(2));
    assert!(!player.active_key_labels().contains(&"voice".to_string()));
    player.handle_audio_event(
        &map_of(json!({"command": "se", "action": "suppressed", "bank": "first", "slot": 0, "file_index": 2})),
        None,
    );
    player.handle_audio_event(
        &map_of(json!({"command": "se", "action": "stop", "bank": "first", "slot": 0})),
        None,
    );
    assert!(handle.borrow().total_bytes > 0);

    // Resampling, clipping, mono downmix.
    let backend = FakeAudioBackend::new(true, false);
    let mut p_resample = AudioPlayer::new(Some(Box::new(backend)), 8000, 2, 1.0).unwrap();
    p_resample.open();
    p_resample.put_index_clip(
        1,
        kaguya_native::audio::PcmClip::new(vec![0, 1000], 1, 4000, None).unwrap(),
    );
    p_resample.handle_audio_event(
        &map_of(json!({"command": "se", "action": "play", "bank": "second", "slot": 0, "file_index": 1, "name": "se.ogg"})),
        None,
    );
    let pcm = p_resample.update(Some(4));
    let left: Vec<i16> = pcm
        .chunks_exact(4)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect();
    assert_eq!(left[0], 0);
    assert!((400..=600).contains(&left[1]));
    assert_eq!(left[2], 1000);
    assert!((400..=600).contains(&left[3]));
    let backend = FakeAudioBackend::new(true, false);
    let mut p_clip = AudioPlayer::new(Some(Box::new(backend)), 8000, 2, 1.0).unwrap();
    p_clip.open();
    let loud = kaguya_native::audio::PcmClip::new(vec![20000, 20000], 1, 8000, None).unwrap();
    p_clip.put_index_clip(1, loud.clone());
    p_clip.put_index_clip(2, loud);
    p_clip.handle_audio_event(
        &map_of(
            json!({"command": "se", "action": "play", "bank": "first", "slot": 0, "file_index": 1}),
        ),
        None,
    );
    p_clip.handle_audio_event(
        &map_of(json!({"command": "se", "action": "play", "bank": "second", "slot": 0, "file_index": 2})),
        None,
    );
    let mixed = p_clip.mix(1, 1.0);
    assert_eq!(i16::from_le_bytes([mixed[0], mixed[1]]), 32767);
    let half = p_clip.mix(1, 0.4);
    assert_eq!(i16::from_le_bytes([half[0], half[1]]), 16000);
    let backend = FakeAudioBackend::new(true, false);
    let mut p_mono = AudioPlayer::new(Some(Box::new(backend)), 8000, 1, 1.0).unwrap();
    p_mono.open();
    p_mono.put_index_clip(
        1,
        kaguya_native::audio::PcmClip::new(vec![100, 300], 2, 8000, None).unwrap(),
    );
    p_mono.handle_audio_event(
        &map_of(json!({"command": "se", "action": "play", "bank": "second", "slot": 0, "file_index": 1})),
        None,
    );
    let mono_pcm = p_mono.update(Some(1));
    assert_eq!(i16::from_le_bytes([mono_pcm[0], mono_pcm[1]]), 200);

    // sound tree category volumes (BGM/SE/voice) scale mixed output.
    let backend = FakeAudioBackend::new(true, false);
    let mut p_cat = AudioPlayer::new(Some(Box::new(backend)), 8000, 2, 1.0).unwrap();
    p_cat.set_audio_settings(kaguya_native::audio::AudioSettings {
        bgm_volume: Some(40),
        se_volume: Some(70),
        voice_volume: Some(80),
        from_settings: true,
        ..kaguya_native::audio::AudioSettings::default()
    });
    p_cat.open();
    let unit = kaguya_native::audio::PcmClip::new(vec![1000, 1000], 1, 8000, None).unwrap();
    p_cat.put_index_clip(1, unit.clone());
    p_cat.put_index_clip(2, unit.clone());
    p_cat.put_voice_clip("v.ogg", unit);
    p_cat.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "play", "file_index": 1})),
        None,
    );
    let pcm_bgm = p_cat.update(Some(1));
    assert_eq!(
        i16::from_le_bytes([pcm_bgm[0], pcm_bgm[1]]),
        (1000.0 * user_volume_to_gain(100, 40)).round_ties_even() as i16
    );
    p_cat.handle_audio_event(
        &map_of(json!({"command": "bgm", "action": "stop", "file_index": -1})),
        None,
    );
    p_cat.handle_audio_event(
        &map_of(json!({"command": "se", "action": "play", "bank": "second", "slot": 0, "file_index": 2})),
        None,
    );
    let pcm_se = p_cat.update(Some(1));
    assert_eq!(
        i16::from_le_bytes([pcm_se[0], pcm_se[1]]),
        (1000.0 * user_volume_to_gain(100, 70)).round_ties_even() as i16
    );
    p_cat.handle_audio_event(
        &map_of(json!({"command": "se", "action": "stop_all", "bank": "all"})),
        None,
    );
    p_cat.handle_event(&event_from("voice", json!({"file": "v.ogg"})), None);
    let pcm_voice = p_cat.update(Some(1));
    assert_eq!(
        i16::from_le_bytes([pcm_voice[0], pcm_voice[1]]),
        (1000.0 * user_volume_to_gain(100, 80)).round_ties_even() as i16
    );
    assert!((p_cat.category_volume("bgm") - user_volume_to_gain(100, 40)).abs() < 1e-6);
    assert!((p_cat.category_volume("se") - user_volume_to_gain(100, 70)).abs() < 1e-6);
    assert!((p_cat.category_volume("voice") - user_volume_to_gain(100, 80)).abs() < 1e-6);

    // Backend failure and silent fallback paths.
    let mut failing_open = AudioPlayer::new(
        Some(Box::new(FakeAudioBackend::new(true, true))),
        48000,
        2,
        1.0,
    )
    .unwrap();
    assert!(!failing_open.open());
    assert!(failing_open.update(Some(4)).is_empty());
    assert!(
        failing_open
            .diagnostics
            .iter()
            .any(|d| d.code == "app.audio_backend_unavailable")
    );

    let mut failing_write = AudioPlayer::new(
        Some(Box::new(FakeAudioBackend::failing_write())),
        48000,
        2,
        1.0,
    )
    .unwrap();
    assert!(failing_write.open());
    failing_write.update(Some(2));
    failing_write.update(Some(2));
    assert!(
        failing_write
            .diagnostics
            .iter()
            .any(|d| d.code == "app.audio_output_failed")
    );
    let mut silent = SilentAudioBackend::new();
    assert!(silent.open(8000, 2));
    assert!(silent.write(&[0, 0, 0, 0]));

    // GameAudioLoader with synthetic WAV archive and missing/decode failures.
    let tmp = TempDir::new("r3_audio_loader");
    let wav_bgm = wav_i16(&[1000, -1000], 2, 8000);
    let mut p = simple_params();
    let mut m = MessageBuilder::default();
    m.messages = vec![MessageItem::text("x")];
    write_game(
        &tmp.path,
        &mut p,
        &m,
        vec![
            FileSpec::Plain("main.scr".into()),
            FileSpec::Plain("bgm.bgm".into()),
            FileSpec::Plain("missing.sed".into()),
        ],
        vec![],
        vec![
            AssetSpec::new(
                "scr",
                "main.scr",
                &build_script(&[], 2, Some(vec![]), &[], b""),
            ),
            AssetSpec::new("bgm", "bgm.wav", &wav_bgm),
            AssetSpec::new("bad", "bad.ogg", b"OggS-bad"),
        ],
    );
    let game = Game::load(&tmp.path).unwrap();
    let mut loader = GameAudioLoader::new();
    let clip = loader.load_index(&game, 1).unwrap();
    assert_eq!(
        (clip.sample_rate, clip.channels, clip.frames()),
        (8000, 2, 1)
    );
    assert_eq!(clip.samples, vec![1000, -1000]);
    let count = loader.diagnostics.len();
    let cached = loader.load_index(&game, 1).unwrap();
    assert_eq!(cached.samples, clip.samples);
    assert_eq!(loader.diagnostics.len(), count);
    assert!(loader.load_index(&game, 2).is_none());
    assert!(
        loader
            .diagnostics
            .iter()
            .any(|d| d.code == "audio.asset_unresolved")
    );
    // Voice resolution via Files index and logical filename.
    assert!(loader.load_voice(&game, "bgm.wav", Some(1)).is_some());
    assert!(loader.load_voice(&game, "bgm.bgm", None).is_some());
}

#[test]
fn audio_voice_archive_scan_and_playback_failure_diagnostic() {
    let tmp = TempDir::new("r3_voice_scan");
    let wav_voice = wav_i16(&[300, -300], 1, 8000);
    let mut p = simple_params();
    p.screen = (160, 120);
    let m = MessageBuilder::default();
    write_game(
        &tmp.path,
        &mut p,
        &m,
        vec![FileSpec::Plain("main.scr".into())],
        vec![],
        vec![AssetSpec::new("voice", "v001.ogg", &wav_voice)],
    );
    let game = Game::load(&tmp.path).unwrap();
    let mut loader = GameAudioLoader::new();
    assert!(loader.load_voice(&game, "v001.ogg", None).is_some());
    assert!(loader.load_voice(&game, "v001", None).is_some());
    assert!(loader.load_voice(&game, "missing.ogg", None).is_none());
    assert!(
        loader
            .diagnostics
            .iter()
            .any(|d| d.code == "audio.voice_unresolved")
    );
    // Inject the loader's decoded clip into the player and check missing voice diagnostics.
    let backend = FakeAudioBackend::new(true, false);
    let mut player = AudioPlayer::new(Some(Box::new(backend)), 8000, 1, 1.0).unwrap();
    player.open();
    player.put_voice_clip(
        "v001.ogg",
        kaguya_native::audio::PcmClip::new(vec![300, -300], 1, 8000, None).unwrap(),
    );
    player.handle_event(
        &event_from("voice", json!({"file": "missing.ogg"})),
        Some(&game),
    );
    assert!(player.diagnostics.iter().any(|d| {
        d.code == "audio.voice_playback_failed" && d.message.contains("voice playback failed")
    }));
    player.handle_event(
        &event_from("voice", json!({"file": "v001.ogg"})),
        Some(&game),
    );
    assert!(player.active_key_labels().contains(&"voice".to_string()));
    assert_eq!(player.update(Some(2)).len(), 4);
}

// ---------------------------------------------------------------------------
// Fonts tests

fn system_font() -> Option<String> {
    Some(fixture_font("LiberationSans-Regular.ttf"))
}

#[test]
fn fonts_truetype_layout_cp932_and_overlay_fallback() {
    let tmp = TempDir::new("r3_fonts");
    let Some(font_path) = system_font() else {
        eprintln!("skipping TrueType tests: no system font available");
        return;
    };
    let mut renderer = TextRenderer::load(&font_path, 24, None).unwrap();
    let metrics = renderer.metrics(1.0);
    assert_eq!(metrics.pixel_size, 24);
    assert!(metrics.ascent > 0);
    assert!(metrics.descent >= 0);
    assert!(metrics.line_height >= metrics.ascent + metrics.descent);
    let width = renderer.measure("Hello", 1.0).0;
    assert!(width > 0);
    assert_eq!(renderer.measure("Hello", 1.0).1, metrics.line_height);
    assert_eq!(
        renderer.measure("Hello\nWorld", 1.0).1,
        metrics.line_height * 2
    );
    assert_eq!(renderer.measure("", 1.0), (0, 0));
    assert!(renderer.metrics(2.0).line_height > metrics.line_height);

    let mut frame = FrameBuffer::new_with_clear(80, 50, [0, 0, 0, 255]).unwrap();
    let box_ = renderer.draw(
        &mut frame,
        "A",
        2,
        2,
        [255, 255, 255, 255],
        1.0,
        None,
        "left",
        false,
    );
    assert!(box_.2 > box_.0);
    assert!(box_.3 > box_.1);
    let reds: Vec<u8> = frame.rgba.iter().step_by(4).copied().collect();
    assert!(reds.iter().any(|v| *v > 0 && *v < 255));
    assert!(reds.iter().any(|v| *v > 200));

    let mut f1 = FrameBuffer::new(100, 80).unwrap();
    let mut f2 = FrameBuffer::new(100, 80).unwrap();
    renderer.draw(
        &mut f1,
        "A\r\nB",
        1,
        1,
        [255, 255, 255, 255],
        1.0,
        None,
        "left",
        false,
    );
    renderer.draw(
        &mut f2,
        "A\nB",
        1,
        1,
        [255, 255, 255, 255],
        1.0,
        None,
        "left",
        false,
    );
    assert_eq!(f1.rgba, f2.rgba);
    let mut clipped = FrameBuffer::new(8, 8).unwrap();
    renderer.draw(
        &mut clipped,
        "ABCD",
        -10,
        -10,
        [255, 255, 255, 255],
        1.0,
        None,
        "left",
        false,
    );
    assert_eq!(clipped.rgba.len(), 8 * 8 * 4);

    let raw = cp932("テスト\r\nabc");
    assert_eq!(TextRenderer::decode_text_bytes(&raw), "テスト\r\nabc");
    assert_eq!(TextRenderer::normalize_text("テスト\r\nabc"), "テスト\nabc");
    assert_eq!(TextRenderer::normalize_text("\x01A\rB\nC"), "AB\nC");
    assert!(TextRenderer::decode_text_bytes("café".as_bytes()).contains("caf"));
    let mut raw_frame = FrameBuffer::new(120, 80).unwrap();
    let raw_box = renderer.draw(
        &mut raw_frame,
        "テスト\r\nabc",
        2,
        2,
        [255, 0, 0, 255],
        1.0,
        None,
        "left",
        false,
    );
    assert!(raw_box.2 > raw_box.0 && raw_frame.rgba.iter().any(|b| *b != 0));

    let mut renderer16 = TextRenderer::load(&font_path, 16, None).unwrap();
    let hello_width = renderer16.measure("hello", 1.0).0;
    let world_width = renderer16.measure("world", 1.0).0;
    let wrap_width = hello_width.max(world_width);
    let lines = renderer16.wrap("hello world", wrap_width, 1.0);
    assert_eq!(lines, vec!["hello".to_string(), "world".to_string()]);
    for line in &lines {
        assert!(renderer16.measure(line, 1.0).0 <= wrap_width);
    }
    let char_width = renderer16.measure("あ", 1.0).0;
    let jp_lines = renderer16.wrap("あいうえ", char_width, 1.0);
    assert!(jp_lines.len() >= 2);
    let mut align_frame = FrameBuffer::new(160, 60).unwrap();
    let left = renderer16.draw(
        &mut align_frame,
        "AB",
        10,
        10,
        [255, 255, 255, 255],
        1.0,
        Some(100),
        "left",
        false,
    );
    let center = renderer16.draw(
        &mut align_frame,
        "AB",
        10,
        10,
        [255, 255, 255, 255],
        1.0,
        Some(100),
        "center",
        false,
    );
    let right = renderer16.draw(
        &mut align_frame,
        "AB",
        10,
        10,
        [255, 255, 255, 255],
        1.0,
        Some(100),
        "right",
        false,
    );
    assert_eq!(left.0, 10);
    assert!(center.0 > left.0 && right.0 > center.0);
    assert_eq!(center.2 - center.0, left.2 - left.0);
    let mut cache_frame = FrameBuffer::new(80, 40).unwrap();
    renderer16.draw(
        &mut cache_frame,
        "AA",
        1,
        1,
        [255, 255, 255, 255],
        1.0,
        None,
        "left",
        false,
    );
    let cache_size = renderer16.glyph_cache_len();
    renderer16.draw(
        &mut cache_frame,
        "AA",
        1,
        1,
        [255, 255, 255, 255],
        1.0,
        None,
        "left",
        false,
    );
    assert_eq!(renderer16.glyph_cache_len(), cache_size);

    // Font discovery diagnostics and fallback behavior.
    let custom_dir = tmp.path.join("custom");
    fs::create_dir_all(&custom_dir).unwrap();
    let game_font = custom_dir.join("gamefont.ttf");
    fs::write(&game_font, fs::read(&font_path).unwrap()).unwrap();
    let mut diags = Vec::new();
    let found = find_font(
        Some(&custom_dir),
        Some("/definitely/missing/font.ttf"),
        &mut diags,
    )
    .unwrap();
    assert_eq!(Path::new(&found), game_font);
    assert!(diag_codes(&diags).contains(&"font.configured_missing"));
    let mut bad_diags = Vec::new();
    let dummy = tmp.path.join("dummy.ttf");
    fs::write(&dummy, b"not-a-font").unwrap();
    assert!(
        create_text_renderer(None, Some(dummy.to_str().unwrap()), 12, &mut bad_diags).is_none()
    );
    assert!(diag_codes(&bad_diags).contains(&"font.load_failed"));

    // Overlay integration with a real font renderer.
    let mut p = simple_params();
    let m = MessageBuilder::default();
    write_game(
        &tmp.path.join("overlay"),
        &mut p,
        &m,
        vec![],
        vec![],
        vec![],
    );
    let game = Game::load(&tmp.path.join("overlay")).unwrap();
    let text_state = json!({"speaker": "Alice", "text": "Hello\nWorld"});
    let menu_state = json!({"options": ["Yes", "No"], "selected_index": 1});
    let (frame_font, diags_font) = kaguya_native::render::compose_scene_with_renderer(
        &game,
        &BTreeMap::new(),
        320,
        240,
        Some(&text_state),
        Some(&menu_state),
        true,
        None,
        &BTreeMap::new(),
        &BTreeMap::new(),
        0,
        None,
        Some(&mut renderer),
    )
    .unwrap();
    assert_eq!((frame_font.width, frame_font.height), (320, 240));
    assert!(diag_codes(&diags_font).contains(&"render.overlay_font_note"));
    assert!(!diag_codes(&diags_font).contains(&"render.overlay_fallback_note"));
    let (_, fallback_diags) = kaguya_native::render::compose_scene(
        &game,
        &BTreeMap::new(),
        320,
        240,
        Some(&json!({"text": "Hello"})),
        None,
        true,
        None,
        &BTreeMap::new(),
        &BTreeMap::new(),
        0,
        None,
    )
    .unwrap();
    assert!(diag_codes(&fallback_diags).contains(&"render.overlay_fallback_note"));
}

// ---------------------------------------------------------------------------
// SDL3/app tests

fn text_script() -> Vec<u8> {
    let words = [0i32, 0, -1, -1, -1, -1, -1, -1, -1, 1];
    let mut payload = Vec::new();
    for w in words {
        payload.extend_from_slice(&i32le(w));
    }
    build_script(
        &[
            instruction(0x07, &payload),
            set_inst(105, 77),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    )
}

fn menu_script() -> Vec<u8> {
    let flat = [0i32, 1, 1, 0, -1, -1, -1, -1, -1, -1, -1, 7];
    let mut payload = vec![0x01, 2];
    for value in flat {
        payload.extend_from_slice(&i32le(value));
    }
    build_script(
        &[
            instruction(0x08, &payload),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    )
}

fn make_app_game(tmp: &TempDir, name: &str, script: &[u8], assets: Vec<AssetSpec>) -> PathBuf {
    let dir = tmp.path.join(name);
    let mut p = simple_params();
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Alice")];
    m.choices = vec![cp932("Yes"), cp932("No")];
    m.messages = vec![MessageItem::text("Hello"), MessageItem::text("Pick")];
    m.commands = vec![(0, vec![0]), (-1, vec![1])];
    let mut all_assets = vec![AssetSpec::new("scr", "main.scr", script)];
    all_assets.extend(assets);
    write_game(
        &dir,
        &mut p,
        &m,
        vec![
            FileSpec::Plain("main.scr".into()),
            FileSpec::Plain("bgm.bgm".into()),
            FileSpec::Plain("se.sed".into()),
        ],
        vec![vec![]],
        all_assets,
    );
    dir
}

fn make_runtime(game_dir: &Path, options: RuntimeOptions) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        game_dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        options,
    )
    .unwrap()
}

#[test]
fn sdl3_translation_and_synthetic_backend() {
    // Missing SDL3 library error is clear.
    let missing = SDL3::load(Some("/definitely/missing/libSDL3.so.0"))
        .err()
        .unwrap();
    let message = missing.to_string();
    assert!(message.contains("could not load SDL3 library"));
    assert!(message.contains("/definitely/missing/libSDL3.so.0"));
    assert!(message.contains("KAGUYA_SDL3_LIBRARY"));
    assert!(message.contains("--sdl-library"));

    // Raw event constants and translation: focus-gained must not quit.
    assert_eq!(SDL_EVENT_WINDOW_FOCUS_GAINED, 0x20E);
    assert_eq!(SDL_EVENT_WINDOW_DESTROYED, 0x219);
    assert_ne!(SDL_EVENT_WINDOW_DESTROYED, SDL_EVENT_WINDOW_FOCUS_GAINED);
    for raw_type in [
        SDL_EVENT_QUIT,
        SDL_EVENT_WINDOW_CLOSE_REQUESTED,
        SDL_EVENT_WINDOW_DESTROYED,
    ] {
        let event = SdlEvent {
            padding: {
                let mut bytes = [0u8; 128];
                bytes[..4].copy_from_slice(&raw_type.to_le_bytes());
                bytes
            },
        };
        let translated = translate_sdl_event(&event).unwrap();
        assert_eq!(translated.kind, "quit");
        assert_eq!(translated.raw_type, Some(raw_type));
    }
    let focus_gained = SdlEvent {
        window: SdlWindowEvent {
            type_: SDL_EVENT_WINDOW_FOCUS_GAINED,
            reserved: 0,
            timestamp: 0,
            window_id: 1,
            data1: 0,
            data2: 0,
        },
    };
    assert!(translate_sdl_event(&focus_gained).is_none());
    let unknown_window = SdlEvent {
        window: SdlWindowEvent {
            type_: 0x202,
            reserved: 0,
            timestamp: 0,
            window_id: 1,
            data1: 0,
            data2: 0,
        },
    };
    assert!(translate_sdl_event(&unknown_window).is_none());
    let key = SdlEvent {
        key: SdlKeyboardEvent {
            type_: SDL_EVENT_KEY_DOWN,
            reserved: 0,
            timestamp: 0,
            window_id: 1,
            which: 0,
            scancode: 40,
            key: SDLK_RETURN,
            mod_: 0x100,
            raw: 0x0D,
            down: true,
            repeat: true,
        },
    };
    let translated = translate_sdl_event(&key).unwrap();
    assert_eq!(translated.kind, "keydown");
    assert_eq!(translated.key, Some(SDLK_RETURN));
    assert_eq!(translated.scancode, Some(40));
    assert!(translated.repeat);
    let key_up = SdlEvent {
        key: SdlKeyboardEvent {
            type_: SDL_EVENT_KEY_UP,
            reserved: 0,
            timestamp: 0,
            window_id: 1,
            which: 0,
            scancode: 44,
            key: SDLK_SPACE,
            mod_: 0,
            raw: 0x20,
            down: false,
            repeat: false,
        },
    };
    assert_eq!(translate_sdl_event(&key_up).unwrap().kind, "keyup");
    let motion = SdlEvent {
        motion: SdlMouseMotionEvent {
            type_: SDL_EVENT_MOUSE_MOTION,
            reserved: 0,
            timestamp: 0,
            window_id: 1,
            which: 0,
            state: 0,
            x: 10.5,
            y: 20.25,
            xrel: 1.5,
            yrel: -2.5,
        },
    };
    let motion = translate_sdl_event(&motion).unwrap();
    assert_eq!((motion.x, motion.y), (Some(10.5), Some(20.25)));
    assert_eq!((motion.xrel, motion.yrel), (Some(1.5), Some(-2.5)));
    let button = SdlEvent {
        button: SdlMouseButtonEvent {
            type_: SDL_EVENT_MOUSE_BUTTON_DOWN,
            reserved: 0,
            timestamp: 0,
            window_id: 1,
            which: 0,
            button: SDL_BUTTON_LEFT as u8,
            down: true,
            clicks: 1,
            padding: 0,
            x: 5.0,
            y: 6.0,
        },
    };
    let button = translate_sdl_event(&button).unwrap();
    assert_eq!(button.kind, "mousebuttondown");
    assert_eq!(button.button, Some(SDL_BUTTON_LEFT));
    let up = SdlEvent {
        button: SdlMouseButtonEvent {
            type_: SDL_EVENT_MOUSE_BUTTON_UP,
            reserved: 0,
            timestamp: 0,
            window_id: 1,
            which: 0,
            button: SDL_BUTTON_RIGHT as u8,
            down: false,
            clicks: 1,
            padding: 0,
            x: 7.0,
            y: 8.0,
        },
    };
    assert_eq!(translate_sdl_event(&up).unwrap().kind, "mousebuttonup");
    let wheel = SdlEvent {
        wheel: SdlMouseWheelEvent {
            type_: SDL_EVENT_MOUSE_WHEEL,
            reserved: 0,
            timestamp: 123,
            window_id: 1,
            which: 0,
            x: 1.25,
            y: -2.5,
            direction: 0,
            mouse_x: 111.5,
            mouse_y: 222.25,
            integer_x: 111,
            integer_y: 222,
        },
    };
    let wheel = translate_sdl_event(&wheel).unwrap();
    assert_eq!(wheel.kind, "mousewheel");
    assert_eq!((wheel.x, wheel.y), (Some(111.5), Some(222.25)));
    assert_eq!((wheel.xrel, wheel.yrel), (Some(1.25), Some(-2.5)));
    let resize = SdlEvent {
        window: SdlWindowEvent {
            type_: SDL_EVENT_WINDOW_RESIZED,
            reserved: 0,
            timestamp: 0,
            window_id: 1,
            data1: 800,
            data2: 600,
        },
    };
    let resize = translate_sdl_event(&resize).unwrap();
    assert_eq!(resize.kind, "windowresize");
    assert_eq!((resize.width, resize.height), (Some(800), Some(600)));

    // Synthetic lifecycle, events, fullscreen, and audio stream APIs.
    let synthetic = SyntheticSDL3::new((320, 240));
    let control = synthetic.control();
    let sdl = Sdl::new(synthetic);
    sdl.init().unwrap();
    sdl.create_window("test", 320, 240, 0x20).unwrap();
    sdl.create_renderer().unwrap();
    sdl.create_streaming_texture(320, 240).unwrap();
    sdl.update_texture(&vec![0u8; 320 * 240 * 4], 320 * 4)
        .unwrap();
    sdl.render_clear([0, 0, 0, 255]).unwrap();
    sdl.render_copy((0.0, 0.0, 320.0, 240.0)).unwrap();
    sdl.render_present().unwrap();
    assert_eq!(control.present_calls(), 1);
    assert_eq!(control.last_pitch(), Some(320 * 4));
    assert_eq!(control.last_dst_rect(), Some((0.0, 0.0, 320.0, 240.0)));
    let calls_before_close = control.calls();
    let tail = &calls_before_close[calls_before_close.len() - 4..];
    assert_eq!(
        tail,
        &[
            "update_texture",
            "render_clear",
            "render_copy",
            "render_present"
        ]
    );
    assert!(!sdl.is_fullscreen());
    assert!(sdl.set_fullscreen(true).unwrap());
    assert!(!sdl.toggle_fullscreen().unwrap());
    control.push_event(InputEvent::quit());
    assert_eq!(sdl.peek_events(1)[0].kind, "quit");
    assert_eq!(sdl.poll_events()[0].kind, "quit");
    assert!(sdl.poll_events().is_empty());
    sdl.set_window_size(640, 360).unwrap();
    assert_eq!(sdl.get_window_size(), (640, 360));
    assert_eq!(sdl.get_surface_size(), (640, 360));

    let backend = SDL3AudioBackend::new(sdl.clone());
    let mut backend = backend;
    assert!(kaguya_native::audio::AudioBackend::open(
        &mut backend,
        48000,
        2
    ));
    assert_eq!(control.state.borrow().audio_spec, Some((0x8010, 2, 48000)));
    backend.set_volume(0.4);
    assert!((control.audio_gain() - 0.4).abs() < 1e-6);
    assert!(kaguya_native::audio::AudioBackend::write(
        &mut backend,
        &[1, 2, 3, 4]
    ));
    assert_eq!(control.audio_bytes(), vec![1, 2, 3, 4]);
    backend.pause();
    assert!(control.state.borrow().audio_paused);
    backend.resume();
    assert!(!control.state.borrow().audio_paused);
    backend.clear();
    assert!(control.audio_bytes().is_empty());
    backend.close();
    assert!(control.state.borrow().audio_stream.is_none());
    sdl.close();
    assert!(control.closed());
}

struct FakeClock {
    now: f64,
    sleeps: Vec<f64>,
}
impl FakeClock {
    fn clock(&self) -> f64 {
        self.now
    }
    fn sleep(&mut self, seconds: f64) {
        self.sleeps.push(seconds);
        self.now += seconds;
    }
}

#[test]
fn interactive_app_text_menu_pause_scaling_and_state() {
    let tmp = TempDir::new("r3_app");
    let text_dir = make_app_game(&tmp, "text", &text_script(), vec![]);
    // letterbox and pause geometry.
    assert_eq!(letterbox_rect(1280, 720, 1280, 720), (0, 0, 1280, 720));
    assert_eq!(letterbox_rect(1280, 720, 640, 360), (0, 0, 640, 360));
    assert_eq!(letterbox_rect(1280, 720, 640, 480), (0, 60, 640, 360));
    assert_eq!(letterbox_rect(1280, 720, 1600, 720), (160, 0, 1280, 720));
    assert_eq!(letterbox_rect(1280, 720, 1280, 1024), (0, 152, 1280, 720));
    assert_eq!(letterbox_rect(0, 720, 800, 600), (0, 0, 0, 0));
    let (box_, regions, scale) = pause_overlay_layout(320, 240, &["Resume".into(), "Quit".into()]);
    assert_eq!(regions.len(), 2);
    assert!(box_.width > 0 && scale >= 1);

    // Text pauses until Enter, Space, or left click.
    for (label, event) in [
        ("enter", InputEvent::keydown(SDLK_RETURN)),
        ("space", InputEvent::keydown(SDLK_SPACE)),
        (
            "click",
            InputEvent::mouse_button(true, SDL_BUTTON_LEFT, 40.0, 40.0, None),
        ),
    ] {
        let runtime = make_runtime(&text_dir, RuntimeOptions::default());
        let synthetic = SyntheticSDL3::new((320, 240));
        let control = synthetic.control();
        let sdl = Sdl::new(synthetic);
        let mut app = InteractiveApp::new(
            runtime,
            sdl,
            PlayOptions {
                audio: false,
                font: false,
                window_size: Some((320, 240)),
                ..PlayOptions::default()
            },
        )
        .unwrap();
        app.setup_display();
        assert!(app.logic_tick(), "{label}");
        assert!(app.waiting_text);
        assert_eq!(
            app.runtime
                .vm
                .current_text
                .as_ref()
                .and_then(|t| t.get("text"))
                .and_then(Value::as_str),
            Some("Hello")
        );
        let steps_at_text = app.runtime.steps;
        app.logic_tick();
        app.logic_tick();
        assert_eq!(app.runtime.steps, steps_at_text);
        assert_eq!(app.runtime.vm.vars.get(5).unwrap(), 0);
        let frame = app.present_frame().unwrap();
        assert_eq!((frame.width, frame.height), (320, 240));
        assert_eq!(control.present_calls(), 1);
        assert_eq!(control.last_pitch(), Some(320 * 4));
        assert_eq!(control.last_rgba().unwrap().len(), 320 * 240 * 4);
        // Let the line finish appearing.
        while app.text_revealing() {
            app.logic_tick();
        }
        app.handle_event(&event);
        assert!(!app.waiting_text);
        app.logic_tick();
        // Entering the title screen always resets script variable 5 (the
        // replay flag) to 0 so quick loading is enabled.
        assert_eq!(app.runtime.vm.vars.get(5).unwrap(), 0);
        assert_eq!(app.runtime.vm.vars.get(7).unwrap(), 1);
        assert!(app.title_menu_active);
        assert_eq!(app.finish_reason, None);
        assert!(!app.quit_requested);
        assert!(app.runtime.ended);
        assert!(app.runtime.ended);
        app.close();
        assert!(control.closed());
    }

    // Menu keyboard navigation and confirmation.
    let menu_dir = make_app_game(&tmp, "menu", &menu_script(), vec![]);
    let runtime = make_runtime(&menu_dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((320, 240));
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    assert!(app.menu_waiting);
    let menu_options = app
        .runtime
        .vm
        .current_menu
        .as_ref()
        .and_then(|m| m.get("options"))
        .and_then(Value::as_array)
        .cloned()
        .unwrap();
    assert_eq!(menu_options, vec![json!("Yes"), json!("No")]);
    assert!(app.last_menu_hits.is_empty());
    app.present_frame().unwrap();
    assert_eq!(app.last_menu_hits.len(), 2);
    assert_eq!(app.runtime.menu_selected_index, 0);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.runtime.menu_selected_index, 1);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.runtime.menu_selected_index, 0);
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert_eq!(app.runtime.menu_selected_index, 1);
    let steps = app.runtime.steps;
    app.logic_tick();
    assert_eq!(app.runtime.steps, steps);
    assert!(app.runtime.vm.current_menu.is_some());
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.runtime.vm.current_menu.is_none());
    assert!(!app.menu_waiting);
    assert_eq!(app.runtime.vm.vars.get(0).unwrap(), 1);
    assert!(
        app.runtime
            .events()
            .iter()
            .any(|e| e.kind == "choice" && e.data.get("selected_index") == Some(&json!(1)))
    );
    app.logic_tick();
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);
    assert!(!app.quit_requested);
    assert!(app.runtime.ended);
    assert_eq!(app.runtime.vm.vars.get(7).unwrap(), 1);
    app.close();

    // Menu mouse motion and click through scaled letterboxed hit regions.
    let runtime = make_runtime(&menu_dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((640, 480));
    let control = synthetic.control();
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((640, 480)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    app.present_frame().unwrap();
    assert_eq!(control.last_dst_rect(), Some((0.0, 0.0, 640.0, 480.0)));
    let second = app.last_menu_hits[1].rect;
    let game_x = second.x + (second.width / 2).max(1);
    let game_y = second.y + (second.height / 2).max(1);
    app.handle_event(&InputEvent::mouse_motion(
        game_x as f32 * 2.0,
        game_y as f32 * 2.0,
        0.0,
        0.0,
        None,
    ));
    assert_eq!(app.runtime.menu_selected_index, 1);
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        game_x as f32 * 2.0,
        game_y as f32 * 2.0,
        None,
    ));
    assert!(app.runtime.vm.current_menu.is_none());
    assert_eq!(app.runtime.vm.vars.get(0).unwrap(), 1);
    app.close();

    // Escape/right-click open the full system menu (no Resume/Quit-only pause
    // overlay): hover Quit, Enter quits; Resume/Escape closes back to the game.
    let runtime = make_runtime(&text_dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((320, 240));
    let control = synthetic.control();
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    assert!(app.waiting_text);
    let before = app.present_frame().unwrap().rgba.clone();
    // Default click preset 1: right-click erases the message window.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
    assert!(!app.system_active);
    assert!(app.message_window_erased);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
    app.message_window_erased = false;
    // Escape opens the full system menu.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(app.system_active);
    assert!(!app.pause_active);
    let steps = app.runtime.steps;
    app.logic_tick();
    assert_eq!(app.runtime.steps, steps);
    assert!(app.waiting_text);
    let paused = app.present_frame().unwrap();
    assert_ne!(paused.rgba, before);
    assert_eq!(app.last_system_hits.len(), 8);
    let labels: Vec<&str> = app
        .last_system_hits
        .iter()
        .map(|hit| hit.label.as_str())
        .collect();
    for expected in ["Save", "Load", "Config", "Backlog", "Resume", "Quit"] {
        assert!(labels.contains(&expected), "missing {expected}");
    }
    let quit_rect = app
        .last_system_hits
        .iter()
        .find(|hit| hit.label == "Quit")
        .unwrap()
        .rect;
    app.handle_event(&InputEvent::mouse_motion(
        (quit_rect.x + quit_rect.width / 2) as f32,
        (quit_rect.y + quit_rect.height / 2) as f32,
        0.0,
        0.0,
        None,
    ));
    assert_eq!(app.system_selected_index, 7);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.finish_reason.as_deref(), Some("quit"));
    assert!(app.quit_requested);
    assert!(app.waiting_text);
    app.close();
    assert!(control.closed());

    let runtime = make_runtime(&text_dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((320, 240));
    let sdl = Sdl::new(synthetic);
    let mut app2 = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app2.setup_display();
    app2.logic_tick();
    app2.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(app2.system_active);
    assert!(!app2.pause_active);
    app2.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app2.system_active);
    assert!(app2.waiting_text);
    // Let the line finish appearing.
    while app2.text_revealing() {
        app2.logic_tick();
    }
    app2.handle_event(&InputEvent::keydown(SDLK_SPACE));
    assert!(!app2.waiting_text);
    app2.handle_event(&InputEvent::quit());
    assert_eq!(app2.finish_reason.as_deref(), Some("quit"));
    assert!(app2.quit_requested);
    app2.close();

    // Presentation call order and resize letterboxing.
    let runtime = make_runtime(&text_dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((640, 480));
    let control = synthetic.control();
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((640, 480)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    app.present_frame().unwrap();
    assert_eq!(control.last_dst_rect(), Some((0.0, 0.0, 640.0, 480.0)));
    assert_eq!(control.last_pitch(), Some(320 * 4));
    assert_eq!(control.last_clear_color(), Some([0, 0, 0, 255]));
    let calls = control.calls();
    assert!(calls.iter().any(|c| c == "update_texture"));
    app.handle_event(&InputEvent::window_resize(
        320,
        480,
        Some(SDL_EVENT_WINDOW_RESIZED),
    ));
    control.set_window_size(320, 480);
    assert_eq!(app.resize_count, 1);
    assert_eq!(app.output_size, (320, 480));
    app.present_frame().unwrap();
    assert_eq!(control.last_dst_rect(), Some((0.0, 120.0, 320.0, 240.0)));
    app.close();

    // F11 fullscreen toggle and keyup tracking.
    let runtime = make_runtime(&text_dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((320, 240));
    let control = synthetic.control();
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    // F11 toggles full screen in story scenes too.
    app.handle_event(&InputEvent::keydown(SDLK_F11));
    assert!(control.state.borrow().fullscreen);
    app.handle_event(&InputEvent::keyup(SDLK_F11));
    assert!(!app.keys_down.contains(&SDLK_F11));
    app.close();

    // Frame budget, clean shutdown, state save, and quit before first frame.
    let state_path = tmp.path.join("app_state.json");
    let runtime = make_runtime(&text_dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((320, 240));
    let control = synthetic.control();
    let sdl = Sdl::new(synthetic);
    let clock = Rc::new(RefCell::new(FakeClock {
        now: 0.0,
        sleeps: Vec::new(),
    }));
    let clock_c = clock.clone();
    let clock_s = clock.clone();
    let app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            max_frames: Some(3),
            state_save: Some(state_path.to_string_lossy().into_owned()),
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    let mut app = app.with_driver(
        move || clock_c.borrow().clock(),
        move |seconds| clock_s.borrow_mut().sleep(seconds),
    );
    let result = app.run();
    assert_eq!(result.reason, "frame_limit");
    assert_eq!(result.frames, 3);
    assert_eq!(result.steps, 1);
    assert_eq!(result.ticks, 0);
    assert!(result.elapsed > 0.0);
    assert!(result.average_fps > 0.0);
    assert_eq!(control.present_calls(), 3);
    assert!(control.closed());
    assert!(!clock.borrow().sleeps.is_empty());
    assert!(state_path.is_file());
    let saved: Value = serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    assert_eq!(saved["format"], "kaguya-headless-state-v1");
    assert!(saved.get("variables").is_some());
    assert!(
        app.logs
            .iter()
            .any(|line| line.contains("finished reason=frame_limit"))
    );

    let runtime = make_runtime(&text_dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((320, 240));
    let control = synthetic.control();
    control.push_event(InputEvent::quit());
    let sdl = Sdl::new(synthetic);
    let clock = Rc::new(RefCell::new(FakeClock {
        now: 0.0,
        sleeps: Vec::new(),
    }));
    let c1 = clock.clone();
    let c2 = clock.clone();
    let mut app2 = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            max_frames: Some(5),
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_driver(
        move || c1.borrow().clock(),
        move |s| c2.borrow_mut().sleep(s),
    );
    let result2 = app2.run();
    assert_eq!(result2.reason, "quit");
    assert_eq!(result2.frames, 0);
    assert!(result2.quit_requested);
    assert!(control.closed());

    // Invalid options are rejected on creation.
    let runtime = make_runtime(&text_dir, RuntimeOptions::default());
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    assert!(
        InteractiveApp::new(
            runtime,
            sdl,
            PlayOptions {
                volume: 1.5,
                ..PlayOptions::default()
            }
        )
        .is_err()
    );
    let runtime = make_runtime(&text_dir, RuntimeOptions::default());
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    assert!(
        InteractiveApp::new(
            runtime,
            sdl,
            PlayOptions {
                font_size: 0,
                ..PlayOptions::default()
            }
        )
        .is_err()
    );
}

#[test]
fn interactive_app_audio_integration_and_graceful_fallbacks() {
    let tmp = TempDir::new("r3_app_audio");
    let words = [0i32, 0, 1, 2, -1, -1, -1, -1, -1, 1];
    let mut payload = Vec::new();
    for w in words {
        payload.extend_from_slice(&i32le(w));
    }
    let script = build_script(
        &[
            instruction(0x0A, &i32le(1)),
            instruction(0x09, &concat(&[vec![0], i32le(2)])),
            instruction(0x07, &payload),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let wav_bgm = wav_i16(&[500, -500, 500, -500], 2, 8000);
    let wav_se = wav_i16(&[250, -250], 1, 8000);
    let dir = tmp.path.join("audio_game");
    let mut p = simple_params();
    p.screen = (160, 120);
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Alice")];
    m.messages = vec![MessageItem::text("Hello")];
    m.commands = vec![(0, vec![0])];
    write_game(
        &dir,
        &mut p,
        &m,
        vec![
            FileSpec::Plain("main.scr".into()),
            FileSpec::Plain("bgm.bgm".into()),
            FileSpec::Plain("se.sed".into()),
        ],
        vec![vec![]],
        vec![
            AssetSpec::new("scr", "main.scr", &script),
            AssetSpec::new("bgm", "bgm.wav", &wav_bgm),
            AssetSpec::new("sed", "se.wav", &wav_se),
        ],
    );
    let runtime = make_runtime(&dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((160, 120));
    let control = synthetic.control();
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            volume: 0.5,
            font: false,
            window_size: Some((160, 120)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    assert!(app.audio_player.is_some());
    assert!(app.audio_player.as_ref().unwrap().opened);
    assert!((control.audio_gain() - 0.5).abs() < 1e-6);
    app.logic_tick();
    assert!(app.waiting_text);
    let pcm = app.update_audio(Some(2));
    assert_eq!(pcm.len(), 2 * 2 * 2);
    let keys = app.audio_player.as_ref().unwrap().active_key_labels();
    assert!(keys.contains(&"bgm".to_string()));
    assert!(keys.contains(&"se:first:0".to_string()));
    assert!(!control.audio_bytes().is_empty());
    assert!(app.runtime.events().iter().any(|e| e.kind == "audio"));
    app.close();
    assert!(control.state.borrow().audio_stream.is_none());
    assert!(app.audio_player.is_none());

    // No audio/font diagnostics and bad backend graceful fallback.
    let script_simple = build_script(
        &[set_inst(7, 1), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let simple_dir = tmp.path.join("simple");
    let mut p2 = simple_params();
    p2.screen = (160, 120);
    let m2 = MessageBuilder::default();
    write_game(
        &simple_dir,
        &mut p2,
        &m2,
        vec![FileSpec::Plain("main.scr".into())],
        vec![vec![]],
        vec![AssetSpec::new("scr", "main.scr", &script_simple)],
    );
    let runtime = make_runtime(&simple_dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((160, 120));
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((160, 120)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    assert!(app.audio_player.is_none());
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.audio_disabled"));
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.font_disabled"));
    app.close();

    let runtime = make_runtime(&simple_dir, RuntimeOptions::default());
    let synthetic = SyntheticSDL3::new((160, 120));
    let sdl = Sdl::new(synthetic);
    let mut app2 = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            font: false,
            window_size: Some((160, 120)),
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, true)));
    app2.setup_display();
    assert!(app2.audio_player.is_some());
    assert!(!app2.audio_player.as_ref().unwrap().opened);
    assert!(diag_codes(app2.runtime.diagnostics()).contains(&"app.audio_backend_unavailable"));
    assert!(app2.update_audio(Some(2)).is_empty());
    app2.close();
}

#[test]
fn controller_status_mapping_and_runtime_state_fields() {
    use kaguya_native::controller::{is_known_screen, resolve_controller_status};
    assert!(is_known_screen("title"));
    assert!(!is_known_screen("date change"));
    for (status, state) in [(3, 1), (4, 4), (5, 3), (7, 5)] {
        let info = resolve_controller_status(status, Some("A")).unwrap();
        assert_eq!(info.kind, "state");
        assert_eq!(info.state, Some(state));
    }
    let info13 = resolve_controller_status(13, Some("A")).unwrap();
    assert_eq!(info13.screen_name.as_deref(), Some("character selection"));
    let info13d = resolve_controller_status(13, Some("D")).unwrap();
    assert_eq!(info13d.screen_name.as_deref(), Some("selection screen"));
    let info16c = resolve_controller_status(16, Some("C")).unwrap();
    assert_eq!(info16c.kind, "scene_request");
    assert_eq!(info16c.screen_name.as_deref(), Some("scribble page"));
    let info16d = resolve_controller_status(16, Some("D")).unwrap();
    assert_eq!(info16d.kind, "noop");
    assert!(resolve_controller_status(16, Some("A")).is_none());
    assert!(resolve_controller_status(1, Some("A")).is_none());
    let info10 = resolve_controller_status(10, Some("A")).unwrap();
    assert_eq!(info10.screen_name.as_deref(), Some("date change"));
    assert!(!info10.has_screen);

    let tmp = TempDir::new("r3_controller");
    let text = text_script();
    let text_dir = make_app_game(&tmp, "text_ctrl", &text, vec![]);
    let mut runtime = make_runtime(&text_dir, RuntimeOptions::default());
    let result = runtime.run(1, None).unwrap();
    assert_eq!(result.reason, "step_budget");
    assert_eq!(runtime.controller_state, 3);
    assert_eq!(runtime.last_controller_status, Some(5));
    let state = runtime.state_summary();
    assert_eq!(state["controller_state"], 3);
    assert_eq!(state["last_controller_status"], 5);
    assert!(state.get("audio_settings").is_some());
    assert!(state.get("layer_update_state").is_some());

    // Program status mapping to screen names.
    let instructions = vec![
        instruction(0x14, &concat(&[vec![1], u16le(3)])),
        instruction(0x14, &concat(&[vec![1], u16le(11)])),
        instruction(0x14, &concat(&[vec![1], u16le(14)])),
        instruction(0x14, &concat(&[vec![1], u16le(20)])),
        set_inst(7, 1),
        instruction(0x04, b""),
    ];
    let script = build_script(&instructions, 2, Some(vec![]), &[], b"");
    let dir = tmp.path.join("programs");
    let mut p = simple_params();
    p.screen = (64, 48);
    let m = MessageBuilder::default();
    write_game(
        &dir,
        &mut p,
        &m,
        vec![FileSpec::Plain("main.scr".into())],
        vec![],
        vec![AssetSpec::new("scr", "main.scr", &script)],
    );
    let mut runtime = HeadlessRuntime::from_game_dir(
        &dir,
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
    let result = runtime.run(100, None).unwrap();
    assert_eq!(result.reason, "scene_end");
    let stubs: Vec<_> = runtime
        .events()
        .iter()
        .filter(|e| e.kind == "controller_stub")
        .map(|e| e.data.clone())
        .collect();
    let statuses: Vec<i64> = stubs
        .iter()
        .filter_map(|d| d.get("status").and_then(Value::as_i64))
        .collect();
    assert_eq!(statuses, vec![12]);
    assert_eq!(
        stubs[0].get("screen_name"),
        Some(&json!("text screen"))
    );
    assert!(runtime.events().iter().any(|e| {
        e.kind == "controller_optional_hook"
            && e.data.get("status") == Some(&json!(10))
            && e.data.get("registered") == Some(&json!(false))
    }));
    assert!(runtime.events().iter().any(|e| {
        e.kind == "controller_optional_hook"
            && e.data.get("status") == Some(&json!(15))
            && e.data.get("registered") == Some(&json!(false))
    }));
    assert!(
        runtime
            .events()
            .iter()
            .any(|e| e.kind == "controller_passthrough"
                && e.data.get("status") == Some(&json!(13))
                && e.data.get("skipped") == Some(&json!(true)))
    );
    assert!(
        diag_codes(runtime.diagnostics())
            .contains(&"runtime.controller_status13_passthrough")
    );
}

#[test]
fn newer_build_program23_and_state_program_word_names() {
    let tmp = TempDir::new("r3_prog23");
    let dir = tmp.path.join("newer");
    let mut p = ParamsSpec::new((5, 8));
    p.screen = (64, 48);
    let m = MessageBuilder::default();
    let script23 = build_script(
        &[instruction(0x14, &concat(&[vec![1], u16le(23)]))],
        3,
        Some(vec![]),
        &[],
        b"",
    );
    write_game(
        &dir,
        &mut p,
        &m,
        vec![FileSpec::Plain("main.scr".into())],
        vec![],
        vec![AssetSpec::new("scr", "main.scr", &script23)],
    );
    let game = Game::load(&dir).unwrap();
    assert!(matches!(game.build_profile.as_str(), "C" | "D" | "C/D"));
    let mut vm = load_script_vm(game.clone(), &script23);
    assert_eq!(vm.step().status, 16);
    assert_eq!(
        vm.program_state_flags.get("cleanup_epilogue"),
        Some(&json!(true))
    );
    // The word table is saved and restored whole.
    vm.set_program_word(5, 0xABCD).unwrap();
    let exported = vm.export_state();
    assert_eq!(exported["program_table"][5], 0xABCD);
    assert_eq!(exported["layer_update_state"], json!({}));
    let mut restored = VM::new_default(game).unwrap();
    restored.import_runtime_state(&exported, true).unwrap();
    assert_eq!(restored.program_table[5], 0xABCD);
}

// ---------------------------------------------------------------------------
// CLI play tests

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
fn cli_play_synthetic_options_json_state_and_errors() {
    let tmp = TempDir::new("r3_cli_play");
    let game_dir = make_app_game(&tmp, "game", &text_script(), vec![]);
    let game_path = game_dir.to_str().unwrap();

    let (code, stdout, stderr) = run_native_cli(&["play", "--help"]);
    assert_eq!(code, 0, "{stderr}");
    for needle in [
        "SDL3 window",
        "--backend",
        "synthetic",
        "--frames",
        "--state-save",
        "--state-load",
        "--sdl-library",
        "KAGUYA_SDL3_LIBRARY",
        "--no-audio",
        "--volume",
        "--font",
        "--no-font",
        "Enter/Space/left click",
    ] {
        assert!(stdout.contains(needle), "help missing {needle}");
    }

    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--script",
        "main.scr",
        "--backend",
        "synthetic",
        "--frames",
        "2",
        "--verbose",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "frame_limit");
    assert_eq!(data["run"]["frames"], 2);
    assert_eq!(data["run"]["steps"], 1);
    assert_eq!(data["state"]["script_name"], "main.scr");
    assert_eq!(data["state"]["current_text"]["text"], "Hello");
    assert!(
        data["logs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|line| line.as_str().unwrap_or("").contains("text waiting"))
    );
    assert!(stderr.contains("[play]"));

    // State save/load round-trip through CLI play.
    let state_path = tmp.path.join("play_state.json");
    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--script",
        "main.scr",
        "--backend",
        "synthetic",
        "--frames",
        "1",
        "--state-save",
        state_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let first: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(first["run"]["reason"], "frame_limit");
    assert!(state_path.is_file());
    let saved: Value = serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    assert_eq!(saved["format"], "kaguya-headless-state-v1");
    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--backend",
        "synthetic",
        "--state-load",
        state_path.to_str().unwrap(),
        "--frames",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let loaded: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(loaded["run"]["reason"], "frame_limit");
    assert_eq!(loaded["state"]["current_text"]["text"], "Hello");
    assert_eq!(loaded["state"]["variables"]["values"][5], 0);

    // Audio/font CLI options diagnostics.
    let (code, stdout, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--script",
        "main.scr",
        "--backend",
        "synthetic",
        "--frames",
        "1",
        "--no-audio",
        "--no-font",
        "--volume",
        "0.4",
        "--font-size",
        "16",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    let codes: Vec<&str> = data["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|d| d["code"].as_str())
        .collect();
    assert!(codes.contains(&"app.audio_disabled"));
    assert!(codes.contains(&"app.font_disabled"));
    assert!(data["state"]["audio_settings"]["bgm_volume"].is_null());
    assert_eq!(data["state"]["audio_settings"]["bgm_gain"], 1.0);

    // Missing SDL3 library and invalid options.
    let (code, _, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--script",
        "main.scr",
        "--sdl-library",
        "/definitely/missing/libSDL3.so.0",
        "--frames",
        "1",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("could not load SDL3 library"));
    assert!(stderr.contains("/definitely/missing/libSDL3.so.0"));
    assert!(!stderr.contains("Traceback"));

    let (code, _, stderr) =
        run_native_cli(&["play", game_path, "--backend", "synthetic", "--frames", "0"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--frames must be positive"));
    let (code, _, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--backend",
        "synthetic",
        "--window-size",
        "bad",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--window-size"));
    let (code, _, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--backend",
        "synthetic",
        "--volume",
        "2.0",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--volume"));
    let (code, _, stderr) = run_native_cli(&[
        "play",
        game_path,
        "--backend",
        "synthetic",
        "--font-size",
        "0",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--font-size"));
}
