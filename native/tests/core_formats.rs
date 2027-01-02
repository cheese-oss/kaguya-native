#[path = "common/mod.rs"]
mod common;

use common::*;
use kaguya_native::alp::{decode_image, encrypted_blocks, parse_animation, parse_pl};
use kaguya_native::binary::{KaguyaError, diagnostics_to_json};
use kaguya_native::compression::{expand_lanes, read_bmr_header, unpack_bmr};
use kaguya_native::link6::{decrypt_payload, parse_archive};
use kaguya_native::message::{
    decode_message_text, encode_message_text, parse_message_file, parse_sjis_extension_table,
};
use kaguya_native::params::{FileKind, SequenceCommand, parse_params};
use kaguya_native::png::encode_png;
use kaguya_native::scr::{SAVE_ELIGIBLE_OPCODES, disassemble, parse_script};
use serde_json::Value;

fn diag_codes(diags: &[kaguya_native::binary::Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn assert_format<T: std::fmt::Debug>(result: kaguya_native::binary::Result<T>) {
    match result {
        Err(KaguyaError::Format(_)) => {}
        other => panic!("expected Format error, got {other:?}"),
    }
}
fn assert_truncated<T: std::fmt::Debug>(result: kaguya_native::binary::Result<T>) {
    match result {
        Err(KaguyaError::Truncated(_)) => {}
        other => panic!("expected Truncated error, got {other:?}"),
    }
}
fn assert_unsupported<T: std::fmt::Debug>(result: kaguya_native::binary::Result<T>) {
    match result {
        Err(KaguyaError::Unsupported(_)) => {}
        other => panic!("expected Unsupported error, got {other:?}"),
    }
}

#[test]
fn bmr_and_rle_vectors_and_errors() {
    let bmr = build_bmr_from_symbols(&[1, 1, 1, 1], 0, 0, Some(4));
    assert_eq!(
        unpack_bmr(&bmr, 1024, &mut Vec::new()).unwrap(),
        vec![0, 0, 1, 1]
    );
    let bmr = build_bmr_from_symbols(&[65, 0, 0, 0, 0, 0], 0, 0, None);
    assert_eq!(
        unpack_bmr(&bmr, 1024, &mut Vec::new()).unwrap(),
        b"AAAAAA"
    );

    let bmr = build_bmr_from_symbols(&[1, 0, 0], 0, 1, Some(3));
    assert_eq!(
        unpack_bmr(&bmr, 1024, &mut Vec::new()).unwrap(),
        vec![1, 1, 1]
    );

    let bmr = build_bmr_from_symbols(&[1, 1, 1, 1], 0, 0, Some(7));
    assert_format(unpack_bmr(&bmr, 1024, &mut Vec::new()));

    let bmr = build_bmr_from_symbols(&[65, 0, 0], 4, 2, Some(3));
    let header = read_bmr_header(&bmr).unwrap();
    assert_eq!(
        (
            header.lanes,
            header.file_size,
            header.primary_index,
            header.symbol_count
        ),
        (2, 3, 4, 3)
    );
    assert_truncated(read_bmr_header(&bmr[..19]));
    assert_truncated(unpack_bmr(&bmr[..20], 1024, &mut Vec::new()));

    let bmr = build_bmr_from_symbols(&[65, 0, 0, 0, 0, 0], 0, 0, None);
    let mut with_extra = bmr.clone();
    with_extra.extend_from_slice(b"XX");
    let mut diags = Vec::new();
    assert_eq!(
        unpack_bmr(&with_extra, 1024, &mut diags).unwrap(),
        b"AAAAAA"
    );
    assert!(diag_codes(&diags).contains(&"bmr.trailing_bytes"));

    assert_eq!(expand_lanes(&[1, 2, 3, 4], 4, 4).unwrap(), [1, 2, 3, 4]);
    assert_eq!(expand_lanes(&[1, 1, 2, 2], 1, 5).unwrap(), [1, 1, 1, 1, 2]);
    let out = expand_lanes(&[7, 7, 0x80, 0, 9, 10], 1, 132).unwrap();
    assert_eq!(&out[..130], &[7u8; 130][..]);
    assert_eq!(&out[130..], &[9, 10]);
    assert_eq!(
        expand_lanes(&[1, 2, 3, 4, 5, 6], 2, 6).unwrap(),
        [1, 4, 2, 5, 3, 6]
    );
    assert_format(expand_lanes(b"", 0, 1));
    assert_truncated(expand_lanes(&[0], 1, 3));

    assert_format(unpack_bmr(
        b"BMX\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
        1024,
        &mut Vec::new(),
    ));
    assert_truncated(unpack_bmr(b"BMR\0\0\0\0\0", 1024, &mut Vec::new()));
    let bad_key = build_bmr_from_symbols(&[1, 1, 1, 1], 99, 0, Some(4));
    assert_format(unpack_bmr(&bad_key, 1024, &mut Vec::new()));
    let too_small = build_bmr_from_symbols(&[65, 0, 0, 0, 0, 0], 0, 0, None);
    assert_format(unpack_bmr(&too_small, 5, &mut Vec::new()));
}

#[test]
fn link6_link45_legacy_and_encryption() {
    let data = build_link6(
        &[
            LinkEntry::new("alpha.bin", b"hello").timestamp([2023, 11, 30, 12, 34, 56]),
            LinkEntry::new("画像.bin", b"world")
                .flags(4)
                .timestamp([2024, 2, 29, 23, 59, 58]),
        ],
        b"arc",
        7,
        b"",
        false,
    );
    let archive = parse_archive(&data).unwrap();
    assert_eq!(archive.format, "LINK6");
    assert_eq!(archive.archive_label.as_deref(), Some("arc"));
    assert_eq!(archive.header_reserved, Some(7));
    assert_eq!(archive.entries.len(), 2);
    assert_eq!(archive.entries[0].read().unwrap().as_ref(), b"hello");
    assert_eq!(archive.entries[0].entry_size, 0x0F + 9 * 2 + 5);
    assert_eq!(archive.entries[0].timestamp.unwrap().year, 2023);
    assert_eq!(archive.entries[1].name, "画像.bin");
    assert!(archive.entries[1].encrypted());
    assert!(!archive.entries[1].compressed());

    let trailing = build_link6(&[LinkEntry::new("a", b"x")], b"TEST", 0, b"TAIL", false);
    assert_format(parse_archive(&trailing));
    let unknown_flags = build_link6(
        &[LinkEntry::new("a", b"x").flags(0x100)],
        b"TEST",
        0,
        b"",
        false,
    );
    let archive = parse_archive(&unknown_flags).unwrap();
    assert_eq!(archive.entries[0].flags, 0x100);
    assert!(diag_codes(&archive.diagnostics).contains(&"link.unknown_flags"));
    assert_truncated(parse_archive(&build_link6(&[], b"TEST", 0, b"", true)).map(|_| ()));
    assert_format(parse_archive(&build_link6(&[], b"TEST", 0, b"X", false)).map(|_| ()));
    let empty = parse_archive(&build_link6(&[], b"TEST", 0, b"", false)).unwrap();
    assert_eq!(empty.entries.len(), 0);
    assert_eq!(
        empty.end_marker_offset,
        Some(b"LINK6\x00\x00\x04TEST".len())
    );
    assert_truncated(parse_archive(b"LINK").map(|_| ()));
    assert_format(parse_archive(b"XXXX6\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0").map(|_| ()));
    // Chunk size too small.
    let mut small = b"LINK6\0\0\x01A".to_vec();
    small.extend_from_slice(&u32le(0x0E));
    assert_format(parse_archive(&small).map(|_| ()));
    // Chunk past EOF.
    let mut past = b"LINK6\0\0\x01A".to_vec();
    past.extend_from_slice(&u32le(0x100));
    past.extend_from_slice(&[0u8; 10]);
    assert_truncated(parse_archive(&past).map(|_| ()));
    // Odd UTF-16LE name length.
    let mut odd = b"LINK6\0\0\0".to_vec();
    let mut body = u16le(0);
    body.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0]);
    body.extend_from_slice(&u16le(3));
    body.extend_from_slice(b"ABC");
    odd.extend_from_slice(&u32le((4 + body.len()) as u32));
    odd.extend_from_slice(&body);
    assert_format(parse_archive(&odd).map(|_| ()));

    for version in [4u8, 5] {
        let data = build_link45(
            version,
            &[
                LinkEntry::new("テスト.txt", b"abc"),
                LinkEntry::new("raw", b"xyz").flags(4),
            ],
            None,
            b"Z",
        );
        let archive = parse_archive(&data).unwrap();
        assert_eq!(archive.format, format!("LINK{version}"));
        assert_eq!(archive.entries[0].name, "テスト.txt");
        assert_eq!(archive.entries[1].read().unwrap().as_ref(), b"xyz");
        assert_eq!(archive.trailing, b"Z");
        assert!(diag_codes(&archive.diagnostics).contains(&"link45.layout_notes"));
    }
    let mut small45 = b"LINK4\0\0\0\0\0".to_vec();
    small45.extend_from_slice(&u32le(0x0F));
    assert_format(parse_archive(&small45).map(|_| ()));

    let legacy = build_legacy_link(&[("one.txt", b"111"), ("二.txt", b"2222")], b"T");
    let archive = parse_archive(&legacy).unwrap();
    assert_eq!(archive.format, "LEGACY");
    assert_eq!(archive.entries[0].name, "one.txt");
    assert_eq!(archive.entries[1].name, "二.txt");
    assert_eq!(archive.entries[1].read().unwrap().as_ref(), b"2222");
    assert_eq!(archive.trailing, b"T");
    assert!(diag_codes(&archive.diagnostics).contains(&"link.legacy_layout_unknown"));
    let mut bad_legacy = b"LINK".to_vec();
    bad_legacy.extend_from_slice(&u32le(1));
    bad_legacy.extend_from_slice(&u32le(2));
    bad_legacy.extend_from_slice(b"a\0");
    bad_legacy.extend_from_slice(&u32le(999));
    bad_legacy.extend_from_slice(&u32le(3));
    assert_truncated(parse_archive(&bad_legacy).map(|_| ()));
}

