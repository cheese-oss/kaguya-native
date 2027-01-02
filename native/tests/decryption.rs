//! Encrypted-range rules for flagged entries (headers and difference data stay
//! clear), and the 16384-pixel picture size limit.

mod common;

use common::*;
use kaguya_native::alp::{MAX_IMAGE_DIM, decode_image, encrypted_blocks};
use kaguya_native::link6::parse_archive;
use std::ops::Range;

fn blocks(data: &[u8]) -> Vec<Range<usize>> {
    encrypted_blocks(data, true).unwrap().unwrap()
}

#[test]
fn clear_headers_of_pictures() {
    let mut bm = b"BM".to_vec();
    bm.resize(100, 0);
    bm[10..14].copy_from_slice(&u32le(70));
    assert_eq!(blocks(&bm), [70..100]);
    for (magic, header) in [(&b"AP-2"[..], 24), (b"AP-3", 24), (b"AP-0", 12), (b"AP-7", 12), (b"AP\0\0", 12)] {
        let mut data = magic.to_vec();
        data.resize(40, 0);
        assert_eq!(blocks(&data), [header..40], "{magic:?}");
        assert!(encrypted_blocks(&data[..header - 1], true).is_err());
    }
    bm[10..14].copy_from_slice(&u32le(101));
    assert!(encrypted_blocks(&bm, true).is_err());
    assert_eq!(encrypted_blocks(b"OggS....", true).unwrap(), None);

    // A file beginning BM counts as a bitmap only when at least 54 bytes long.
    let mut short = b"BM".to_vec();
    short.resize(53, 0);
    short[10..14].copy_from_slice(&u32le(20));
    assert_eq!(encrypted_blocks(&short, true).unwrap(), None);
    let mut smallest = b"BM".to_vec();
    smallest.resize(54, 0);
    smallest[10..14].copy_from_slice(&u32le(54));
    assert_eq!(encrypted_blocks(&smallest, true).unwrap(), Some(vec![54..54]));
}

/// A frame record of `size` pixel bytes, one channel, one row.
fn frame(size: u32, channels: bool) -> Vec<u8> {
    let mut out = concat(&[u32le(0), u32le(0), u32le(size), u32le(1)]);
    if channels {
        out.extend(u32le(1));
    }
    out.extend(vec![7; size as usize]);
    out
}

fn an21(marker: &[u8]) -> Vec<u8> {
    concat(&[
        b"AN21".to_vec(),
        u16le(1),
        vec![0, 0, 0], // one command that does nothing
        u16le(1),
        vec![0; 8],
        marker.to_vec(),
        u16le(2),
        vec![0; 16],
        frame(5, true),
    ])
}

#[test]
fn frames_of_animations() {
    // AN21 [PIC]10: the first frame only; [PIC]00: every frame.
    let mut first_only = an21(b"[PIC]10");
    let start = first_only.len() - 5;
    first_only.extend([1, 2, 0, 0, 0, 9, 9]);
    assert_eq!(blocks(&first_only), [start..start + 5]);
    let mut all = an21(b"[PIC]00");
    let second = all.len() + 20;
    all.extend(frame(6, true));
    assert_eq!(blocks(&all), [start..start + 5, second..second + 6]);

    for magic in [&b"PL00"[..], b"PL10"] {
        let mut data = concat(&[magic.to_vec(), u16le(2), vec![0; 16]]);
        data.extend(frame(5, true));
        data.extend(frame(3, true));
        assert_eq!(data.len(), 22 + 25 + 23);
        let expected: &[Range<usize>] = if magic == b"PL00" {
            &[42..47, 67..70]
        } else {
            &[42..47]
        };
        assert_eq!(blocks(&data), expected);
        data[4] = 0;
        assert!(encrypted_blocks(&data, true).is_err(), "no frames");
    }

    // AN00 records state no channel count and use 4.
    let an00 = concat(&[
        b"AN00".to_vec(),
        vec![0; 16],
        u16le(1),
        vec![0; 6],
        u16le(1),
        frame(0, false)[..8].to_vec(),
        u32le(2),
        u32le(1),
        vec![7; 8],
    ]);
    let end = an00.len();
    assert_eq!(blocks(&an00), [end - 8..end]);
    assert!(encrypted_blocks(&an00[..end - 1], true).is_err());

    for bad in [
        b"AN30....".to_vec(),
        b"PL20....".to_vec(),
        an21(b"[PIC]01"),
        an21(b"[PIC]11"),
        an21(b"[PIC]20"),
        an21(b"[PIC]30"),
    ] {
        assert!(encrypted_blocks(&bad, true).is_err());
    }
}

#[test]
fn only_link5_and_link6_archives_encrypt_animations() {
    let plain = concat(&[b"PL10".to_vec(), u16le(1), vec![0; 16], frame(6, true)]);
    let mut stored = plain.clone();
    let cipher = encrypt_block(&plain[42..], &test_key());
    stored[42..].copy_from_slice(&cipher);
    let entries = [LinkEntry::new("a.pl", &stored).flags(4)];
    let open = |data: Vec<u8>| {
        parse_archive(&data)
            .unwrap()
            .extract_entry_default(0, Some(&test_key()))
            .unwrap()
    };
    assert_eq!(open(build_link6(&entries, b"T", 0, b"", false)), plain);
    assert_eq!(open(build_link45(5, &entries, None, b"")), plain);
    assert_eq!(open(build_link45(4, &entries, None, b"")), stored);
}

#[test]
fn picture_sides_of_zero_or_above_the_limit_are_refused() {
    assert_eq!(MAX_IMAGE_DIM, 16384);
    for (width, height) in [(0, 1), (1, 0), (16385, 1), (1, 16385), (u32::MAX, u32::MAX)] {
        let mut data = b"AP-0".to_vec();
        data.extend(u32le(width));
        data.extend(u32le(height));
        let message = decode_image(&data).unwrap_err().to_string();
        assert!(message.contains("dimensions"), "{width}x{height}: {message}");
    }
    let mut widest = concat(&[b"AP-0".to_vec(), u32le(16384), u32le(1)]);
    widest.resize(12 + 16384, 0);
    assert_eq!(decode_image(&widest).unwrap().width, 16384);
}
