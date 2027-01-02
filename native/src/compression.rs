//! Unpacking of `BMR` archive entries (Huffman, move-to-front, inverse block
//! sort and lane run-length expansion) and the lane run-length expansion that
//! AN21 animations share with them.
//!
//! Every function takes time and memory linear in its input and output.

use crate::binary::{Diagnostic, Result, format_error, truncated_error, warn};

/// Largest unpacked file accepted unless the caller says otherwise.
pub const MAX_UNPACKED_SIZE: usize = 64 * 1024 * 1024;

const HEADER_LENGTH: usize = 20;
const MAX_BRANCHES: usize = 255;

/// The 20-byte header of a `BMR` entry: magic, lanes, unpacked size, primary
/// index, symbol count and coded length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BmrHeader {
    /// Number of lanes of the run-length stage; 0 leaves the stage out.
    pub lanes: u8,
    /// Size of the unpacked file.
    pub file_size: usize,
    /// Where the inverse block sort starts.
    pub primary_index: usize,
    /// Number of bytes the Huffman stage produces.
    pub symbol_count: usize,
    /// Number of coded bytes after the header.
    pub coded_length: usize,
}

pub fn read_bmr_header(entry: &[u8]) -> Result<BmrHeader> {
    let magic = &entry[..entry.len().min(3)];
    if magic != &b"BMR"[..magic.len()] {
        return Err(format_error("packed entry does not begin with BMR"));
    }
    let Some(header) = entry.first_chunk::<HEADER_LENGTH>() else {
        return Err(truncated_error(format!(
            "BMR entry of {} bytes is shorter than its {HEADER_LENGTH}-byte header",
            entry.len()
        )));
    };
    let field = |at: usize| {
        u32::from_le_bytes([header[at], header[at + 1], header[at + 2], header[at + 3]]) as usize
    };
    Ok(BmrHeader {
        lanes: header[3],
        file_size: field(4),
        primary_index: field(8),
        symbol_count: field(12),
        coded_length: field(16),
    })
}

/// Unpack a `BMR` entry. A header asking for more than `limit` bytes is
/// refused before memory is reserved.
pub fn unpack_bmr(
    entry: &[u8],
    limit: usize,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<u8>> {
    let header = read_bmr_header(entry)?;
    let BmrHeader {
        lanes,
        file_size,
        primary_index,
        symbol_count,
        coded_length,
    } = header;
    let stored = &entry[HEADER_LENGTH..];
    let Some(coded) = stored.get(..coded_length) else {
        return Err(truncated_error(format!(
            "BMR entry announces {coded_length} coded bytes but holds {}",
            stored.len()
        )));
    };
    if file_size > limit {
        return Err(format_error(format!(
            "BMR file size {file_size} is above the limit of {limit} bytes"
        )));
    }
    if symbol_count > file_size {
        return Err(format_error(format!(
            "BMR symbol count {symbol_count} is above the file size {file_size}"
        )));
    }
    if primary_index >= symbol_count {
        return Err(format_error(format!(
            "BMR primary index {primary_index} is not below the symbol count {symbol_count}"
        )));
    }
    if lanes == 0 && symbol_count != file_size {
        return Err(format_error(format!(
            "BMR entry without a run-length stage: symbol count {symbol_count} differs from file size {file_size}"
        )));
    }
    if stored.len() > coded_length {
        diagnostics.push(warn(
            "bmr.trailing_bytes",
            format!(
                "{} bytes follow the coded data",
                stored.len() - coded_length
            ),
            Some(HEADER_LENGTH + coded_length),
        ));
    }

    let mut bytes = huffman_decode(coded, symbol_count, diagnostics)?;
    move_to_front_decode(&mut bytes);
    let sorted = inverse_block_sort(&bytes, primary_index);
    if lanes == 0 {
        Ok(sorted)
    } else {
        expand_lanes(&sorted, usize::from(lanes), file_size)
    }
}

/// A bit stream read from the most significant bit of each byte.
struct Bits<'a> {
    data: &'a [u8],
    used: usize,
}

impl Bits<'_> {
    fn bit(&mut self) -> Result<usize> {
        let Some(byte) = self.data.get(self.used / 8) else {
            return Err(truncated_error("BMR bit stream ends early"));
        };
        let bit = (byte >> (7 - self.used % 8)) & 1;
        self.used += 1;
        Ok(usize::from(bit))
    }

    fn byte(&mut self) -> Result<u8> {
        let mut value = 0;
        for _ in 0..8 {
            value = value << 1 | self.bit()? as u8;
        }
        Ok(value)
    }
}

#[derive(Clone, Copy)]
enum Node {
    Leaf(u8),
    /// Index of the branch.
    Branch(usize),
}

