//! Parser and static disassembler for [SCR-Ver5.x] script files.

use std::collections::{BTreeMap, HashSet};

use serde_json::{Map, Value};

use crate::binary::{
    Diagnostic, Result, format_error, json_hex, read_i16_at, read_u16_at, read_u32_at,
    slice_at, truncated_error, unsupported_error, warn,
};
use crate::message::{
    TextDecodeConfig, decode_text_report_with_extension, describe_encoding_issues,
    validate_encoding_label,
};

pub const SCRIPT_SIGNATURE_PREFIX: &[u8] = b"[SCR-Ver5.";
pub const SAVE_ELIGIBLE_OPCODES: [u16; 3] = [0x07, 0x08, 0x19];
pub const MAX_SCRIPT_BYTES: usize = 64 * 1024 * 1024;
pub const MAX_SCRIPT_INSTRUCTIONS: usize = 1_000_000;

pub struct OpcodeInfo {
    pub role: &'static str,
    pub layout_status: &'static str,
}

pub fn opcode_info(opcode: u16) -> Option<OpcodeInfo> {
    let (role, layout_status) = match opcode {
        0x01 => ("write_variable", "known"),
        0x02 => ("unknown_02", "unknown"),
        0x03 => ("unknown_03", "unknown"),
        0x04 => ("end_script", "known"),
        0x05 => ("wait", "known"),
        0x06 => ("apply_layer", "known"),
        0x07 => ("dialogue", "known"),
        0x08 => ("choices", "known"),
        0x09 => ("se", "known"),
        0x0A => ("bgm", "known"),
        0x0B => ("jump", "known"),
        0x0C => ("exec", "known"),
        0x0D => ("compare", "known"),
        0x0E => ("branch_true", "known"),
        0x0F => ("branch_false", "known"),
        0x10 => ("call", "inferred"),
        0x11 => ("return", "known"),
        0x12 => ("save_position", "unknown"),
        0x13 => ("restore_position", "known"),
        0x14 => ("program", "known"),
        0x15 => ("save_title", "known"),
        0x16 => ("register_scene", "known"),
        0x17 => ("test_replay_state", "known"),
        0x18 => ("refresh_save_metadata", "known"),
        0x19 => ("save_point", "known"),
        0x1A => ("follow", "known"),
        0x1B => ("voice", "known"),
        0x1C => ("noop", "known"),
        _ => return None,
    };
    Some(OpcodeInfo {
        role,
        layout_status,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    pub file_offset: usize,
    pub code_offset: usize,
    pub opcode: u16,
    pub length: u16,
    pub payload: Vec<u8>,
    pub role: Option<String>,
    pub layout_status: String,
    pub decoded: Map<String, Value>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Segment {
    pub label: String,
    pub marker_offset: usize,
    pub count_offset: usize,
    pub count: u32,
    pub offsets: Vec<u32>,
    pub end_offset: usize,
    pub raw: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerRecord {
    pub offset: usize,
    pub tag: u16,
    pub layer_group: u16,
    pub flags: u16,
    pub layer: u8,
    pub x: i16,
    pub y: i16,
    pub reserved: u8,
    pub record_size: usize,
    pub raw: Vec<u8>,
    /// Unified 0x000E/0x001A schema: signed filter kind at +0x0C.
    pub filter_kind: i8,
    /// Appended u32 filter parameter array (`N` at +0x0D).
    pub filter_params: Vec<u32>,
    // Legacy JSON/test aliases retained for older diagnostics:
    pub trailer: Option<Vec<u8>>,
    pub mode: Option<u8>,
    pub constant: Option<u8>,
    pub values: Option<(i32, i32, i32)>,
}

impl LayerRecord {
    pub fn screen_position(&self, image_offset_x: i32, image_offset_y: i32) -> (i32, i32) {
        (
            image_offset_x + i32::from(self.x),
            image_offset_y + i32::from(self.y),
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerGroup {
    pub offset: usize,
    pub relative_offset: u32,
    pub record_count: u8,
    pub records: Vec<LayerRecord>,
    pub end_offset: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    pub signature: String,
    pub version: String,
    pub minor: u8,
    pub code_size: u32,
    pub code_region: Vec<u8>,
    pub instructions: Vec<Instruction>,
    pub segments: Vec<Segment>,
    pub layers: Vec<LayerRecord>,
    pub layer_groups: Vec<LayerGroup>,
    pub layer_region_start: usize,
    pub diagnostics: Vec<Diagnostic>,
    pub trailing: Vec<u8>,
}

impl Script {
    pub fn segment(&self, label: &str) -> Option<&Segment> {
        self.segments.iter().find(|s| s.label == label)
    }

    pub fn disassemble(&self) -> String {
        disassemble(self)
    }
}

fn bytes_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn map_of(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    let mut map = Map::new();
    for (k, v) in pairs {
        map.insert(k.to_string(), v);
    }
    map
}

fn i64v(value: i64) -> Value {
    Value::Number(value.into())
}

fn slice_i32(payload: &[u8], offset: usize, count: usize) -> Vec<i32> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let s = offset + i * 4;
        out.push(i32::from_le_bytes(payload[s..s + 4].try_into().unwrap()));
    }
    out
}

fn slice_u32(payload: &[u8], offset: usize, count: usize) -> Vec<u32> {
    let mut out = Vec::with_capacity(count);
    for i in 0..count {
        let s = offset + i * 4;
        out.push(u32::from_le_bytes(payload[s..s + 4].try_into().unwrap()));
    }
    out
}

fn json_i32_array(values: &[i32]) -> Value {
    Value::Array(values.iter().map(|&v| i64v(v as i64)).collect())
}

#[allow(clippy::too_many_arguments)]
fn decode_instruction(
    file_offset: usize,
    _code_offset: usize,
    opcode: u16,
    _length: u16,
    payload: &[u8],
    minor: u8,
    audio_counts: Option<(usize, usize)>,
    text_config: &TextDecodeConfig,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<(Option<String>, String, Map<String, Value>)> {
    let Some(info) = opcode_info(opcode) else {
        diagnostics.push(warn(
            "scr.unknown_opcode",
            format!("unknown opcode 0x{opcode:04X} at 0x{file_offset:X}; emitting raw payload"),
            Some(file_offset),
        ));
        return Ok((None, "unknown".into(), Map::new()));
    };
    let mut decoded = Map::new();
    match opcode {
        0x01 => {
            if payload.len() == 12 {
                let flags = payload[0];
                let op = payload[1];
                let dest_var = u16::from_le_bytes([payload[2], payload[3]]);
                let a = i32::from_le_bytes(payload[4..8].try_into().unwrap());
                let b = i32::from_le_bytes(payload[8..12].try_into().unwrap());
                decoded = map_of(vec![
                    ("flags", i64v(flags as i64)),
                    ("op", i64v(op as i64)),
                    ("dest_var", i64v(dest_var as i64)),
                    ("a", i64v(a as i64)),
                    ("b", i64v(b as i64)),
                    ("kind", i64v((flags as i64) | ((op as i64) << 8))),
                    ("var_index", i64v(dest_var as i64)),
                ]);
            } else {
                diagnostics.push(warn(
                    "scr.write_variable_length",
                    format!(
                        "opcode 0x01 at 0x{file_offset:X} payload length {}, expected 12",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x04 => {
            if !payload.is_empty() {
                diagnostics.push(warn(
                    "scr.end_script_length",
                    format!(
                        "opcode 0x04 at 0x{file_offset:X} has unexpected payload of {} bytes",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x05 => {
            if payload.len() == 3 {
                decoded = map_of(vec![
                    ("mode", i64v(payload[0] as i64)),
                    (
                        "frames",
                        i64v(u16::from_le_bytes([payload[1], payload[2]]) as i64),
                    ),
                ]);
            } else {
                diagnostics.push(warn(
                    "scr.wait_length",
                    format!(
                        "wait instruction at 0x{file_offset:X} has payload length {}, expected 3",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x06 => {
            if payload.len() >= 9 {
                let layer_index = u32::from_le_bytes(payload[0..4].try_into().unwrap());
                let field_value = i32::from_le_bytes(payload[4..8].try_into().unwrap());
                let mode = payload[8];
                let rest = &payload[9..];
                decoded = map_of(vec![
                    ("layer_index", i64v(layer_index as i64)),
                    ("field", i64v(field_value as i64)),
                    ("mode", i64v(mode as i64)),
                ]);
                let word_path = mode & 0x01 != 0 || mode & 0x06 != 0;
                if mode == 0 {
                    if !rest.is_empty() {
                        diagnostics.push(warn(
                            "scr.apply_layer_length",
                            format!(
                                "opcode 0x06 mode 0 at 0x{file_offset:X} has {} trailing payload bytes",
                                rest.len()
                            ),
                            Some(file_offset),
                        ));
                    }
                } else if word_path {
                    if rest.len() == 4 {
                        decoded.insert(
                            "param".into(),
                            i64v(u32::from_le_bytes(rest[0..4].try_into().unwrap()) as i64),
                        );
                    } else {
                        diagnostics.push(warn(
                            "scr.apply_layer_length",
                            format!(
                                "opcode 0x06 mode {mode} at 0x{file_offset:X} has {} extra bytes, expected 4",
                                rest.len()
                            ),
                            Some(file_offset),
                        ));
                    }
                } else if mode & 0x08 != 0 {
                    if rest.is_empty() {
                        diagnostics.push(warn(
                            "scr.apply_layer_length",
                            format!(
                                "opcode 0x06 mode {mode} at 0x{file_offset:X} has no entry count byte"
                            ),
                            Some(file_offset),
                        ));
                    } else {
                        let count = rest[0] as usize;
                        let expected = 1 + count * 5;
                        if rest.len() == expected {
                            let mut entries = Vec::with_capacity(count);
                            for index in 0..count {
                                let base = 1 + index * 5;
                                let target = rest[base];
                                let v1 = i16::from_le_bytes([rest[base + 1], rest[base + 2]]);
                                let v2 = i16::from_le_bytes([rest[base + 3], rest[base + 4]]);
                                entries.push(serde_json::json!({
                                    "target": target,
                                    "v1": v1,
                                    "v2": v2,
                                }));
                                if index == 0 {
                                    // Legacy decoded aliases retained for R1 output/tests.
                                    decoded.insert("constant".into(), i64v(count as i64));
                                    decoded.insert("x".into(), i64v(target as i64));
                                    decoded.insert("y".into(), i64v(v1 as i64));
                                    decoded.insert("z".into(), i64v(v2 as i64));
                                }
                            }
                            decoded.insert("count".into(), i64v(count as i64));
                            decoded.insert("entries".into(), Value::Array(entries));
                            if count != 1 {
                                diagnostics.push(warn(
                                    "scr.apply_layer_mode8_constant",
                                    format!(
                                        "opcode 0x06 mode 8 at 0x{file_offset:X} has count {count} (sampled scripts use 1)"
                                    ),
                                    Some(file_offset),
                                ));
                            }
                        } else {
                            diagnostics.push(warn(
                                "scr.apply_layer_length",
                                format!(
                                    "opcode 0x06 mode {mode} at 0x{file_offset:X} has {} extra bytes, expected {expected}",
                                    rest.len()
                                ),
                                Some(file_offset),
                            ));
                        }
                    }
                } else {
                    diagnostics.push(warn(
                        "scr.apply_layer_mode",
                        format!(
                            "opcode 0x06 at 0x{file_offset:X} uses mode 0x{mode:02X} with no known extension layout"
                        ),
                        Some(file_offset),
                    ));
                }
            } else {
                diagnostics.push(warn(
                    "scr.apply_layer_length",
                    format!(
                        "opcode 0x06 at 0x{file_offset:X} has payload length {}, expected at least 9",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x07 => {
            // Layout: 3 header words, one word per character-loop channel,
            // one per effect-loop channel, the trailing word and the line number.
            let older_character_loop = if minor >= 3 { 3usize } else { 2usize };
            let (character_loop, effect_loop, word_count) = match audio_counts {
                Some((character_loop, effect_loop)) => (character_loop, effect_loop, 3 + character_loop + effect_loop + 2),
                None => {
                    let effect_loop = 3usize;
                    let mut character_loop = older_character_loop;
                    let legacy_words = 3 + character_loop + effect_loop + 2;
                    if payload.len() != 4 * legacy_words && minor >= 3 && payload.len() % 4 == 0 {
                        let words = payload.len() / 4;
                        if words >= 3 + effect_loop + 2 {
                            let inferred = words - (3 + effect_loop + 2);
                            if inferred <= 16 {
                                character_loop = inferred;
                            }
                        }
                    }
                    (character_loop, effect_loop, 3 + character_loop + effect_loop + 2)
                }
            };
            let expected = 4 * word_count;
            if payload.len() == expected {
                let words = slice_i32(payload, 0, word_count);
                let first_bank = words[3..3 + character_loop].to_vec();
                let second_bank = words[3 + character_loop..3 + character_loop + effect_loop].to_vec();
                let trailing_word = words[3 + character_loop + effect_loop];
                let line_number = words[word_count - 1];
                let mut audio_files = first_bank.clone();
                audio_files.extend_from_slice(&second_bank);
                decoded = map_of(vec![
                    ("words", json_i32_array(&words)),
                    ("command_index", i64v(words[0] as i64)),
                    ("layer_index", i64v(words[1] as i64)),
                    ("bgm_file", i64v(words[2] as i64)),
                    ("first_bank", json_i32_array(&first_bank)),
                    ("second_bank", json_i32_array(&second_bank)),
                    ("audio_files", json_i32_array(&audio_files)),
                    ("trailing_word", i64v(trailing_word as i64)),
                    ("line_number", i64v(line_number as i64)),
                ]);
            } else {
                diagnostics.push(warn(
                    "scr.dialogue_length",
                    format!(
                        "opcode 0x07 at 0x{file_offset:X} payload length {}, expected {expected} for version 5.{minor}",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x08 => {
            if payload.len() >= 2 {
                let flags_raw = payload[0];
                let flags = i64::from(flags_raw as i8);
                let option_count = payload[1] as usize;
                let older_character_loop = if minor >= 3 { 3usize } else { 2usize };
                let (character_loop, effect_loop) = match audio_counts {
                    Some(counts) => counts,
                    None => {
                        let effect_loop = 3usize;
                        let mut character_loop = older_character_loop;
                        let legacy_words = option_count
                            .checked_add(5)
                            .and_then(|v| v.checked_add(character_loop))
                            .and_then(|v| v.checked_add(effect_loop));
                        let legacy_expected = legacy_words
                            .and_then(|w| w.checked_mul(4))
                            .and_then(|bytes| bytes.checked_add(2));
                        if legacy_expected != Some(payload.len())
                            && minor >= 3
                            && payload.len() >= 2
                            && (payload.len() - 2) % 4 == 0
                        {
                            let words = (payload.len() - 2) / 4;
                            if let Some(inferred) = words
                                .checked_sub(option_count)
                                .and_then(|v| v.checked_sub(5 + effect_loop))
                            {
                                if inferred <= 16 {
                                    character_loop = inferred;
                                }
                            }
                        }
                        (character_loop, effect_loop)
                    }
                };
                let word_count = option_count
                    .checked_add(5)
                    .and_then(|v| v.checked_add(character_loop))
                    .and_then(|v| v.checked_add(effect_loop));
                let expected = word_count
                    .and_then(|w| w.checked_mul(4))
                    .and_then(|bytes| bytes.checked_add(2));
                if expected == Some(payload.len()) {
                    let n = option_count;
                    let flat_words = slice_i32(payload, 2, word_count.unwrap());
                    let choice_indices = flat_words[..n].to_vec();
                    let command_index = flat_words[n];
                    let layer_index = flat_words[n + 1];
                    let bgm_file = flat_words[n + 2];
                    let first_bank = flat_words[n + 3..n + 3 + character_loop].to_vec();
                    let second_bank = flat_words[n + 3 + character_loop..n + 3 + character_loop + effect_loop].to_vec();
                    let trailing_word = flat_words[n + 3 + character_loop + effect_loop];
                    let line_number = flat_words[n + 4 + character_loop + effect_loop];
                    let mut aux_slots = first_bank.clone();
                    aux_slots.extend_from_slice(&second_bank);
                    let flags_path = match flags_raw as i8 {
                        0 | 3 => "path_0_3",
                        1 => "path_1",
                        2 => "path_2",
                        4 => "path_4",
                        _ => "default",
                    };
                    let groups = vec![
                        choice_indices.clone(),
                        vec![command_index, layer_index, bgm_file],
                        first_bank.clone(),
                        second_bank.clone(),
                        vec![trailing_word, line_number],
                    ];
                    let groups_json =
                        Value::Array(groups.iter().map(|g| json_i32_array(g)).collect());
                    decoded.insert("flags".into(), i64v(flags));
                    decoded.insert("flags_byte".into(), i64v(i64::from(flags_raw)));
                    decoded.insert("flags_path".into(), Value::String(flags_path.into()));
                    decoded.insert("option_count".into(), i64v(option_count as i64));
                    decoded.insert("groups".into(), groups_json);
                    decoded.insert("flat_words".into(), json_i32_array(&flat_words));
                    decoded.insert("choice_indices".into(), json_i32_array(&choice_indices));
                    decoded.insert("command_index".into(), i64v(command_index as i64));
                    decoded.insert("layer_index".into(), i64v(layer_index as i64));
                    decoded.insert("bgm_file".into(), i64v(bgm_file as i64));
                    decoded.insert("first_bank".into(), json_i32_array(&first_bank));
                    decoded.insert("second_bank".into(), json_i32_array(&second_bank));
                    decoded.insert("aux_slots".into(), json_i32_array(&aux_slots));
                    decoded.insert("trailing_word".into(), i64v(trailing_word as i64));
                    decoded.insert("line_number".into(), i64v(line_number as i64));
                } else {
                    diagnostics.push(warn(
                        "scr.choices_length",
                        format!(
                            "choice instruction at 0x{file_offset:X} payload length {}, expected {:?} for {option_count} options",
                            payload.len(),
                            expected
                        ),
                        Some(file_offset),
                    ));
                }
            } else {
                diagnostics.push(warn(
                    "scr.choices_length",
                    format!("choice instruction at 0x{file_offset:X} payload is too short"),
                    Some(file_offset),
                ));
            }
        }
        0x09 => {
            if payload.len() == 5 {
                decoded = map_of(vec![
                    ("channel", i64v(payload[0] as i64)),
                    (
                        "file_index",
                        i64v(i32::from_le_bytes(payload[1..5].try_into().unwrap()) as i64),
                    ),
                ]);
            } else {
                diagnostics.push(warn(
                    "scr.se_length",
                    format!(
                        "SE instruction at 0x{file_offset:X} has payload length {}, expected 5",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x0A => {
            if payload.len() == 4 {
                decoded = map_of(vec![(
                    "file_index",
                    i64v(i32::from_le_bytes(payload[0..4].try_into().unwrap()) as i64),
                )]);
            } else {
                diagnostics.push(warn(
                    "scr.bgm_length",
                    format!(
                        "BGM instruction at 0x{file_offset:X} has payload length {}, expected 4",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x0B => {
            if payload.len() == 4 {
                decoded = map_of(vec![(
                    "target",
                    i64v(u32::from_le_bytes(payload[0..4].try_into().unwrap()) as i64),
                )]);
            } else {
                diagnostics.push(warn(
                    "scr.jump_length",
                    format!(
                        "jump instruction at 0x{file_offset:X} has payload length {}, expected 4",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x0C => {
            if payload.len() == 5 {
                let flags = payload[0];
                decoded = map_of(vec![
                    ("flags", i64v(flags as i64)),
                    ("prefix", i64v(flags as i64)),
                    (
                        "script_files_index",
                        i64v(u32::from_le_bytes(payload[1..5].try_into().unwrap()) as i64),
                    ),
                ]);
            } else if payload.len() == 9 {
                let flags = payload[0];
                decoded = map_of(vec![
                    ("flags", i64v(flags as i64)),
                    ("prefix", i64v(flags as i64)),
                    (
                        "script_files_index",
                        i64v(u32::from_le_bytes(payload[1..5].try_into().unwrap()) as i64),
                    ),
                    (
                        "extra",
                        i64v(u32::from_le_bytes(payload[5..9].try_into().unwrap()) as i64),
                    ),
                    ("variant", Value::Bool(true)),
                ]);
            } else {
                diagnostics.push(warn(
                    "scr.exec_length",
                    format!(
                        "opcode 0x0C at 0x{file_offset:X} has payload length {}, expected 5 or 9",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x0D => {
            if payload.len() == 12 {
                let flags = payload[0];
                let op = payload[1];
                let dest_var = u16::from_le_bytes([payload[2], payload[3]]);
                let a = i32::from_le_bytes(payload[4..8].try_into().unwrap());
                let b = i32::from_le_bytes(payload[8..12].try_into().unwrap());
                decoded = map_of(vec![
                    ("flags", i64v(flags as i64)),
                    ("op", i64v(op as i64)),
                    ("dest_var", i64v(dest_var as i64)),
                    ("a", i64v(a as i64)),
                    ("b", i64v(b as i64)),
                    ("kind", i64v((flags as i64) | ((op as i64) << 8))),
                    ("var_index", i64v(dest_var as i64)),
                ]);
            } else {
                diagnostics.push(warn(
                    "scr.compare_length",
                    format!(
                        "opcode 0x0D at 0x{file_offset:X} has payload length {}, expected 12",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x0E | 0x0F => {
            if payload.len() == 7 {
                let prefix = payload[0];
                decoded = map_of(vec![
                    ("prefix", i64v(prefix as i64)),
                    ("mode", i64v(prefix as i64)),
                    (
                        "var_index",
                        i64v(u16::from_le_bytes([payload[1], payload[2]]) as i64),
                    ),
                    (
                        "target",
                        i64v(u32::from_le_bytes(payload[3..7].try_into().unwrap()) as i64),
                    ),
                ]);
            } else {
                diagnostics.push(warn(
                    "scr.branch_length",
                    format!(
                        "opcode 0x{opcode:02X} at 0x{file_offset:X} has payload length {}, expected 7",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x10 => {
            if payload.len() == 5 {
                let flags = payload[0];
                let target = u32::from_le_bytes(payload[1..5].try_into().unwrap());
                decoded = map_of(vec![
                    ("flags", i64v(flags as i64)),
                    ("prefix", i64v(flags as i64)),
                    ("target", i64v(target as i64)),
                    ("script_files_index", i64v(target as i64)),
                ]);
            } else {
                diagnostics.push(warn(
                    "scr.call_length",
                    format!(
                        "opcode 0x10 at 0x{file_offset:X} has payload length {}, expected 5",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x11 => {
            if !payload.is_empty() {
                diagnostics.push(warn(
                    "scr.return_length",
                    format!(
                        "opcode 0x11 at 0x{file_offset:X} has unexpected payload of {} bytes",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x13 => {
            if !payload.is_empty() {
                diagnostics.push(warn(
                    "scr.restore_position_length",
                    format!(
                        "opcode 0x13 at 0x{file_offset:X} has unexpected payload of {} bytes",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x14 => {
            if payload.len() == 3 {
                let flags = payload[0];
                decoded = map_of(vec![
                    ("flags", i64v(flags as i64)),
                    ("prefix", i64v(flags as i64)),
                    (
                        "program_id",
                        i64v(u16::from_le_bytes([payload[1], payload[2]]) as i64),
                    ),
                ]);
            } else {
                diagnostics.push(warn(
                    "scr.program_length",
                    format!(
                        "opcode 0x14 at 0x{file_offset:X} has payload length {}, expected 3",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x15 => {
            if !payload.is_empty() {
                let byte_length = payload[0] as usize;
                if payload.len() == 1 + byte_length {
                    let raw_title = &payload[1..1 + byte_length];
                    let report = decode_text_report_with_extension(
                        raw_title,
                        &text_config.encoding,
                        text_config.error_policy,
                        false,
                        &text_config.extension_table,
                    )
                    .map_err(|exc| {
                        format_error(format!(
                            "opcode 0x15 save title decode failed at 0x{file_offset:X}: {exc}"
                        ))
                    })?;
                    if report.error_count > 0 {
                        diagnostics.push(warn(
                            "scr.save_title_encoding",
                            format!(
                                "opcode 0x15 at 0x{file_offset:X} save title contains invalid text sequences: {}; raw=[{}]",
                                describe_encoding_issues(
                                    &report.issues,
                                    report.error_count,
                                    &text_config.encoding,
                                    text_config.error_policy
                                ),
                                bytes_hex(raw_title)
                            ),
                            Some(file_offset),
                        ));
                    }
                    decoded = map_of(vec![
                        ("byte_length", i64v(byte_length as i64)),
                        ("title", Value::String(report.text)),
                        ("title_raw", json_hex(raw_title)),
                        ("encoding", Value::String(text_config.encoding.clone())),
                        (
                            "encoding_error_policy",
                            Value::String(text_config.error_policy.as_str().into()),
                        ),
                        ("encoding_error_count", i64v(report.error_count as i64)),
                    ]);
                } else {
                    diagnostics.push(warn(
                        "scr.save_title_length",
                        format!(
                            "opcode 0x15 at 0x{file_offset:X} payload length {}, expected {}",
                            payload.len(),
                            1 + byte_length
                        ),
                        Some(file_offset),
                    ));
                }
            } else {
                diagnostics.push(warn(
                    "scr.save_title_length",
                    format!("opcode 0x15 at 0x{file_offset:X} payload is empty"),
                    Some(file_offset),
                ));
            }
        }
        0x16 => {
            if payload.len() == 2 {
                decoded = map_of(vec![(
                    "id",
                    i64v(u16::from_le_bytes([payload[0], payload[1]]) as i64),
                )]);
            } else {
                diagnostics.push(warn(
                    "scr.register_scene_length",
                    format!(
                        "opcode 0x16 at 0x{file_offset:X} has payload length {}, expected 2",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x17 => {
            if !payload.is_empty() {
                diagnostics.push(warn(
                    "scr.test_replay_length",
                    format!(
                        "opcode 0x17 at 0x{file_offset:X} has unexpected payload of {} bytes",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x18 => {
            if !payload.is_empty() {
                diagnostics.push(warn(
                    "scr.refresh_save_length",
                    format!(
                        "opcode 0x18 at 0x{file_offset:X} has unexpected payload of {} bytes",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x19 => {
            if payload.len() == 4 {
                decoded = map_of(vec![(
                    "value",
                    i64v(u32::from_le_bytes(payload[0..4].try_into().unwrap()) as i64),
                )]);
            } else {
                diagnostics.push(warn(
                    "scr.save_point_length",
                    format!(
                        "opcode 0x19 at 0x{file_offset:X} has payload length {}, expected 4",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x1A => {
            if payload.len() == 5 {
                let flags = payload[0];
                let target = u32::from_le_bytes(payload[1..5].try_into().unwrap());
                decoded = map_of(vec![
                    ("flags", i64v(flags as i64)),
                    ("prefix", i64v(flags as i64)),
                    ("target", i64v(target as i64)),
                    ("script_files_index", i64v(target as i64)),
                ]);
            } else {
                diagnostics.push(warn(
                    "scr.follow_length",
                    format!(
                        "opcode 0x1A at 0x{file_offset:X} has payload length {}, expected 5",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        0x1B => {
            if !payload.is_empty() {
                let count = payload[0] as usize;
                let expected = 1usize.checked_add(count.saturating_mul(4));
                if expected == Some(payload.len()) {
                    let indices = slice_i32(payload, 1, count);
                    decoded = map_of(vec![
                        ("count", i64v(count as i64)),
                        ("file_indices", json_i32_array(&indices)),
                    ]);
                } else {
                    diagnostics.push(warn(
                        "scr.voice_length",
                        format!(
                            "opcode 0x1B at 0x{file_offset:X} payload length {}, expected {}",
                            payload.len(),
                            1 + 4 * count
                        ),
                        Some(file_offset),
                    ));
                }
            } else {
                diagnostics.push(warn(
                    "scr.voice_length",
                    format!("opcode 0x1B at 0x{file_offset:X} payload is empty"),
                    Some(file_offset),
                ));
            }
        }
        0x1C => {
            if !payload.is_empty() {
                diagnostics.push(warn(
                    "scr.noop_length",
                    format!(
                        "opcode 0x1C at 0x{file_offset:X} has unexpected payload of {} bytes",
                        payload.len()
                    ),
                    Some(file_offset),
                ));
            }
        }
        _ => {}
    }
    Ok((Some(info.role.into()), info.layout_status.into(), decoded))
}

fn parse_instructions(
    code: &[u8],
    base_offset: usize,
    minor: u8,
    audio_counts: Option<(usize, usize)>,
    text_config: &TextDecodeConfig,
) -> Result<Vec<Instruction>> {
    let mut instructions = Vec::new();
    let mut pos = 0usize;
    let total = code.len();
    while pos < total {
        if instructions.len() >= MAX_SCRIPT_INSTRUCTIONS {
            return Err(format_error(format!(
                "script contains more than {MAX_SCRIPT_INSTRUCTIONS} instructions; safety limit exceeded"
            )));
        }
        let file_offset = base_offset + pos;
        if total - pos < 4 {
            return Err(truncated_error(format!(
                "truncated instruction header at file offset 0x{file_offset:X}"
            )));
        }
        let opcode = u16::from_le_bytes([code[pos], code[pos + 1]]);
        let length = u16::from_le_bytes([code[pos + 2], code[pos + 3]]);
        if length < 4 {
            return Err(format_error(format!(
                "instruction at 0x{file_offset:X} has invalid length {length} (< 4)"
            )));
        }
        let length_usize = length as usize;
        let end = pos.checked_add(length_usize).ok_or_else(|| {
            truncated_error(format!("instruction at 0x{file_offset:X} length overflow"))
        })?;
        if end > total {
            return Err(truncated_error(format!(
                "instruction at 0x{file_offset:X} length {length} exceeds code region"
            )));
        }
        let payload = code[pos + 4..end].to_vec();
        let mut instruction_diagnostics = Vec::new();
        let (role, layout_status, decoded) = decode_instruction(
            file_offset,
            pos,
            opcode,
            length,
            &payload,
            minor,
            audio_counts,
            text_config,
            &mut instruction_diagnostics,
        )?;
        instructions.push(Instruction {
            file_offset,
            code_offset: pos,
            opcode,
            length,
            payload,
            role,
            layout_status,
            decoded,
            diagnostics: instruction_diagnostics,
        });
        pos = end;
    }
    Ok(instructions)
}

fn parse_segments(data: &[u8], code_end: usize) -> Result<(Vec<Segment>, usize)> {
    let mut pos = code_end;
    let mut segments = Vec::new();
    for expected_label in [b"[SAVE]".as_slice(), b"[LAYER]".as_slice()] {
        if !data
            .get(pos..)
            .map(|rest| rest.starts_with(expected_label))
            .unwrap_or(false)
        {
            return Err(format_error(format!(
                "expected segment tag {:?} at offset 0x{pos:X}",
                expected_label
            )));
        }
        let marker_offset = pos;
        pos += expected_label.len();
        if pos + 4 > data.len() {
            return Err(truncated_error(format!(
                "truncated segment count for {:?} at 0x{pos:X}",
                expected_label
            )));
        }
        let count_offset = pos;
        let count = read_u32_at(data, pos, "segment count")?;
        pos += 4;
        if count as usize > (data.len() - pos) / 4 {
            return Err(truncated_error(format!(
                "segment {:?} offset array extends past EOF",
                expected_label
            )));
        }
        let offsets = slice_u32(data, pos, count as usize);
        pos += count as usize * 4;
        segments.push(Segment {
            label: String::from_utf8_lossy(expected_label).into_owned(),
            marker_offset,
            count_offset,
            count,
            offsets,
            end_offset: pos,
            raw: data[marker_offset..pos].to_vec(),
        });
    }
    Ok((segments, pos))
}

fn read_layer_record(data: &[u8], pos: usize, tag: u16, size: usize) -> Result<LayerRecord> {
    let raw_slice = slice_at(
        data,
        pos,
        size,
        &format!("layer record at offset 0x{pos:X}"),
    )?;
    let parsed_tag = read_u16_at(data, pos, "layer tag")?;
    if parsed_tag != tag {
        return Err(format_error(format!(
            "layer record tag mismatch at 0x{pos:X}"
        )));
    }
    let layer_group = read_u16_at(data, pos + 2, "layer layer_group")?;
    let flags = read_u16_at(data, pos + 4, "layer flags")?;
    let layer = data[pos + 6];
    let x = read_i16_at(data, pos + 7, "layer x")?;
    let y = read_i16_at(data, pos + 9, "layer y")?;
    let reserved = data[pos + 0x0B];
    let filter_kind = data[pos + 0x0C] as i8;
    let param_count = data[pos + 0x0D] as usize;
    let expected = 14usize
        .checked_add(param_count.saturating_mul(4))
        .ok_or_else(|| format_error("layer record size overflow"))?;
    if size != expected {
        return Err(format_error(format!(
            "layer record at 0x{pos:X} size/tag {size} does not match unified schema 14+4*{param_count}={expected}"
        )));
    }
    let mut filter_params = Vec::with_capacity(param_count);
    for index in 0..param_count {
        filter_params.push(read_u32_at(
            data,
            pos + 0x0E + index * 4,
            "layer filter parameter",
        )?);
    }
    let raw = raw_slice.to_vec();
    let mode = Some(data[pos + 0x0C]);
    let constant = Some(data[pos + 0x0D]);
    let values = if filter_params.len() >= 3 {
        Some((
            filter_params[0] as i32,
            filter_params[1] as i32,
            filter_params[2] as i32,
        ))
    } else {
        None
    };
    let trailer = if tag == 0x000E {
        Some(data[pos + 0x0C..pos + 0x0E].to_vec())
    } else {
        None
    };
    Ok(LayerRecord {
        offset: pos,
        tag,
        layer_group,
        flags,
        layer,
        x,
        y,
        reserved,
        record_size: size,
        raw,
        filter_kind,
        filter_params,
        trailer,
        mode,
        constant,
        values,
    })
}

fn parse_layers(
    data: &[u8],
    segments: &[Segment],
    region_start: usize,
) -> Result<(Vec<LayerRecord>, Vec<LayerGroup>)> {
    let layer_segment = &segments[1];
    let offsets = &layer_segment.offsets;
    let region_length = data.len().saturating_sub(region_start);
    if offsets.is_empty() {
        if region_length != 0 {
            return Err(format_error(
                "layer-record region contains bytes but [LAYER] offset count is 0",
            ));
        }
        return Ok((Vec::new(), Vec::new()));
    }
    if offsets[0] != 0 {
        return Err(format_error(format!(
            "first [LAYER] offset is {}, expected 0 relative to layer region",
            offsets[0]
        )));
    }
    for &offset in offsets {
        if offset as usize >= region_length {
            return Err(format_error(format!(
                "[LAYER] offset {offset} is outside layer-record region of {region_length} bytes"
            )));
        }
    }
    let mut flat_records = Vec::new();
    let mut groups = Vec::new();
    for (index, &relative_offset) in offsets.iter().enumerate() {
        let group_start = region_start + relative_offset as usize;
        if group_start >= data.len() {
            return Err(truncated_error(format!(
                "layer group at 0x{group_start:X} is past EOF"
            )));
        }
        let record_count = data[group_start];
        let mut pos = group_start + 1;
        let mut records = Vec::new();
        for _ in 0..record_count {
            if pos + 2 > data.len() {
                return Err(truncated_error(format!(
                    "truncated layer record tag at 0x{pos:X}"
                )));
            }
            let tag = read_u16_at(data, pos, "layer record length/tag")?;
            // Unified parser: first u16 is both record length/tag;
            // remainder schema is 14 + 4*N bytes (0x000E N=0, 0x001A N=3).
            let record_size = usize::from(tag);
            if record_size < 14 {
                return Err(format_error(format!(
                    "layer record length/tag 0x{tag:04X} at 0x{pos:X} is smaller than 14 bytes"
                )));
            }
            let record = read_layer_record(data, pos, tag, record_size)?;
            records.push(record.clone());
            flat_records.push(record);
            pos += record_size;
        }
        let next_relative = offsets
            .get(index + 1)
            .copied()
            .map(|v| v as usize)
            .unwrap_or(region_length);
        let expected_end = region_start + next_relative;
        if pos != expected_end {
            return Err(format_error(format!(
                "layer group at 0x{group_start:X} ends at 0x{pos:X}, expected 0x{expected_end:X}"
            )));
        }
        groups.push(LayerGroup {
            offset: group_start,
            relative_offset,
            record_count,
            records,
            end_offset: pos,
        });
    }
    Ok((flat_records, groups))
}

fn validate_references(
    instructions: &[Instruction],
    save_offsets: &[u32],
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut by_offset: BTreeMap<usize, &Instruction> = BTreeMap::new();
    for inst in instructions {
        by_offset.insert(inst.file_offset, inst);
    }
    let save_eligible: HashSet<usize> = instructions
        .iter()
        .filter(|inst| SAVE_ELIGIBLE_OPCODES.contains(&inst.opcode))
        .map(|inst| inst.file_offset)
        .collect();
    let save_set: HashSet<u32> = save_offsets.iter().copied().collect();
    for &offset in save_offsets {
        match by_offset.get(&(offset as usize)) {
            None => diagnostics.push(warn(
                "scr.save_offset_not_instruction",
                format!("[SAVE] offset 0x{offset:X} does not match an instruction start"),
                None,
            )),
            Some(inst) => {
                if !SAVE_ELIGIBLE_OPCODES.contains(&inst.opcode) {
                    diagnostics.push(warn(
                        "scr.save_offset_opcode",
                        format!(
                            "[SAVE] offset 0x{offset:X} points to opcode 0x{:02X}, not one of 0x07/0x08/0x19",
                            inst.opcode
                        ),
                        Some(offset as usize),
                    ));
                }
            }
        }
    }
    let mut missing: Vec<usize> = save_eligible
        .iter()
        .copied()
        .filter(|offset| !save_set.contains(&(*offset as u32)))
        .collect();
    missing.sort_unstable();
    if !missing.is_empty() {
        diagnostics.push(warn(
            "scr.save_missing_opcode_offsets",
            format!(
                "[SAVE] table is missing offset(s) for save-eligible instructions: {}",
                missing
                    .iter()
                    .map(|o| format!("0x{o:X}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            None,
        ));
    }
    if save_offsets.len() != save_set.len() {
        diagnostics.push(warn(
            "scr.save_duplicate_offsets",
            "[SAVE] table contains duplicate offsets",
            None,
        ));
    }
    for inst in instructions {
        if matches!(inst.opcode, 0x0B | 0x0E | 0x0F) {
            if let Some(target) = inst.decoded.get("target").and_then(Value::as_i64) {
                if !by_offset.contains_key(&(target as usize)) {
                    diagnostics.push(warn(
                        "scr.branch_target_not_instruction",
                        format!(
                            "opcode 0x{:02X} at 0x{:X} targets 0x{:X}, which is not an instruction start",
                            inst.opcode, inst.file_offset, target
                        ),
                        Some(inst.file_offset),
                    ));
                }
            }
        }
    }
}

pub fn parse_script(data: &[u8]) -> Result<Script> {
    let config = TextDecodeConfig::default();
    parse_script_with_text_config(data, &config)
}

pub fn parse_script_with_text_config(
    data: &[u8],
    text_config: &TextDecodeConfig,
) -> Result<Script> {
    parse_script_with_text_config_and_audio_counts(data, text_config, None)
}

/// Parse a script, using params.dat effect-slot counts for the sound-word
/// layout of text (0x07) and choice (0x08) instructions when supplied.
pub fn parse_script_with_text_config_and_audio_counts(
    data: &[u8],
    text_config: &TextDecodeConfig,
    audio_counts: Option<(usize, usize)>,
) -> Result<Script> {
    validate_encoding_label(&text_config.encoding)?;
    if data.len() > MAX_SCRIPT_BYTES {
        return Err(format_error(format!(
            "script is too large ({} bytes; safety limit {MAX_SCRIPT_BYTES})",
            data.len()
        )));
    }
    if data.len() < 16 {
        return Err(truncated_error("script is shorter than its 16-byte header"));
    }
    let signature_bytes = &data[..12];
    if !signature_bytes.starts_with(SCRIPT_SIGNATURE_PREFIX)
        || signature_bytes[11] != b']'
        || !signature_bytes[10].is_ascii_digit()
    {
        if signature_bytes.starts_with(b"[SCR-Ver") {
            return Err(unsupported_error(format!(
                "unsupported script version signature: {signature_bytes:?}"
            )));
        }
        return Err(format_error(format!(
            "bad script signature: {signature_bytes:?}"
        )));
    }
    let minor = signature_bytes[10] - b'0';
    let version = format!("5.{minor}");
    let signature = String::from_utf8_lossy(signature_bytes).into_owned();
    let code_size = read_u32_at(data, 12, "script code size")?;
    let code_start = 0x10usize;
    let code_end = code_start
        .checked_add(code_size as usize)
        .ok_or_else(|| truncated_error("script code region extends past EOF"))?;
    if code_end > data.len() {
        return Err(truncated_error(format!(
            "script code region (size 0x{code_size:X}) extends past EOF"
        )));
    }
    let code_region = data[code_start..code_end].to_vec();
    let instructions = parse_instructions(
        &code_region,
        code_start,
        minor,
        audio_counts,
        text_config,
    )?;
    let mut diagnostics = Vec::new();
    let (segments, layer_region_start) = parse_segments(data, code_end)?;
    let (layers, layer_groups) = parse_layers(data, &segments, layer_region_start)?;
    validate_references(&instructions, &segments[0].offsets, &mut diagnostics);
    Ok(Script {
        signature,
        version,
        minor,
        code_size,
        code_region,
        instructions,
        segments,
        layers,
        layer_groups,
        layer_region_start,
        diagnostics,
        trailing: Vec::new(),
    })
}

fn dec_i64(inst: &Instruction, key: &str) -> Option<i64> {
    inst.decoded.get(key).and_then(Value::as_i64)
}

fn dec_numeric_list(inst: &Instruction, key: &str) -> String {
    let items: Vec<String> = inst
        .decoded
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|v| match v {
                    Value::Number(n) => n.to_string(),
                    _ => "null".into(),
                })
                .collect()
        })
        .unwrap_or_default();
    format!("[{}]", items.join(", "))
}

fn dec_str_list(inst: &Instruction, key: &str) -> Vec<String> {
    inst.decoded
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .map(|v| match v {
                    Value::Number(n) => n.to_string(),
                    Value::String(s) => s.clone(),
                    _ => "null".into(),
                })
                .collect()
        })
        .unwrap_or_default()
}

fn format_instruction(instruction: &Instruction) -> String {
    let offset = instruction.file_offset;
    let role = instruction.role.as_deref().unwrap_or("unknown");
    let mut parts = vec![
        format!("{offset:08X}:"),
        format!("op=0x{:04X}", instruction.opcode),
        format!("len={}", instruction.length),
        role.to_string(),
    ];
    let decoded = &instruction.decoded;
    match instruction.opcode {
        0x01 | 0x0D if !decoded.is_empty() => {
            parts.push(format!(
                "kind=0x{:04X} var={} a={} b={}",
                dec_i64(instruction, "kind").unwrap_or(0),
                dec_i64(instruction, "var_index").unwrap_or(0),
                dec_i64(instruction, "a").unwrap_or(0),
                dec_i64(instruction, "b").unwrap_or(0)
            ));
        }
        0x05 if !decoded.is_empty() => {
            parts.push(format!(
                "mode=0x{:02X} frames={}",
                dec_i64(instruction, "mode").unwrap_or(0),
                dec_i64(instruction, "frames").unwrap_or(0)
            ));
        }
        0x06 if !decoded.is_empty() => {
            parts.push(format!(
                "layer_index={} field={} mode={}",
                dec_i64(instruction, "layer_index").unwrap_or(0),
                dec_i64(instruction, "field").unwrap_or(0),
                dec_i64(instruction, "mode").unwrap_or(0)
            ));
            if let Some(param) = dec_i64(instruction, "param") {
                parts.push(format!("param={param}"));
            }
            if let Some(count) = dec_i64(instruction, "count") {
                let entry_text = decoded
                    .get("entries")
                    .and_then(Value::as_array)
                    .map(|items| {
                        items
                            .iter()
                            .filter_map(|item| {
                                let obj = item.as_object()?;
                                Some(format!(
                                    "target={} v1={} v2={}",
                                    obj.get("target").and_then(Value::as_i64).unwrap_or(0),
                                    obj.get("v1").and_then(Value::as_i64).unwrap_or(0),
                                    obj.get("v2").and_then(Value::as_i64).unwrap_or(0)
                                ))
                            })
                            .collect::<Vec<_>>()
                            .join("; ")
                    })
                    .unwrap_or_default();
                parts.push(format!("count={count} entries=[{entry_text}]"));
            } else if let Some(x) = dec_i64(instruction, "x") {
                parts.push(format!(
                    "x={x} y={} z={}",
                    dec_i64(instruction, "y").unwrap_or(0),
                    dec_i64(instruction, "z").unwrap_or(0)
                ));
            }
        }
        0x07 if !decoded.is_empty() => {
            let words = dec_str_list(instruction, "words");
            parts.push(format!(
                "command={} layer={} bgm={} trailing={} line={} words=[{}]",
                dec_i64(instruction, "command_index").unwrap_or(0),
                dec_i64(instruction, "layer_index").unwrap_or(0),
                dec_i64(instruction, "bgm_file").unwrap_or(0),
                dec_i64(instruction, "trailing_word").unwrap_or(0),
                dec_i64(instruction, "line_number").unwrap_or(0),
                words.join(",")
            ));
        }
        0x08 if !decoded.is_empty() => {
            let groups_value = decoded.get("groups").and_then(Value::as_array);
            let group_text = groups_value
                .map(|groups| {
                    groups
                        .iter()
                        .map(|group| {
                            let vals = group
                                .as_array()
                                .map(|a| {
                                    a.iter()
                                        .map(|v| match v {
                                            Value::Number(n) => n.to_string(),
                                            _ => "null".into(),
                                        })
                                        .collect::<Vec<_>>()
                                        .join(",")
                                })
                                .unwrap_or_default();
                            format!("[{vals}]")
                        })
                        .collect::<Vec<_>>()
                        .join("; ")
                })
                .unwrap_or_default();
            let choice_text = dec_str_list(instruction, "choice_indices").join(",");
            parts.push(format!(
                "flags=0x{:02X} options={} choice_indices=[{}] groups={}",
                dec_i64(instruction, "flags").unwrap_or(0) as u8,
                dec_i64(instruction, "option_count").unwrap_or(0),
                choice_text,
                group_text
            ));
            if decoded.contains_key("first_bank") {
                parts.push(format!(
                    "first_bank={} second_bank={}",
                    dec_numeric_list(instruction, "first_bank"),
                    dec_numeric_list(instruction, "second_bank")
                ));
            }
        }
        0x09 if !decoded.is_empty() => {
            parts.push(format!(
                "channel=0x{:02X} file_index={}",
                dec_i64(instruction, "channel").unwrap_or(0),
                dec_i64(instruction, "file_index").unwrap_or(0)
            ));
        }
        0x0A if !decoded.is_empty() => {
            parts.push(format!(
                "file_index={}",
                dec_i64(instruction, "file_index").unwrap_or(0)
            ));
        }
        0x0B if !decoded.is_empty() => {
            parts.push(format!(
                "target=0x{:X} (file-relative)",
                dec_i64(instruction, "target").unwrap_or(0)
            ));
        }
        0x0C if !decoded.is_empty() => {
            parts.push(format!(
                "prefix=0x{:02X} script_files_index={}",
                dec_i64(instruction, "prefix").unwrap_or(0),
                dec_i64(instruction, "script_files_index").unwrap_or(0)
            ));
            if let Some(extra) = dec_i64(instruction, "extra") {
                parts.push(format!("extra=0x{extra:X}"));
            }
        }
        0x0E | 0x0F if !decoded.is_empty() => {
            parts.push(format!(
                "prefix=0x{:02X} var={} target=0x{:X}",
                dec_i64(instruction, "prefix").unwrap_or(0),
                dec_i64(instruction, "var_index").unwrap_or(0),
                dec_i64(instruction, "target").unwrap_or(0)
            ));
        }
        0x14 if !decoded.is_empty() => {
            parts.push(format!(
                "prefix=0x{:02X} program_id={}",
                dec_i64(instruction, "prefix").unwrap_or(0),
                dec_i64(instruction, "program_id").unwrap_or(0)
            ));
        }
        0x15 if !decoded.is_empty() => {
            parts.push(format!(
                "byte_length={} title='{}'",
                dec_i64(instruction, "byte_length").unwrap_or(0),
                decoded.get("title").and_then(Value::as_str).unwrap_or("")
            ));
        }
        0x16 if !decoded.is_empty() => {
            parts.push(format!("id={}", dec_i64(instruction, "id").unwrap_or(0)));
        }
        0x19 if !decoded.is_empty() => {
            parts.push(format!(
                "value=0x{:08X}",
                dec_i64(instruction, "value").unwrap_or(0)
            ));
        }
        0x1A if !decoded.is_empty() => {
            parts.push(format!(
                "prefix=0x{:02X} script_files_index={}",
                dec_i64(instruction, "prefix").unwrap_or(0),
                dec_i64(instruction, "script_files_index").unwrap_or(0)
            ));
        }
        _ => {
            if !instruction.payload.is_empty() {
                let hex: String = instruction
                    .payload
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect();
                parts.push(format!("raw={hex}"));
            }
        }
    }
    if instruction.layout_status != "known"
        && instruction.layout_status != "unknown"
        && !decoded.is_empty()
    {
        parts.push(format!("({} layout)", instruction.layout_status));
    }
    if !instruction.diagnostics.is_empty() {
        let notes = instruction
            .diagnostics
            .iter()
            .map(|d| d.message.clone())
            .collect::<Vec<_>>()
            .join("; ");
        parts.push(format!("; {notes}"));
    }
    parts.join("  ")
}

pub fn disassemble(script: &Script) -> String {
    script
        .instructions
        .iter()
        .map(format_instruction)
        .collect::<Vec<_>>()
        .join("\n")
}
