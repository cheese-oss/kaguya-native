#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::binary::Diagnostic;
use kaguya_native::original_save::{
    ORIGINAL_SAVE_VARIABLE_COUNT, OriginalSaveDat, encode_original_bmp_frame,
    encode_original_save_dat, parse_original_bmp, parse_original_save_dat,
};
use kaguya_native::persistence::{
    CONFIG_FORMAT, CONFIG_VERSION, GameConfig, SaveStore, SlotFamily, SlotOrigin,
    SlotThumbnailKind, format_unix_timestamp_with_offset, set_file_mtime_unix,
    stored_timestamp_to_epoch_with_offset,
};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{InputEvent, SDLK_ESCAPE, SDLK_RETURN, Sdl, SyntheticSDL3};
use serde_json::{Value, json};

const LOCAL_EPOCH: i64 = 1_798_407_664; // 2026-12-27 21:41:04 UTC
const TEXT_OFFSET: i32 = 0x20;
const MENU_OFFSET: i32 = 0x50;

fn banner(seed: u8) -> [u8; 32] {
    let mut out = [0u8; 32];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(7).wrapping_add(0x21).wrapping_add(seed);
    }
    out
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn choices_payload(option_count: u8) -> Vec<u8> {
    let word_count = option_count as usize + 11;
    let mut words = vec![-1i32; word_count];
    for index in 0..option_count as usize {
        words[index] = index as i32;
    }
    words[word_count - 1] = 1;
    // Flags 0xFF (-1): ordinary choice menu.
    let mut payload = vec![0xFFu8, option_count];
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

/// Script: set var54=0x20 at 0x00, text instruction at 0x20, choice instruction at 0x50, end.
fn script_text_then_menu() -> Vec<u8> {
    build_script(
        &[
            set_inst(54, TEXT_OFFSET),
            instruction(0x07, &text_payload(0, 1)),
            instruction(0x08, &choices_payload(1)),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn script_with_two_text_saves() -> Vec<u8> {
    build_script(
        &[
            set_inst(54, TEXT_OFFSET),
            instruction(0x07, &text_payload(0, 1)),
            instruction(0x07, &text_payload(0, 2)),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn script_single_text() -> Vec<u8> {
    build_script(
        &[
            set_inst(54, TEXT_OFFSET),
            instruction(0x07, &text_payload(0, 1)),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn message_fixture() -> MessageBuilder {
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Synthetic Speaker")];
    m.messages = vec![MessageItem::text("Synthetic body")];
    m.commands = vec![(0, vec![0])];
    m
}

fn write_fixture_game(tmp: &TempDir, name: &str, version: (u8, u8), script: &[u8]) -> PathBuf {
    let dir = tmp.path.join(name);
    let mut params = ParamsSpec::new(version);
    params.screen = (1280, 720);
    params.given_name = "SyntheticGiven".into();
    params.family_name = "SyntheticFamily".into();
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let assets = vec![AssetSpec::new("scr", "main.scr", script)];
    write_game_dir(&dir, &params, &message_fixture(), &assets);
    dir
}

fn runtime_for(dir: &Path) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn runtime_at_text_save(dir: &Path) -> HeadlessRuntime {
    let mut runtime = runtime_for(dir);
    runtime.vm.script_index = Some(0);
    runtime.vm.current_position = TEXT_OFFSET as usize;
    runtime.vm.pc = TEXT_OFFSET as usize;
    runtime.vm.vars.set(105, 321).unwrap();
    runtime.vm.vars.set(54, TEXT_OFFSET.into()).unwrap();
    runtime.vm.vars.set(511, -77).unwrap();
    runtime
}

fn app_for(dir: &Path, save_dir: &Path, config: Option<&Path>) -> InteractiveApp {
    let runtime = runtime_for(dir);
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_path: config.map(|p| p.to_string_lossy().into_owned()),
            config_enabled: config.is_some(),
            show_title_menu: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    app.present_frame().unwrap();
    app
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<String> {
    diags.iter().map(|d| d.code.clone()).collect()
}

fn has_diag(diags: &[Diagnostic], code: &str) -> bool {
    diags.iter().any(|d| d.code == code)
}

fn has_event(runtime: &HeadlessRuntime, kind: &str) -> bool {
    runtime.events().iter().any(|event| event.kind == kind)
}

fn event_with_field(
    runtime: &HeadlessRuntime,
    kind: &str,
    field: &str,
    expected: Value,
) -> bool {
    runtime.events().iter().any(|event| {
        event.kind == kind && event.data.get(field) == Some(&expected)
    })
}

fn make_dat(
    banner: [u8; 32],
    seed: u32,
    title: &str,
    comment: &str,
    save_point: u32,
    vars: &[i32; ORIGINAL_SAVE_VARIABLE_COUNT],
    ids: Vec<u32>,
) -> OriginalSaveDat {
    OriginalSaveDat::from_text(banner, seed, title, comment, 0, save_point, vars, ids).unwrap()
}

fn small_bmp_frame() -> FrameBuffer {
    let mut frame = FrameBuffer::new_with_clear(32, 18, [24, 96, 160, 255]).unwrap();
    frame.fill_rect(0, 0, 16, 9, [220, 80, 40, 255]);
    frame
}

fn write_original_pair(
    save_dir: &Path,
    stem: &str,
    dat: &OriginalSaveDat,
    with_bmp: bool,
    mtime: Option<i64>,
) {
    fs::create_dir_all(save_dir).unwrap();
    let dat_path = save_dir.join(format!("{stem}.dat"));
    fs::write(&dat_path, encode_original_save_dat(dat).unwrap()).unwrap();
    if let Some(mtime) = mtime {
        set_file_mtime_unix(&dat_path, mtime).unwrap();
    }
    if with_bmp {
        let bmp = encode_original_bmp_frame(&small_bmp_frame()).unwrap();
        fs::write(save_dir.join(format!("{stem}.bmp")), bmp).unwrap();
    }
}

#[test]
fn merged_inventory_precedence_metadata_bmp_mtime_and_diagnostics() {
    let tmp = TempDir::new("orig_inventory");
    let game = write_fixture_game(&tmp, "game", (5, 8), &script_single_text());
    let save_dir = tmp.path.join("Save");
    let banner = banner(0);
    let mut vars = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
    vars[54] = TEXT_OFFSET;
    vars[511] = -123;
    let store = SaveStore::new(&game, Some(&save_dir))
        .with_original_save_banner(banner);

    // Native slot 1 + original slot 1: native wins.
    let native_meta = kaguya_native::persistence::SlotMetadata {
        slot: 1,
        title: "Native Title".into(),
        comment: Some("Native comment".into()),
        date: "26/12/27 21:41".into(),
        place: None,
        script_index: Some(0),
        script_name: Some("main.scr".into()),
        pc: Some(TEXT_OFFSET as usize),
        position: Some(0),
        tick: 0,
        time: 0.0,
        thumbnail: None,
        save_point: None,
    };
    let state = json!({"format": "kaguya-headless-state-v1"});
    store
        .save_slot_family_v58(SlotFamily::Normal, 1, &state, native_meta.clone(), None, None)
        .unwrap();
    write_original_pair(
        &save_dir,
        "save0001_01",
        &make_dat(banner, 0x1111, "Original One", "Original comment", 0, &vars, vec![2, 5]),
        true,
        Some(LOCAL_EPOCH),
    );

    // Original-only normal slot 9 (page 2 row 1) with valid BMP.
    write_original_pair(
        &save_dir,
        "save0002_01",
        &make_dat(banner, 0x2222, "Original Nine", "", 0, &vars, vec![7]),
        true,
        Some(LOCAL_EPOCH),
    );

    // Uppercase filename + sidecar normal slot 8 should decode case-insensitively.
    let upper_dat = save_dir.join("SAVE0001_08.DAT");
    fs::write(
        &upper_dat,
        encode_original_save_dat(&make_dat(banner, 0x3333, "Upper Eight", "Upper", 0, &vars, vec![]))
            .unwrap(),
    )
    .unwrap();
    set_file_mtime_unix(&upper_dat, LOCAL_EPOCH).unwrap();
    fs::write(
        save_dir.join("SAVE0001_08.BMP"),
        encode_original_bmp_frame(&small_bmp_frame()).unwrap(),
    )
    .unwrap();

    // Quick slot 2 with corrupt BMP: valid slot, missing preview.
    write_original_pair(
        &save_dir,
        "qsave02",
        &make_dat(banner, 0x4444, "Quick Two", "Quick comment", 0, &vars, vec![1]),
        false,
        Some(LOCAL_EPOCH),
    );
    fs::write(save_dir.join("qsave02.bmp"), b"not-a-bmp").unwrap();

    // Auto slot 8 valid; wrong banner auto1 invalid under expected banner;
    // truncated normal file invalid; out-of-range filename ignored.
    write_original_pair(
        &save_dir,
        "asave08",
        &make_dat(banner, 0x5555, "Auto Eight", "", 0, &vars, vec![9]),
        true,
        Some(LOCAL_EPOCH),
    );
    let mut wrong_banner = banner;
    wrong_banner[0] ^= 0x55;
    fs::write(
        save_dir.join("asave01.dat"),
        encode_original_save_dat(&make_dat(wrong_banner, 0x6666, "Wrong Banner", "", 0, &vars, vec![]))
            .unwrap(),
    )
    .unwrap();
    fs::write(save_dir.join("save0003_01.dat"), b"truncated").unwrap();
    fs::write(save_dir.join("save0051_01.dat"), b"ignored").unwrap();

    let mut store_tz = store.clone();
    store_tz.original_timezone_offset = Some(3600);
    let expected_time = format_unix_timestamp_with_offset(LOCAL_EPOCH, 3600);

    let (normal, diags) =
        store_tz.list_merged_slots_for_family_v58(SlotFamily::Normal, "is_new");
    assert_eq!(normal.len(), 400);
    assert_eq!(normal[0].slot, 1);
    let slot1 = &normal[0];
    assert!(slot1.exists);
    assert_eq!(slot1.origin, SlotOrigin::Native);
    assert!(slot1.original_present);
    assert!(!slot1.read_only);
    assert_eq!(slot1.thumbnail_kind, SlotThumbnailKind::NativePng);
    assert_eq!(slot1.metadata.as_ref().unwrap().title, "Native Title");

    let slot8 = &normal[7];
    assert_eq!(slot8.origin, SlotOrigin::Original);
    assert!(slot8.read_only);
    assert!(slot8.original_present);
    assert_eq!(slot8.thumbnail_kind, SlotThumbnailKind::OriginalBmp);
    assert_eq!(slot8.metadata.as_ref().unwrap().title, "Upper Eight");
    assert_eq!(slot8.metadata.as_ref().unwrap().date, expected_time);

    let slot9 = &normal[8];
    assert_eq!(slot9.origin, SlotOrigin::Original);
    assert!(slot9.read_only);
    assert_eq!(slot9.thumbnail_kind, SlotThumbnailKind::OriginalBmp);
    assert_eq!(slot9.metadata.as_ref().unwrap().title, "Original Nine");
    assert_eq!(slot9.metadata.as_ref().unwrap().comment, None);
    assert_eq!(slot9.metadata.as_ref().unwrap().display_caption(), "Original Nine");
    assert_eq!(slot9.metadata.as_ref().unwrap().date, expected_time);
    assert_eq!(
        slot9.metadata.as_ref().unwrap().thumbnail.as_deref(),
        Some("save0002_01.bmp")
    );
    assert!(!slot9.is_new);

    // Invalid original file does not replace/remove native slot and emits diagnostics.
    assert!(!normal[8].is_new);
    let codes = diag_codes(&diags);
    assert!(codes.contains(&"persistence.original_save_precedence_native".into()));
    assert!(codes.contains(&"persistence.original_save_invalid".into()));
    assert!(codes.contains(&"persistence.original_save_parsed".into()));

    let (quick, quick_diags) =
        store_tz.list_merged_slots_for_family_v58(SlotFamily::Quick, "is_new");
    let quick2 = &quick[1];
    assert_eq!(quick2.origin, SlotOrigin::Original);
    assert_eq!(quick2.thumbnail_kind, SlotThumbnailKind::Missing);
    assert_eq!(quick2.metadata.as_ref().unwrap().title, "Quick Two");
    assert_eq!(quick2.metadata.as_ref().unwrap().display_caption(), "Quick comment");
    assert!(has_diag(&quick_diags, "persistence.original_save_bmp_invalid"));
    assert!(quick[0].metadata.is_none() || !quick[0].exists);
    assert!(has_diag(&diags, "persistence.original_save_invalid"));

    let (auto, auto_diags) =
        store_tz.list_merged_slots_for_family_v58(SlotFamily::Auto, "is_new");
    assert_eq!(auto.len(), 8);
    let auto8 = &auto[7];
    assert_eq!(auto8.origin, SlotOrigin::Original);
    assert_eq!(auto8.thumbnail_kind, SlotThumbnailKind::OriginalBmp);
    assert_eq!(auto8.metadata.as_ref().unwrap().title, "Auto Eight");
    assert!(has_diag(&auto_diags, "persistence.original_save_invalid"));

    // Native metadata unchanged by original layering.
    let loaded_native = store.load_slot_family_v58(SlotFamily::Normal, 1).unwrap();
    assert_eq!(loaded_native.metadata.title, "Native Title");
    // Unrelated/unrecognized files untouched.
    assert_eq!(fs::read(save_dir.join("save0051_01.dat")).unwrap(), b"ignored");
}

#[test]
fn config_new_fields_backcompat_warnings_and_ui_toggle_persists_without_touching_originals() {
    let tmp = TempDir::new("orig_config");
    let game = write_fixture_game(&tmp, "game", (5, 8), &script_single_text());
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    let banner = banner(2);
    let original_bytes = encode_original_save_dat(&make_dat(
        banner,
        0x1111,
        "Sentinel Original",
        "Keep",
        0,
        &[0i32; ORIGINAL_SAVE_VARIABLE_COUNT],
        vec![],
    ))
    .unwrap();
    fs::write(save_dir.join("save0001_01.dat"), &original_bytes).unwrap();

    // Legacy configs without new keys keep safe defaults and round-trip.
    let legacy_v1 = json!({
        "format": CONFIG_FORMAT,
        "config_version": 1,
        "auto_delay_frames": 30,
        "audio": false,
        "read_text": ["0|A|B"],
        "unknown_future_key": {"ignored": true}
    });
    let (legacy, warnings) = GameConfig::from_json_with_warnings(&legacy_v1).unwrap();
    assert!(warnings.is_empty());
    assert!(legacy.original_save_export);
    assert!(!legacy.original_save_delete);
    assert!(legacy.original_save_banner_hex.is_none());
    assert_eq!(legacy.auto_wait, None);
    let restored = GameConfig::from_json(&legacy.to_json()).unwrap();
    assert_eq!(restored, legacy);

    let valid_hex = hex_bytes(&banner);
    let custom = json!({
        "format": CONFIG_FORMAT,
        "config_version": CONFIG_VERSION,
        "original_save_export": false,
        "original_save_delete": true,
        "original_save_banner_hex": valid_hex,
        "unknown_key": 42
    });
    let parsed = GameConfig::from_json(&custom).unwrap();
    assert!(!parsed.original_save_export);
    assert!(parsed.original_save_delete);
    assert_eq!(parsed.original_save_banner_hex.as_deref(), Some(valid_hex.as_str()));
    assert_eq!(GameConfig::from_json(&parsed.to_json()).unwrap(), parsed);

    let invalid_hex = json!({
        "format": CONFIG_FORMAT,
        "config_version": CONFIG_VERSION,
        "original_save_banner_hex": "abcd"
    });
    let (invalid, warnings) = GameConfig::from_json_with_warnings(&invalid_hex).unwrap();
    assert!(invalid.original_save_banner_hex.is_none());
    assert!(warnings.iter().any(|w| w.contains("decodes to 2 bytes")));

    let conflict = json!({
        "format": CONFIG_FORMAT,
        "config_version": CONFIG_VERSION,
        "original_save_banner_hex": valid_hex,
        "original_save_banner_file": "/tmp/ignored-banner.bin"
    });
    let (conflict_cfg, warnings) = GameConfig::from_json_with_warnings(&conflict).unwrap();
    assert!(conflict_cfg.original_save_banner_hex.is_none());
    assert!(conflict_cfg.original_save_banner_file.is_none());
    assert!(warnings.iter().any(|w| w.contains("mutually exclusive")));

    // App config toggle persists native config only; original file untouched.
    let config_path = save_dir.join("native_config.json");
    let initial = json!({
        "format": CONFIG_FORMAT,
        "config_version": CONFIG_VERSION,
        "original_save_export": true,
        "original_save_banner_hex": valid_hex,
        "audio": false,
        "font": false
    });
    fs::write(&config_path, serde_json::to_string_pretty(&initial).unwrap()).unwrap();
    let mut app = app_for(&game, &save_dir, Some(&config_path));
    assert!(app.save_store.original_save_export);
    assert_eq!(app.original_banner_source, "config");
    assert!(app.original_banner_available);
    app.open_system_page(SystemPage::Config, 0);
    let options = app.system_menu_options();
    let toggle_index = options
        .iter()
        .position(|option| option == "Original Export: ON")
        .expect("export toggle row");
    let banner_index = options
        .iter()
        .position(|option| option.starts_with("Original Banner: config"))
        .expect("banner status row");
    assert!(banner_index < options.len());
    app.system_selected_index = toggle_index;
    let scans_before = app.slot_entries_scan_count();
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.save_store.original_save_export);
    assert_eq!(app.slot_entries_scan_count(), scans_before);
    assert!(has_event(&app.runtime, "original_save_export_toggled"));
    assert!(event_with_field(
        &app.runtime,
        "original_save_export_toggled",
        "enabled",
        json!(false)
    ));
    assert!(has_diag(app.runtime.diagnostics(), "app.original_save_export_toggled"));
    let saved = GameConfig::load(&config_path).unwrap();
    assert!(!saved.original_save_export);
    assert_eq!(fs::read(save_dir.join("save0001_01.dat")).unwrap(), original_bytes);
    assert_eq!(
        app.system_menu_options()
            .iter()
            .filter(|option| option.as_str() == "Original Export: OFF")
            .count(),
        1
    );

    // Config invalid warnings surface as app diagnostics on load.
    let warn_path = save_dir.join("warn_config.json");
    fs::write(
        &warn_path,
        serde_json::to_string_pretty(&json!({
            "format": CONFIG_FORMAT,
            "config_version": CONFIG_VERSION,
            "original_save_banner_hex": "abcd"
        }))
        .unwrap(),
    )
    .unwrap();
    let warn_app = app_for(&game, &save_dir, Some(&warn_path));
    assert!(has_diag(
        warn_app.runtime.diagnostics(),
        "app.config_original_save_warning"
    ));
}

#[test]
fn export_conflict_atomicity_seed_mtime_fallback_and_toggle_off() {
    let tmp = TempDir::new("orig_export");
    let game = write_fixture_game(&tmp, "game", (5, 8), &script_single_text());
    let save_dir = tmp.path.join("Save");
    let banner = banner(1);
    let mut store = SaveStore::new(&game, Some(&save_dir)).with_original_save_banner(banner);
    store.original_save_seed = Some(0x1234);
    store.original_timezone_offset = Some(3600);
    let mut runtime = runtime_at_text_save(&game);
    let frame = small_bmp_frame();
    let mut meta = kaguya_native::persistence::SlotMetadata {
        slot: 1,
        title: "Export Title".into(),
        comment: Some("Export Comment".into()),
        date: "26/12/27 21:41".into(),
        place: None,
        script_index: Some(0),
        script_name: Some("main.scr".into()),
        pc: Some(TEXT_OFFSET as usize),
        position: Some(TEXT_OFFSET as usize),
        tick: 0,
        time: 0.0,
        thumbnail: None,
        save_point: None,
    };
    let saved = store
        .save_runtime_slot_family_v58_with_metadata(
            SlotFamily::Normal,
            &mut runtime,
            1,
            meta.clone(),
            Some(&frame),
            Some(&json!({"read_command_ids": [3, 1, 3]})),
        )
        .unwrap();
    assert_eq!(saved.title, "Export Title");
    let dat_path = save_dir.join("save0001_01.dat");
    let bmp_path = save_dir.join("save0001_01.bmp");
    assert!(dat_path.is_file() && bmp_path.is_file());
    let bytes = fs::read(&dat_path).unwrap();
    let parsed = parse_original_save_dat(&bytes, &banner).unwrap();
    assert_eq!(parsed.seed, 0x1234);
    assert!(parsed.seed <= 0x7FFF);
    assert_eq!(parsed.title, "Export Title");
    assert_eq!(parsed.comment, "Export Comment");
    assert_eq!(parsed.script_index, 0);
    assert_eq!(parsed.save_point_index, 0);
    assert_eq!(parsed.command_ids, vec![3, 1]);
    assert_eq!(parsed.variables[105], 321);
    assert_eq!(parsed.variables[511], -77);
    let expected_epoch = stored_timestamp_to_epoch_with_offset("26/12/27 21:41", 3600).unwrap();
    let mtime = fs::metadata(&dat_path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    assert_eq!(mtime, expected_epoch);
    assert!(has_diag(runtime.diagnostics(), "original_save.mtime_applied"));
    assert!(has_event(&runtime, "original_save_export"));
    assert!(event_with_field(
        &runtime,
        "original_save_export",
        "action",
        json!("exported")
    ));
    // Reimport (read-only) displays the same local timestamp.
    let entry = read_original_save_entry_with_tz(&save_dir.join("save0001_01.dat"), Some(3600));
    assert_eq!(entry.timestamp, "26/12/27 21:41");
    let bmp = parse_original_bmp(&fs::read(&bmp_path).unwrap()).unwrap();
    assert_eq!(bmp.width, 294);
    assert_eq!(bmp.height, 166);

    // Conflict without explicit permission: native JSON updates, originals intact.
    let original_dats = fs::read(&dat_path).unwrap();
    let original_bmp = fs::read(&bmp_path).unwrap();
    meta.title = "Second Export".into();
    store
        .save_runtime_slot_family_v58_with_metadata(
            SlotFamily::Normal,
            &mut runtime,
            1,
            meta.clone(),
            Some(&frame),
            None,
        )
        .unwrap();
    assert_eq!(fs::read(&dat_path).unwrap(), original_dats);
    assert_eq!(fs::read(&bmp_path).unwrap(), original_bmp);
    assert!(has_diag(runtime.diagnostics(), "original_save.export_conflict_blocked"));
    assert!(has_diag(runtime.diagnostics(), "original_save.original_overwrite_not_confirmed"));
    assert!(has_event(&runtime, "original_save_overwrite_blocked"));
    assert!(event_with_field(
        &runtime,
        "original_save_export",
        "action",
        json!("blocked_conflict")
    ));
    let native = store.load_slot_family_v58(SlotFamily::Normal, 1).unwrap();
    assert_eq!(native.metadata.title, "Second Export");

    // Explicit permission allows overwrite.
    store.original_save_overwrite = true;
    meta.title = "Confirmed Export".into();
    store
        .save_runtime_slot_family_v58_with_metadata(
            SlotFamily::Normal,
            &mut runtime,
            1,
            meta.clone(),
            Some(&frame),
            None,
        )
        .unwrap();
    let overwritten = parse_original_save_dat(&fs::read(&dat_path).unwrap(), &banner).unwrap();
    assert_eq!(overwritten.title, "Confirmed Export");
    assert!(fs::read(&dat_path).unwrap() != original_dats);

    // Validation failure with overwrite permission leaves existing original untouched.
    let before_failure = fs::read(&dat_path).unwrap();
    let mut bad_runtime = runtime_at_text_save(&game);
    bad_runtime.vm.vars.set(54, 0x123456).unwrap();
    bad_runtime.vm.current_position = 0x123456;
    meta.title = "Bad Script Position".into();
    store
        .save_runtime_slot_family_v58_with_metadata(
            SlotFamily::Normal,
            &mut bad_runtime,
            1,
            meta.clone(),
            Some(&frame),
            None,
        )
        .unwrap();
    assert_eq!(fs::read(&dat_path).unwrap(), before_failure);
    assert!(has_diag(bad_runtime.diagnostics(), "original_save.export_failed"));

    // Invalid metadata date falls back to injected current write time with diagnostic.
    store.original_save_overwrite = false;
    store.original_save_clock_epoch = Some(LOCAL_EPOCH);
    let mut fallback_meta = meta.clone();
    fallback_meta.date = "not-a-date".into();
    let mut runtime2 = runtime_at_text_save(&game);
    store
        .save_runtime_slot_family_v58_with_metadata(
            SlotFamily::Normal,
            &mut runtime2,
            2,
            fallback_meta,
            Some(&frame),
            None,
        )
        .unwrap();
    let fallback_path = save_dir.join("save0001_02.dat");
    assert!(fallback_path.is_file());
    let fallback_mtime = fs::metadata(&fallback_path)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    assert_eq!(fallback_mtime, LOCAL_EPOCH);
    assert!(has_diag(runtime2.diagnostics(), "original_save.mtime_set_failed"));

    // Export toggle off writes no original sidecars, native JSON still saved.
    store.original_save_export = false;
    let mut runtime3 = runtime_at_text_save(&game);
    meta.date = "26/12/27 21:41".into();
    meta.title = "Toggle Off".into();
    store
        .save_runtime_slot_family_v58_with_metadata(
            SlotFamily::Normal,
            &mut runtime3,
            3,
            meta,
            Some(&frame),
            None,
        )
        .unwrap();
    assert!(store.slot_path_for_v58(SlotFamily::Normal, 3).unwrap().is_file());
    assert!(!save_dir.join("save0001_03.dat").exists());
    assert!(!save_dir.join("save0001_03.bmp").exists());

    // Banner unavailable skips export but native save succeeds.
    let no_banner_dir = tmp.path.join("NoBanner");
    let no_banner_store = SaveStore::new(&game, Some(&no_banner_dir));
    let mut runtime4 = runtime_at_text_save(&game);
    no_banner_store
        .save_runtime_slot_family_v58(
            SlotFamily::Normal,
            &mut runtime4,
            1,
            Some(&frame),
            None,
        )
        .unwrap();
    assert!(no_banner_store.slot_path_for_v58(SlotFamily::Normal, 1).unwrap().is_file());
    assert!(!no_banner_dir.join("save0001_01.dat").exists());
    assert!(has_diag(runtime4.diagnostics(), "original_save.export_banner_unavailable"));
    assert_eq!(no_banner_store.describe_original_banner_source().0, "unavailable");

    // Explicit banner wins over discovery and reports configured source.
    let mut explicit_store = SaveStore::new(&game, Some(&save_dir));
    explicit_store.set_original_save_banner_with_source(banner, "configured");
    let (source, available) = explicit_store.describe_original_banner_source();
    assert!(available);
    assert_eq!(source, "configured");
    let discovery_store = SaveStore::new(&game, Some(&save_dir));
    let (source, available) = discovery_store.describe_original_banner_source();
    assert!(available);
    assert_eq!(source, "save0001_01.dat");
}

fn read_original_save_entry_with_tz(
    path: &Path,
    offset: Option<i64>,
) -> kaguya_native::original_save::OriginalSaveEntry {
    let filename = path.file_name().unwrap().to_str().unwrap();
    let location = kaguya_native::original_save::parse_original_slot_filename(filename).unwrap();
    kaguya_native::original_save::read_original_save_entry_with_timezone(
        path, filename, location, None, offset,
    )
    .unwrap()
}

#[test]
fn original_load_direct_auto_choice_legacy_fallback_validation_and_block2() {
    let tmp = TempDir::new("orig_load");
    let game = write_fixture_game(&tmp, "game", (5, 8), &script_text_then_menu());
    let banner = banner(0);
    let mut vars = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
    vars[105] = 321;
    vars[42] = 12;
    vars[54] = TEXT_OFFSET;
    vars[511] = -99;

    let normal = make_dat(banner, 0x1111, "Normal Direct", "Comment", 0, &vars, vec![0, 2, 2, 5]);
    let mut runtime = runtime_for(&game);
    let info = runtime.load_original_save_dat(&normal, SlotFamily::Normal).unwrap();
    assert_eq!(info.save_point_index, 0);
    assert_eq!(info.save_table_index, 0);
    assert_eq!(info.resume_offset, TEXT_OFFSET as u32);
    assert!(!info.auto_relation_applied);
    assert!(!info.legacy_auto_fallback);
    assert_eq!(runtime.vm.script_index, Some(0));
    assert_eq!(runtime.vm.pc, TEXT_OFFSET as usize);
    assert_eq!(runtime.vm.vars.get(105).unwrap(), 321);
    assert_eq!(runtime.vm.vars.get(42).unwrap(), 12);
    assert_eq!(runtime.vm.vars.get(511).unwrap(), -99);
    assert_eq!(runtime.original_read_command_ids, vec![0, 2, 2, 5]);
    let codes = diag_codes(runtime.diagnostics());
    assert!(codes.contains(&"original_save.replay_direct".into()));
    assert!(codes.contains(&"runtime.original_save_loaded".into()));
    assert!(codes.contains(&"runtime.original_replay_note".into()));
    assert!(!codes.contains(&"original_save.auto_w1_fallback".into()));
    assert!(has_event(&runtime, "original_save_load"));
    assert!(has_event(&runtime, "original_save_load"));

    // Auto direct: w1=1 points at choice instruction 0x08, variable 54 holds preceding
    // text instruction offset 0x10 -> direct resolution resumes at the choice menu.
    let auto_direct = make_dat(banner, 0x2222, "Auto Direct", "", 1, &vars, vec![1]);
    let mut auto_runtime = runtime_for(&game);
    let auto_info = auto_runtime
        .load_original_save_dat(&auto_direct, SlotFamily::Auto)
        .unwrap();
    assert_eq!(auto_info.save_table_index, 1);
    assert_eq!(auto_info.resume_offset, MENU_OFFSET as u32);
    assert!(!auto_info.auto_relation_applied);
    assert!(!auto_info.legacy_auto_fallback);
    assert_eq!(auto_runtime.vm.pc, MENU_OFFSET as usize);
    assert!(has_diag(auto_runtime.diagnostics(), "original_save.replay_direct"));
    assert!(!has_diag(auto_runtime.diagnostics(), "original_save.auto_w1_fallback"));

    // Legacy auto fallback only when direct w1 resolution fails validation.
    let fallback_game = write_fixture_game(&tmp, "game_fallback", (5, 8), &script_with_two_text_saves());
    let mut fallback_vars = vars;
    fallback_vars[54] = MENU_OFFSET;
    let auto_fallback = make_dat(banner, 0x3333, "Auto Fallback", "", 2, &fallback_vars, vec![]);
    let mut fallback_runtime = runtime_for(&fallback_game);
    let fallback_info = fallback_runtime
        .load_original_save_dat(&auto_fallback, SlotFamily::Auto)
        .unwrap();
    assert_eq!(fallback_info.save_table_index, 1);
    assert_eq!(fallback_info.resume_offset, MENU_OFFSET as u32);
    assert!(fallback_info.auto_relation_applied);
    assert!(fallback_info.legacy_auto_fallback);
    assert!(has_diag(fallback_runtime.diagnostics(), "original_save.auto_w1_fallback"));
    assert!(has_diag(
        fallback_runtime.diagnostics(),
        "runtime.original_auto_save_w1_fallback"
    ));

    // Validation failures happen before any runtime mutation.
    let mut mismatch_vars = vars;
    mismatch_vars[54] = 0x60;
    let mismatch = make_dat(banner, 0x4444, "Mismatch", "", 0, &mismatch_vars, vec![]);
    let mut stable = runtime_at_text_save(&game);
    let before_script = stable.vm.script_index;
    let before_pc = stable.vm.pc;
    let before_vars = stable.vm.vars.snapshot();
    assert!(stable.load_original_save_dat(&mismatch, SlotFamily::Normal).is_err());
    assert_eq!(stable.vm.script_index, before_script);
    assert_eq!(stable.vm.pc, before_pc);
    assert_eq!(stable.vm.vars.snapshot(), before_vars);

    let out_of_range = make_dat(banner, 0x5555, "Out", "", 9, &vars, vec![]);
    assert!(stable.load_original_save_dat(&out_of_range, SlotFamily::Normal).is_err());
    let mut bad_script_vars = vars;
    bad_script_vars[54] = TEXT_OFFSET;
    let bad_script = OriginalSaveDat::from_text(
        banner,
        0x6666,
        "Bad Files",
        "",
        99,
        0,
        &bad_script_vars,
        vec![],
    )
    .unwrap();
    assert!(stable.load_original_save_dat(&bad_script, SlotFamily::Normal).is_err());

    // Old profile/build is rejected without touching original files or runtime.
    let old_game = write_fixture_game(&tmp, "old_game", (5, 7), &script_single_text());
    let old_save_dir = tmp.path.join("old_save");
    let old_dat = make_dat(banner, 0x7777, "Old", "", 0, &vars, vec![]);
    write_original_pair(&old_save_dir, "save0001_01", &old_dat, false, None);
    let old_path = old_save_dir.join("save0001_01.dat");
    let old_bytes = fs::read(&old_path).unwrap();
    let old_store = SaveStore::new(&old_game, Some(&old_save_dir)).with_original_save_banner(banner);
    let mut old_runtime = HeadlessRuntime::from_game_dir(
        &old_game,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("A".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    assert!(old_store
        .load_original_save_into_runtime(
            SlotFamily::Normal,
            1,
            Some(&banner),
            &mut old_runtime,
        )
        .is_err());
    assert_eq!(fs::read(&old_path).unwrap(), old_bytes);
}

#[test]
fn ui_original_cards_load_events_error_delete_bulk_and_overwrite_confirm() {
    let tmp = TempDir::new("orig_ui");
    let game = write_fixture_game(&tmp, "game", (5, 8), &script_text_then_menu());
    let save_dir = tmp.path.join("Save");
    let banner = banner(0);
    let mut vars = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
    vars[105] = 321;
    vars[54] = TEXT_OFFSET;
    vars[511] = -55;
    let dat1 = make_dat(banner, 0x1111, "Original One", "Card Caption", 0, &vars, vec![0, 1]);
    write_original_pair(&save_dir, "save0001_01", &dat1, true, Some(LOCAL_EPOCH));
    // Slot 2 has a valid file but mismatched save point -> load error.
    let bad = make_dat(banner, 0x2222, "Bad Slot", "Bad", 9, &vars, vec![]);
    write_original_pair(&save_dir, "save0001_02", &bad, false, Some(LOCAL_EPOCH));

    let mut app = app_for(&game, &save_dir, None);
    app.open_system_page(SystemPage::Load, 0);
    app.present_frame().unwrap();
    let card0 = app
        .last_save_load_hits
        .iter()
        .find(|hit| hit.index == kaguya_native::save_load::SAVE_LOAD_HIT_CARD_BASE)
        .expect("card 0 hit");
    assert!(card0.label.contains("Card Caption"), "label={}", card0.label);
    assert!(app
        .system_menu_options()
        .iter()
        .any(|option| option.contains("Card Caption") && !option.contains("Original One")));

    // Load original slot 1 through UI confirm.
    app.system_selected_index = 0;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.runtime.vm.pc, TEXT_OFFSET as usize);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 321);
    assert_eq!(app.runtime.vm.vars.get(511).unwrap(), -55);
    assert_eq!(app.runtime.original_read_command_ids, vec![0, 1]);
    assert!(!app.system_active);
    assert!(has_diag(app.runtime.diagnostics(), "app.original_slot_loaded"));
    assert!(has_diag(app.runtime.diagnostics(), "runtime.original_save_loaded"));
    assert!(has_event(&app.runtime, "load_slot"));
    assert!(has_event(&app.runtime, "original_save_load"));
    assert!(has_event(&app.runtime, "original_save_slot_loaded"));
    assert!(event_with_field(
        &app.runtime,
        "original_save_slot_loaded",
        "origin",
        json!("original")
    ));
    assert!(event_with_field(
        &app.runtime,
        "original_save_slot_loaded",
        "slot",
        json!(1)
    ));
    assert!(!save_dir.join("native_config.json").exists());
    assert!(!save_dir.join("unread.ini").exists());

    // Failed original load shows error prompt, preserves runtime state, emits events.
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Load, 0);
    app.system_selected_index = 1;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    let pc_before = app.runtime.vm.pc;
    let vars_before = app.runtime.vm.vars.snapshot();
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert_eq!(app.runtime.vm.pc, pc_before);
    assert_eq!(app.runtime.vm.vars.snapshot(), vars_before);
    assert!(has_diag(app.runtime.diagnostics(), "app.original_slot_load_failed"));
    assert!(event_with_field(
        &app.runtime,
        "save_load_error",
        "operation",
        json!("load")
    ));
    assert!(event_with_field(
        &app.runtime,
        "save_load_error",
        "origin",
        json!("original")
    ));
    // Dismiss error prompt.
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));

    // Delete original-only read-only blocked by default.
    app.open_system_page(SystemPage::Save, 0);
    app.save_store.original_save_delete = false;
    app.request_delete_slot(1);
    assert_ne!(app.system_page, SystemPage::ConfirmDeleteSlot);
    assert!(save_dir.join("save0001_01.dat").is_file());
    assert!(has_diag(app.runtime.diagnostics(), "app.original_slot_delete_blocked"));
    assert!(has_diag(app.runtime.diagnostics(), "original_save.delete_blocked_read_only"));
    assert!(event_with_field(
        &app.runtime,
        "original_save_deleted",
        "blocked_read_only",
        json!(true)
    ));

    // Explicit delete opt-in opens existing confirm and removes only pair files.
    fs::write(save_dir.join("unrelated.dat"), b"unrelated").unwrap();
    app.save_store.original_save_delete = true;
    app.request_delete_slot(1);
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteSlot);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!save_dir.join("save0001_01.dat").exists());
    assert!(!save_dir.join("save0001_01.bmp").exists());
    assert_eq!(fs::read(save_dir.join("unrelated.dat")).unwrap(), b"unrelated");
    assert!(has_diag(app.runtime.diagnostics(), "app.original_slot_deleted"));
    assert!(event_with_field(
        &app.runtime,
        "original_save_deleted",
        "deleted",
        json!(true)
    ));

    // Bulk delete default skips originals while deleting native JSON.
    write_original_pair(&save_dir, "save0001_03", &dat1, true, Some(LOCAL_EPOCH));
    write_original_pair(&save_dir, "save0001_04", &dat1, false, Some(LOCAL_EPOCH));
    app.save_store.original_save_delete = false;
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Save, 0);
    app.pending_family = SlotFamily::Normal;
    app.request_delete_all();
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteAll);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(save_dir.join("save0001_03.dat").is_file());
    assert!(save_dir.join("save0001_04.dat").is_file());
    assert!(has_diag(app.runtime.diagnostics(), "app.original_slot_delete_blocked"));

    // Overwrite confirm warns; cancel leaves originals/native untouched.
    write_original_pair(&save_dir, "save0001_05", &dat1, true, Some(LOCAL_EPOCH));
    write_original_pair(&save_dir, "save0001_06", &dat1, true, Some(LOCAL_EPOCH));
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Save, 0);
    app.system_selected_index = 4; // slot 5
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    assert!(app
        .system_message
        .as_deref()
        .unwrap_or("")
        .contains("original game's save"));
    assert!(has_diag(app.runtime.diagnostics(), "app.original_slot_overwrite_warning"));
    assert!(event_with_field(
        &app.runtime,
        "save_load_state",
        "event_action",
        json!("prompt_overwrite")
    ));
    let slot5_before = fs::read(save_dir.join("save0001_05.dat")).unwrap();
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert_eq!(fs::read(save_dir.join("save0001_05.dat")).unwrap(), slot5_before);
    assert!(!save_dir.join("slot_0005.json").exists());

    // Confirm overwrite writes native JSON and overwrites original via export.
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Save, 0);
    app.system_selected_index = 4;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(save_dir.join("slot_0005.json").is_file());
    assert_ne!(fs::read(save_dir.join("save0001_05.dat")).unwrap(), slot5_before);
    assert!(has_diag(app.runtime.diagnostics(), "original_save.exported"));
    // Export toggle off: overwrite confirm writes native only and leaves original.
    app.save_store.original_save_export = false;
    app.invalidate_slot_entries_cache();
    let slot6_before = fs::read(save_dir.join("save0001_06.dat")).unwrap();
    app.open_system_page(SystemPage::Save, 0);
    app.system_selected_index = 5;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(save_dir.join("slot_0006.json").is_file());
    assert_eq!(fs::read(save_dir.join("save0001_06.dat")).unwrap(), slot6_before);
}

#[test]
fn cli_import_export_roundtrip_errors_and_json_events() {
    let tmp = TempDir::new("orig_cli");
    let game = write_fixture_game(&tmp, "game", (5, 8), &script_single_text());
    let src_dir = tmp.path.join("src");
    let banner = banner(0);
    let mut vars = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
    vars[105] = 432;
    vars[54] = TEXT_OFFSET;
    vars[511] = -909;
    let dat = make_dat(banner, 0x2222, "CLI Original", "CLI Comment", 0, &vars, vec![0, 4]);
    write_original_pair(&src_dir, "save0002_03", &dat, true, Some(LOCAL_EPOCH));
    let src_dat = src_dir.join("save0002_03.dat");
    let src_bmp = src_dir.join("save0002_03.bmp");
    let src_dat_bytes = fs::read(&src_dat).unwrap();
    let src_bmp_bytes = fs::read(&src_bmp).unwrap();
    let src_mtime = fs::metadata(&src_dat)
        .unwrap()
        .modified()
        .unwrap()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs() as i64;
    let native_dir = tmp.path.join("native");
    let bin = env!("CARGO_BIN_EXE_kaguya-native");

    let import = Command::new(bin)
        .args([
            "save",
            "import",
            game.to_str().unwrap(),
            src_dat.to_str().unwrap(),
            "--save-dir",
            native_dir.to_str().unwrap(),
            "--family",
            "normal",
            "--slot",
            "11",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        import.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&import.stderr)
    );
    let import_json: Value = serde_json::from_slice(&import.stdout).unwrap();
    assert_eq!(import_json["action"], json!("imported"));
    assert_eq!(import_json["source_untouched"], json!(true));
    assert_eq!(import_json["thumbnail_converted"], json!(true));
    assert!(import_json["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == json!("original_save_imported")));
    let native_json_path = native_dir.join("slot_0011.json");
    assert!(native_json_path.is_file());
    assert!(native_dir.join("slot_0011.png").is_file());
    // Source untouched.
    assert_eq!(fs::read(&src_dat).unwrap(), src_dat_bytes);
    assert_eq!(fs::read(&src_bmp).unwrap(), src_bmp_bytes);
    assert_eq!(
        fs::metadata(&src_dat)
            .unwrap()
            .modified()
            .unwrap()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_secs() as i64,
        src_mtime
    );
    let store = SaveStore::new(&game, Some(&native_dir));
    let loaded_native = store.load_slot_family_v58(SlotFamily::Normal, 11).unwrap();
    assert_eq!(loaded_native.metadata.title, "CLI Original");
    assert_eq!(loaded_native.metadata.comment.as_deref(), Some("CLI Comment"));
    let expected_ts = format_unix_timestamp_with_offset(LOCAL_EPOCH, 0);
    // Compare against host local display used by CLI (same process TZ).
    let source_entry = read_original_save_entry_with_tz(&src_dat, None);
    assert_eq!(loaded_native.metadata.date, source_entry.timestamp);
    let _ = expected_ts;

    // Refuse existing target without --overwrite.
    let existing_bytes = fs::read(&native_json_path).unwrap();
    let refused = Command::new(bin)
        .args([
            "save",
            "import",
            game.to_str().unwrap(),
            src_dat.to_str().unwrap(),
            "--save-dir",
            native_dir.to_str().unwrap(),
            "--family",
            "normal",
            "--slot",
            "11",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(refused.status.code(), Some(1));
    let refused_json: Value = serde_json::from_slice(&refused.stdout).unwrap();
    assert_eq!(refused_json["imported"], json!(false));
    assert!(String::from_utf8_lossy(&refused.stderr).is_empty() || refused_json["error"].is_string());
    assert_eq!(fs::read(&native_json_path).unwrap(), existing_bytes);

    // Overwrite allowed.
    let overwrite = Command::new(bin)
        .args([
            "save",
            "import",
            game.to_str().unwrap(),
            src_dat.to_str().unwrap(),
            "--save-dir",
            native_dir.to_str().unwrap(),
            "--family",
            "normal",
            "--slot",
            "11",
            "--overwrite",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(overwrite.status.success());

    // Export native JSON to original pair.
    let export_dir = tmp.path.join("exported");
    let export = Command::new(bin)
        .args([
            "save",
            "export",
            game.to_str().unwrap(),
            native_json_path.to_str().unwrap(),
            "--out-dir",
            export_dir.to_str().unwrap(),
            "--banner-hex",
            &hex_bytes(&banner),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        export.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&export.stderr)
    );
    let export_json: Value = serde_json::from_slice(&export.stdout).unwrap();
    assert_eq!(export_json["exported"], json!(true));
    assert_eq!(export_json["banner_source"], json!("cli"));
    assert_eq!(export_json["mtime_applied"], json!(true));
    assert!(export_json["events"]
        .as_array()
        .unwrap()
        .iter()
        .any(|e| e["kind"] == json!("original_save_export")));
    let exported_dat = export_dir.join("save0002_03.dat");
    let exported_bmp = export_dir.join("save0002_03.bmp");
    assert!(exported_dat.is_file() && exported_bmp.is_file());
    let round = parse_original_save_dat(&fs::read(&exported_dat).unwrap(), &banner).unwrap();
    assert_eq!(round.title, "CLI Original");
    assert_eq!(round.comment, "CLI Comment");
    assert_eq!(round.script_index, 0);
    assert_eq!(round.save_point_index, 0);
    assert_eq!(round.variables[105], 432);
    assert_eq!(round.variables[511], -909);
    assert_eq!(round.command_ids, vec![0, 4]);
    let round_entry = read_original_save_entry_with_tz(&exported_dat, None);
    assert_eq!(round_entry.timestamp, source_entry.timestamp);

    // Conflict-protected export refuses existing target without flag.
    let exported_before = fs::read(&exported_dat).unwrap();
    let blocked = Command::new(bin)
        .args([
            "save",
            "export",
            game.to_str().unwrap(),
            native_json_path.to_str().unwrap(),
            "--out-dir",
            export_dir.to_str().unwrap(),
            "--banner-hex",
            &hex_bytes(&banner),
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(blocked.status.code(), Some(1));
    let blocked_json: Value = serde_json::from_slice(&blocked.stdout).unwrap();
    assert_eq!(blocked_json["blocked"], json!(true));
    assert_eq!(fs::read(&exported_dat).unwrap(), exported_before);
    let allowed = Command::new(bin)
        .args([
            "save",
            "export",
            game.to_str().unwrap(),
            native_json_path.to_str().unwrap(),
            "--out-dir",
            export_dir.to_str().unwrap(),
            "--banner-hex",
            &hex_bytes(&banner),
            "--overwrite-original",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(allowed.status.success());

    // Malformed original import fails nonzero and leaves no native JSON.
    let bad_dir = tmp.path.join("bad");
    fs::create_dir_all(&bad_dir).unwrap();
    let bad_dat = bad_dir.join("save0001_01.dat");
    fs::write(&bad_dat, b"truncated").unwrap();
    let bad_target = tmp.path.join("bad_native");
    let bad = Command::new(bin)
        .args([
            "save",
            "import",
            game.to_str().unwrap(),
            bad_dat.to_str().unwrap(),
            "--save-dir",
            bad_target.to_str().unwrap(),
            "--family",
            "normal",
            "--slot",
            "1",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(1));
    assert!(!bad_target.join("slot_0001.json").exists());

    // Old profile import fails nonzero without writing native JSON.
    let old_script = build_script(
        &[instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let old_game = write_fixture_game(&tmp, "old_game", (5, 7), &old_script);
    let old_target = tmp.path.join("old_native");
    let old_import = Command::new(bin)
        .args([
            "save",
            "import",
            old_game.to_str().unwrap(),
            src_dat.to_str().unwrap(),
            "--save-dir",
            old_target.to_str().unwrap(),
            "--family",
            "normal",
            "--slot",
            "11",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(old_import.status.code(), Some(1));
    assert!(!old_target.join("slot_0011.json").exists());

    // save dir --merged includes additive merged inventory/precedence diagnostics.
    let merged = Command::new(bin)
        .args([
            "save",
            "dir",
            native_dir.to_str().unwrap(),
            "--merged",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(merged.status.success());
    let merged_json: Value = serde_json::from_slice(&merged.stdout).unwrap();
    // copy a valid original into native dir so both native+original exist
    fs::write(native_dir.join("save0002_03.dat"), &src_dat_bytes).unwrap();
    let merged2 = Command::new(bin)
        .args([
            "save",
            "dir",
            native_dir.to_str().unwrap(),
            "--merged",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(merged2.status.success());
    let merged2_json: Value = serde_json::from_slice(&merged2.stdout).unwrap();
    assert!(merged_json["entries"].is_array());
    assert!(merged2_json["merged_slots"].is_array());
    assert!(merged2_json["precedence_diagnostics"].is_array());
    assert!(merged2_json["merged_slots"]
        .as_array()
        .unwrap()
        .iter()
        .any(|entry| entry["slot"] == json!(11)
            && entry["origin"] == json!("native")
            && entry["original_present"] == json!(true)));
}

#[test]
fn cli_play_and_run_original_toggle_delete_and_json_fields() {
    let tmp = TempDir::new("orig_cli_play");
    let game = write_fixture_game(&tmp, "game", (5, 8), &script_single_text());
    let save_dir = tmp.path.join("Save");
    let banner = banner(0);
    let dat = make_dat(
        banner,
        0x1111,
        "Play Original",
        "Comment",
        0,
        &{
            let mut vars = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
            vars[54] = TEXT_OFFSET;
            vars
        },
        vec![0],
    );
    write_original_pair(&save_dir, "save0001_01", &dat, true, Some(LOCAL_EPOCH));
    let bin = env!("CARGO_BIN_EXE_kaguya-native");

    let play = Command::new(bin)
        .args([
            "play",
            game.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--no-audio",
            "--no-font",
            "--save-dir",
            save_dir.to_str().unwrap(),
            "--no-config",
            "--original-save-export",
            "--original-delete",
            "--original-banner-hex",
            &hex_bytes(&banner),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        play.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&play.stderr)
    );
    let play_json: Value = serde_json::from_slice(&play.stdout).unwrap();
    assert_eq!(play_json["original_save_export"], json!(true));
    assert_eq!(play_json["original_save_delete"], json!(true));
    assert_eq!(play_json["original_banner_source"], json!("cli"));
    assert_eq!(play_json["original_banner_available"], json!(true));
    assert_eq!(play_json["original_slots"]["entries"][0]["dat"]["title"], json!("Play Original"));
    assert_eq!(play_json["original_export"]["enabled"], json!(true));
    assert_eq!(play_json["original_export"]["delete_enabled"], json!(true));
    assert!(play_json["slots"].is_array());

    // No-original-export + env banner precedence (CLI over env if both).
    let play2 = Command::new(bin)
        .args([
            "play",
            game.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--no-audio",
            "--no-font",
            "--save-dir",
            save_dir.to_str().unwrap(),
            "--no-config",
            "--no-original-save-export",
            "--json",
        ])
        .env("KAGUYA_ORIGINAL_SAVE_BANNER_HEX", hex_bytes(&banner))
        .output()
        .unwrap();
    assert!(play2.status.success());
    let play2_json: Value = serde_json::from_slice(&play2.stdout).unwrap();
    assert_eq!(play2_json["original_save_export"], json!(false));
    assert_eq!(play2_json["original_banner_source"], json!("env"));
    assert_eq!(play2_json["original_save_delete"], json!(false));

    // run accepts parity options and reports toggle state.
    let run = Command::new(bin)
        .args([
            "run",
            game.to_str().unwrap(),
            "--steps",
            "1",
            "--save-dir",
            save_dir.to_str().unwrap(),
            "--original-banner-hex",
            &hex_bytes(&banner),
            "--no-original-save-export",
            "--original-delete",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        run.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&run.stderr)
    );
    let run_json: Value = serde_json::from_slice(&run.stdout).unwrap();
    assert_eq!(run_json["original_save_export"], json!(false));
    assert_eq!(run_json["original_save_delete"], json!(true));
    assert_eq!(run_json["original_save_banner_available"], json!(true));

    // Invalid banner length is a CLI usage/parse error (exit 2).
    let bad = Command::new(bin)
        .args([
            "play",
            game.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--original-banner-hex",
            "abcd",
            "--json",
        ])
        .output()
        .unwrap();
    assert_eq!(bad.status.code(), Some(2));
}
