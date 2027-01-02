#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::binary::Diagnostic;
use kaguya_native::persistence::{
    FinfoLayout, GameConfig, SaveStore, UnreadLayout, picture_key_byte_zero_substituted,
    encode_global_ini, parse_env_ini, parse_finfo_ini, parse_global_ini, parse_secret_ini,
    parse_secret_ini_with_key, parse_sosf_ini, parse_unread_ini,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use serde_json::json;

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn push_nul_string(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&cp932(text));
    out.push(0);
}

fn build_env_full() -> Vec<u8> {
    let mut out = vec![
        0x00, 0x01, 0x71, 0x02, 0x01, 0, 0, 0, 0x01, 0, 0, 0,
    ];
    // record_count + two 16-byte records
    out.extend_from_slice(&u32le(2));
    for record in [[1u32, 2, 3, 4], [5, 6, 7, 8]] {
        for word in record {
            out.extend_from_slice(&u32le(word));
        }
    }
    out.extend_from_slice(&u32le(3));
    for (label, volume) in [("BGM", 40), ("SE", 70), ("Voice", 80)] {
        push_nul_string(&mut out, label);
        out.push(0);
        out.extend_from_slice(&i32le(volume));
    }
    out.push(1);
    out.extend_from_slice(&u32le(1));
    out.push(1);
    push_nul_string(&mut out, "Alice");
    out.push(1);
    out.extend_from_slice(&u32le(1));
    push_nul_string(&mut out, "Volume");
    out.push(0);
    out.extend_from_slice(&i32le(100));
    out.extend_from_slice(&u32le(1));
    push_nul_string(&mut out, "Effect");
    out.push(0);
    out.extend_from_slice(&i32le(100));

    // Structured tail, matching the field order/widths.
    for word in [2u32, 1, 1] {
        out.extend_from_slice(&u32le(word));
    }
    out.push(0);
    push_nul_string(&mut out, "Hero");
    push_nul_string(&mut out, "Heroine");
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

fn build_finfo_old() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&u32le(2));
    out.push(cp932("bgd.arc").len() as u8);
    out.extend_from_slice(&cp932("bgd.arc"));
    out.push(cp932("bgd").len() as u8);
    out.extend_from_slice(&cp932("bgd"));
    let mut entries = Vec::new();
    for (name, offset, size, flags) in [("bg.bmp", 0x100u32, 0x1234u32, 0u16), ("ev.bmp", 0x200, 0x10, 4)] {
        entries.extend_from_slice(&u16le(cp932(name).len() as u16));
        entries.extend_from_slice(&cp932(name));
        entries.extend_from_slice(&u32le(offset));
        entries.extend_from_slice(&u32le(size));
        entries.extend_from_slice(&u16le(flags));
    }
    out.extend_from_slice(&u32le(entries.len() as u32));
    out.extend_from_slice(&u32le(2));
    out.extend_from_slice(&123456789u64.to_le_bytes());
    out.extend_from_slice(&u32le(0x5678));
    out.extend_from_slice(&u32le(6));
    out.extend_from_slice(&entries);
    out
}

fn build_finfo_new() -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&u32le(1));
    out.push(6);
    out.extend_from_slice(&cp932("ev.arc"));
    out.extend_from_slice(&123456789u64.to_le_bytes());
    out.extend_from_slice(&0x1_0000_0000u64.to_le_bytes());
    out.extend_from_slice(&u32le(6));
    out.extend_from_slice(&u32le(1));
    let mut entry = Vec::new();
    entry.push(1);
    entry.extend_from_slice(&u16le(cp932("ev.bmp").len() as u16));
    entry.extend_from_slice(&cp932("ev.bmp"));
    entry.extend_from_slice(&u32le(0x100));
    entry.extend_from_slice(&u32le(0));
    entry.extend_from_slice(&u32le(0x1234));
    entry.extend_from_slice(&u16le(4));
    out.extend_from_slice(&u32le(entry.len() as u32));
    out.extend_from_slice(&entry);
    out
}

fn build_sosf(fields: [u32; 7], slots: &[u16]) -> Vec<u8> {
    let mut out = Vec::new();
    for field in fields {
        out.extend_from_slice(&u32le(field));
    }
    out.extend_from_slice(&u32le(slots.len() as u32));
    for slot in slots {
        out.extend_from_slice(&u16le(*slot));
    }
    out
}

