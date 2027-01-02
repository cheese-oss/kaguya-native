#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;
use std::process::Command;

use common::*;
use kaguya_native::binary::Diagnostic;
use kaguya_native::original_save::{
    ORIGINAL_BMP_FILE_SIZE, ORIGINAL_BMP_HEADER_SIZE, ORIGINAL_BMP_HEIGHT, ORIGINAL_BMP_STRIDE,
    ORIGINAL_BMP_WIDTH, ORIGINAL_SAVE_BLOCK1_LEN, ORIGINAL_SAVE_VARIABLE_COUNT, OriginalSaveDat,
    decode_original_cp932, encode_original_bmp_frame, encode_original_bmp_rgb,
    encode_original_cp932, encode_original_save_dat, original_slot_bmp_filename,
    original_slot_dat_filename, parse_original_bmp, parse_original_save_dat, parse_original_save_dat_any_banner,
    parse_original_slot_filename, resolve_original_export_save_point,
    resolve_original_import_save_point,
};
use kaguya_native::persistence::{
    SaveStore, SlotFamily, UnreadFlags, UnreadLayout, command_ids_read_signatures,
    encode_unread_ini, parse_unread_ini,
};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use serde_json::{Value, json};

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    // v5.8 layout: character-loop channels=3 + effect-loop channels=3 => 11 words for text instruction.
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn synthetic_banner() -> [u8; 32] {
    let mut banner = [0u8; 32];
    for (index, byte) in banner.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(7).wrapping_add(0x21);
    }
    banner
}