#[test]
fn link_encryption_extraction_and_policies() {
    let plain = build_ap2(3, 4, 1, 1, &vec![vec![[10, 20, 30, 40]]], 24, b"");
    let key = test_key();
    let mut cipher = plain.clone();
    let enc = encrypt_block(&plain[0x18..], &key);
    cipher[0x18..].copy_from_slice(&enc);
    let data = build_link6(
        &[LinkEntry::new("pic.ap2", &cipher).flags(4)],
        b"TEST",
        0,
        b"",
        false,
    );
    let archive = parse_archive(&data).unwrap();
    let mut diags = Vec::new();
    assert_eq!(
        archive
            .extract_entry(0, Some(&key), &mut diags, 1024)
            .unwrap(),
        plain
    );
    assert!(diags.is_empty());
    assert_eq!(archive.entries[0].read().unwrap()[..0x18], plain[..0x18]);
    assert_ne!(archive.entries[0].read().unwrap()[0x18..], plain[0x18..]);
    match archive.extract_entry_default(0, None) {
        Err(KaguyaError::MissingKey(m)) => assert!(m.contains("encrypted")),
        other => panic!("expected MissingKey, got {other:?}"),
    }
    assert_format(archive.extract_entry_default(0, Some(b"")));
    assert_format(archive.extract_entry_default(0, Some(&key[..31])));

    let unknown = b"UNKNOWN-DATA-12345".to_vec();
    let data = build_link6(
        &[LinkEntry::new("blob", &unknown).flags(4)],
        b"TEST",
        0,
        b"",
        false,
    );
    let archive = parse_archive(&data).unwrap();
    let mut diags = Vec::new();
    assert_eq!(
        archive
            .extract_entry(0, Some(&key), &mut diags, 1024)
            .unwrap(),
        unknown
    );
    assert!(diag_codes(&diags).contains(&"link.encrypted_ranges_unknown"));

    // A PL00 file of zeros has no frames, which is an error.
    let pl00 = build_pl00();
    let data = build_link6(
        &[LinkEntry::new("x.pl", &pl00).flags(4)],
        b"TEST",
        0,
        b"",
        false,
    );
    let archive = parse_archive(&data).unwrap();
    assert_format(archive.extract_entry_default(0, Some(&key)));

    let blocks = |data: &[u8]| encrypted_blocks(data, true).unwrap().unwrap();
    let ap = build_ap(1, 1, &vec![vec![[1, 2, 3, 4]]], 24, b"");
    assert_eq!(blocks(&ap), vec![0x0C..ap.len()]);
    let ap2 = build_ap2(0, 0, 1, 1, &vec![vec![[1, 2, 3, 4]]], 0, b"");
    assert_eq!(blocks(&ap2), vec![0x18..ap2.len()]);
    let mut bm = b"BM".to_vec();
    bm.extend_from_slice(&vec![7u8; 79]);
    bm[10..14].copy_from_slice(&u32le(0x36));
    assert_eq!(blocks(&bm), vec![0x36..81]);
    let pl10 = build_pl10(1, 1, 4, &[1, 2, 3, 4], &[1, 0]);
    assert_eq!(blocks(&pl10), vec![0x2A..pl10.len()]);
    for payload in [ap, ap2, bm, pl10] {
        let mut cipher = payload.clone();
        for block in blocks(&payload) {
            let x = encrypt_block(&payload[block.clone()], &key);
            cipher[block].copy_from_slice(&x);
        }
        let mut diags = Vec::new();
        assert_eq!(
            decrypt_payload(cipher, &key, true, &mut diags).unwrap(),
            payload
        );
    }
    let anim = build_an00(
        &[
            AnimFrame {
                dx: 0,
                dy: 0,
                width: 1,
                height: 1,
                channels: 4,
                rows: vec![vec![[1, 2, 3, 4]]],
            },
            AnimFrame {
                dx: 1,
                dy: 0,
                width: 1,
                height: 1,
                channels: 4,
                rows: vec![vec![[5, 6, 7, 8]]],
            },
        ],
        (0, 0),
        (1, 1),
        &[[1, 0, 0, 0]],
        [0, 0],
    );
    let ranges = encrypted_blocks(&anim, true).unwrap().unwrap();
    assert_eq!(ranges.len(), 2);
    assert!(ranges.iter().all(|r| r.len() == 4));
    let mut cipher = anim.clone();
    for block in ranges {
        let x = encrypt_block(&anim[block.clone()], &key);
        cipher[block].copy_from_slice(&x);
    }
    assert_eq!(
        decrypt_payload(cipher, &key, true, &mut Vec::new()).unwrap(),
        anim
    );

    // Only flags 0, 2 and 4 are opened.
    let bmr = build_bmr_from_symbols(&[65, 0, 0, 0, 0, 0], 0, 0, None);
    for flags in [1u16, 2, 3, 5, 6, 8] {
        let data = build_link6(
            &[LinkEntry::new("a", &bmr).flags(flags)],
            b"TEST",
            0,
            b"",
            false,
        );
        let archive = parse_archive(&data).unwrap();
        let result = archive.extract_entry_default(0, Some(&key));
        if flags == 2 {
            assert_eq!(result.unwrap(), b"AAAAAA");
        } else {
            let message = result.unwrap_err().to_string();
            assert!(message.contains("\"a\""), "{message}");
            assert!(message.contains(&format!("flag {flags}")), "{message}");
            assert_unsupported(archive.entries[0].read().map(|_| ()));
        }
    }
}

#[test]
fn flagged_non_picture_entries_do_not_require_a_key() {
    for payload in [
        b"OggS\x00\x02not a picture or animation".to_vec(),
        {
            let mut short_bm = b"BM".to_vec();
            short_bm.resize(53, 0);
            short_bm[10..14].copy_from_slice(&u32le(20));
            short_bm
        },
    ] {
        let data = build_link6(
            &[LinkEntry::new("blob", &payload).flags(4)],
            b"TEST",
            0,
            b"",
            false,
        );
        let archive = parse_archive(&data).unwrap();
        let mut diags = Vec::new();
        assert_eq!(
            archive.extract_entry(0, None, &mut diags, 1024).unwrap(),
            payload
        );
        assert!(diag_codes(&diags).contains(&"link.encrypted_ranges_unknown"));
    }

    // Real encrypted pictures still require the key.
    let key = test_key();
    let plain = build_ap(1, 1, &vec![vec![[1, 2, 3, 4]]], 24, b"");
    let mut cipher = plain.clone();
    cipher[12..].copy_from_slice(&encrypt_block(&plain[12..], &key));
    let data = build_link6(
        &[LinkEntry::new("pic.ap", &cipher).flags(4)],
        b"TEST",
        0,
        b"",
        false,
    );
    let archive = parse_archive(&data).unwrap();
    match archive.extract_entry_default(0, None) {
        Err(KaguyaError::MissingKey(m)) => assert!(m.contains("encrypted")),
        other => panic!("expected MissingKey, got {other:?}"),
    }
}

