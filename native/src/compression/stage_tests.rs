//! Worked Huffman, move-to-front and inverse block sort examples, stage by
//! stage.

use super::*;

fn decode(coded: &[u8], count: usize) -> Vec<u8> {
    let mut diagnostics = Vec::new();
    let out = huffman_decode(coded, count, &mut diagnostics).unwrap();
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    out
}

#[test]
fn huffman_examples() {
    assert_eq!(
        decode(&[0x90, 0x64, 0x22, 0x1A, 0x60], 5),
        [0x41, 0x42, 0x41, 0x43, 0x41]
    );
    assert_eq!(decode(&[0x3D, 0x00], 5), [0x7A; 5]);
    assert_eq!(
        decode(&[0xC0, 0x00, 0x18, 0x0A, 0xFF, 0x02, 0x85, 0xBA, 0x00], 7),
        [0x00, 0x00, 0x02, 0xFF, 0x05, 0x01, 0x00]
    );
}

#[test]
fn move_to_front_examples() {
    for (input, output) in [
        (&[0x41, 0, 0, 0x42, 0, 1][..], &[0x41, 0x41, 0x41, 0x42, 0x42, 0x41][..]),
        (&[0, 0, 3, 2, 1, 0, 2], &[0, 0, 3, 1, 3, 3, 0]),
        (&[2, 2, 2, 0], &[2, 1, 0, 0]),
    ] {
        let mut bytes = input.to_vec();
        move_to_front_decode(&mut bytes);
        assert_eq!(bytes, output);
    }
}

#[test]
fn inverse_block_sort_examples() {
    assert_eq!(inverse_block_sort(b"MOTTOA", 4), b"TOMATO");
    assert_eq!(inverse_block_sort(b"BBBAAA", 0), b"ABABAB");
    assert_eq!(
        inverse_block_sort(&[5, 5, 5, 5, 2, 1, 0, 0], 4),
        [5, 0, 5, 1, 5, 0, 5, 2]
    );
}

/// A tree that is one chain of `branches` branches, with its leaves.
fn chain(branches: usize) -> Vec<u8> {
    let mut bits = vec![true; branches];
    bits.extend(std::iter::repeat_n(false, (branches + 1) * 9));
    let mut out = vec![0u8; bits.len().div_ceil(8) + 1];
    for (i, bit) in bits.into_iter().enumerate() {
        out[i / 8] |= u8::from(bit) << (7 - i % 8);
    }
    out
}

#[test]
fn a_tree_may_have_255_branches_and_no_more() {
    assert!(huffman_decode(&chain(255), 0, &mut Vec::new()).is_ok());
    let error = huffman_decode(&chain(256), 0, &mut Vec::new()).unwrap_err();
    assert!(error.to_string().contains("255 branches"), "{error}");
}