fn hex_bytes(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn synthetic_frame(width: i32, height: i32) -> FrameBuffer {
    let mut frame = FrameBuffer::new_with_clear(width, height, [0, 0, 0, 255]).unwrap();
    for y in 0..height {
        for x in 0..width {
            let offset = ((y * width + x) * 4) as usize;
            frame.rgba[offset] = (x * 3 % 256) as u8;
            frame.rgba[offset + 1] = (y * 5 % 256) as u8;
            frame.rgba[offset + 2] = ((x + y) * 7 % 256) as u8;
            frame.rgba[offset + 3] = 255;
        }
    }
    frame
}

fn variable_pattern() -> [i32; ORIGINAL_SAVE_VARIABLE_COUNT] {
    let mut vars = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
    vars[0] = 1;
    vars[1] = -1;
    vars[12] = 0x1234_5678;
    vars[42] = 12;
    vars[54] = 0x50;
    vars[55] = -1;
    vars[108] = i32::MIN;
    vars[511] = i32::MAX;
    vars
}

fn original_game(tmp: &TempDir, name: &str, version: (u8, u8)) -> std::path::PathBuf {
    let dir = tmp.path.join(name);
    let script = build_script(
        &[
            set_inst(105, 42),
            instruction(0x07, &text_payload(0, 1)),
            instruction(0x07, &text_payload(1, 2)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut params = ParamsSpec::new(version);
    params.screen = (320, 240);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice"), cp932("Bob")];
    message.messages = vec![MessageItem::text("Line one"), MessageItem::text("Line two")];
    message.commands = vec![(0, vec![0]), (1, vec![1])];
    write_game_dir(
        &dir,
        &params,
        &message,
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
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

fn runtime_at_second_save_point(dir: &Path) -> HeadlessRuntime {
    let mut runtime = runtime_for(dir);
    let _ = runtime.run(2, None).unwrap();
    runtime
        .vm
        .save_metadata
        .as_object_mut()
        .unwrap()
        .insert("title".into(), json!("Synthetic Slot"));
    runtime
        .vm
        .save_metadata
        .as_object_mut()
        .unwrap()
        .insert("comment".into(), json!("Synthetic comment"));
    runtime.vm.current_text = Some(json!({
        "speaker": "Tester",
        "text": "Synthetic comment"
    }));
    runtime.vm.vars.set(105, 321).unwrap();
    runtime.vm.vars.set(54, 0x50).unwrap();
    runtime.vm.vars.set(511, -77).unwrap();
    runtime.vm.current_position = 0x50;
    runtime
}

#[test]
fn original_dat_byte_exact_roundtrip_cp932_variables_and_validation() {
    let banner = synthetic_banner();
    let variables = variable_pattern();
    let command_ids = vec![7, 2, 9, 65_000];
    let dat = OriginalSaveDat::from_text(
        banner,
        0x5A3C,
        "セーブ",
        "コメント",
        12,
        3,
        &variables,
        command_ids.clone(),
    )
    .unwrap();
    let bytes = encode_original_save_dat(&dat).unwrap();
    assert_eq!(&bytes[..32], &banner);
    assert_eq!(u32::from_le_bytes(bytes[32..36].try_into().unwrap()), 0x5A3C);
    let len0 = u32::from_le_bytes(bytes[36..40].try_into().unwrap()) as usize;
    let block0_start = 40;
    let len1_pos = block0_start + len0;
    let len1 = u32::from_le_bytes(bytes[len1_pos..len1_pos + 4].try_into().unwrap()) as usize;
    assert_eq!(len1, ORIGINAL_SAVE_BLOCK1_LEN);
    let len2_pos = len1_pos + 4 + len1;
    let len2 = u32::from_le_bytes(bytes[len2_pos..len2_pos + 4].try_into().unwrap()) as usize;
    assert_eq!(len2, 4 + command_ids.len() * 4);
    assert_eq!(bytes.len(), 48 + len0 + len1 + len2);

    let parsed = parse_original_save_dat(&bytes, &banner).unwrap();
    assert_eq!(parsed, dat);
    assert_eq!(parsed.title, "セーブ");
    assert_eq!(parsed.comment, "コメント");
    assert_eq!(parsed.script_index, 12);
    assert_eq!(parsed.save_point_index, 3);
    assert_eq!(parsed.variables, variables);
    assert_eq!(parsed.command_ids, command_ids);
    assert_eq!(parsed.title_raw, encode_original_cp932("セーブ").0);
    assert_eq!(encode_original_save_dat(&parsed).unwrap(), bytes);
    assert_eq!(parse_original_save_dat_any_banner(&bytes).unwrap(), dat);

    // Raw CP932 bytes survive round-trip even for tolerant/invalid tails.
    let mut raw_dat = dat.clone();
    raw_dat.title_raw = vec![0x82, 0xA0, 0x81];
    raw_dat.title = decode_original_cp932(&raw_dat.title_raw);
    raw_dat.comment_raw = vec![0xFF, 0x41];
    raw_dat.comment = decode_original_cp932(&raw_dat.comment_raw);
    let raw_bytes = encode_original_save_dat(&raw_dat).unwrap();
    let raw_parsed = parse_original_save_dat_any_banner(&raw_bytes).unwrap();
    assert_eq!(raw_parsed.title_raw, raw_dat.title_raw);
    assert_eq!(raw_parsed.comment_raw, raw_dat.comment_raw);

    // Attempted banner mismatch/seed validation and ragged input safety.
    let mut wrong_banner = banner;
    wrong_banner[31] ^= 0xFF;
    assert!(parse_original_save_dat(&bytes, &wrong_banner).is_err());
    assert!(parse_original_save_dat(&bytes, &banner[..31]).is_err());
    let mut wide_seed = dat.clone();
    wide_seed.seed = 0x8000_1234;
    let wide_seed_bytes = encode_original_save_dat(&wide_seed).unwrap();
    assert_eq!(
        parse_original_save_dat(&wide_seed_bytes, &banner).unwrap().seed,
        0x8000_1234
    );
    for cut in [0, 4, 31, 32, 35, 36, 40, bytes.len() - 1] {
        assert!(
            parse_original_save_dat_any_banner(&bytes[..cut]).is_err(),
            "cut {cut} must fail"
        );
    }
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(parse_original_save_dat_any_banner(&trailing).is_err());
    let mut huge = bytes.clone();
    huge[36..40].copy_from_slice(&u32le(u32::MAX));
    assert!(parse_original_save_dat_any_banner(&huge).is_err());
    let mut raw_nul = dat.clone();
    raw_nul.title_raw.insert(0, 0);
    assert!(encode_original_save_dat(&raw_nul).is_err());

    // Block0 must consume exactly two NUL-terminated strings.
    let key = (dat.seed & 0xFF) as u8;
    let plain_block0: Vec<u8> = bytes[block0_start..block0_start + len0]
        .iter()
        .map(|byte| *byte ^ key)
        .collect();
    let remainder = &bytes[len1_pos..];
    for label in ["trailing", "missing-second-nul"] {
        let mut bad = Vec::new();
        bad.extend_from_slice(&bytes[..block0_start]);
        let mut variant = plain_block0.clone();
        if label == "trailing" {
            variant.push(0);
        } else {
            variant.pop();
        }
        bad.extend_from_slice(&u32le(variant.len() as u32));
        bad.extend(variant.iter().map(|byte| *byte ^ key));
        bad.extend_from_slice(remainder);
        assert!(
            parse_original_save_dat_any_banner(&bad).is_err(),
            "block0 {label} variant must fail"
        );
    }
}

#[test]
fn original_bmp_byte_exact_roundtrip_headers_and_validation() {
    let width = ORIGINAL_BMP_WIDTH as usize;
    let height = ORIGINAL_BMP_HEIGHT as usize;
    let mut rgb = Vec::with_capacity(width * height * 3);
    for y in 0..height {
        for x in 0..width {
            rgb.push((x % 256) as u8);
            rgb.push((y % 256) as u8);
            rgb.push(((x + y * 3) % 256) as u8);
        }
    }
    let bmp = encode_original_bmp_rgb(ORIGINAL_BMP_WIDTH, ORIGINAL_BMP_HEIGHT, &rgb).unwrap();
    assert_eq!(bmp.len(), ORIGINAL_BMP_FILE_SIZE);
    assert_eq!(&bmp[0..2], b"BM");
    assert_eq!(
        u32::from_le_bytes(bmp[2..6].try_into().unwrap()) as usize,
        ORIGINAL_BMP_FILE_SIZE
    );
    assert_eq!(u16::from_le_bytes(bmp[6..8].try_into().unwrap()), 0);
    assert_eq!(u16::from_le_bytes(bmp[8..10].try_into().unwrap()), 0);
    assert_eq!(
        u32::from_le_bytes(bmp[10..14].try_into().unwrap()),
        ORIGINAL_BMP_HEADER_SIZE
    );
    assert_eq!(u32::from_le_bytes(bmp[14..18].try_into().unwrap()), 40);
    assert_eq!(
        i32::from_le_bytes(bmp[18..22].try_into().unwrap()),
        ORIGINAL_BMP_WIDTH
    );
    assert_eq!(
        i32::from_le_bytes(bmp[22..26].try_into().unwrap()),
        ORIGINAL_BMP_HEIGHT
    );
    assert_eq!(u16::from_le_bytes(bmp[26..28].try_into().unwrap()), 1);
    assert_eq!(u16::from_le_bytes(bmp[28..30].try_into().unwrap()), 24);
    assert_eq!(u32::from_le_bytes(bmp[30..34].try_into().unwrap()), 0);
    assert_eq!(u32::from_le_bytes(bmp[34..38].try_into().unwrap()), 0);
    assert_eq!(i32::from_le_bytes(bmp[38..42].try_into().unwrap()), 3780);
    assert_eq!(i32::from_le_bytes(bmp[42..46].try_into().unwrap()), 3780);
    assert_eq!(u32::from_le_bytes(bmp[46..50].try_into().unwrap()), 0);
    assert_eq!(u32::from_le_bytes(bmp[50..54].try_into().unwrap()), 0);
    for row in 0..height {
        let start = 54 + row * ORIGINAL_BMP_STRIDE + width * 3;
        assert_eq!(&bmp[start..start + 2], &[0, 0]);
    }
    let parsed = parse_original_bmp(&bmp).unwrap();
    assert_eq!(parsed.width, ORIGINAL_BMP_WIDTH);
    assert_eq!(parsed.height, ORIGINAL_BMP_HEIGHT);
    assert!(!parsed.top_down);
    assert_eq!(parsed.pixel_offset, 54);
    assert_eq!(parsed.dib_size, 40);
    assert_eq!(parsed.stride, ORIGINAL_BMP_STRIDE);
    assert_eq!(parsed.pixels_rgb, rgb);
    assert_eq!(
        encode_original_bmp_rgb(parsed.width, parsed.height, &parsed.pixels_rgb).unwrap(),
        bmp
    );
    let frame_from_bmp = parsed.to_frame_buffer().unwrap();
    assert_eq!(frame_from_bmp.width, 294);
    assert_eq!(frame_from_bmp.height, 166);
    assert_eq!(&frame_from_bmp.rgba[0..4], &[rgb[0], rgb[1], rgb[2], 255]);

    // Saved-frame thumbnail scales to fixed 294x166 and uses canonical header.
    let frame = synthetic_frame(320, 240);
    let frame_bmp = encode_original_bmp_frame(&frame).unwrap();
    assert_eq!(frame_bmp.len(), ORIGINAL_BMP_FILE_SIZE);
    let frame_parsed = parse_original_bmp(&frame_bmp).unwrap();
    assert_eq!(frame_parsed.width, 294);
    assert_eq!(frame_parsed.height, 166);
    assert_eq!(frame_parsed.pixels_rgb[0], frame.rgba[0]);
    assert_eq!(frame_parsed.pixels_rgb[1], frame.rgba[1]);
    assert_eq!(frame_parsed.pixels_rgb[2], frame.rgba[2]);

    // Generic reader supports top-down negative-height BMPs.
    let top_rgb = vec![255, 0, 0, 0, 255, 0, 0, 0, 255, 255, 255, 255];
    let mut top_down = Vec::new();
    top_down.extend_from_slice(b"BM");
    let stride2 = 8usize;
    top_down.extend_from_slice(&u32le((54 + stride2 * 2) as u32));
    top_down.extend_from_slice(&[0; 4]);
    top_down.extend_from_slice(&u32le(54));
    top_down.extend_from_slice(&u32le(40));
    top_down.extend_from_slice(&i32le(2));
    top_down.extend_from_slice(&i32le(-2));
    top_down.extend_from_slice(&u16le(1));
    top_down.extend_from_slice(&u16le(24));
    top_down.extend_from_slice(&u32le(0));
    top_down.extend_from_slice(&u32le(0));
    top_down.extend_from_slice(&i32le(3780));
    top_down.extend_from_slice(&i32le(3780));
    top_down.extend_from_slice(&u32le(0));
    top_down.extend_from_slice(&u32le(0));
    for row in top_rgb.chunks_exact(6) {
        for px in row.chunks_exact(3) {
            top_down.push(px[2]);
            top_down.push(px[1]);
            top_down.push(px[0]);
        }
        top_down.extend_from_slice(&[0, 0]);
    }
    let top_parsed = parse_original_bmp(&top_down).unwrap();
    assert!(top_parsed.top_down);
    assert_eq!(top_parsed.pixels_rgb, top_rgb);

    // Malformed/truncated/unsupported headers fail safely.
    for cut in [0, 1, 53, 54, bmp.len() - 1] {
        assert!(parse_original_bmp(&bmp[..cut]).is_err(), "cut {cut}");
    }
    let mut bad_sig = bmp.clone();
    bad_sig[0] = b'X';
    assert!(parse_original_bmp(&bad_sig).is_err());
    let mut bad_bpp = bmp.clone();
    bad_bpp[28..30].copy_from_slice(&u16le(32));
    assert!(parse_original_bmp(&bad_bpp).is_err());
    let mut bad_compression = bmp.clone();
    bad_compression[30..34].copy_from_slice(&u32le(1));
    assert!(parse_original_bmp(&bad_compression).is_err());
    let mut bad_width = bmp.clone();
    bad_width[18..22].copy_from_slice(&i32le(0));
    assert!(parse_original_bmp(&bad_width).is_err());
    let mut huge_dims = bmp.clone();
    huge_dims[18..22].copy_from_slice(&i32le(20_000));
    assert!(parse_original_bmp(&huge_dims).is_err());
    let mut bad_offset = bmp.clone();
    bad_offset[10..14].copy_from_slice(&u32le(20));
    assert!(parse_original_bmp(&bad_offset).is_err());
}

#[test]
fn original_filename_mapping_unread_encoding_and_save_point_helpers() {
    assert_eq!(
        original_slot_dat_filename(SlotFamily::Normal, 1).unwrap(),
        "save0001_01.dat"
    );
    assert_eq!(
        original_slot_bmp_filename(SlotFamily::Normal, 8).unwrap(),
        "save0001_08.bmp"
    );
    assert_eq!(
        original_slot_dat_filename(SlotFamily::Normal, 9).unwrap(),
        "save0002_01.dat"
    );
    assert_eq!(
        original_slot_dat_filename(SlotFamily::Normal, 20).unwrap(),
        "save0003_04.dat"
    );
    assert_eq!(
        original_slot_bmp_filename(SlotFamily::Normal, 400).unwrap(),
        "save0050_08.bmp"
    );
    assert!(original_slot_dat_filename(SlotFamily::Normal, 0).is_err());
    assert!(original_slot_dat_filename(SlotFamily::Normal, 401).is_err());
    assert_eq!(
        original_slot_dat_filename(SlotFamily::Quick, 1).unwrap(),
        "qsave01.dat"
    );
    assert_eq!(
        original_slot_bmp_filename(SlotFamily::Quick, 8).unwrap(),
        "qsave08.bmp"
    );
    assert_eq!(
        original_slot_dat_filename(SlotFamily::Auto, 8).unwrap(),
        "asave08.dat"
    );
    assert!(original_slot_dat_filename(SlotFamily::Quick, 0).is_err());
    assert!(original_slot_dat_filename(SlotFamily::Auto, 9).is_err());

    let normal = parse_original_slot_filename("SAVE0002_03.DAT").unwrap();
    assert_eq!(normal.family, SlotFamily::Normal);
    assert_eq!(normal.page, Some(2));
    assert_eq!(normal.slot, 3);
    assert_eq!(normal.logical_slot, 11);
    let quick = parse_original_slot_filename("qsave02.bmp").unwrap();
    assert_eq!(quick.family, SlotFamily::Quick);
    assert_eq!(quick.logical_slot, 2);
    let auto = parse_original_slot_filename("asave04.dat").unwrap();
    assert_eq!(auto.family, SlotFamily::Auto);
    assert_eq!(auto.slot, 4);
    for invalid in [
        "save0000_01.dat",
        "save0051_01.dat",
        "save0001_00.dat",
        "save0001_09.dat",
        "save0001_01.png",
        "qsave00.dat",
        "qsave09.dat",
        "asave1.dat",
        "random.dat",
    ] {
        assert!(
            parse_original_slot_filename(invalid).is_none(),
            "{invalid} should not map"
        );
    }

    let flags = UnreadFlags {
        command_read: vec![1, 0, 1, 1, 0],
        choice_read: vec![0, 1, 0],
        message_read: vec![1, 0, 0, 1],
        layout: UnreadLayout::New3Section,
        old_section_mapping_unknown: false,
    };
    let encoded = encode_unread_ini(&flags, UnreadLayout::New3Section).unwrap();
    let parsed = parse_unread_ini(&encoded).unwrap();
    assert_eq!(parsed.layout, UnreadLayout::New3Section);
    assert_eq!(parsed.command_read, flags.command_read);
    assert_eq!(parsed.choice_read, flags.choice_read);
    assert_eq!(parsed.message_read, flags.message_read);
    assert_eq!(parsed.read_command_ids(), vec![0, 2, 3]);
    let old_encoded = encode_unread_ini(&flags, UnreadLayout::Old2Section).unwrap();
    let old_parsed = parse_unread_ini(&old_encoded).unwrap();
    assert_eq!(old_parsed.layout, UnreadLayout::Old2Section);
    assert!(old_parsed.message_read.is_empty());
    assert!(old_parsed.old_section_mapping_unknown);
    let mut invalid_flags = flags.clone();
    invalid_flags.command_read[0] = 9;
    assert!(encode_unread_ini(&invalid_flags, UnreadLayout::New3Section).is_err());

    // Save-point export/import mapping, including the auto one-past rule.
    let offsets = [0x100u32, 0x220, 0x340];
    let normal_export =
        resolve_original_export_save_point(&offsets, Some(0x220), 0x999, SlotFamily::Normal)
            .unwrap();
    assert_eq!(normal_export.save_point_index, 1);
    assert_eq!(normal_export.resume_offset, 0x220);
    assert!(normal_export.matched_resume_position);
    assert!(!normal_export.auto_adjusted);
    let auto_export =
        resolve_original_export_save_point(&offsets, Some(0x340), 0x999, SlotFamily::Auto)
            .unwrap();
    assert_eq!(auto_export.save_point_index, 3);
    assert_eq!(auto_export.resume_offset, 0x340);
    assert!(auto_export.auto_adjusted);
    let fallback =
        resolve_original_export_save_point(&offsets, Some(0x999), 0x100, SlotFamily::Quick)
            .unwrap();
    assert_eq!(fallback.save_point_index, 0);
    assert!(!fallback.matched_resume_position);
    assert!(resolve_original_export_save_point(&offsets, Some(0x999), 0x999, SlotFamily::Normal).is_err());
    assert!(resolve_original_export_save_point(&[], Some(0), 0, SlotFamily::Normal).is_err());

    let normal_import =
        resolve_original_import_save_point(&offsets, 1, Some(0x220), SlotFamily::Normal).unwrap();
    assert_eq!(normal_import.resume_offset, 0x220);
    assert_eq!(normal_import.save_table_index, 1);
    assert!(!normal_import.auto_relation_applied);
    let auto_import =
        resolve_original_import_save_point(&offsets, 3, Some(0x340), SlotFamily::Auto).unwrap();
    assert_eq!(auto_import.resume_offset, 0x340);
    assert_eq!(auto_import.save_table_index, 2);
    assert!(auto_import.auto_relation_applied);
    assert!(resolve_original_import_save_point(&offsets, 0, Some(0x100), SlotFamily::Auto).is_err());
    assert!(resolve_original_import_save_point(&offsets, 1, Some(0x100), SlotFamily::Normal).is_err());
    assert!(resolve_original_import_save_point(&offsets, 9, Some(0x100), SlotFamily::Normal).is_err());
}

#[test]
fn v58_runtime_save_exports_original_dat_bmp_and_keeps_unrelated_files() {
    let tmp = TempDir::new("r31_export");
    let dir = original_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    fs::write(save_dir.join("save0001_01.dat"), b"unrelated-dat-sentinel").unwrap();
    fs::write(save_dir.join("save0001_01.bmp"), b"unrelated-bmp-sentinel").unwrap();
    fs::write(save_dir.join("qsave08.dat"), b"unrelated-qsave-sentinel").unwrap();
    let banner = synthetic_banner();
    let store = SaveStore::new(&dir, Some(&save_dir)).with_original_save_banner(banner);
    let mut runtime = runtime_at_second_save_point(&dir);
    let frame = synthetic_frame(320, 240);
    let app_state = json!({
        "read_signatures": [
            "0|Alice|Line one",
            "2|Bob|Line two",
            "0|Alice|duplicate"
        ]
    });
    let metadata = store
        .save_runtime_slot_family(
            SlotFamily::Normal,
            &mut runtime,
            9,
            Some(&frame),
            Some(&app_state),
        )
        .unwrap();
    assert_eq!(metadata.slot, 9);
    assert!(store.slot_path_for(SlotFamily::Normal, 9).unwrap().is_file());
    let dat_path = save_dir.join("save0002_01.dat");
    let bmp_path = save_dir.join("save0002_01.bmp");
    assert!(dat_path.is_file());
    assert!(bmp_path.is_file());
    let dat_bytes = fs::read(&dat_path).unwrap();
    let dat = parse_original_save_dat(&dat_bytes, &banner).unwrap();
    assert!(dat.seed <= 0x7FFF);
    assert_eq!(dat.title, "Synthetic Slot");
    assert_eq!(dat.comment, "Synthetic comment");
    assert_eq!(dat.script_index, 0);
    assert_eq!(dat.save_point_index, 1);
    assert_eq!(dat.command_ids, vec![0, 2]);
    assert_eq!(dat.variables[105], 321);
    assert_eq!(dat.variables[54], 0x50);
    assert_eq!(dat.variables[511], -77);
    let runtime_snapshot = runtime.vm.vars.snapshot();
    assert_eq!(
        dat.variables.as_slice(),
        &runtime_snapshot[..ORIGINAL_SAVE_VARIABLE_COUNT]
    );
    let bmp = parse_original_bmp(&fs::read(&bmp_path).unwrap()).unwrap();
    assert_eq!(bmp.width, ORIGINAL_BMP_WIDTH);
    assert_eq!(bmp.height, ORIGINAL_BMP_HEIGHT);
    assert_eq!(bmp.pixels_rgb.len(), ORIGINAL_BMP_WIDTH as usize * ORIGINAL_BMP_HEIGHT as usize * 3);
    assert!(diag_codes(runtime.diagnostics()).contains(&"original_save.exported"));
    let export_event = runtime
        .events()
        .iter()
        .rev()
        .find(|event| event.kind == "original_save_export")
        .unwrap();
    assert_eq!(export_event.data.get("action"), Some(&json!("exported")));
    assert_eq!(export_event.data.get("save_point_index"), Some(&json!(1)));
    assert_eq!(export_event.data.get("command_ids_source"), Some(&json!("app_state.read_signatures")));
    assert_eq!(export_event.data.get("thumbnail_written"), Some(&json!(true)));
    // Native JSON remains authoritative and loadable.
    let native = store.load_slot_family(SlotFamily::Normal, 9).unwrap();
    assert_eq!(native.metadata.slot, 9);
    // Unrelated original files are left untouched.
    assert_eq!(fs::read(save_dir.join("save0001_01.dat")).unwrap(), b"unrelated-dat-sentinel");
    assert_eq!(fs::read(save_dir.join("save0001_01.bmp")).unwrap(), b"unrelated-bmp-sentinel");
    assert_eq!(fs::read(save_dir.join("qsave08.dat")).unwrap(), b"unrelated-qsave-sentinel");

    // Quick export uses qsave01.dat; auto export stores +1 w1.
    let mut quick_runtime = runtime_at_second_save_point(&dir);
    quick_runtime
        .vm
        .save_metadata
        .as_object_mut()
        .unwrap()
        .insert("title".into(), json!("Quick Slot"));
    store
        .save_runtime_slot_family(
            SlotFamily::Quick,
            &mut quick_runtime,
            1,
            Some(&frame),
            None,
        )
        .unwrap();
    assert!(save_dir.join("qsave01.dat").is_file());
    assert!(save_dir.join("qsave01.bmp").is_file());
    let quick_dat =
        parse_original_save_dat(&fs::read(save_dir.join("qsave01.dat")).unwrap(), &banner).unwrap();
    // Quick and auto saves store the generated title of their slot.
    assert_eq!(quick_dat.title, "クイックセーブ01");
    assert_eq!(quick_dat.save_point_index, 1);
    // No app_state: command IDs fall back to unread.ini (empty when absent).
    assert!(quick_dat.command_ids.is_empty());

    let mut auto_runtime = runtime_at_second_save_point(&dir);
    auto_runtime
        .vm
        .save_metadata
        .as_object_mut()
        .unwrap()
        .insert("title".into(), json!("Auto Slot"));
    let auto_meta = store
        .save_runtime_slot_family(
            SlotFamily::Auto,
            &mut auto_runtime,
            2,
            Some(&frame),
            None,
        )
        .unwrap();
    assert_eq!(auto_meta.slot, 2);
    assert!(save_dir.join("asave02.dat").is_file());
    assert!(save_dir.join("asave02.bmp").is_file());
    let auto_dat =
        parse_original_save_dat(&fs::read(save_dir.join("asave02.dat")).unwrap(), &banner).unwrap();
    assert_eq!(auto_dat.title, "オートセーブ02");
    assert_eq!(auto_dat.save_point_index, 2);
    assert!(diag_codes(auto_runtime.diagnostics())
        .contains(&"original_save.auto_save_w1_unknown"));
    let auto_event = auto_runtime
        .events()
        .iter()
        .rev()
        .find(|event| event.kind == "original_save_export")
        .unwrap();
    assert_eq!(auto_event.data.get("auto_adjusted"), Some(&json!(true)));

    // Banner unavailable: native JSON succeeds, no original files written.
    let missing_banner_dir = tmp.path.join("SaveNoBanner");
    let no_banner_store = SaveStore::new(&dir, Some(&missing_banner_dir));
    let mut no_banner_runtime = runtime_at_second_save_point(&dir);
    no_banner_store
        .save_runtime_slot_family(
            SlotFamily::Normal,
            &mut no_banner_runtime,
            1,
            Some(&frame),
            None,
        )
        .unwrap();
    assert!(no_banner_store.slot_path(1).unwrap().is_file());
    assert!(!missing_banner_dir.join("save0001_01.dat").exists());
    assert!(diag_codes(no_banner_runtime.diagnostics())
        .contains(&"original_save.export_banner_unavailable"));

    // Unmappable save point: native JSON still succeeds, export eager-safe fails.
    let unmappable_dir = tmp.path.join("SaveUnmappable");
    let mapped_store = SaveStore::new(&dir, Some(&unmappable_dir)).with_original_save_banner(banner);
    let mut bad_runtime = runtime_at_second_save_point(&dir);
    bad_runtime.vm.vars.set(54, 0x123456).unwrap();
    bad_runtime.vm.current_position = 0x123456;
    mapped_store
        .save_runtime_slot_family(
            SlotFamily::Normal,
            &mut bad_runtime,
            1,
            Some(&frame),
            None,
        )
        .unwrap();
    assert!(mapped_store.slot_path(1).unwrap().is_file());
    assert!(!unmappable_dir.join("save0001_01.dat").exists());
    assert!(diag_codes(bad_runtime.diagnostics()).contains(&"original_save.export_failed"));
}

#[test]
fn original_save_listing_decode_sidecar_bmp_and_cli_inspect() {
    let tmp = TempDir::new("r31_listing");
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    let banner = synthetic_banner();
    let vars = variable_pattern();
    let normal = OriginalSaveDat::from_text(
        banner,
        0x1111,
        "Normal Original",
        "Normal comment",
        4,
        2,
        &vars,
        vec![1, 3, 5],
    )
    .unwrap();
    let quick = OriginalSaveDat::from_text(
        banner,
        0x2222,
        "Quick Original",
        "",
        4,
        1,
        &vars,
        vec![1],
    )
    .unwrap();
    let auto = OriginalSaveDat::from_text(
        banner,
        0x3333,
        "Auto Original",
        "Auto comment",
        4,
        3,
        &vars,
        vec![1, 3],
    )
    .unwrap();
    fs::write(save_dir.join("save0002_03.dat"), encode_original_save_dat(&normal).unwrap()).unwrap();
    let bmp = encode_original_bmp_frame(&synthetic_frame(294, 166)).unwrap();
    fs::write(save_dir.join("save0002_03.bmp"), &bmp).unwrap();
    fs::write(save_dir.join("qsave02.dat"), encode_original_save_dat(&quick).unwrap()).unwrap();
    fs::write(save_dir.join("qsave02.bmp"), b"bad-bmp").unwrap();
    fs::write(save_dir.join("asave04.dat"), encode_original_save_dat(&auto).unwrap()).unwrap();
    fs::write(save_dir.join("save0003_01.dat"), b"truncated").unwrap();

    let store = SaveStore::new(&tmp.path, Some(&save_dir));
    let inspection = store.list_original_saves(Some(&banner));
    assert_eq!(inspection.entries.len(), 3);
    assert_eq!(inspection.errors.len(), 1);
    assert_eq!(inspection.errors[0].filename, "save0003_01.dat");
    assert_eq!(inspection.entries[0].filename, "save0002_03.dat");
    assert_eq!(inspection.entries[0].location.family, SlotFamily::Normal);
    assert_eq!(inspection.entries[0].location.logical_slot, 11);
    assert_eq!(inspection.entries[0].dat.title, "Normal Original");
    assert_eq!(inspection.entries[0].dat.comment, "Normal comment");
    assert_eq!(inspection.entries[0].dat.variables, vars);
    assert_eq!(inspection.entries[0].dat.command_ids, vec![1, 3, 5]);
    assert_eq!(inspection.entries[0].banner_matches_expected, Some(true));
    assert_eq!(inspection.entries[0].thumbnail.unwrap().width, 294);
    assert!(inspection.entries[0].timestamp.len() == 14);
    assert_eq!(inspection.entries[1].filename, "qsave02.dat");
    assert_eq!(inspection.entries[1].location.family, SlotFamily::Quick);
    assert!(inspection.entries[1].thumbnail.is_none());
    assert!(inspection.entries[1].thumbnail_error.is_some());
    assert_eq!(inspection.entries[2].filename, "asave04.dat");
    assert_eq!(inspection.entries[2].location.family, SlotFamily::Auto);
    let codes = diag_codes(&inspection.diagnostics);
    assert!(codes.contains(&"persistence.original_save_parsed"));
    assert!(codes.contains(&"persistence.original_save_bmp_invalid"));
    assert!(codes.contains(&"persistence.original_save_invalid"));

    let legacy = store.inspect_legacy_files_with_picture_key_and_banner(None, Some(&banner));
    assert_eq!(legacy.original_saves.len(), 3);
    assert_eq!(legacy.original_save_errors.len(), 1);
    assert!(legacy.to_json()["original_saves"].as_array().unwrap().len() == 3);
    let legacy_codes = diag_codes(&legacy.diagnostics);
    assert!(legacy_codes.contains(&"persistence.original_save_parsed"));
    assert!(legacy_codes.contains(&"persistence.legacy_normal_slots_unparsed"));
    assert!(!legacy_codes.contains(&"persistence.legacy_quick_auto_slots_unparsed"));

    let wrong_banner = {
        let mut b = banner;
        b[0] ^= 1;
        b
    };
    let mismatch = store.list_original_saves(Some(&wrong_banner));
    assert!(mismatch.entries.is_empty());
    assert_eq!(mismatch.errors.len(), 4);

    let by_location = store
        .read_original_save_by_location(SlotFamily::Normal, 11, Some(&banner))
        .unwrap();
    assert_eq!(by_location.dat, normal);

    // CLI inspect prints structured JSON and enforces supplied banner.
    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "save",
            "inspect",
            save_dir.join("save0002_03.dat").to_str().unwrap(),
            "--banner-hex",
            &hex_bytes(&banner),
            "--json",
        ])
        .output()
        .expect("run kaguya-native save inspect");
    assert!(
        output.status.success(),
        "stderr: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["family"], "normal");
    assert_eq!(value["logical_slot"], 11);
    assert_eq!(value["dat"]["title"], "Normal Original");
    assert_eq!(value["dat"]["script_index"], 4);
    assert_eq!(value["dat"]["save_point_index"], 2);
    assert_eq!(value["dat"]["variable_count"], 512);
    assert_eq!(value["dat"]["command_count"], 3);
    assert_eq!(value["thumbnail"]["width"], 294);
    assert_eq!(value["thumbnail"]["height"], 166);
    let bad_output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "save",
            "inspect",
            save_dir.join("save0002_03.dat").to_str().unwrap(),
            "--banner-hex",
            &hex_bytes(&wrong_banner),
        ])
        .output()
        .expect("run mismatched inspect");
    assert!(!bad_output.status.success());
    assert!(String::from_utf8_lossy(&bad_output.stderr).contains("banner"));
}

#[test]
fn runtime_original_save_load_restores_variables_position_and_auto_diagnostics() {
    let tmp = TempDir::new("r31_import");
    let dir = original_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("Save");
    fs::create_dir_all(&save_dir).unwrap();
    let banner = synthetic_banner();
    let mut vars = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
    vars[105] = 321;
    vars[54] = 0x50;
    vars[511] = -99;
    let dat = OriginalSaveDat::from_text(
        banner,
        0x4444,
        "Import Normal",
        "Import comment",
        0,
        1,
        &vars,
        vec![0, 2],
    )
    .unwrap();
    fs::write(save_dir.join("save0002_03.dat"), encode_original_save_dat(&dat).unwrap()).unwrap();
    let store = SaveStore::new(&dir, Some(&save_dir));
    let mut runtime = runtime_for(&dir);
    let (entry, info) = store
        .load_original_save_into_runtime(
            SlotFamily::Normal,
            11,
            Some(&banner),
            &mut runtime,
        )
        .unwrap();
    assert_eq!(entry.dat, dat);
    assert_eq!(info.script_index, 0);
    assert_eq!(info.save_point_index, 1);
    assert_eq!(info.save_table_index, 1);
    assert_eq!(info.resume_offset, 0x50);
    assert!(!info.auto_relation_applied);
    assert_eq!(info.variables_restored, 512);
    assert_eq!(info.command_ids, vec![0, 2]);
    assert_eq!(runtime.vm.script_index, Some(0));
    assert_eq!(runtime.vm.pc, 0x50);
    assert_eq!(runtime.vm.current_position, 0x50);
    assert_eq!(runtime.vm.vars.get(105).unwrap(), 321);
    assert_eq!(runtime.vm.vars.get(54).unwrap(), 0x50);
    assert_eq!(runtime.vm.vars.get(511).unwrap(), -99);
    assert_eq!(runtime.original_read_command_ids, vec![0, 2]);
    assert_eq!(
        runtime.vm.save_metadata.get("title"),
        Some(&json!("Import Normal"))
    );
    let codes = diag_codes(runtime.diagnostics());
    assert!(codes.contains(&"runtime.original_save_loaded"));
    assert!(codes.contains(&"runtime.original_replay_note"));
    assert!(runtime
        .events()
        .iter()
        .any(|event| event.kind == "original_save_load"));
    let signatures = command_ids_read_signatures(&runtime.vm.game, &[0, 1]);
    assert_eq!(signatures.len(), 2);

    // Continuing from the restored save point executes line two.
    let _ = runtime.run(1, None).unwrap();
    assert!(runtime.vm.current_text.is_some());
    assert!(runtime
        .vm
        .current_text
        .as_ref()
        .unwrap()
        .to_string()
        .contains("Line two"));

    // Auto mapping uses SAVE[w1-1] and emits a diagnostic.
    let mut auto_vars = vars;
    auto_vars[54] = 0x50;
    let auto_dat = OriginalSaveDat::from_text(
        banner,
        0x5555,
        "Import Auto",
        "",
        0,
        2,
        &auto_vars,
        vec![1],
    )
    .unwrap();
    let mut auto_runtime = runtime_for(&dir);
    let auto_info = auto_runtime
        .load_original_save_dat(&auto_dat, SlotFamily::Auto)
        .unwrap();
    assert!(auto_info.auto_relation_applied);
    assert_eq!(auto_info.save_table_index, 1);
    assert_eq!(auto_info.resume_offset, 0x50);
    assert_eq!(auto_runtime.vm.pc, 0x50);
    assert!(diag_codes(auto_runtime.diagnostics())
        .contains(&"runtime.original_auto_save_w1_fallback"));

    // Mismatched save_point_index/resume_position is rejected before mutation.
    let bad_dat = OriginalSaveDat::from_text(
        banner,
        0x6666,
        "Bad",
        "",
        0,
        1,
        &{
            let mut v = vars;
            v[54] = 0x20;
            v
        },
        vec![],
    )
    .unwrap();
    let mut bad_runtime = runtime_for(&dir);
    assert!(bad_runtime
        .load_original_save_dat(&bad_dat, SlotFamily::Normal)
        .is_err());
    assert_eq!(bad_runtime.vm.script_index, Some(0));
    assert_eq!(bad_runtime.vm.pc, 0x10);
}