#[test]
fn image_decoders_and_png_writer() {
    let rows = vec![
        vec![[1, 2, 3, 4], [5, 6, 7, 8]],
        vec![[9, 10, 11, 12], [13, 14, 15, 16]],
    ];
    let img = decode_image(&build_ap(2, 2, &rows, 24, b"")).unwrap();
    assert_eq!(img.format, "AP");
    assert_eq!(img.bits_per_pixel, Some(32));
    assert_eq!(img.header_bits_per_pixel, Some(24));
    assert_eq!(img.rgba, rgba_expected(&rows));
    assert!(diag_codes(&img.diagnostics).contains(&"ap.depth_24_is_bgra32"));
    let img = decode_image(&build_ap(
        1,
        1,
        &vec![vec![[100, 110, 120, 130]]],
        32,
        b"EXTRA",
    ))
    .unwrap();
    assert_eq!(img.rgba, vec![100, 110, 120, 130]);
    assert!(diag_codes(&img.diagnostics).contains(&"image.trailing_bytes"));
    assert_unsupported(decode_image(&build_ap(1, 1, &rows, 16, b"")));
    assert_format(decode_image(&concat(&[
        b"AP".to_vec(),
        u32le(0),
        u32le(1),
        i16le(24),
    ])));
    assert_truncated(decode_image(&concat(&[
        b"AP".to_vec(),
        u32le(1),
        u32le(1),
        i16le(24),
        vec![0, 0],
    ])));

    let gray_rows = vec![vec![0u8, 128], vec![255, 64]];
    let img = decode_image(&build_ap0(2, 2, &gray_rows, b"")).unwrap();
    assert_eq!(img.format, "AP-0");
    assert_eq!(img.rgba[..8], [0, 0, 0, 255, 128, 128, 128, 255]);

    let img = decode_image(&build_ap2(-5, 7, 1, 1, &vec![vec![[1, 2, 3, 4]]], 32, b"")).unwrap();
    assert_eq!((img.offset_x, img.offset_y), (-5, 7));
    assert!(img.positioned);
    assert!(diag_codes(&img.diagnostics).contains(&"ap2.unusual_depth_field"));
    let img = decode_image(&build_ap2(0, 0, 1, 1, &vec![vec![[1, 2, 3, 4]]], 0, b"")).unwrap();
    assert!(!diag_codes(&img.diagnostics).contains(&"ap2.unusual_depth_field"));

    let img = decode_image(&build_ap3(
        1,
        2,
        2,
        1,
        &vec![vec![[10, 20, 30, 40], [50, 60, 70, 80]]],
        32,
        b"",
    ))
    .unwrap();
    assert_eq!(img.rgba, vec![10, 20, 30, 40, 50, 60, 70, 80]);
    let img = decode_image(&build_ap3(
        1,
        2,
        2,
        1,
        &vec![vec![[10, 20, 30, 40], [50, 60, 70, 80]]],
        24,
        b"",
    ))
    .unwrap();
    assert_eq!(img.rgba, vec![10, 20, 30, 255, 50, 60, 70, 255]);
    assert_unsupported(decode_image(&concat(&[
        b"AP-3".to_vec(),
        i32le(0),
        i32le(0),
        u32le(1),
        u32le(1),
        i32le(16),
        vec![0; 8],
    ])));
    assert_truncated(decode_image(b"A"));
    assert_unsupported(decode_image(b"AP-9................"));
    assert_unsupported(decode_image(b"ZZZZ................"));

    let bmp_rows = vec![vec![[1, 2, 3, 255]], vec![[4, 5, 6, 255]]];
    let img = decode_image(&build_bmp(1, 2, &bmp_rows, 24, false, None, 0, b"")).unwrap();
    assert_eq!(img.rgba, vec![1, 2, 3, 255, 4, 5, 6, 255]);
    let top = decode_image(&build_bmp(2, 2, &rows, 32, true, None, 0, b"")).unwrap();
    let bottom = decode_image(&build_bmp(2, 2, &rows, 32, false, None, 0, b"")).unwrap();
    assert_eq!(top.rgba, rgba_expected(&rows));
    assert_eq!(bottom.rgba, rgba_expected(&rows));
    let palette = vec![[255, 0, 0, 255], [0, 255, 0, 255], [0, 0, 255, 255]];
    let pal_rows = vec![vec![palette[0], palette[1]], vec![palette[2], palette[0]]];
    let img = decode_image(&build_bmp(
        2,
        2,
        &pal_rows,
        8,
        false,
        Some(&palette),
        0,
        b"",
    ))
    .unwrap();
    assert_eq!(img.rgba, rgba_expected(&pal_rows));
    let img = decode_image(&build_bmp(
        1,
        1,
        &vec![vec![[1, 2, 3, 255]]],
        24,
        false,
        None,
        0,
        b"\0\0",
    ))
    .unwrap();
    assert!(!diag_codes(&img.diagnostics).contains(&"image.trailing_bytes"));
    assert_unsupported(decode_image(&build_bmp(
        1,
        1,
        &vec![vec![[1, 2, 3, 255]]],
        24,
        false,
        None,
        1,
        b"",
    )));
    let mut raw = build_bmp(1, 1, &vec![vec![[1, 2, 3, 255]]], 24, true, None, 0, b"");
    let len = raw.len();
    assert_truncated(decode_image(&raw[..len - 1]));
    raw[0x0A..0x0E].copy_from_slice(&u32le(10));
    assert_format(decode_image(&raw));
    let mut raw = build_bmp(1, 1, &vec![vec![[1, 2, 3, 255]]], 24, true, None, 0, b"");
    raw[0x1A..0x1C].copy_from_slice(&u16le(2));
    let img = decode_image(&raw).unwrap();
    assert!(diag_codes(&img.diagnostics).contains(&"bmp.planes"));

    let png = encode_png(2, 1, &[1, 2, 3, 4, 5, 6, 7, 8]).unwrap();
    assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
    assert_eq!(&png[12..16], b"IHDR");
    assert_eq!(u32::from_be_bytes(png[16..20].try_into().unwrap()), 2);
    assert_eq!(u32::from_be_bytes(png[20..24].try_into().unwrap()), 1);
    assert_format(encode_png(0, 1, b""));
    assert_format(encode_png(1, 1, b"\0"));
}