/// Read one node and everything below it. The branch limit also limits the
/// depth of the recursion.
fn read_node(bits: &mut Bits, branches: &mut Vec<[Node; 2]>) -> Result<Node> {
    if bits.bit()? == 0 {
        return Ok(Node::Leaf(bits.byte()?));
    }
    let index = branches.len();
    if index == MAX_BRANCHES {
        return Err(format_error(format!(
            "BMR code tree has more than {MAX_BRANCHES} branches"
        )));
    }
    branches.push([Node::Leaf(0); 2]);
    for side in 0..2 {
        let child = read_node(bits, branches)?;
        branches[index][side] = child;
    }
    Ok(Node::Branch(index))
}

fn huffman_decode(coded: &[u8], count: usize, diagnostics: &mut Vec<Diagnostic>) -> Result<Vec<u8>> {
    let mut bits = Bits {
        data: coded,
        used: 0,
    };
    let mut branches = Vec::new();
    let top = read_node(&mut bits, &mut branches)?;
    let mut out = Vec::with_capacity(count);
    match top {
        Node::Leaf(value) => out.resize(count, value),
        Node::Branch(_) => {
            for _ in 0..count {
                let mut node = top;
                while let Node::Branch(index) = node {
                    node = branches[index][bits.bit()?];
                }
                if let Node::Leaf(value) = node {
                    out.push(value);
                }
            }
        }
    }
    let used_bytes = bits.used.div_ceil(8);
    if used_bytes < coded.len() {
        diagnostics.push(warn(
            "bmr.unused_coded_bytes",
            format!("{} coded bytes are not used", coded.len() - used_bytes),
            None,
        ));
    }
    if bits.used % 8 != 0 && coded[used_bytes - 1] << (bits.used % 8) != 0 {
        diagnostics.push(warn(
            "bmr.nonzero_padding",
            "the bits after the last symbol are not zero",
            None,
        ));
    }
    Ok(out)
}

/// Replace each place in the list by the value found there.
fn move_to_front_decode(bytes: &mut [u8]) {
    let mut list: [u8; 256] = std::array::from_fn(|value| value as u8);
    for byte in bytes {
        let place = usize::from(*byte);
        list[..=place].rotate_right(1);
        *byte = list[0];
    }
}

/// `primary` is below `input.len()`, which fits in a u32.
fn inverse_block_sort(input: &[u8], primary: usize) -> Vec<u8> {
    // Where the positions holding each byte value start in the sorted list.
    let mut next = [0usize; 256];
    for &byte in input {
        next[usize::from(byte)] += 1;
    }
    let mut start = 0;
    for slot in &mut next {
        start += std::mem::replace(slot, start);
    }
    let mut sorted = vec![0u32; input.len()];
    for (position, &byte) in input.iter().enumerate() {
        let slot = &mut next[usize::from(byte)];
        sorted[*slot] = position as u32;
        *slot += 1;
    }
    let mut position = sorted[primary] as usize;
    (0..input.len())
        .map(|_| {
            let byte = input[position];
            position = sorted[position] as usize;
            byte
        })
        .collect()
}

/// Expand run-length packed lanes into exactly `size` bytes. Lane `i` fills
/// positions `i`, `i + lanes`, `i + 2 * lanes` and so on, and the lanes follow
/// one another in `packed`, which must be used up. The caller bounds `size`.
pub fn expand_lanes(packed: &[u8], lanes: usize, size: usize) -> Result<Vec<u8>> {
    if lanes == 0 {
        return Err(format_error("run-length data with 0 lanes"));
    }
    let mut input = packed.iter().copied();
    let mut take = || {
        input
            .next()
            .ok_or_else(|| truncated_error("run-length data ends early"))
    };
    let mut out = vec![0; size];
    // A lane beyond the end of the output has nothing to store.
    for lane in 0..lanes.min(size) {
        let mut position = lane;
        // The literal a following one is compared with.
        let mut previous = None;
        while position < size {
            let literal = take()?;
            out[position] = literal;
            position += lanes;
            if previous != Some(literal) {
                previous = Some(literal);
                continue;
            }
            let first = take()?;
            let count = if first < 128 {
                usize::from(first)
            } else {
                usize::from(first & 127) * 256 + usize::from(take()?) + 128
            };
            for _ in 0..count {
                let Some(slot) = out.get_mut(position) else {
                    return Err(format_error(
                        "run-length data runs past the end of the output",
                    ));
                };
                *slot = literal;
                position += lanes;
            }
            previous = None;
        }
    }
    match input.len() {
        0 => Ok(out),
        left => Err(format_error(format!(
            "{left} bytes of run-length data are left over"
        ))),
    }
}

#[cfg(test)]
mod stage_tests;
