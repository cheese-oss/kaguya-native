//! Compressed entry unpacking: whole entries, Huffman/move-to-front/block-sort
//! stages, run-length expansion, damaged input, and the rule encrypting one
//! block in groups of four with the leftover bytes in reverse key order.

mod common;

use common::*;
use kaguya_native::binary::KaguyaError;
use kaguya_native::compression::{MAX_UNPACKED_SIZE, expand_lanes, read_bmr_header, unpack_bmr};
use kaguya_native::link6::{decrypt_block, parse_archive};

/// A worked whole-chain entry.
const EXAMPLE: [u8; 32] = [
    0x42, 0x4D, 0x52, 0x02, 0x16, 0, 0, 0, 0x06, 0, 0, 0, 0x09, 0, 0, 0, //
    0x0C, 0, 0, 0, 0xC8, 0x50, 0x00, 0x0B, 0x05, 0x03, 0x21, 0x20, 0x20, 0x65, 0xDD, 0xF0,
];

fn example_output() -> Vec<u8> {
    let mut out = [0x41, 0x10].repeat(8);
    out.extend([0x42, 0x10].repeat(3));
    out
}

fn unpack(entry: &[u8]) -> Result<Vec<u8>, KaguyaError> {
    unpack_bmr(entry, MAX_UNPACKED_SIZE, &mut Vec::new())
}

/// The example with one header field replaced.
fn with_field(at: usize, value: u32) -> Vec<u8> {
    let mut entry = EXAMPLE.to_vec();
    entry[at..at + 4].copy_from_slice(&u32le(value));
    entry
}

fn refused(entry: &[u8], part: &str) {
    let message = unpack(entry).expect_err(part).to_string();
    assert!(message.contains(part), "{message:?} lacks {part:?}");
}

/// An entry whose first three stages produce `runs`: the unpacking transforms
/// run backwards.
fn pack(runs: &[u8], lanes: u8, size: usize) -> Vec<u8> {
    // Block sort: the last column of the sorted rotations.
    let n = runs.len();
    let mut rotations: Vec<usize> = (0..n).collect();
    rotations.sort_by_key(|&r| (0..n).map(|i| runs[(r + i) % n]).collect::<Vec<_>>());
    let primary = rotations.iter().position(|&r| r == 0).unwrap();
    let last: Vec<u8> = rotations.iter().map(|&r| runs[(r + n - 1) % n]).collect();
    // Move to front.
    let mut list: Vec<u8> = (0..=255).collect();
    let places: Vec<u8> = last
        .iter()
        .map(|&value| {
            let place = list.iter().position(|&v| v == value).unwrap();
            list.remove(place);
            list.insert(0, value);
            place as u8
        })
        .collect();
    // A tree with all 256 byte values at depth 8.
    fn tree(bits: &mut Vec<u8>, depth: u32, value: u32) {
        bits.push(u8::from(depth < 8));
        if depth < 8 {
            tree(bits, depth + 1, value * 2);
            tree(bits, depth + 1, value * 2 + 1);
        } else {
            bits.extend((0..8).rev().map(|i| (value >> i) as u8 & 1));
        }
    }
    let mut bits = Vec::new();
    tree(&mut bits, 0, 0);
    for place in places {
        bits.extend((0..8).rev().map(|i| place >> i & 1));
    }
    let coded: Vec<u8> = bits
        .chunks(8)
        .map(|c| c.iter().enumerate().fold(0, |b, (i, bit)| b | bit << (7 - i)))
        .collect();
    let mut entry = vec![b'B', b'M', b'R', lanes];
    for field in [size, primary, n, coded.len()] {
        entry.extend(u32le(field as u32));
    }
    entry.extend(coded);
    entry
}

#[test]
fn data_packed_backwards_unpacks() {
    // Repeating data, on which the chain of the block sort closes early.
    for plain in [&b"A"[..], b"ABABABAB", b"TOMATOTOMATO", &[0; 300], &[255, 0, 255, 0, 1]] {
        assert_eq!(unpack(&pack(plain, 0, plain.len())).unwrap(), plain);
    }
    let all: Vec<u8> = (0..2000u32).map(|i| (i * i % 257) as u8).collect();
    assert_eq!(unpack(&pack(&all, 0, all.len())).unwrap(), all);
    assert_eq!(
        unpack(&pack(&[4, 4, 5], 1, 8)).unwrap_err().to_string(),
        "run-length data ends early"
    );
}

#[test]
fn whole_chain_example() {
    let header = read_bmr_header(&EXAMPLE).unwrap();
    assert_eq!(
        (
            header.lanes,
            header.file_size,
            header.primary_index,
            header.symbol_count,
            header.coded_length
        ),
        (2, 22, 6, 9, 12)
    );
    let mut diagnostics = Vec::new();
    assert_eq!(
        unpack_bmr(&EXAMPLE, 22, &mut diagnostics).unwrap(),
        example_output()
    );
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
}