#[test]
fn animation_and_pl_parsers() {
    let rows0 = vec![
        vec![[1, 2, 3, 4], [5, 6, 7, 8]],
        vec![[9, 10, 11, 12], [13, 14, 15, 16]],
    ];
    let rows1 = vec![vec![[20, 30, 40, 50]]];
    let raw = build_an00(
        &[
            AnimFrame {
                dx: 1,
                dy: 2,
                width: 2,
                height: 2,
                channels: 4,
                rows: rows0.clone(),
            },
            AnimFrame {
                dx: -3,
                dy: 4,
                width: 1,
                height: 1,
                channels: 4,
                rows: rows1.clone(),
            },
        ],
        (10, 20),
        (640, 480),
        &[[1, 2, 3, 4], [5, 6, 7, 8]],
        [0, 0],
    );
    let anim = parse_animation(&raw, true).unwrap();
    assert_eq!(anim.magic, "AN00");
    assert_eq!(
        (anim.base_offset_x, anim.base_offset_y),
        (Some(10), Some(20))
    );
    assert_eq!(
        anim.control_table_raw,
        vec![vec![1, 2, 3, 4], vec![5, 6, 7, 8]]
    );
    assert_eq!(
        anim.frames[0].rgba.as_deref(),
        Some(rgba_expected(&rows0).as_slice())
    );
    assert_eq!(
        anim.frames[1].rgba.as_deref(),
        Some(rgba_expected(&rows1).as_slice())
    );
    let meta = parse_animation(&raw, false).unwrap();
    assert!(meta.frames.iter().all(|f| f.rgba.is_none()));

    let rows3 = vec![vec![[10, 20, 30, 255], [40, 50, 60, 255]]];
    let rows1ch = vec![vec![[100, 0, 0, 0], [200, 0, 0, 0]]];
    let raw = build_an10(
        &[
            AnimFrame {
                dx: 0,
                dy: 0,
                width: 2,
                height: 1,
                channels: 3,
                rows: rows3,
            },
            AnimFrame {
                dx: 1,
                dy: 2,
                width: 2,
                height: 1,
                channels: 1,
                rows: rows1ch,
            },
        ],
        (0, 0),
        (100, 100),
    );
    let anim = parse_animation(&raw, true).unwrap();
    assert_eq!(
        anim.frames[0].rgba.as_deref(),
        Some(&[10, 20, 30, 255, 40, 50, 60, 255][..])
    );
    assert_eq!(
        anim.frames[1].rgba.as_deref(),
        Some(&[100, 100, 100, 255, 200, 200, 200, 255][..])
    );

    let control = vec![
        (0u8, vec![]),
        (1, [1u32.to_le_bytes(), 0u32.to_le_bytes()].concat()),
        (2, b"abcd".to_vec()),
        (5, b"wxyz".to_vec()),
    ];
    let table2 = [[0, 0, 0, 0, 4, 5, 6, 7], [3, 0, 0, 0, 12, 13, 14, 15]];
    let raw = build_an20(
        &[AnimFrame {
            dx: 4,
            dy: 5,
            width: 1,
            height: 1,
            channels: 3,
            rows: vec![vec![[1, 2, 3, 255]]],
        }],
        &control,
        &table2,
        (7, 8),
        (100, 50),
        [0, 0],
    );
    let anim = parse_animation(&raw, true).unwrap();
    assert_eq!(anim.magic, "AN20");
    assert_eq!(
        anim.control_table.iter().map(|c| c.tag).collect::<Vec<_>>(),
        vec![0, 1, 2, 5]
    );
    assert_eq!(anim.control_table[1].payload, [1, 0, 0, 0, 0, 0, 0, 0]);
    assert_eq!(
        anim.table2,
        table2.iter().map(|t| t.to_vec()).collect::<Vec<_>>()
    );
    assert_eq!(anim.frames[0].rgba.as_deref(), Some(&[1, 2, 3, 255][..]));
    // An AN20 animation with an empty command list is invalid.
    let raw_res = build_an20(&[], &[], &[], (5, 6), (320, 240), [1, 0]);
    assert!(parse_animation(&raw_res, false).is_err());

    let base_rows = vec![vec![[10, 20, 30, 250], [40, 50, 60, 70]]];
    let packed_delta = vec![1, 1, 5, 1];
    let raw = build_an21(
        2,
        1,
        4,
        &base_rows,
        &[(1, packed_delta)],
        &[(1, vec![0; 8]), (3, b"abcd".to_vec())],
        &[[0, 0, 0, 0, b'E', b'F', b'G', b'H']],
        (11, 12),
        // Base block: x 100, y 200, width 2, height 1.
        [100, 0, 0, 0, 200, 0, 0, 0, 2, 0, 0, 0, 1, 0, 0, 0],
    );
    let anim = parse_animation(&raw, true).unwrap();
    assert_eq!(anim.magic, "AN21");
    assert_eq!(
        (anim.base_offset_x, anim.base_offset_y),
        (Some(100), Some(200))
    );
    assert_eq!((anim.frames[1].delta_x, anim.frames[1].delta_y), (11, 12));
    assert_eq!(anim.frames.len(), 2);
    assert_eq!(
        anim.frames[0].rgba.as_deref(),
        Some(&[10, 20, 30, 250, 40, 50, 60, 70][..])
    );
    assert_eq!(
        anim.frames[1].rgba.as_deref(),
        Some(&[11, 21, 31, 251, 41, 51, 61, 71][..])
    );
    assert_eq!(anim.frames[1].lanes, Some(1));

    // AN21 [PIC]00: after the marker come the AN20 frame count, global
    // placement and whole AN10-style frames, with no difference data.
    let raw = concat(&[
        b"AN21".to_vec(),
        u16le(2),
        vec![0, 0],
        vec![1],
        concat(&[u32le(0), i32le(0)]),
        vec![2],
        u32le(0),
        u16le(0),
        b"[PIC]00".to_vec(),
        u16le(2),
        concat(&[i32le(100), i32le(200), u32le(2), u32le(1)]),
        concat(&[
            i32le(0),
            i32le(0),
            u32le(1),
            u32le(1),
            i32le(4),
            vec![30, 20, 10, 250],
        ]),
        concat(&[
            i32le(5),
            i32le(-6),
            u32le(1),
            u32le(1),
            i32le(3),
            vec![60, 50, 40],
        ]),
    ]);
    let anim = parse_animation(&raw, true).unwrap();
    assert_eq!(anim.magic, "AN21");
    assert_eq!(
        (anim.base_offset_x, anim.base_offset_y, anim.base_width, anim.base_height),
        (Some(100), Some(200), Some(2), Some(1))
    );
    assert_eq!(anim.frames.len(), 2);
    assert_eq!((anim.frames[1].delta_x, anim.frames[1].delta_y), (5, -6));
    assert_eq!(anim.frames[0].lanes, None);
    assert_eq!(anim.frames[1].lanes, None);
    assert_eq!(
        anim.frames[0].rgba.as_deref(),
        Some(&[10, 20, 30, 250][..])
    );
    assert_eq!(
        anim.frames[1].rgba.as_deref(),
        Some(&[40, 50, 60, 255][..])
    );
    assert_eq!(anim.commands.len(), 2);
    assert_truncated(parse_animation(&raw[..raw.len() - 1], true));
    for marker in [b"[PIC]01", b"[PIC]11", b"[PIC]20", b"[PIC]30"] {
        let mut bad = raw.clone();
        let at = bad.windows(7).position(|w| w == b"[PIC]00").unwrap();
        bad[at..at + 7].copy_from_slice(marker);
        let err = parse_animation(&bad, true).unwrap_err();
        assert_unsupported(Err::<(), _>(err));
    }

    assert_unsupported(parse_animation(b"AN99................", true));
    assert_truncated(parse_animation(b"AN", true));
    let raw = build_an00(
        &[AnimFrame {
            dx: 0,
            dy: 0,
            width: 1,
            height: 1,
            channels: 4,
            rows: vec![vec![[1, 2, 3, 4]]],
        }],
        (0, 0),
        (1, 1),
        &[[1, 0, 0, 0]],
        [0, 0],
    );
    let len = raw.len();
    assert_truncated(parse_animation(&raw[..len - 1], true));

    let info = parse_pl(&build_pl00()).unwrap();
    assert_eq!(info.magic, "PL00");
    assert!(diag_codes(&info.diagnostics).contains(&"pl00.layout_note"));
    let raw = build_pl10(2, 1, 3, &[0, 1, 2, 3, 4, 5], b"SYNTH");
    let info = parse_pl(&raw).unwrap();
    assert_eq!(
        (info.width, info.height, info.channels),
        (Some(2), Some(1), Some(3))
    );
    assert_eq!(info.pixel_offset, Some(0x2A));
    assert_eq!(info.pixel_size, Some(6));
    assert!(diag_codes(&info.diagnostics).contains(&"pl10.layout_note"));
    assert_truncated(parse_pl(&raw[..raw.len() - 1]));
    assert_truncated(parse_pl(&raw[..0x20]));
    assert_unsupported(parse_pl(
        b"PL99\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
    ));
}

#[test]
fn message_text_codec_rules() {
    let mut raw = cp932("テスト");
    raw.extend_from_slice(b"\xF0\x40 \xF0\x41");
    let text = decode_message_text(&raw, "cp932", "strict", true).unwrap();
    assert_eq!(text, "テスト{FN} {LN}");
    assert_eq!(
        encode_message_text(&text, "cp932", "strict", true).unwrap(),
        raw
    );
    assert_eq!(
        decode_message_text(b"\xF0\x40", "cp932", "strict", true).unwrap(),
        "{FN}"
    );
    assert_eq!(
        encode_message_text("{FN}{LN}", "cp932", "strict", true).unwrap(),
        b"\xF0\x40\xF0\x41"
    );
    assert_eq!(
        decode_message_text(b"abc", "cp932", "strict", false).unwrap(),
        "abc"
    );
    assert_eq!(
        encode_message_text("abc", "cp932", "strict", false).unwrap(),
        b"abc"
    );

    let lf = cp932("一行目\n二行目");
    let crlf = cp932("一行目\r\n二行目");
    assert_eq!(
        decode_message_text(&crlf, "cp932", "strict", true).unwrap(),
        decode_message_text(&lf, "cp932", "strict", true).unwrap()
    );
    assert_eq!(
        decode_message_text(&crlf, "cp932", "strict", true).unwrap(),
        "一行目\n二行目"
    );
    assert_eq!(
        decode_message_text(b"A\rB\r\nC", "cp932", "strict", true).unwrap(),
        "AB\nC"
    );

    let decoded =
        decode_message_text(b"\xF0\x40\xF0\x41\xF0\x42", "cp932", "strict", true).unwrap();
    assert!(decoded.starts_with("{FN}{LN}"));
    let other = decode_message_text(b"\xF0\x42", "cp932", "strict", false).unwrap();
    assert!(!other.contains('{'));
    assert_eq!(decoded, format!("{{FN}}{{LN}}{other}"));
    let embedded = decode_message_text(b"\x81\xF0\x40", "cp932", "replace", true).unwrap();
    assert!(!embedded.contains("{FN}"));

    let (gbk, _, _) = encoding_rs::GBK.encode("测试");
    assert_eq!(
        decode_message_text(&gbk, "gbk", "strict", true).unwrap(),
        "测试"
    );
    assert_format(decode_message_text(b"\x81", "cp932", "strict", true));
    assert!(
        decode_message_text(b"\x81", "cp932", "replace", true)
            .unwrap()
            .contains('\u{FFFD}')
    );
    assert_format(decode_message_text(b"abc", "no-such-codec", "strict", true));
    assert_format(encode_message_text("测试", "cp932", "strict", true));

    let table = parse_sjis_extension_table(&[0x34, 0x12, 0x78, 0x56, 0xBC, 0x9A], false).unwrap();
    assert_eq!(table, vec![0x1234, 0x5678, 0x9ABC]);
    let table_be = parse_sjis_extension_table(&[0x34, 0x12, 0x78, 0x56, 0xBC, 0x9A], true).unwrap();
    assert_eq!(table_be, vec![0x3412, 0x7856, 0xBC9A]);
    assert_format(parse_sjis_extension_table(&[0], false));
}