fn global_key() -> Vec<u8> {
    let mut key = vec![0u8; 80];
    for (index, byte) in key.iter_mut().enumerate() {
        *byte = ((index as u8).wrapping_mul(37).wrapping_add(11)) | 1;
    }
    // Zero bytes exercise the engine K(j) 0x00 -> 0xFF substitution in low,
    // high and non-slice positions.
    key[0] = 0;
    key[5] = 0;
    key[40] = 0;
    key[51] = 0;
    key[79] = 0;
    key
}

fn secret_stream(key: &[u8], flags: &[bool], wrong_marker_at: Option<usize>) -> (Vec<u8>, Vec<u8>) {
    let mut raw = Vec::new();
    for (index, flag) in flags.iter().enumerate() {
        if Some(index) == wrong_marker_at {
            raw.push(0x7E);
        } else if *flag {
            raw.push(picture_key_byte_zero_substituted(key, index).unwrap());
        } else {
            raw.push(0);
        }
    }
    let mut out = Vec::new();
    out.extend_from_slice(&u32le(raw.len() as u32));
    out.extend_from_slice(&raw);
    (out, raw)
}

fn game_with_params_key(tmp: &TempDir, name: &str, picture_key: Vec<u8>) -> PathBuf {
    let script = build_script(
        &[
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let dir = tmp.path.join(name);
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.picture_key = picture_key;
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut messages = MessageBuilder::default();
    messages.names = vec![cp932("Alice")];
    messages.messages = vec![MessageItem::text("Line one")];
    messages.commands = vec![(0, vec![0])];
    write_game_dir(
        &dir,
        &params,
        &messages,
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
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

fn app_for(runtime: HeadlessRuntime, options: PlayOptions) -> InteractiveApp {
    let sdl = Sdl::new(SyntheticSDL3::new((320, 240)));
    InteractiveApp::new(runtime, sdl, options).unwrap()
}

#[test]
fn env_ini_full_grammar_tail_precedence_and_safety() {
    let bytes = build_env_full();
    let env = parse_env_ini(&bytes).unwrap();
    assert_eq!(env.header.len(), 12);
    assert_eq!(&env.header[0..4], &[0x00, 0x01, 0x71, 0x02]);
    assert_eq!(&env.header[8..12], &[0x01, 0, 0, 0]);
    assert_eq!(env.record_count, 2);
    assert_eq!(env.records, vec![[1, 2, 3, 4], [5, 6, 7, 8]]);
    assert_eq!(env.masters.len(), 3);
    assert_eq!(env.master_volumes(), (Some(40), Some(70), Some(80)));
    assert_eq!(env.character_groups[0].subentries[0].value, 100);
    assert_eq!(env.effects.len(), 1);
    assert_eq!(env.effects[0].value, 100);

    assert_eq!(env.tail.head_words, [2, 1, 1]);
    assert_eq!(env.tail.skip_name_entry, 0);
    assert_eq!(env.tail.given_name, "Hero");
    assert_eq!(env.tail.family_name, "Heroine");
    assert_eq!(env.tail.window_style, [-1, 166]);
    assert_eq!(env.tail.alternate_window_style, [-1, 102]);
    assert_eq!(env.tail.text_effects, 0x0101);
    assert_eq!(env.tail.reserved_after_text_effects, 0);
    assert_eq!(env.tail.unread_text_color, 0x00FF_FFFF);
    assert_eq!(env.tail.read_text_color, 0x0063_FFF5);
    assert_eq!(env.tail.animation_switches, [1, 1, 1, 1]);
    assert_eq!(env.tail.effect_speed, 2);
    assert_eq!(env.tail.voice_repeat, 0);
    assert_eq!(env.tail.save_switches, [1, 1, 1]);
    assert_eq!(env.tail.confirm_switches, [1, 1, 0, 0, 1, 1, 1, 1, 1, 1]);
    assert_eq!(env.tail.reserved_before_movie, 0);
    assert_eq!(env.tail.movie_switches, 0);
    assert_eq!(env.tail.reserved_after_movie, 0);
    assert_eq!(env.tail.movie_volume, 50);
    assert_eq!(env.tail.right_mouse_action, 1);
    assert_eq!(env.raw_tail.len(), 89);
    assert!(env.tail_contains_string("Hero"));
    assert!(env.tail_contains_string("Heroine"));
    let json_value = env.to_json();
    assert_eq!(json_value["header"], json!(hex(&env.header)));
    assert_eq!(json_value["record_count"], 2);
    assert_eq!(json_value["tail"]["family_name"], "Heroine");

    // Malformed/truncated/trailing safety at every major boundary.
    for cut in [0, 1, 11, 12, 15, 16, 20, 40, 60, bytes.len() - 1] {
        assert!(parse_env_ini(&bytes[..cut]).is_err(), "cut {cut} must fail");
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(parse_env_ini(&trailing).is_err());
    let mut huge_records = bytes.clone();
    huge_records[12..16].copy_from_slice(&u32le(u32::MAX));
    assert!(parse_env_ini(&huge_records).is_err());
    let mut huge_masters = bytes.clone();
    huge_masters[48..52].copy_from_slice(&u32le(u32::MAX));
    assert!(parse_env_ini(&huge_masters).is_err());

    // Explicit native config values win; unset fields receive safe defaults.
    let mut config = GameConfig::default();
    config.bgm_volume = Some(12);
    config.se_volume = None;
    config.voice_volume = Some(99);
    assert!(config.apply_legacy_env_defaults(&env));
    assert_eq!(config.bgm_volume, Some(12));
    assert_eq!(config.se_volume, Some(70));
    assert_eq!(config.voice_volume, Some(99));
    let mut fresh = GameConfig::default();
    assert!(fresh.apply_legacy_env_defaults(&env));
    assert_eq!(
        (fresh.bgm_volume, fresh.se_volume, fresh.voice_volume),
        (Some(40), Some(70), Some(80))
    );

    // Read-only helper read and inspection never rewrite the original file.
    let tmp = TempDir::new("r22_env");
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    let path = save_dir.join("env.ini");
    fs::write(&path, &bytes).unwrap();
    let store = SaveStore::new(&tmp.path, Some(&save_dir));
    let loaded = store.read_legacy_env().unwrap().unwrap();
    assert_eq!(loaded.tail.given_name, "Hero");
    let inspection = store.inspect_legacy_files();
    assert!(inspection.env.is_some());
    assert!(diag_codes(&inspection.diagnostics).contains(&"persistence.env_ini_parsed"));
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[test]
fn global_ini_xor_roundtrip_app_seeding_and_no_clobber() {
    let key = global_key();
    assert_eq!(key.len() % 2, 0);
    let mut words = [0u16; 32];
    for (index, word) in words.iter_mut().enumerate() {
        *word = (index as u16).wrapping_mul(0x1234).wrapping_sub(0x4000);
    }
    words[0] = 0;
    words[2] = 0xFFFF;
    words[3] = 0xFFFF;
    words[6] = 1;
    let encoded = encode_global_ini(&words, &key).unwrap();
    assert_eq!(encoded.len(), 64);
    let parsed = parse_global_ini(&encoded, &key).unwrap();
    assert_eq!(parsed.words, words);
    // Explicitly verify zero-substitution on both low and high key slices.
    assert_eq!(picture_key_byte_zero_substituted(&key, 0), Some(0xFF));
    assert_eq!(picture_key_byte_zero_substituted(&key, 40), Some(0xFF));
    let raw0 = u16::from_le_bytes([encoded[0], encoded[1]]);
    assert_eq!(raw0, 0xFFFF);
    let raw2 = u16::from_le_bytes([encoded[4], encoded[5]]);
    let key2 = u16::from_le_bytes([
        picture_key_byte_zero_substituted(&key, 2).unwrap(),
        picture_key_byte_zero_substituted(&key, 42).unwrap(),
    ]);
    assert_eq!(raw2 ^ key2, 0xFFFF);

    // Malformed sizes/keys are rejected.
    assert!(parse_global_ini(&encoded[..63], &key).is_err());
    let mut too_long = encoded.clone();
    too_long.push(0);
    assert!(parse_global_ini(&too_long, &key).is_err());
    assert!(parse_global_ini(&encoded, &key[..62]).is_err());
    let mut odd_key = key.clone();
    odd_key.push(0x11);
    assert!(parse_global_ini(&encoded, &odd_key).is_err());

    // SaveStore read-only decode.
    let tmp = TempDir::new("r22_global");
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    let global_path = save_dir.join("global.ini");
    fs::write(&global_path, &encoded).unwrap();
    let store = SaveStore::new(&tmp.path, Some(&save_dir));
    assert_eq!(store.read_legacy_global(&key).unwrap().unwrap().words, words);
    let no_key = store.inspect_legacy_files();
    assert!(no_key.global.is_none());
    assert!(diag_codes(&no_key.diagnostics).contains(&"persistence.global_ini_key_unavailable"));
    let with_key = store.inspect_legacy_files_with_picture_key(Some(&key));
    assert_eq!(with_key.global.as_ref().unwrap().words, words);
    let codes = diag_codes(&with_key.diagnostics);
    assert!(codes.contains(&"persistence.global_ini_parsed"));
    assert!(codes.contains(&"persistence.legacy_config_note"));
    let json_value = with_key.to_json();
    assert_eq!(json_value["global"]["word_count"], 32);
    assert_eq!(json_value["global"]["words"][2], 0xFFFF);
    assert_eq!(fs::read(&global_path).unwrap(), encoded);
    let bad_global = store.inspect_legacy_files_with_picture_key(Some(&key[..8]));
    assert!(bad_global.global.is_none());
    assert!(bad_global.global_error.is_some());
    assert!(diag_codes(&bad_global.diagnostics).contains(&"persistence.global_ini_invalid"));

    // InteractiveApp seeds the native program words + prologue_seen read-only,
    // leaving the original global.ini bytes untouched.
    let game_dir = game_with_params_key(&tmp, "global_game", key.clone());
    let game_save = game_dir.join("Save");
    fs::create_dir_all(&game_save).unwrap();
    fs::write(game_save.join("global.ini"), &encoded).unwrap();
    let before = fs::read(game_save.join("global.ini")).unwrap();
    let runtime = runtime_for(&game_dir);
    let mut app = app_for(
        runtime,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            config_enabled: false,
            ..PlayOptions::default()
        },
    );
    for (index, word) in words.iter().enumerate() {
        assert_eq!(app.runtime.vm.program_table[index], i32::from(*word));
    }
    assert_eq!(app.runtime.vm.first_program_word, i32::from(words[0]));
    assert_eq!(
        app.runtime.vm.variable(ScriptVariable::PrologueSeen).unwrap(),
        i32::from(words[0])
    );
    let app_codes = diag_codes(app.runtime.diagnostics());
    assert!(app_codes.contains(&"app.legacy_global_ini_seeded"));
    assert!(app_codes.contains(&"persistence.global_ini_parsed"));
    assert_eq!(fs::read(game_save.join("global.ini")).unwrap(), before);

    // Existing native program words are not clobbered.
    let runtime = runtime_for(&game_dir);
    let mut runtime = runtime;
    runtime.vm.set_program_word(0, 0x1234).unwrap();
    runtime.vm.set_program_word(7, 0x5678).unwrap();
    let app = app_for(
        runtime,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            config_enabled: false,
            ..PlayOptions::default()
        },
    );
    assert_eq!(app.runtime.vm.first_program_word, 0x1234);
    assert_eq!(app.runtime.vm.program_table[7], 0x5678);
    assert!(diag_codes(app.runtime.diagnostics()).contains(&"app.legacy_global_ini_preserved"));
    assert_eq!(fs::read(game_save.join("global.ini")).unwrap(), before);
}

#[test]
fn secret_ini_keyed_streams_and_safety() {
    let key = global_key();
    let (stream1, raw1) = secret_stream(
        &key,
        &[true, false, true, true, false, false, true],
        Some(3),
    );
    let (stream2, raw2) = secret_stream(&key, &[false, true, false], None);
    let mut bytes = stream1.clone();
    bytes.extend_from_slice(&stream2);
    let parsed = parse_secret_ini_with_key(&bytes, Some(&key)).unwrap();
    assert!(parsed.keyed_decode);
    assert_eq!(parsed.array1, raw1);
    assert_eq!(parsed.array2, raw2);
    // Index 3 was deliberately a nonzero non-key byte, so keyed decode says false.
    assert_eq!(parsed.flags1, vec![true, false, true, false, false, false, true]);
    assert_eq!(parsed.flags2, vec![false, true, false]);
    let json_value = parsed.to_json();
    assert_eq!(json_value["keyed_decode"], true);
    assert_eq!(json_value["flags1_true"], 3);

    let unkeyed = parse_secret_ini(&bytes).unwrap();
    assert!(!unkeyed.keyed_decode);
    assert_eq!(unkeyed.flags1, vec![true, false, true, true, false, false, true]);
    assert_eq!(unkeyed.flags2, vec![false, true, false]);

    // Zero-count streams are structurally valid (empty flags).
    let empty = [u32le(0), u32le(0)].concat();
    let parsed_empty = parse_secret_ini_with_key(&empty, Some(&key)).unwrap();
    assert!(parsed_empty.array1.is_empty());
    assert!(parsed_empty.array2.is_empty());
    assert!(parsed_empty.flags1.is_empty());

    // Malformed/truncated/trailing/count-overflow safety.
    for cut in [0, 3, 4, 5, bytes.len() - 1] {
        assert!(parse_secret_ini(&bytes[..cut]).is_err(), "cut {cut} must fail");
    }
    let mut trailing = bytes.clone();
    trailing.push(9);
    assert!(parse_secret_ini(&trailing).is_err());
    let mut huge = bytes.clone();
    huge[0..4].copy_from_slice(&u32le(u32::MAX));
    assert!(parse_secret_ini(&huge).is_err());

    let tmp = TempDir::new("r22_secret");
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    let path = save_dir.join("secret.ini");
    fs::write(&path, &bytes).unwrap();
    let store = SaveStore::new(&tmp.path, Some(&save_dir));
    let loaded = store.read_legacy_secret(Some(&key)).unwrap().unwrap();
    assert_eq!(loaded.flags1, parsed.flags1);
    let inspection = store.inspect_legacy_files_with_picture_key(Some(&key));
    assert!(inspection.secret.as_ref().unwrap().keyed_decode);
    let codes = diag_codes(&inspection.diagnostics);
    assert!(codes.contains(&"persistence.secret_ini_parsed"));
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn unread_ini_old_new_layouts_and_safety() {
    let mut old = Vec::new();
    old.extend_from_slice(&u32le(3));
    old.extend_from_slice(&[1, 0, 1]);
    old.extend_from_slice(&u32le(2));
    old.extend_from_slice(&[0, 1]);
    let old_parsed = parse_unread_ini(&old).unwrap();
    assert_eq!(old_parsed.layout, UnreadLayout::Old2Section);
    assert!(old_parsed.old_section_mapping_unknown);
    assert_eq!(old_parsed.command_read, vec![1, 0, 1]);
    assert_eq!(old_parsed.choice_read, vec![0, 1]);
    assert!(old_parsed.message_read.is_empty());
    assert_eq!(old_parsed.to_json()["section_count"], 2);
    assert_eq!(old_parsed.to_json()["layout"], "old_2_section");

    let mut new = old.clone();
    new.extend_from_slice(&u32le(4));
    new.extend_from_slice(&[1, 1, 0, 0]);
    let new_parsed = parse_unread_ini(&new).unwrap();
    assert_eq!(new_parsed.layout, UnreadLayout::New3Section);
    assert!(!new_parsed.old_section_mapping_unknown);
    assert_eq!(new_parsed.message_read, vec![1, 1, 0, 0]);
    assert_eq!(new_parsed.to_json()["section_count"], 3);
    assert_eq!(new_parsed.to_json()["layout"], "new_3_section");

    for cut in [0, 3, 4, 8, old.len() - 1, new.len() - 1] {
        let data = if cut < old.len() { &old[..cut] } else { &new[..cut] };
        assert!(parse_unread_ini(data).is_err(), "cut {cut} must fail");
    }
    let mut bad_value = old.clone();
    bad_value[4] = 2;
    assert!(parse_unread_ini(&bad_value).is_err());
    let mut bad_value_new = new.clone();
    bad_value_new[old.len() + 4] = 0xFF;
    assert!(parse_unread_ini(&bad_value_new).is_err());
    let mut trailing_old = old.clone();
    trailing_old.push(0);
    assert!(parse_unread_ini(&trailing_old).is_err());
    let mut huge = old.clone();
    huge[0..4].copy_from_slice(&u32le(u32::MAX));
    assert!(parse_unread_ini(&huge).is_err());

    let tmp = TempDir::new("r22_unread");
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    let old_path = save_dir.join("unread.ini");
    fs::write(&old_path, &old).unwrap();
    let store = SaveStore::new(&tmp.path, Some(&save_dir));
    let inspection = store.inspect_legacy_files();
    let parsed = inspection.unread.as_ref().unwrap();
    assert_eq!(parsed.layout, UnreadLayout::Old2Section);
    let diag = inspection
        .diagnostics
        .iter()
        .find(|d| d.code == "persistence.unread_ini_parsed")
        .unwrap();
    assert!(diag.message.contains("old_2_section"));
    fs::write(&old_path, &new).unwrap();
    let inspection = store.inspect_legacy_files();
    assert_eq!(inspection.unread.unwrap().layout, UnreadLayout::New3Section);
    assert_eq!(fs::read(&old_path).unwrap(), new);
}

#[test]
fn sosf_ini_old_build_grammar_and_diagnostics() {
    let fields = [0xFFFF_FFFF, 0xFFFF_FFFF, 0, 1, 2, 3, 3];
    let bytes = build_sosf(fields, &[1, 3, 7, 1000]);
    let parsed = parse_sosf_ini(&bytes).unwrap();
    assert_eq!(parsed.fields, fields);
    assert_eq!(parsed.slots, vec![1, 3, 7, 1000]);
    assert_eq!(bytes.len(), 32 + 2 * 4);
    let empty = build_sosf(fields, &[]);
    assert_eq!(empty.len(), 32);
    assert!(parse_sosf_ini(&empty).unwrap().slots.is_empty());
    assert_eq!(parsed.to_json()["old_build_only"], true);

    for cut in [0, 4, 27, 28, 31, bytes.len() - 1] {
        assert!(parse_sosf_ini(&bytes[..cut]).is_err(), "cut {cut} must fail");
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(parse_sosf_ini(&trailing).is_err());
    let mut huge = bytes.clone();
    huge[28..32].copy_from_slice(&u32le(u32::MAX));
    assert!(parse_sosf_ini(&huge).is_err());

    let tmp = TempDir::new("r22_sosf");
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    let path = save_dir.join("sosf.ini");
    fs::write(&path, &bytes).unwrap();
    let store = SaveStore::new(&tmp.path, Some(&save_dir));
    assert_eq!(store.read_legacy_sosf().unwrap().unwrap().fields, fields);
    let inspection = store.inspect_legacy_files();
    assert_eq!(inspection.sosf.as_ref().unwrap().slots, vec![1, 3, 7, 1000]);
    let codes = diag_codes(&inspection.diagnostics);
    assert!(codes.contains(&"persistence.sosf_ini_parsed"));
    assert!(!codes.contains(&"persistence.legacy_config_unknown_names"));
    let diag = inspection
        .diagnostics
        .iter()
        .find(|d| d.code == "persistence.sosf_ini_parsed")
        .unwrap();
    assert!(diag.message.contains("old-build"));
    assert!(diag.message.contains("new builds do not persist"));
    assert_eq!(fs::read(&path).unwrap(), bytes);

    // Invalid sosf.ini is reported safely and does not affect native slots.
    let bad_path = save_dir.join("sosf.ini");
    fs::write(&bad_path, &bytes[..20]).unwrap();
    let bad = store.inspect_legacy_files();
    assert!(bad.sosf.is_none());
    assert!(bad.sosf_error.is_some());
    assert!(diag_codes(&bad.diagnostics).contains(&"persistence.sosf_ini_invalid"));

    // Old sosf.ini file list never substitutes for native JSON slot listing.
    fs::write(&bad_path, &bytes).unwrap();
    let runtime = runtime_for(&game_with_params_key(&tmp, "sosf_game", vec![0x11; 64]));
    let mut runtime = runtime;
    let saved = store.save_runtime_slot(&mut runtime, 2, None, None).unwrap();
    assert_eq!(saved.slot, 2);
    let slots = store.list_slots();
    assert!(!slots[0].exists);
    assert!(slots[1].exists);
    assert!(!store.slot_path(1).unwrap().exists());
}

#[test]
fn finfo_diagnostics_original_slot_recognition_and_no_clobber() {
    let old = parse_finfo_ini(&build_finfo_old()).unwrap();
    assert_eq!(old.layout, FinfoLayout::V57Old);
    assert_eq!(old.archives[0].key.as_deref(), Some("bgd"));
    assert_eq!(old.archives[0].entries.len(), 2);
    let new = parse_finfo_ini(&build_finfo_new()).unwrap();
    assert_eq!(new.layout, FinfoLayout::V58New);
    assert_eq!(new.archives[0].entries[0].marker, Some(1));
    assert_eq!(new.archives[0].entries[0].reserved, Some(0));

    // Entry-region mismatch, count mismatch, and trailing/truncated safety.
    let mut bad_region = build_finfo_old();
    let region_pos = 4 + 1 + cp932("bgd.arc").len() + 1 + cp932("bgd").len();
    bad_region[region_pos..region_pos + 4].copy_from_slice(&u32le(9999));
    assert!(parse_finfo_ini(&bad_region).is_err());
    let mut bad_total = build_finfo_new();
    bad_total[0..4].copy_from_slice(&u32le(99));
    assert!(parse_finfo_ini(&bad_total).is_err());
    for cut in [0, 3, 4, 10, build_finfo_old().len() - 1, build_finfo_new().len() - 1] {
        let data = if cut < build_finfo_old().len() {
            &build_finfo_old()[..cut]
        } else {
            &build_finfo_new()[..cut]
        };
        assert!(parse_finfo_ini(data).is_err(), "cut {cut} must fail");
    }
    let mut trailing = build_finfo_new();
    trailing.push(0);
    assert!(parse_finfo_ini(&trailing).is_err());

    let key = global_key();
    let mut words = [0u16; 32];
    words[2] = 0xFFFF;
    let global = encode_global_ini(&words, &key).unwrap();
    let tmp = TempDir::new("r22_inspect");
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    let files: Vec<(&str, Vec<u8>)> = vec![
        ("finfo.ini", build_finfo_new()),
        ("env.ini", build_env_full()),
        (
            "unread.ini",
            [u32le(1), vec![1], u32le(0), u32le(0)].concat(),
        ),
        (
            "secret.ini",
            [
                u32le(2),
                vec![picture_key_byte_zero_substituted(&key, 0).unwrap(), 0],
                u32le(1),
                vec![0],
            ]
            .concat(),
        ),
        ("global.ini", global.clone()),
        ("sosf.ini", build_sosf([0, 0, 0, 0, 0, 0, 3], &[1])),
        ("save0001_01.dat", b"original-slot-opaque".to_vec()),
        ("qsave01.dat", b"original-quick-opaque".to_vec()),
        ("asave01.dat", b"original-auto-opaque".to_vec()),
    ];
    for (name, bytes) in &files {
        fs::write(save_dir.join(name), bytes).unwrap();
    }
    let store = SaveStore::new(&tmp.path, Some(&save_dir));
    let inspection = store.inspect_legacy_files_with_picture_key(Some(&key));
    let codes = diag_codes(&inspection.diagnostics);
    for expected in [
        "persistence.env_ini_parsed",
        "persistence.unread_ini_parsed",
        "persistence.secret_ini_parsed",
        "persistence.sosf_ini_parsed",
        "persistence.finfo_ini_parsed",
        "persistence.global_ini_parsed",
        "persistence.legacy_config_note",
        "persistence.legacy_normal_slots_unparsed",
        "persistence.legacy_quick_auto_slots_unparsed",
    ] {
        assert!(codes.contains(&expected), "missing {expected}: {codes:?}");
    }
    let normal = inspection
        .diagnostics
        .iter()
        .find(|d| d.code == "persistence.legacy_normal_slots_unparsed")
        .unwrap();
    assert!(normal.message.contains("save%04d_%02d.dat"));
    assert!(normal.message.contains("were not parsed"));
    let summary = inspection
        .diagnostics
        .iter()
        .find(|d| d.code == "persistence.legacy_config_note")
        .unwrap();
    assert!(summary.message.contains("never written/overwritten"));
    let json_value = inspection.to_json();
    assert_eq!(json_value["finfo"]["layout"], "v58_new");
    assert_eq!(json_value["global"]["words"][2], 0xFFFF);
    assert_eq!(json_value["sosf"]["fields"][6], 3);

    // No original file bytes were modified; native listing ignores original .dat.
    for (name, bytes) in &files {
        assert_eq!(&fs::read(save_dir.join(name)).unwrap(), bytes);
    }
    assert!(store.list_slots().iter().all(|entry| !entry.exists));
}