#[test]
fn run_length_examples() {
    let mut two_byte = vec![0xAA; 130];
    two_byte.push(0xBB);
    let cases: [(usize, &[u8], Vec<u8>); 6] = [
        (1, &[0x10, 0x20, 0x20, 3], vec![0x10, 0x20, 0x20, 0x20, 0x20, 0x20]),
        (1, &[7, 7, 0, 8, 8, 1, 9], vec![7, 7, 8, 8, 8, 9]),
        (1, &[0x55, 0x55, 0], vec![0x55, 0x55]),
        (
            3,
            &[0x41, 0x41, 2, 0x42, 0x30, 0x31, 0x31, 0, 0x50, 0x60, 0x70, 0x80],
            vec![0x41, 0x42, 0x50, 0x41, 0x30, 0x60, 0x41, 0x31, 0x70, 0x41, 0x31, 0x80],
        ),
        (1, &[0xAA, 0xAA, 0x80, 0, 0xBB], two_byte),
        (2, &[0, 0, 0x81, 0x2C, 0xFF, 0xFF, 0x81, 0x2C], [0, 0xFF].repeat(430)),
    ];
    for (lanes, packed, output) in cases {
        assert_eq!(expand_lanes(packed, lanes, output.len()).unwrap(), output);
    }
}

#[test]
fn run_length_boundaries() {
    // The largest counts of one and two bytes.
    assert_eq!(expand_lanes(&[1, 1, 127], 1, 129).unwrap(), [1; 129]);
    assert_eq!(expand_lanes(&[1, 1, 0xFF, 0xFF], 1, 32897).unwrap(), vec![1; 32897]);
    // The literal after a run is not compared with it, but the next one is
    // compared with that literal.
    assert_eq!(expand_lanes(&[5, 5, 0, 5, 5, 0], 1, 4).unwrap(), [5; 4]);
    // Lanes beyond the end of the output take no input.
    assert_eq!(expand_lanes(&[1, 2], 255, 2).unwrap(), [1, 2]);
    assert_eq!(expand_lanes(&[], 3, 0).unwrap(), Vec::<u8>::new());
    // Equal bytes in different lanes are no pair.
    assert_eq!(expand_lanes(&[9, 9], 2, 2).unwrap(), [9, 9]);

    for (packed, lanes, size) in [
        (&[1u8, 2][..], 0, 2),
        (&[1], 1, 2),             // input ends before a literal
        (&[1, 1], 1, 2),          // the count of a final pair is missing
        (&[1, 1, 0x80], 1, 300),  // half a count
        (&[1, 1, 2], 1, 3),       // run past the end
        (&[1, 2], 1, 1),          // left over
        (&[1], 1, 0),             // left over
    ] {
        assert!(expand_lanes(packed, lanes, size).is_err(), "{packed:?}");
    }
}

#[test]
fn damaged_entries_are_refused() {
    refused(&EXAMPLE[..19], "shorter than");
    refused(b"BMX", "BMR");
    let mut magic = EXAMPLE;
    magic[0] = b'C';
    refused(&magic, "BMR");
    refused(&EXAMPLE[..31], "coded bytes");
    refused(&with_field(16, 11), "ends early");

    // A tree of nothing but branches.
    let mut branches = EXAMPLE[..20].to_vec();
    branches[16..20].copy_from_slice(&u32le(40));
    branches.extend([0xFF; 40]);
    refused(&branches, "255 branches");

    refused(&with_field(8, 9), "primary index");
    refused(&with_field(4, 8), "above the file size");
    let mut no_lanes = EXAMPLE;
    no_lanes[3] = 0;
    refused(&no_lanes, "differs from file size");
    refused(&with_field(4, 23), "ends early");
    refused(&with_field(12, 8), "ends early");
    refused(&with_field(4, 21), "past the end");
    // The run [1, 1, 2] fills four bytes; a fourth byte of data is left over.
    refused(&pack(&[1, 1, 2, 7], 1, 4), "left over");
}

#[test]
fn implausible_sizes_are_refused_before_memory_is_reserved() {
    refused(&with_field(4, u32::MAX), "limit");
    let mut both = with_field(4, u32::MAX);
    both[12..16].copy_from_slice(&u32le(u32::MAX));
    refused(&both, "limit");
    assert!(unpack_bmr(&EXAMPLE, 21, &mut Vec::new()).is_err());
}