#[test]
fn message_file_parse_validation_and_encryption() {
    let mut b = MessageBuilder::default();
    b.names = vec![b"Alpha".to_vec(), b"Beta".to_vec()];
    b.choices = vec![b"Choice A".to_vec(), b"Choice B".to_vec()];
    b.messages = vec![
        MessageItem::text("Line one\nLine two")
            .voices(&["voice_a.ogg", "ボイス_b.ogg"])
            .tail(b"\xDE\xAD"),
        MessageItem::text("No voice"),
    ];
    b.commands = vec![(0, vec![0]), (1, vec![1])];
    b.trailing = b"TAIL".to_vec();
    let parsed = parse_message_file(&b.build(), "cp932", "strict", true).unwrap();
    assert_eq!(parsed.signature, "[SCR-MESSAGE]ver4.0");
    assert!(!parsed.encrypted);
    assert_eq!(parsed.names, vec!["Alpha", "Beta"]);
    assert_eq!(parsed.messages[0].text, "Line one\nLine two");
    assert_eq!(
        parsed.messages[0].voices,
        vec!["voice_a.ogg", "ボイス_b.ogg"]
    );
    assert_eq!(parsed.messages[0].tail, vec![0xDE, 0xAD]);
    assert_eq!(parsed.messages[1].tail, Vec::<u8>::new());
    assert_eq!(parsed.commands[0].params, vec![0]);
    assert_eq!(parsed.resolve_name(&parsed.commands[0]), Some("Alpha"));
    assert_eq!(
        parsed.resolve_message(&parsed.commands[0]).unwrap().index,
        0
    );
    assert_eq!(parsed.resolve_choice(1), Some("Choice B"));
    assert_eq!(parsed.trailing, b"TAIL");
    assert!(diag_codes(&parsed.diagnostics).contains(&"message.trailing_bytes"));
    assert!(diag_codes(&parsed.diagnostics).contains(&"message.trailing_payload_bytes"));

    let mut enc = MessageBuilder::default();
    enc.names = vec![cp932("名前")];
    enc.choices = vec![cp932("選択")];
    enc.messages = vec![MessageItem::text("秘密のテスト").voices(&["v.wav"])];
    enc.commands = vec![(0, vec![0])];
    enc.encrypted = true;
    enc.xor_key = 0xA7;
    let parsed = parse_message_file(&enc.build(), "cp932", "strict", true).unwrap();
    assert!(parsed.encrypted);
    assert_eq!(parsed.xor_key, 0xA7);
    assert_eq!(parsed.names, vec!["名前"]);
    assert_eq!(parsed.messages[0].text, "秘密のテスト");

    let mut unknown_flag = MessageBuilder::default();
    unknown_flag.names = vec![b"A".to_vec()];
    unknown_flag.messages = vec![MessageItem::text("x")];
    unknown_flag.encryption_flag = Some(2);
    unknown_flag.xor_key = 0x10;
    let parsed = parse_message_file(&unknown_flag.build(), "cp932", "strict", true).unwrap();
    assert!(parsed.encrypted);
    assert!(diag_codes(&parsed.diagnostics).contains(&"message.unknown_encryption_flag"));

    let mut placeholders = MessageBuilder::default();
    placeholders.messages = vec![MessageItem::raw(b"Hi \xF0\x40!")];
    let parsed = parse_message_file(&placeholders.build(), "cp932", "strict", true).unwrap();
    assert_eq!(parsed.messages[0].text, "Hi {FN}!");
    assert_eq!(parsed.messages[0].text_raw, b"Hi \xF0\x40!");
    let parsed_no = parse_message_file(&placeholders.build(), "cp932", "strict", false).unwrap();
    assert!(!parsed_no.messages[0].text.contains("{FN}"));

    let mut bad_names = MessageBuilder::default();
    bad_names.names = vec![b"Only".to_vec()];
    bad_names.messages = vec![MessageItem::text("x")];
    bad_names.commands = vec![(-1, vec![0]), (99, vec![0])];
    let parsed = parse_message_file(&bad_names.build(), "cp932", "strict", true).unwrap();
    assert_eq!(parsed.resolve_name(&parsed.commands[0]), None);
    assert_eq!(parsed.resolve_name(&parsed.commands[1]), None);
    assert!(!diag_codes(&parsed.diagnostics).contains(&"message.negative_name_index"));
    assert!(diag_codes(&parsed.diagnostics).contains(&"message.name_index_out_of_range"));
    assert!(diag_codes(&parsed.diagnostics).contains(&"message.duplicate_param"));

    let mut inv_params = MessageBuilder::default();
    inv_params.messages = vec![
        MessageItem::text("a"),
        MessageItem::text("b"),
        MessageItem::text("c"),
    ];
    inv_params.commands = vec![(0, vec![1, 3]), (0, vec![1]), (0, vec![])];
    let parsed = parse_message_file(&inv_params.build(), "cp932", "strict", true).unwrap();
    for code in [
        "message.unusual_param_count",
        "message.param_index_out_of_range",
        "message.duplicate_param",
        "message.non_increasing_params",
        "message.nonconsecutive_pair",
    ] {
        assert!(diag_codes(&parsed.diagnostics).contains(&code), "{code}");
    }
    assert_eq!(parsed.commands[0].params, vec![1, 3]);

    assert_truncated(parse_message_file(b"[SCR-MESSAGE]", "cp932", "strict", true).map(|_| ()));
    assert_format(
        parse_message_file(b"not a message file at all", "cp932", "strict", true).map(|_| ()),
    );
    assert_unsupported(
        parse_message_file(
            b"[SCR-MESSAGE]ver3.0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0",
            "cp932",
            "strict",
            true,
        )
        .map(|_| ()),
    );
}

#[test]
fn params_full_v57_v58_versions_and_malformed() {
    let mut spec = ParamsSpec::new((5, 7));
    spec.archives = vec![("InstallName".into(), "InstallSource".into())];
    let mut child = SettingSpec::leaf("Child", &[("child_key", "child_value")]);
    child.children.clear();
    let mut sound = SettingSpec::leaf("SoundRoot", &[("key", "value"), ("key2", "value2")]);
    sound.children.push(child);
    spec.sound_tree = Some(sound);
    spec.window_tree = Some(SettingSpec::leaf("WindowRoot", &[]));
    spec.unknown_list_1 = vec![(1, 2, 3), (4, 5, 6)];
    spec.picture_key = test_key();
    spec.sequences = vec![SequenceSpec {
        name: "SequenceOne".into(),
        commands: vec![
            (0, vec![]),
            (1, vec![]),
            (2, concat(&[vec![0], i32le(123)])),
            (
                3,
                concat(&[
                    vec![1, 2, 6],
                    "snd".encode_utf16().flat_map(|u| u.to_le_bytes()).collect(),
                ]),
            ),
            (
                4,
                concat(&[
                    vec![3, 8],
                    "load"
                        .encode_utf16()
                        .flat_map(|u| u.to_le_bytes())
                        .collect(),
                ]),
            ),
            (
                5,
                concat(&[
                    vec![2],
                    "a".encode_utf16().flat_map(|u| u.to_le_bytes()).collect(),
                    i32le(77),
                    vec![4],
                    "bc".encode_utf16().flat_map(|u| u.to_le_bytes()).collect(),
                ]),
            ),
            (6, vec![7, 8]),
            (7, vec![]),
            (8, (0..21).collect()),
            (9, (0..9).collect()),
        ],
    }];
    spec.unknown_list_2 = vec!["C8A".into(), "C8B".into()];
    spec.unknown_list_3 = vec![("PlaceA".into(), 10), ("PlaceB".into(), 2)];
    spec.unknown_string_1 = "E0Value".into();
    spec.unknown_list_4 = vec![vec!["a".into(), "b".into()], vec![]];
    spec.thumbnails = vec![ThumbSpec {
        name: "Thumb1".into(),
        labels: (0..7).map(|i| format!("L{i}")).collect(),
        unknown_value_2: 20,
        unknown_value_3: 24,
        unknown_value_4: 28,
    }];
    spec.scene_names = vec!["Scene1".into(), "Scene2".into()];
    spec.picture_gallery = vec![CgSpec {
        name: "CGGroup".into(),
        items: vec![("cg1".into(), (10, 20), 30), ("cg2".into(), (-1, -2), -3)],
    }];
    spec.scene_gallery = vec![SceneRegSpec {
        name: "RecGroup".into(),
        items: vec![
            ("rec1".into(), "001.scr".into(), None),
            ("rec2".into(), "002.scr".into(), None),
        ],
    }];
    spec.file_table = vec![
        FileSpec::Plain("plain.bin".into()),
        FileSpec::Group(
            "group.bin".into(),
            vec!["alt1.bin".into(), "alt2.bin".into()],
        ),
        FileSpec::Exc("exc.bin".into(), "override.bin".into(), 11, 22),
    ];
    spec.layer_group_table = vec![vec![0, 1], vec![], vec![2]];
    spec.picture_groups = vec![("CG1".into(), vec![0, 1]), ("CG2".into(), vec![2])];
    spec.background_groups = vec![("BG1".into(), vec![0])];
    spec.named_positions = vec![("Start".into(), 0, 0x100), ("End".into(), 1, 0)];
    let params = parse_params(&spec.build()).unwrap();
    assert_eq!(params.version, (5, 7));
    assert_eq!(params.unknown_value_1, 0x1234);
    assert_eq!((params.screen_width, params.screen_height), (1280, 720));
    assert_eq!(params.layer_capacities, [1, 2, 3, 4, 5, 6, 7]);
    assert_eq!(params.archives[0].file_name, "InstallName");
    assert_eq!(params.archives[0].medium_label, "InstallSource");
    assert_eq!(params.one_shot_channels, 3);
    assert_eq!(params.effect_loop_channels, 3);
    assert_eq!(params.voice_channels, 1);
    assert_eq!(params.character_loop_channels, 2);
    assert_eq!(params.ducking_mode, 2);
    let layout = params.audio_bank_layout();
    assert_eq!(layout.total_handles(), 10);
    assert_eq!(layout.total_se_slots(), 8);
    assert_eq!(layout.first_se_start(), 2);
    assert_eq!(layout.second_se_start(), 4);
    assert_eq!(layout.third_se_start(), 7);
    assert_eq!(params.picture_key(), Some(&test_key()[..]));
    assert_eq!(params.unknown_list_1, vec![(1, 2, 3), (4, 5, 6)]);
    assert_eq!(params.unknown_list_2, ["C8A", "C8B"]);
    assert_eq!(params.unknown_list_3[1], ("PlaceB".to_string(), 2));
    assert_eq!(params.unknown_string_1, "E0Value");

    let sound = params.sound_tree.as_ref().unwrap();
    assert_eq!(sound.name, "SoundRoot");
    assert_eq!(
        sound.values,
        vec![
            ("key".into(), "value".into()),
            ("key2".into(), "value2".into())
        ]
    );
    assert_eq!(sound.children[0].name, "Child");
    assert!(params.colour_tree.is_none());
    assert_eq!(params.window_tree.as_ref().unwrap().name, "WindowRoot");

    let sequence = &params.sequences[0];
    assert_eq!(sequence.name, "SequenceOne");
    assert_eq!(sequence.commands.len(), 10);
    assert_eq!(sequence.commands[2], SequenceCommand::Wait { frames: 123 });
    assert!(matches!(
        &sequence.commands[3],
        SequenceCommand::Sound { name, .. } if name == "snd"
    ));
    assert!(matches!(
        sequence.commands[5],
        SequenceCommand::Transition { progress: 77, .. }
    ));
    assert_eq!(sequence.commands[8].code(), 8);

    let thumb = &params.thumbnails[0];
    assert_eq!(thumb.name, "Thumb1");
    assert_eq!(thumb.thumbnail, "L0");
    assert_eq!(thumb.further_names[5], "L6");
    assert_eq!(thumb.unknown_value_2, 20);
    assert_eq!(params.scene_names.len(), 2);
    let cg = &params.picture_gallery[0];
    assert_eq!(cg.name, "CGGroup");
    assert_eq!(cg.items.len(), 2);
    assert_eq!(cg.items[0].unknown_value_5, (10, 20));
    let rec = &params.scene_gallery[0];
    assert_eq!(rec.items[0].scenes, ["rec1"]);
    assert_eq!(rec.items[0].thumbnail, "001.scr");
    assert_eq!(
        params.file_table[1].kind,
        FileKind::List(vec!["alt1.bin".into(), "alt2.bin".into()])
    );
    assert!(matches!(
        &params.file_table[2].kind,
        FileKind::Kind2 { name, value_1: 11, value_2: 22 } if name == "override.bin"
    ));
    assert_eq!(params.layer_group_table[0], [0, 1]);
    assert_eq!(params.picture_groups[0].items, [0, 1]);
    assert_eq!(params.background_groups[0].items, [0]);
    assert_eq!(
        (
            params.named_positions[0].script_number,
            params.named_positions[0].byte_offset
        ),
        (0, 0x100)
    );

    let mut v58 = ParamsSpec::new((5, 8));
    v58.scene_gallery = vec![SceneRegSpec {
        name: "Rec58".into(),
        items: vec![("one".into(), "one.scr".into(), Some(1))],
    }];
    let p = parse_params(&v58.build()).unwrap();
    assert_eq!(p.scene_gallery[0].items[0].thumbnail, "one");
    assert_eq!(p.scene_gallery[0].items[0].scenes, ["one.scr"]);

    let mut refs = ParamsSpec::new((5, 7));
    refs.file_table = vec![FileSpec::Plain("only.scr".into())];
    refs.layer_group_table = vec![vec![5], vec![]];
    refs.picture_groups = vec![("CG".into(), vec![9])];
    refs.background_groups = vec![("BG".into(), vec![-1])];
    refs.named_positions = vec![("Bad".into(), 9, 0)];
    let p = parse_params(&refs.build()).unwrap();
    for code in [
        "params.layer_group_index_out_of_range",
        "params.group_index_out_of_range",
        "params.named_position_file_out_of_range",
    ] {
        assert!(diag_codes(&p.diagnostics).contains(&code));
    }

    assert_truncated(parse_params(b"[SCR-PARAMS]v05").map(|_| ()));
    assert_format(parse_params(b"NOTPARAMS\0\0\0\0\0\0\0\0\0\0\0").map(|_| ()));
    let mut trunc_spec = ParamsSpec::new((5, 7));
    trunc_spec.scene_names = vec!["Scene".into()];
    let full = trunc_spec.build();
    assert_truncated(parse_params(&full[..full.len() - 1]).map(|_| ()));
}