#[test]
fn harmless_oddities_only_warn() {
    let warnings = |entry: &[u8]| {
        let mut diagnostics = Vec::new();
        unpack_bmr(entry, 1024, &mut diagnostics).unwrap();
        diagnostics.into_iter().map(|d| d.code).collect::<Vec<_>>()
    };
    let mut after = EXAMPLE.to_vec();
    after.push(0);
    assert_eq!(warnings(&after), ["bmr.trailing_bytes"]);
    let mut inside = with_field(16, 13);
    inside.push(0);
    assert_eq!(warnings(&inside), ["bmr.unused_coded_bytes"]);
    // A single leaf: nine bits of tree, no code bits.
    let mut padding = build_bmr_from_symbols(&[0, 0], 0, 0, None);
    *padding.last_mut().unwrap() |= 1;
    assert_eq!(warnings(&padding), ["bmr.nonzero_padding"]);
}

#[test]
fn entry_flags() {
    let open = |payload: &[u8], flag: u16| {
        let data = build_link6(
            &[LinkEntry::new("one.bin", payload).flags(flag)],
            b"T",
            0,
            b"",
            false,
        );
        let archive = parse_archive(&data).unwrap();
        archive.extract_entry_default(0, Some(&test_key()))
    };
    assert_eq!(open(&EXAMPLE, 0).unwrap(), EXAMPLE);
    assert_eq!(open(&EXAMPLE, 2).unwrap(), example_output());
    assert!(open(b"plain text of a flagged entry", 2).is_err());
    for flag in [1, 3, 5, 6, 7, 8, 0x102] {
        let message = open(&EXAMPLE, flag).unwrap_err().to_string();
        assert!(
            message.contains("one.bin") && message.contains(&format!("flag {flag}")),
            "{message}"
        );
    }
}

#[test]
fn the_last_bytes_of_an_encrypted_block_take_the_key_reversed() {
    let key: Vec<u8> = (0x10..0x30).collect();
    let mut block = [0u8; 6];
    decrypt_block(&mut block, &key).unwrap();
    assert_eq!(block, [0x10, 0x11, 0x12, 0x13, 0x15, 0x14]);
    for (length, tail) in [(1, &[0x10][..]), (3, &[0x12, 0x11, 0x10]), (7, &[0x16, 0x15, 0x14])] {
        let mut block = vec![0; length];
        decrypt_block(&mut block, &key).unwrap();
        assert_eq!(&block[length - tail.len()..], tail);
    }
    // Longer than the key: both parts wrap around it.
    for length in [0, 31, 32, 33, 34, 35, 64, 99] {
        let plain: Vec<u8> = (0..length).map(|i| (i * 7) as u8).collect();
        let mut block = encrypt_block(&plain, &key);
        decrypt_block(&mut block, &key).unwrap();
        assert_eq!(block, plain, "{length}");
    }
    for bad in [0, 1, 31, 33] {
        assert!(decrypt_block(&mut [0; 4], &vec![1; bad]).is_err(), "{bad}");
    }
}

/// `cargo test --release --test packed_data -- --ignored --nocapture`
#[test]
#[ignore = "timing, for release builds"]
fn time_of_a_large_entry() {
    const SIZE: usize = 3_700_000;
    // All 256 leaves at depth 8, so every symbol takes eight code bits.
    fn tree(bits: &mut Vec<bool>, depth: u32, value: u32) {
        bits.push(depth < 8);
        if depth < 8 {
            tree(bits, depth + 1, value * 2);
            tree(bits, depth + 1, value * 2 + 1);
        } else {
            bits.extend((0..8).rev().map(|i| value >> i & 1 != 0));
        }
    }
    let mut bits = Vec::new();
    tree(&mut bits, 0, 0);
    let mut state = 0x1234_5678u32;
    for _ in 0..SIZE {
        state ^= state << 13;
        state ^= state >> 17;
        state ^= state << 5;
        bits.extend((0..8).map(|i| state >> (i + 11) & 1 != 0));
    }
    let coded: Vec<u8> = bits
        .chunks(8)
        .map(|c| (0..c.len()).fold(0, |b, i| b | u8::from(c[i]) << (7 - i)))
        .collect();
    let mut entry = b"BMR\0".to_vec();
    for field in [SIZE, SIZE / 2, SIZE, coded.len()] {
        entry.extend(u32le(field as u32));
    }
    entry.extend(coded);
    let start = std::time::Instant::now();
    assert_eq!(unpack(&entry).unwrap().len(), SIZE);
    println!("stages 1 to 3, {SIZE} bytes: {:?}", start.elapsed());

    let start = std::time::Instant::now();
    let packed: Vec<u8> = (0..4).flat_map(|lane| (0..SIZE / 4).map(move |i| (i + lane) as u8)).collect();
    assert_eq!(expand_lanes(&packed, 4, SIZE).unwrap().len(), SIZE);
    println!("run-length stage, {SIZE} literals: {:?}", start.elapsed());
}