#[test]
fn script_operands_v53_segments_layers_and_validation() {
    let mut choice_payload = vec![0x03, 2];
    let groups = [[0i32, 1], [2, 3], [4, 5], [6, 7], [8, 9], [-1, 7]];
    for group in groups {
        for value in group {
            choice_payload.extend_from_slice(&i32le(value));
        }
    }
    let words = [3i32, 0, 10, -1, -1, 11, 12, -1, -1, 5];
    let mut words_payload = Vec::new();
    for w in words {
        words_payload.extend_from_slice(&i32le(w));
    }
    let mut write_payload = Vec::new();
    write_payload.extend_from_slice(&u16le(0x112));
    write_payload.extend_from_slice(&i32le(5));
    write_payload.extend_from_slice(&i32le(7));
    write_payload.extend_from_slice(&i32le(-1));
    // Two u16 words and two i32 values, the flags/op byte first.
    let mut write_payload = Vec::new();
    write_payload.extend_from_slice(&[0x12, 1]);
    write_payload.extend_from_slice(&u16le(5));
    write_payload.extend_from_slice(&i32le(7));
    write_payload.extend_from_slice(&i32le(-1));
    let title_bytes = cp932("セーブ");
    let instructions = vec![
        instruction(0x01, &write_payload),
        instruction(0x04, b""),
        instruction(0x05, &concat(&[vec![0], u16le(30)])),
        instruction(0x05, &concat(&[vec![0x80], u16le(60)])),
        instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![0]])),
        instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![1], u32le(42)])),
        instruction(
            0x06,
            &concat(&[u32le(0), i32le(-1), vec![8, 1, 2], i16le(-3), i16le(4)]),
        ),
        instruction(0x07, &words_payload),
        instruction(0x08, &choice_payload),
        instruction(0x09, &concat(&[vec![2], i32le(100)])),
        instruction(0x09, &concat(&[vec![0xFF], i32le(-1)])),
        instruction(0x0A, &i32le(-1)),
        instruction(
            0x0D,
            &concat(&[vec![0x22, 7], u16le(7), i32le(100), i32le(-1)]),
        ),
        instruction(0x0C, &concat(&[vec![4], u32le(9)])),
        instruction(0x0C, &concat(&[vec![0x52], u32le(9), u32le(4)])),
        instruction(0x0E, &concat(&[vec![2], u16le(7), u32le(0x10)])),
        instruction(0x0F, &concat(&[vec![2], u16le(7), u32le(0x10)])),
        instruction(0x0B, &u32le(0x10)),
        instruction(0x14, &concat(&[vec![1], u16le(2)])),
        instruction(
            0x15,
            &concat(&[vec![title_bytes.len() as u8], title_bytes.clone()]),
        ),
        instruction(0x16, &u16le(5)),
        instruction(0x18, b""),
        instruction(0x19, &u32le(0)),
        instruction(0x1A, &concat(&[vec![4], u32le(3)])),
    ];
    let raw = build_script(
        &instructions,
        2,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let script = parse_script(&raw).unwrap();
    assert_eq!(script.signature, "[SCR-Ver5.2]");
    assert_eq!(script.version, "5.2");
    assert_eq!(script.minor, 2);
    assert_eq!(script.code_region, concat(&instructions));
    assert_eq!(script.instructions.len(), instructions.len());
    let get = |op: u16| -> Vec<&kaguya_native::scr::Instruction> {
        script
            .instructions
            .iter()
            .filter(|i| i.opcode == op)
            .collect()
    };
    let write = get(0x01)[0];
    assert_eq!(
        write.decoded.get("flags").unwrap(),
        &serde_json::json!(0x12)
    );
    assert_eq!(write.decoded.get("op").unwrap(), &serde_json::json!(1));
    assert_eq!(
        write.decoded.get("dest_var").unwrap(),
        &serde_json::json!(5)
    );
    assert_eq!(write.decoded.get("a").unwrap(), &serde_json::json!(7));
    assert_eq!(write.decoded.get("b").unwrap(), &serde_json::json!(-1));
    assert_eq!(
        write.decoded.get("kind").unwrap(),
        &serde_json::json!(0x112)
    );
    assert_eq!(
        get(0x05)[0].decoded.get("mode").unwrap(),
        &serde_json::json!(0)
    );
    assert_eq!(
        get(0x05)[1].decoded.get("frames").unwrap(),
        &serde_json::json!(60)
    );
    let layer8 = get(0x06)[2];
    assert_eq!(
        layer8.decoded.get("constant").unwrap(),
        &serde_json::json!(1)
    );
    assert_eq!(layer8.decoded.get("x").unwrap(), &serde_json::json!(2));
    assert_eq!(layer8.decoded.get("y").unwrap(), &serde_json::json!(-3));
    assert_eq!(layer8.decoded.get("z").unwrap(), &serde_json::json!(4));
    let dialogue = get(0x07)[0];
    assert_eq!(
        dialogue.decoded.get("command_index").unwrap(),
        &serde_json::json!(3)
    );
    assert_eq!(
        dialogue.decoded.get("bgm_file").unwrap(),
        &serde_json::json!(10)
    );
    assert_eq!(
        dialogue.decoded.get("line_number").unwrap(),
        &serde_json::json!(5)
    );
    assert_eq!(
        dialogue.decoded.get("audio_files").unwrap(),
        &serde_json::json!([-1, -1, 11, 12, -1])
    );
    assert_eq!(
        dialogue.decoded.get("trailing_word").unwrap(),
        &serde_json::json!(-1)
    );
    let choices = get(0x08)[0];
    assert_eq!(
        choices.decoded.get("flags").unwrap(),
        &serde_json::json!(0x03)
    );
    assert_eq!(
        choices.decoded.get("option_count").unwrap(),
        &serde_json::json!(2)
    );
    assert_eq!(
        choices.decoded.get("choice_indices").unwrap(),
        &serde_json::json!([0, 1])
    );
    assert_eq!(
        choices.decoded.get("trailing_word").unwrap(),
        &serde_json::json!(-1)
    );
    assert_eq!(
        get(0x0C)[1].decoded.get("extra").unwrap(),
        &serde_json::json!(4)
    );
    assert_eq!(
        get(0x15)[0].decoded.get("title").unwrap(),
        &serde_json::json!("セーブ")
    );
    assert_eq!(
        get(0x1A)[0].decoded.get("script_files_index").unwrap(),
        &serde_json::json!(3)
    );
    let text = disassemble(&script);
    for needle in [
        "write_variable",
        "mode=0x80 frames=60",
        "layer_index=0 field=-1 mode=0",
        "param=42",
        "command=3 layer=0 bgm=10 trailing=-1 line=5",
        "flags=0x03 options=2",
        "channel=0x02 file_index=100",
        "target=0x10 (file-relative)",
        "program_id=2",
        "title='セーブ'",
    ] {
        assert!(text.contains(needle), "missing {needle}: {text}");
    }

    // v5.3 layouts
    let mut words53 = Vec::new();
    for w in [1i32, 0, -1, 2, 3, -1, 4, 5, -1, -1, 9] {
        words53.extend_from_slice(&i32le(w));
    }
    let groups53 = [[0i32, 1], [2, 3], [4, 5], [6, 7], [8, 9], [10, -1]];
    let mut choice53 = vec![0x01, 2];
    for group in groups53 {
        for value in group {
            choice53.extend_from_slice(&i32le(value));
        }
    }
    choice53.extend_from_slice(&i32le(9));
    let raw = build_script(
        &[instruction(0x07, &words53), instruction(0x08, &choice53)],
        3,
        Some(vec![]),
        &[],
        b"",
    );
    let script = parse_script(&raw).unwrap();
    let dialogue = &script.instructions[0];
    assert_eq!(dialogue.length, 48);
    assert_eq!(
        dialogue.decoded.get("line_number").unwrap(),
        &serde_json::json!(9)
    );
    let choices = &script.instructions[1];
    assert_eq!(choices.length, 58);
    assert_eq!(
        choices.decoded.get("first_bank").unwrap(),
        &serde_json::json!([5, 6, 7])
    );
    assert_eq!(
        choices.decoded.get("second_bank").unwrap(),
        &serde_json::json!([8, 9, 10])
    );
    assert_eq!(
        choices.decoded.get("trailing_word").unwrap(),
        &serde_json::json!(-1)
    );
    assert_eq!(
        choices.decoded.get("line_number").unwrap(),
        &serde_json::json!(9)
    );
    assert_eq!(
        choices.decoded.get("aux_slots").unwrap(),
        &serde_json::json!([5, 6, 7, 8, 9, 10])
    );

    // v5.2 rejects v5.3 lengths.
    let groups52 = [[0i32, 1], [2, 3], [4, 5], [6, 7], [8, 9], [10, 11]].concat();
    let mut groups52_payload = groups52.clone();
    let mut choice52 = vec![0x01, 2];
    for value in groups52_payload.drain(..) {
        choice52.extend_from_slice(&i32le(value));
    }
    choice52.extend_from_slice(&i32le(-1));
    let raw = build_script(
        &[instruction(0x07, &words53), instruction(0x08, &choice52)],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let script = parse_script(&raw).unwrap();
    assert!(diag_codes(&script.instructions[0].diagnostics).contains(&"scr.dialogue_length"));
    assert!(script.instructions[0].decoded.is_empty());
    assert!(diag_codes(&script.instructions[1].diagnostics).contains(&"scr.choices_length"));

    // Unexpected operand lengths diagnostics.
    let bad_instructions = vec![
        instruction(0x01, &[0u8; 11]),
        instruction(0x04, &[0]),
        instruction(0x05, &[0, 1]),
        instruction(0x06, &[0u8; 8]),
        instruction(0x07, &[0u8; 4]),
        instruction(0x08, &[0, 1]),
        instruction(0x09, &[0, 1]),
        instruction(0x0A, &[0, 1]),
        instruction(0x0B, &[0, 1]),
        instruction(0x0C, &[4, 0]),
        instruction(0x0D, &[0u8; 8]),
        instruction(0x0E, &[2]),
        instruction(0x14, &[1]),
        instruction(0x15, &[3, b'a', b'b']),
        instruction(0x16, &[0]),
        instruction(0x18, &[0]),
        instruction(0x19, &[0]),
        instruction(0x1A, &[4]),
    ];
    let raw = build_script(&bad_instructions, 2, Some(vec![]), &[], b"");
    let script = parse_script(&raw).unwrap();
    let expected = [
        "scr.write_variable_length",
        "scr.end_script_length",
        "scr.wait_length",
        "scr.apply_layer_length",
        "scr.dialogue_length",
        "scr.choices_length",
        "scr.se_length",
        "scr.bgm_length",
        "scr.jump_length",
        "scr.exec_length",
        "scr.compare_length",
        "scr.branch_length",
        "scr.program_length",
        "scr.save_title_length",
        "scr.register_scene_length",
        "scr.refresh_save_length",
        "scr.save_point_length",
        "scr.follow_length",
    ];
    for (idx, code) in expected.iter().enumerate() {
        let got = script.instructions[idx]
            .diagnostics
            .iter()
            .find(|d| d.code.starts_with("scr."))
            .map(|d| d.code.as_str());
        assert_eq!(got, Some(*code), "instruction {idx}");
        assert!(script.instructions[idx].decoded.is_empty());
    }

    let bad_title = parse_script(&build_script(
        &[instruction(0x15, &[1, 0x81])],
        2,
        Some(vec![]),
        &[],
        b"",
    ))
    .unwrap();
    assert!(
        diag_codes(&bad_title.instructions[0].diagnostics).contains(&"scr.save_title_encoding")
    );

    let unknown = parse_script(&build_script(
        &[instruction(0x99, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    ))
    .unwrap();
    assert!(unknown.instructions[0].role.is_none());
    assert!(diag_codes(&unknown.instructions[0].diagnostics).contains(&"scr.unknown_opcode"));
    assert!(unknown.disassemble().contains("unknown opcode"));

    assert_truncated(parse_script(b"[SCR-Ver5.2]").map(|_| ()));
    assert_format(parse_script(b"XXXXXXXXXXXX\0\0\0\0").map(|_| ()));
    assert_unsupported(parse_script(b"[SCR-Ver4.2]\0\0\0\0").map(|_| ()));
    assert_truncated(parse_script(b"[SCR-Ver5.2]\0\0\0\x0a\0\0\0\0").map(|_| ()));
    let empty = parse_script(&build_script(&[], 2, Some(vec![]), &[], b"")).unwrap();
    assert!(empty.instructions.is_empty());
    assert_eq!(
        empty
            .segments
            .iter()
            .map(|s| s.label.as_str())
            .collect::<Vec<_>>(),
        vec!["[SAVE]", "[LAYER]"]
    );
    assert!(empty.layer_groups.is_empty());

    // Branch/save validation.
    let bad = parse_script(&build_script(
        &[instruction(0x0B, &u32le(0x1234))],
        2,
        Some(vec![0x10, 0x99]),
        &[],
        b"",
    ))
    .unwrap();
    assert!(diag_codes(&bad.diagnostics).contains(&"scr.branch_target_not_instruction"));
    assert!(diag_codes(&bad.diagnostics).contains(&"scr.save_offset_opcode"));
    assert!(diag_codes(&bad.diagnostics).contains(&"scr.save_offset_not_instruction"));
    let missing = parse_script(&build_script(
        &[instruction(0x07, &[0u8; 40])],
        2,
        Some(vec![]),
        &[],
        b"",
    ))
    .unwrap();
    assert!(diag_codes(&missing.diagnostics).contains(&"scr.save_missing_opcode_offsets"));

    // Layers + segments.
    let group0 = vec![
        layer_record_0e(3, 0x10, 0, -5, -2, 0, b"\xff\0"),
        layer_record_0e(4, 0, 6, 12, 34, 0, b"\0\0"),
    ];
    let group1 = vec![
        layer_record_1a(7, 0, 2, -100, -200, 0, 8, 3, (145, 150, 255)),
        layer_record_0e(5, 0, 1, 0, -32768, 0, b"\0\0"),
    ];
    let raw = build_script(
        &[instruction(0x05, &concat(&[vec![0], u16le(1)]))],
        2,
        Some(vec![]),
        &[group0, group1],
        b"",
    );
    let script = parse_script(&raw).unwrap();
    assert_eq!(script.layer_groups.len(), 2);
    assert_eq!(script.layers.len(), 4);
    let g0 = &script.layer_groups[0];
    assert_eq!(g0.record_count, 2);
    assert_eq!(script.layers[0].trailer.as_deref(), Some(&b"\xff\0"[..]));
    assert_eq!(script.layers[0].screen_position(100, 200), (95, 198));
    let third = &script.layers[2];
    assert_eq!(third.tag, 0x001A);
    assert_eq!(
        (third.mode, third.constant, third.values),
        (Some(8), Some(3), Some((145, 150, 255)))
    );
    assert!(script.layers[3].trailer.is_some());
    assert_eq!(g0.offset, script.layer_region_start);

    let empty_group = parse_script(&build_script(&[], 2, Some(vec![]), &[vec![]], b"")).unwrap();
    assert_eq!(empty_group.layer_groups.len(), 1);
    assert_eq!(empty_group.layer_groups[0].record_count, 0);

    let code = instruction(0x05, &concat(&[vec![0], u16le(1)]));
    assert_format(
        parse_script(&concat(&[
            format!("[SCR-Ver5.2]").as_bytes().to_vec(),
            u32le(code.len() as u32),
            code.clone(),
            b"[SAVE]".to_vec(),
            u32le(0),
            b"[LAYER]".to_vec(),
            u32le(0),
            vec![0],
        ]))
        .map(|_| ()),
    );
    assert_format(
        parse_script(&concat(&[
            b"[SCR-Ver5.2]".to_vec(),
            u32le(code.len() as u32),
            code.clone(),
        ]))
        .map(|_| ()),
    );
}

#[test]
fn json_diagnostics_and_params_json_ready() {
    let diags = vec![kaguya_native::binary::warn("x.y", "msg", Some(4))];
    let json = diagnostics_to_json(&diags);
    assert_eq!(json[0]["code"], "x.y");
    assert_eq!(json[0]["offset"], 4);
    let params = parse_params(&ParamsSpec::new((5, 7)).build()).unwrap();
    assert_eq!(params.version, (5, 7));
    let value: Value = serde_json::to_value(diagnostics_to_json(&params.diagnostics)).unwrap();
    assert!(value.is_array());
    assert_eq!(SAVE_ELIGIBLE_OPCODES, [0x07, 0x08, 0x19]);
}

#[test]
fn binary_reader_bounds_and_shared_helpers() {
    use kaguya_native::binary::{ByteReader, check_count, decode_ansi, decode_utf16le, xor_repeat};
    let mut reader = ByteReader::new(&[0x34, 0x12, 0x78, 0x56, 0xef, 0xbe, 0xad, 0xde], 0x10);
    assert_eq!(reader.offset(), 0x10);
    assert_eq!(reader.u16("u16").unwrap(), 0x1234);
    assert_eq!(
        reader.i32("i32").unwrap(),
        i32::from_le_bytes([0x78, 0x56, 0xEF, 0xBE])
    );
    assert_eq!(reader.remaining(), 2);
    assert_eq!(reader.u16("tail").unwrap(), 0xDEAD);
    assert_eq!(reader.remaining(), 0);
    assert_truncated(reader.u8("missing"));
    assert_truncated(reader.peek(1, "peek"));
    let mut short = ByteReader::new(&[1, 2], 0);
    assert_truncated(short.read(3, "slice"));
    assert_truncated(short.subreader(3, "sub"));
    assert!(short.unread(1).is_err());
    assert_eq!(short.read(1, "byte").unwrap(), &[1]);
    assert!(short.unread(1).is_ok());
    assert_eq!(short.pos(), 0);
    assert!(short.unread(1).is_err());

    assert_eq!(
        decode_utf16le(&[0x41, 0x00, 0x42, 0x00], "text").unwrap(),
        "AB"
    );
    assert_format(decode_utf16le(&[0x41], "text"));
    assert_format(decode_utf16le(&[0x00, 0xD8], "surrogate"));
    assert_eq!(decode_ansi(b"ABC", "name").unwrap(), "ABC");
    assert_eq!(
        xor_repeat(&[1, 2, 3, 4], &[1, 2]).unwrap(),
        vec![0, 0, 2, 6]
    );
    assert_format(xor_repeat(&[1], &[]));
    assert_format(check_count(-1, 1, 10, "items"));
    assert_truncated(check_count(11, 1, 10, "items"));
    assert!(check_count(2, 4, 8, "items").is_ok());
}
