//! Command-line inspection/validation CLI for the native Rust format core.

use std::fs;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value, json};

use crate::input::ClickAction;
use crate::system::{MOUSE_SELECTOR_LEFT, MOUSE_SELECTOR_MIDDLE, MOUSE_SELECTOR_RIGHT};
use crate::alp::{Animation, Image, PlInfo, decode_image, parse_animation, parse_pl};
use crate::app::{InteractiveApp, PlayOptions};
use crate::binary::{Diagnostic, KaguyaError, Result, diagnostics_to_json, json_hex};
use crate::game::Game;
use crate::link6::{Archive, ArchiveEntry, parse_archive};
use crate::message::{
    EncodingErrorPolicy, MessageFile, SJIS_EXT_FILENAME, TextDecodeConfig,
    parse_message_file_with_text_config, parse_sjis_extension_table,
};
use crate::original_save::{
    ORIGINAL_SAVE_BANNER_LEN, parse_original_slot_filename, read_original_save_entry,
};
use crate::params::{
    FileEntry, FileKind, Group, ParamsFile, SequenceCommand, SettingsNode, parse_params,
};
use crate::persistence::{SaveStore, SlotFamily};
use crate::player_messages::MessageId;
use crate::png::write_png;
use crate::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use crate::scr::{Script, parse_script_with_text_config};
use crate::sdl3::{SDL3, Sdl, SyntheticSDL3};

pub fn cli_main(args: Vec<String>) -> i32 {
    match run_cli(&args) {
        Ok(code) => code,
        Err(exc) => {
            eprintln!("error: {exc}");
            2
        }
    }
}

fn print_root_help() {
    println!(
        "usage: kaguya-native <command> [options]\n\n\
         Native Rust player for the Kaguya engine formats.\n\n\
         commands:\n\
           archive   inspect/extract LINK archives\n\
           image     decode AP*/BMP image to PNG\n\
           anim      inspect AN*/PL containers\n\
           message   inspect message.dat\n\
           params    inspect params.dat\n\
           script    inspect/disassemble .scr\n\
           save      inspect original build-D .dat/.bmp or save directory\n\
           run       run a game directory headlessly with deterministic 60 Hz time\n\
           play      play a game directory in an interactive SDL3 window\n\n\
         Run '<command> --help' for command-specific options."
    );
}

fn run_cli(args: &[String]) -> Result<i32> {
    if args.len() < 2 || args[1] == "--help" || args[1] == "-h" {
        print_root_help();
        return Ok(if args.len() < 2 { 2 } else { 0 });
    }
    let command = args[1].as_str();
    let rest = &args[2..];
    match command {
        "archive" => archive_command(rest),
        "image" => image_command(rest),
        "anim" => anim_command(rest),
        "message" => message_command(rest),
        "params" => params_command(rest),
        "script" => script_command(rest),
        "save" => save_command(rest),
        "run" => run_command(rest),
        "play" => play_command(rest),
        _ => Err(KaguyaError::Value(format!(
            "unknown subcommand {command:?}; see --help"
        ))),
    }
}

fn require_value(args: &[String], index: &mut usize, option: &str) -> Result<String> {
    *index += 1;
    args.get(*index)
        .cloned()
        .ok_or_else(|| KaguyaError::Value(format!("{option} requires a value")))
}

fn read_bytes(path: &str) -> Result<Vec<u8>> {
    Ok(fs::read(path)?)
}

fn print_diagnostics(diagnostics: &[Diagnostic]) {
    for diag in diagnostics {
        let where_ = diag
            .offset
            .map(|offset| format!(" @0x{offset:X}"))
            .unwrap_or_default();
        println!("  [{}/{}]{where_}: {}", diag.level, diag.code, diag.message);
    }
}

fn truncate_utf8_preview(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}...", &text[..end])
}

fn print_json(value: &Value) -> Result<()> {
    let text = serde_json::to_string_pretty(value)
        .map_err(|e| KaguyaError::Value(format!("JSON serialization error: {e}")))?;
    println!("{text}");
    Ok(())
}

fn parse_hex_key(value: &str) -> Result<Vec<u8>> {
    let bytes = value.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err(KaguyaError::Value(
            "invalid --key-hex value: odd length".into(),
        ));
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let s = std::str::from_utf8(pair)
            .map_err(|_| KaguyaError::Value("invalid --key-hex value".into()))?;
        let byte = u8::from_str_radix(s, 16)
            .map_err(|e| KaguyaError::Value(format!("invalid --key-hex value: {e}")))?;
        out.push(byte);
    }
    Ok(out)
}

fn entry_json(entry: &ArchiveEntry) -> Value {
    let timestamp = entry.timestamp.map(|ts| {
        json!({
            "year": ts.year,
            "month": ts.month,
            "day": ts.day,
            "hour": ts.hour,
            "minute": ts.minute,
            "second": ts.second,
        })
    });
    json!({
        "index": entry.index,
        "name": entry.name,
        "name_raw": json_hex(&entry.name_raw),
        "offset": entry.offset,
        "entry_size": entry.entry_size,
        "flags": entry.flags,
        "timestamp": timestamp,
        "data_offset": entry.data_offset,
        "payload_size": entry.payload_size,
        "compressed": entry.compressed(),
        "encrypted": entry.encrypted(),
    })
}

fn archive_json(archive: &Archive, extracted: &[Value]) -> Value {
    json!({
        "format": archive.format,
        "archive_label": archive.archive_label,
        "archive_label_raw": archive.archive_label_raw.as_ref().map(|d| json_hex(d)).unwrap_or(Value::Null),
        "entry_count": archive.entries.len(),
        "entries": archive.entries.iter().map(entry_json).collect::<Vec<_>>(),
        "diagnostics": diagnostics_to_json(&archive.diagnostics),
        "trailing": json_hex(&archive.trailing),
        "end_marker_offset": archive.end_marker_offset,
        "extracted": extracted,
    })
}

fn archive_command(args: &[String]) -> Result<i32> {
    let mut json_output = false;
    let mut params_path: Option<String> = None;
    let mut key_hex: Option<String> = None;
    let mut extract_dir: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--help" | "-h" => {
                println!(
                    "usage: kaguya-native archive PATH [--json] [--params PATH]\n\
                     \x20                     [--key-hex HEX] [--extract DIR]"
                );
                return Ok(0);
            }
            "--params" => params_path = Some(require_value(args, &mut i, "--params")?),
            "--key-hex" => key_hex = Some(require_value(args, &mut i, "--key-hex")?),
            "--extract" => extract_dir = Some(require_value(args, &mut i, "--extract")?),
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!(
                    "unknown archive option {other:?}"
                )));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 1 {
        return Err(KaguyaError::Value(
            "archive requires exactly one PATH argument".into(),
        ));
    }
    if key_hex.is_some() && params_path.is_some() {
        return Err(KaguyaError::Value(
            "use either --key-hex or --params, not both".into(),
        ));
    }
    let key: Option<Vec<u8>> = if let Some(hex) = key_hex {
        Some(parse_hex_key(&hex)?)
    } else if let Some(path) = params_path {
        let params = parse_params(&read_bytes(&path)?)?;
        match params.picture_key() {
            Some(key) => Some(key.to_vec()),
            None => return Err(KaguyaError::Value("params file has no picture key".into())),
        }
    } else {
        None
    };
    let archive = parse_archive(&read_bytes(&positional[0])?)?;
    let mut extracted_json: Vec<Value> = Vec::new();
    let mut failures = 0usize;
    if let Some(dir) = extract_dir {
        let out_dir = Path::new(&dir);
        fs::create_dir_all(out_dir)?;
        for entry in &archive.entries {
            let mut target = out_dir.to_path_buf();
            let parts: Vec<String> = entry
                .name
                .replace('\\', "/")
                .split('/')
                .filter(|part| !part.is_empty() && *part != "." && *part != "..")
                .map(|part| part.to_string())
                .collect::<Vec<_>>();
            if parts.is_empty() {
                target.push(format!("entry_{:04}.bin", entry.index));
            } else {
                for part in parts {
                    target.push(part);
                }
            }
            let mut entry_diags = Vec::new();
            match archive.extract_entry(
                entry.index,
                key.as_deref(),
                &mut entry_diags,
                64 * 1024 * 1024,
            ) {
                Ok(payload) => {
                    if let Some(parent) = target.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&target, &payload)?;
                    extracted_json.push(json!({
                        "index": entry.index,
                        "name": entry.name,
                        "path": target.to_string_lossy(),
                        "size": payload.len(),
                        "diagnostics": diagnostics_to_json(&entry_diags),
                    }));
                    if !json_output {
                        println!(
                            "extracted {} ({} bytes) -> {}",
                            entry.name,
                            payload.len(),
                            target.display()
                        );
                        print_diagnostics(&entry_diags);
                    }
                }
                Err(exc) => {
                    failures += 1;
                    eprintln!("error extracting {:?}: {exc}", entry.name);
                    for diag in &entry_diags {
                        print_diagnostics(std::slice::from_ref(diag));
                    }
                }
            }
        }
    }
    if json_output {
        print_json(&archive_json(&archive, &extracted_json))?;
    } else {
        println!(
            "format={} entries={} archive_label={:?}",
            archive.format,
            archive.entries.len(),
            archive.archive_label
        );
        for entry in &archive.entries {
            let mut flags_text = Vec::new();
            if entry.compressed() {
                flags_text.push("compressed".to_string());
            }
            if entry.encrypted() {
                flags_text.push("encrypted".into());
            }
            let flag_text = if flags_text.is_empty() {
                "plain".into()
            } else {
                flags_text.join(",")
            };
            let ts_text = entry
                .timestamp
                .map(|ts| {
                    format!(
                        " ts={:04}-{:02}-{:02} {:02}:{:02}:{:02}",
                        ts.year, ts.month, ts.day, ts.hour, ts.minute, ts.second
                    )
                })
                .unwrap_or_default();
            println!(
                "  [{:03}] {} size={} offset=0x{:X} flags=0x{:04X} {}{}",
                entry.index,
                entry.name,
                entry.payload_size,
                entry.data_offset,
                entry.flags,
                flag_text,
                ts_text
            );
        }
        if !archive.trailing.is_empty() {
            println!("  trailing bytes: {}", archive.trailing.len());
        }
        if !archive.diagnostics.is_empty() {
            println!("diagnostics:");
            print_diagnostics(&archive.diagnostics);
        }
    }
    Ok(if failures > 0 { 1 } else { 0 })
}

fn image_json(image: &Image) -> Value {
    json!({
        "format": image.format,
        "width": image.width,
        "height": image.height,
        "offset_x": image.offset_x,
        "offset_y": image.offset_y,
        "positioned": image.positioned,
        "bits_per_pixel": image.bits_per_pixel,
        "header_bits_per_pixel": image.header_bits_per_pixel,
        "diagnostics": diagnostics_to_json(&image.diagnostics),
    })
}

fn image_command(args: &[String]) -> Result<i32> {
    let mut json_output = false;
    let mut out: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--help" | "-h" => {
                println!("usage: kaguya-native image PATH [-o/--out PATH] [--json]");
                return Ok(0);
            }
            "-o" | "--out" => out = Some(require_value(args, &mut i, "-o/--out")?),
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!(
                    "unknown image option {other:?}"
                )));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 1 {
        return Err(KaguyaError::Value(
            "image requires exactly one PATH argument".into(),
        ));
    }
    let image = decode_image(&read_bytes(&positional[0])?)?;
    if let Some(path) = &out {
        write_png(path, image.width as u32, image.height as u32, &image.rgba)?;
    }
    if json_output {
        print_json(&image_json(&image))?;
    } else {
        let pos = if image.positioned {
            format!(" offset=({},{})", image.offset_x, image.offset_y)
        } else {
            String::new()
        };
        println!(
            "format={} size={}x{} bpp={}{}",
            image.format,
            image.width,
            image.height,
            image
                .bits_per_pixel
                .map(|v| v.to_string())
                .unwrap_or_else(|| "None".into()),
            pos
        );
        if let Some(path) = &out {
            println!("wrote {path}");
        }
        if !image.diagnostics.is_empty() {
            println!("diagnostics:");
            print_diagnostics(&image.diagnostics);
        }
    }
    Ok(0)
}

fn pl_json(info: &PlInfo) -> Value {
    json!({
        "magic": info.magic,
        "width": info.width,
        "height": info.height,
        "channels": info.channels,
        "pixel_offset": info.pixel_offset,
        "pixel_size": info.pixel_size,
        "diagnostics": diagnostics_to_json(&info.diagnostics),
    })
}

fn animation_json(anim: &Animation) -> Value {
    let frames: Vec<Value> = anim
        .frames
        .iter()
        .map(|frame| {
            json!({
                "index": frame.index,
                "delta_x": frame.delta_x,
                "delta_y": frame.delta_y,
                "width": frame.width,
                "height": frame.height,
                "channels": frame.channels,
                "data_offset": frame.data_offset,
                "stored_size": frame.stored_size,
                "record_offset": frame.record_offset,
                "lanes": frame.lanes,
            })
        })
        .collect();
    let control: Vec<Value> = anim
        .control_table
        .iter()
        .map(|c| {
            json!({
                "offset": c.offset,
                "tag": c.tag,
                "payload": json_hex(&c.payload),
            })
        })
        .collect();
    let table2: Vec<Value> = anim.table2.iter().map(|d| json_hex(d)).collect();
    let control_raw: Vec<Value> = anim.control_table_raw.iter().map(|d| json_hex(d)).collect();
    json!({
        "magic": anim.magic,
        "base_offset_x": anim.base_offset_x,
        "base_offset_y": anim.base_offset_y,
        "base_width": anim.base_width,
        "base_height": anim.base_height,
        "frame_count": anim.frame_count,
        "frames": frames,
        "control_table": control,
        "table2": table2,
        "reserved_06": anim.reserved_06.as_ref().map(|d| json_hex(d)).unwrap_or(Value::Null),
        "control_table_raw": control_raw,
        "skipped_16": anim.skipped_16.as_ref().map(|d| json_hex(d)).unwrap_or(Value::Null),
        "diagnostics": diagnostics_to_json(&anim.diagnostics),
    })
}

fn anim_command(args: &[String]) -> Result<i32> {
    let mut json_output = false;
    let mut frame_index: Option<isize> = None;
    let mut out: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--help" | "-h" => {
                println!("usage: kaguya-native anim PATH [--json] [--frame N] [-o/--out FILE.png]");
                return Ok(0);
            }
            "--frame" => {
                let value = require_value(args, &mut i, "--frame")?;
                frame_index = Some(value.parse::<isize>().map_err(|e| {
                    KaguyaError::Value(format!("invalid --frame value {value:?}: {e}"))
                })?);
            }
            "-o" | "--out" => out = Some(require_value(args, &mut i, "-o/--out")?),
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!("unknown anim option {other:?}")));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 1 {
        return Err(KaguyaError::Value(
            "anim requires exactly one PATH argument".into(),
        ));
    }
    let raw = read_bytes(&positional[0])?;
    if raw.len() >= 4 && (&raw[..4] == b"PL00" || &raw[..4] == b"PL10") {
        let info_obj = parse_pl(&raw)?;
        if json_output {
            print_json(&pl_json(&info_obj))?;
        } else {
            let detail = if let (Some(width), Some(height), Some(channels), Some(pixel_offset)) = (
                info_obj.width,
                info_obj.height,
                info_obj.channels,
                info_obj.pixel_offset,
            ) {
                format!("size={width}x{height} channels={channels} pixel_offset=0x{pixel_offset:X}")
            } else {
                "header only".into()
            };
            println!("format={} {}", info_obj.magic, detail);
            if !info_obj.diagnostics.is_empty() {
                println!("diagnostics:");
                print_diagnostics(&info_obj.diagnostics);
            }
        }
        if frame_index.is_some() {
            eprintln!("frame extraction is not supported for PL containers");
            return Ok(2);
        }
        return Ok(0);
    }
    let anim = parse_animation(&raw, frame_index.is_some())?;
    if let Some(index) = frame_index {
        if index < 0 || index as usize >= anim.frames.len() {
            return Err(KaguyaError::Value(format!(
                "frame index {index} out of range (0..{})",
                anim.frames.len().saturating_sub(1)
            )));
        }
        let out_path = out
            .as_ref()
            .ok_or_else(|| KaguyaError::Value("--frame requires --out FILE.png".into()))?;
        let frame = &anim.frames[index as usize];
        let rgba = frame
            .rgba
            .as_ref()
            .ok_or_else(|| KaguyaError::Value("animation frame was not decoded".into()))?;
        write_png(out_path, frame.width as u32, frame.height as u32, rgba)?;
    }
    if json_output {
        print_json(&animation_json(&anim))?;
    } else {
        println!(
            "format={} frames={} base_pos=({},{}) base_size={}x{}",
            anim.magic,
            anim.frames.len(),
            anim.base_offset_x
                .map(|v| v.to_string())
                .unwrap_or_else(|| "None".into()),
            anim.base_offset_y
                .map(|v| v.to_string())
                .unwrap_or_else(|| "None".into()),
            anim.base_width
                .map(|v| v.to_string())
                .unwrap_or_else(|| "None".into()),
            anim.base_height
                .map(|v| v.to_string())
                .unwrap_or_else(|| "None".into()),
        );
        for frame in &anim.frames {
            let delta = frame
                .lanes
                .map(|lanes| format!(" lanes={lanes}"))
                .unwrap_or_default();
            println!(
                "  frame[{}] size={}x{} channels={} delta=({},{}) data_offset=0x{:X} stored={}{}",
                frame.index,
                frame.width,
                frame.height,
                frame.channels,
                frame.delta_x,
                frame.delta_y,
                frame.data_offset,
                frame.stored_size,
                delta
            );
        }
        if let (Some(index), Some(out_path)) = (frame_index, &out) {
            println!("wrote frame {index} -> {out_path}");
        }
        if !anim.diagnostics.is_empty() {
            println!("diagnostics:");
            print_diagnostics(&anim.diagnostics);
        }
    }
    Ok(0)
}

fn message_json(
    message_file: &MessageFile,
    diagnostics: &[Diagnostic],
    extension_table: &[u16],
) -> Value {
    let messages: Vec<Value> = message_file
        .messages
        .iter()
        .map(|msg| {
            json!({
                "index": msg.index,
                "text_raw": json_hex(&msg.text_raw),
                "text": msg.text,
                "voices": msg.voices,
                "voice_raw": msg.voice_raw.iter().map(|v| json_hex(v)).collect::<Vec<_>>(),
                "tail": json_hex(&msg.tail),
                "payload_length": msg.payload_length,
                "data_offset": msg.data_offset,
            })
        })
        .collect();
    let commands: Vec<Value> = message_file
        .commands
        .iter()
        .map(|cmd| {
            json!({
                "index": cmd.index,
                "name_index": cmd.name_index,
                "params": cmd.params,
                "offset": cmd.offset,
            })
        })
        .collect();
    json!({
        "signature": message_file.signature,
        "encryption_flag": message_file.encryption_flag,
        "encrypted": message_file.encrypted,
        "xor_key": message_file.xor_key,
        "encoding": message_file.encoding,
        "encoding_errors": message_file.error_policy.as_str(),
        "names": message_file.names,
        "names_raw": message_file.name_raw.iter().map(|v| json_hex(v)).collect::<Vec<_>>(),
        "choices": message_file.choices,
        "choices_raw": message_file.choice_raw.iter().map(|v| json_hex(v)).collect::<Vec<_>>(),
        "messages": messages,
        "commands": commands,
        "trailing": json_hex(&message_file.trailing),
        "encoding_error_count": message_file.encoding_error_count,
        "encoding_issues": message_file.encoding_issues.iter().map(|issue| json!({
            "field": issue.field,
            "offset": issue.offset,
            "file_offset": issue.file_offset,
            "bytes": json_hex(&issue.bytes),
        })).collect::<Vec<_>>(),
        "diagnostics": diagnostics_to_json(diagnostics),
        "extension_table_entries": message_file.extension_table_entries,
        "extension_table": extension_table.iter().enumerate().map(|(index, unit)| json!({
            "index": index,
            "pair": format!("81{:02X}", index + 1),
            "code_unit": unit,
            "unicode": format!("U+{unit:04X}"),
            "char": char::from_u32(u32::from(*unit)).map(|c| c.to_string()),
        })).collect::<Vec<_>>(),
    })
}

fn message_command(args: &[String]) -> Result<i32> {
    let mut json_output = false;
    let mut encoding = crate::message::DEFAULT_MESSAGE_ENCODING.to_string();
    let mut errors = "replace".to_string();
    let mut placeholders = true;
    let mut extension_table: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--help" | "-h" => {
                println!(
                    "usage: kaguya-native message PATH [--json] [--encoding NAME]\n\
                     \x20                        [--encoding-errors strict|replace|ignore]\n\
                     \x20                        [--errors POLICY] [--no-placeholders]\n\
                     \x20                        [--extension-table PATH]\n\
                     Default encoding is cp932 with replace policy for patched text.\n\
                     A sibling sjis_ext.bin next to PATH is auto-loaded when present;\n\
                     --extension-table overrides it and maps 81 01..81 NN to UTF-16LE\n\
                     code units before CP932 decoding."
                );
                return Ok(0);
            }
            "--encoding" => encoding = require_value(args, &mut i, "--encoding")?,
            "--encoding-errors" | "--errors" => {
                errors = require_value(args, &mut i, "--encoding-errors")?
            }
            "--no-placeholders" => placeholders = false,
            "--extension-table" => {
                extension_table = Some(require_value(args, &mut i, "--extension-table")?)
            }
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!(
                    "unknown message option {other:?}"
                )));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 1 {
        return Err(KaguyaError::Value(
            "message requires exactly one PATH argument".into(),
        ));
    }
    let policy =
        EncodingErrorPolicy::parse(&errors).map_err(|exc| KaguyaError::Value(exc.to_string()))?;
    let message_path = positional[0].clone();
    let mut loaded_table: Vec<u16> = Vec::new();
    let mut extension_source: Option<String> = None;
    let mut extension_warning: Option<String> = None;
    if let Some(path) = extension_table {
        let table = parse_sjis_extension_table(&read_bytes(&path)?, false)?;
        loaded_table = table;
        extension_source = Some(path);
    } else {
        let sibling = Path::new(&message_path).with_file_name(SJIS_EXT_FILENAME);
        if sibling.is_file() {
            match fs::read(&sibling)
                .map_err(KaguyaError::from)
                .and_then(|raw| parse_sjis_extension_table(&raw, false))
            {
                Ok(table) => {
                    loaded_table = table;
                    extension_source = Some(sibling.to_string_lossy().into_owned());
                }
                Err(exc) => {
                    extension_warning = Some(format!(
                        "{SJIS_EXT_FILENAME} could not be parsed ({exc}); ignored, using tolerant CP932 fallback"
                    ));
                }
            }
        }
    }
    let text_config = TextDecodeConfig::new(encoding, policy)
        .map_err(|exc| KaguyaError::Value(exc.to_string()))?
        .with_extension_table(loaded_table.clone());
    let message_file = parse_message_file_with_text_config(
        &read_bytes(&message_path)?,
        &text_config,
        placeholders,
    )?;
    let mut diagnostics = message_file.diagnostics.clone();
    if let Some(source) = &extension_source {
        let mut pairs = Vec::new();
        for (index, unit) in loaded_table.iter().enumerate().take(8) {
            pairs.push(format!("81{:02X}->U+{unit:04X}", index + 1));
        }
        if loaded_table.len() > 8 {
            pairs.push(format!("... {} more", loaded_table.len() - 8));
        }
        diagnostics.push(crate::binary::info(
            "message.extension_table_loaded",
            format!(
                "applied {} extension table entr(y/ies) from {source}: {}",
                loaded_table.len(),
                pairs.join(", ")
            ),
            None,
        ));
    }
    if let Some(warning) = extension_warning {
        diagnostics.push(crate::binary::warn(
            "message.extension_table_invalid",
            warning,
            None,
        ));
    }
    if json_output {
        print_json(&message_json(&message_file, &diagnostics, &loaded_table))?;
    } else {
        println!(
            "signature={} encrypted={} xor_key=0x{:02X}",
            message_file.signature, message_file.encrypted, message_file.xor_key
        );
        println!(
            "names={} choices={} messages={} commands={}",
            message_file.names.len(),
            message_file.choices.len(),
            message_file.messages.len(),
            message_file.commands.len()
        );
        for name in message_file.names.iter().take(5) {
            println!("  name: {name}");
        }
        for choice in message_file.choices.iter().take(5) {
            println!("  choice: {choice}");
        }
        for msg in message_file.messages.iter().take(3) {
            let preview = truncate_utf8_preview(&msg.text.replace('\n', "\\n"), 57);
            println!(
                "  message[{}]: {:?} voices={:?} tail={}",
                msg.index,
                preview,
                msg.voices,
                msg.tail.len()
            );
        }
        for cmd in message_file.commands.iter().take(5) {
            println!(
                "  command[{}]: name_index={} params={:?}",
                cmd.index, cmd.name_index, cmd.params
            );
        }
        if !message_file.trailing.is_empty() {
            println!("  trailing bytes: {}", message_file.trailing.len());
        }
        if !loaded_table.is_empty() {
            println!(
                "  extension table entries: {} (applied from {})",
                loaded_table.len(),
                extension_source.as_deref().unwrap_or("?")
            );
        }
        if !diagnostics.is_empty() {
            println!("diagnostics:");
            print_diagnostics(&diagnostics);
        }
    }
    Ok(0)
}

fn settings_node_json(node: &SettingsNode) -> Value {
    json!({
        "name": node.name,
        "values": node.values.iter().map(|(k, v)| json!([k, v])).collect::<Vec<_>>(),
        "children": node.children.iter().map(settings_node_json).collect::<Vec<_>>(),
    })
}

fn sequence_command_json(command: &SequenceCommand) -> Value {
    let mut value = match command {
        SequenceCommand::End => json!({"command": "end"}),
        SequenceCommand::WaitForMotion => json!({"command": "wait_for_motion"}),
        SequenceCommand::Wait { frames } => json!({"command": "wait", "frames": frames}),
        SequenceCommand::Sound {
            kind,
            unknown_value_7,
            name,
        } => json!({
            "command": "sound",
            "kind": kind,
            "unknown_value_7": unknown_value_7,
            "name": name,
        }),
        SequenceCommand::LoadPicture { layer, name } => {
            json!({"command": "load_picture", "layer": layer, "name": name})
        }
        SequenceCommand::Transition {
            method,
            progress,
            mask,
        } => json!({
            "command": "transition",
            "method": method,
            "progress": progress,
            "mask": mask,
        }),
        SequenceCommand::ShowLayers { layer, visible } => {
            json!({"command": "show_layers", "layer": layer, "visible": visible})
        }
        SequenceCommand::Redraw => json!({"command": "redraw"}),
        SequenceCommand::MoveLayer {
            layer,
            duration,
            start,
            end,
        } => json!({
            "command": "move_layer",
            "layer": layer,
            "duration": duration,
            "start": [start.0, start.1],
            "end": [end.0, end.1],
        }),
        SequenceCommand::PlaceLayer { layer, x, y } => {
            json!({"command": "place_layer", "layer": layer, "x": x, "y": y})
        }
    };
    value["type"] = json!(command.code());
    value
}

fn file_entry_json(entry: &FileEntry) -> Value {
    let mut value = match &entry.kind {
        FileKind::Plain => json!({"kind": 0}),
        FileKind::List(names) => json!({"kind": 1, "names": names}),
        FileKind::Kind2 {
            name,
            value_1,
            value_2,
        } => json!({"kind": 2, "extra_name": name, "extra_value_1": value_1, "extra_value_2": value_2}),
        FileKind::Kind3 { name, value } => {
            json!({"kind": 3, "extra_name": name, "extra_value_1": value})
        }
    };
    value["name"] = json!(entry.name);
    value
}

fn group_json(group: &Group) -> Value {
    json!({"name": group.name, "items": group.items})
}

fn params_json(params: &ParamsFile, show_key: bool) -> Value {
    let version = format!("{}.{}", params.version.0, params.version.1);
    let tree = |node: &Option<SettingsNode>| node.as_ref().map(settings_node_json);
    let archives: Vec<Value> = params
        .archives
        .iter()
        .map(|a| json!({"file_name": a.file_name, "medium_label": a.medium_label}))
        .collect();
    let sequences: Vec<Value> = params
        .sequences
        .iter()
        .map(|sequence| {
            json!({
                "name": sequence.name,
                "commands": sequence.commands.iter().map(sequence_command_json).collect::<Vec<_>>(),
            })
        })
        .collect();
    let thumbnails: Vec<Value> = params
        .thumbnails
        .iter()
        .map(|record| {
            json!({
                "name": record.name,
                "thumbnail": record.thumbnail,
                "further_names": record.further_names,
                "unknown_value_2": record.unknown_value_2,
                "unknown_value_3": record.unknown_value_3,
                "unknown_value_4": record.unknown_value_4,
            })
        })
        .collect();
    let picture_gallery: Vec<Value> = params
        .picture_gallery
        .iter()
        .map(|group| {
            let items: Vec<Value> = group
                .items
                .iter()
                .map(|item| {
                    json!({
                        "name": item.name,
                        "unknown_value_5": [item.unknown_value_5.0, item.unknown_value_5.1],
                        "unknown_value_6": item.unknown_value_6,
                    })
                })
                .collect();
            json!({"name": group.name, "items": items})
        })
        .collect();
    let scene_gallery: Vec<Value> = params
        .scene_gallery
        .iter()
        .map(|group| {
            let items: Vec<Value> = group
                .items
                .iter()
                .map(|item| json!({"thumbnail": item.thumbnail, "scenes": item.scenes}))
                .collect();
            json!({"name": group.name, "items": items})
        })
        .collect();
    let named_positions: Vec<Value> = params
        .named_positions
        .iter()
        .map(|p| {
            json!({
                "name": p.name,
                "script_number": p.script_number,
                "byte_offset": p.byte_offset,
            })
        })
        .collect();
    let mut value = json!({
        "signature": format!("[SCR-PARAMS]v0{version}"),
        "version": [params.version.0, params.version.1],
        "version_string": version,
        "unknown_value_1": params.unknown_value_1,
        "screen_width": params.screen_width,
        "screen_height": params.screen_height,
        "layer_capacities": params.layer_capacities,
        "title": params.title,
        "subtitle": params.subtitle,
        "maker_name": params.maker_name,
        "name_edit_permissions": params.name_edit_permissions,
        "given_name": params.given_name,
        "family_name": params.family_name,
        "archives": archives,
        "one_shot_channels": params.one_shot_channels,
        "effect_loop_channels": params.effect_loop_channels,
        "voice_channels": params.voice_channels,
        "character_loop_channels": params.character_loop_channels,
        "ducking_mode": params.ducking_mode,
        "sound_tree": tree(&params.sound_tree),
        "colour_tree": tree(&params.colour_tree),
        "window_tree": tree(&params.window_tree),
        "unknown_list_1": params.unknown_list_1,
        "picture_key_length": params.picture_key.len(),
        "sequences": sequences,
        "unknown_list_2": params.unknown_list_2,
        "unknown_list_3": params.unknown_list_3,
        "unknown_string_1": params.unknown_string_1,
        "unknown_list_4": params.unknown_list_4,
        "thumbnails": thumbnails,
        "scene_names": params.scene_names,
        "picture_gallery": picture_gallery,
        "scene_gallery": scene_gallery,
        "file_table": params.file_table.iter().map(file_entry_json).collect::<Vec<_>>(),
        "layer_group_table": params.layer_group_table,
        "picture_groups": params.picture_groups.iter().map(group_json).collect::<Vec<_>>(),
        "background_groups": params.background_groups.iter().map(group_json).collect::<Vec<_>>(),
        "named_positions": named_positions,
        "diagnostics": diagnostics_to_json(&params.diagnostics),
    });
    if show_key {
        value["picture_key"] = json_hex(&params.picture_key);
    }
    value
}

/// The text form of the params command: one line for every value, as
/// `path = value`.
fn print_values(path: &str, value: &Value) {
    match value {
        Value::Object(members) if !members.is_empty() => {
            for (name, member) in members {
                let dot = if path.is_empty() { "" } else { "." };
                print_values(&format!("{path}{dot}{name}"), member);
            }
        }
        Value::Array(items) if !items.is_empty() => {
            for (index, item) in items.iter().enumerate() {
                print_values(&format!("{path}[{index}]"), item);
            }
        }
        _ => println!("{path} = {value}"),
    }
}

fn params_command(args: &[String]) -> Result<i32> {
    let mut json_output = false;
    let mut show_key = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--show-key" => show_key = true,
            "--help" | "-h" => {
                println!("usage: kaguya-native params PATH [--json] [--show-key]");
                return Ok(0);
            }
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!(
                    "unknown params option {other:?}"
                )));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 1 {
        return Err(KaguyaError::Value(
            "params requires exactly one PATH argument".into(),
        ));
    }
    let params = parse_params(&read_bytes(&positional[0])?)?;
    let mut value = params_json(&params, show_key);
    if json_output {
        print_json(&value)?;
    } else {
        if let Some(members) = value.as_object_mut() {
            members.remove("diagnostics");
        }
        print_values("", &value);
        if !params.diagnostics.is_empty() {
            println!("diagnostics:");
            print_diagnostics(&params.diagnostics);
        }
    }
    Ok(0)
}

fn layer_record_json(record: &crate::scr::LayerRecord) -> Value {
    json!({
        "offset": record.offset,
        "tag": record.tag,
        "layer_group": record.layer_group,
        "flags": record.flags,
        "layer": record.layer,
        "x": record.x,
        "y": record.y,
        "reserved": record.reserved,
        "record_size": record.record_size,
        "raw": json_hex(&record.raw),
        "filter_kind": record.filter_kind,
        "filter_params": record.filter_params,
        "trailer": record.trailer.as_ref().map(|d| json_hex(d)).unwrap_or(Value::Null),
        "mode": record.mode,
        "constant": record.constant,
        "values": record.values.map(|(a, b, c)| json!([a, b, c])).unwrap_or(Value::Null),
    })
}

fn script_json(script: &Script) -> Value {
    let instructions: Vec<Value> = script
        .instructions
        .iter()
        .map(|inst| {
            json!({
                "file_offset": inst.file_offset,
                "code_offset": inst.code_offset,
                "opcode": inst.opcode,
                "length": inst.length,
                "payload": json_hex(&inst.payload),
                "role": inst.role,
                "layout_status": inst.layout_status,
                "decoded": Value::Object(inst.decoded.clone()),
                "diagnostics": diagnostics_to_json(&inst.diagnostics),
            })
        })
        .collect();
    let segments: Vec<Value> = script
        .segments
        .iter()
        .map(|segment| {
            json!({
                "label": segment.label,
                "marker_offset": segment.marker_offset,
                "count_offset": segment.count_offset,
                "count": segment.count,
                "offsets": segment.offsets,
                "end_offset": segment.end_offset,
                "raw": json_hex(&segment.raw),
            })
        })
        .collect();
    let layers: Vec<Value> = script.layers.iter().map(layer_record_json).collect();
    let groups: Vec<Value> = script
        .layer_groups
        .iter()
        .map(|group| {
            json!({
                "offset": group.offset,
                "relative_offset": group.relative_offset,
                "record_count": group.record_count,
                "records": group.records.iter().map(layer_record_json).collect::<Vec<_>>(),
                "end_offset": group.end_offset,
            })
        })
        .collect();
    let disassembly = script
        .disassemble()
        .lines()
        .map(|line| Value::String(line.to_string()))
        .collect::<Vec<_>>();
    json!({
        "signature": script.signature,
        "version": script.version,
        "minor": script.minor,
        "code_size": script.code_size,
        "code_region": json_hex(&script.code_region),
        "instructions": instructions,
        "segments": segments,
        "layers": layers,
        "layer_groups": groups,
        "layer_region_start": script.layer_region_start,
        "diagnostics": diagnostics_to_json(&script.diagnostics),
        "trailing": json_hex(&script.trailing),
        "disassembly": disassembly,
    })
}

fn script_command(args: &[String]) -> Result<i32> {
    let mut json_output = false;
    let mut disasm = false;
    let mut encoding = crate::message::DEFAULT_MESSAGE_ENCODING.to_string();
    let mut errors = "replace".to_string();
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--disasm" => disasm = true,
            "--encoding" => encoding = require_value(args, &mut i, "--encoding")?,
            "--encoding-errors" | "--errors" => {
                errors = require_value(args, &mut i, "--encoding-errors")?
            }
            "--help" | "-h" => {
                println!(
                    "usage: kaguya-native script PATH [--json] [--disasm] [--encoding NAME]\n\
                     \x20                        [--encoding-errors strict|replace|ignore]"
                );
                return Ok(0);
            }
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!(
                    "unknown script option {other:?}"
                )));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 1 {
        return Err(KaguyaError::Value(
            "script requires exactly one PATH argument".into(),
        ));
    }
    let policy =
        EncodingErrorPolicy::parse(&errors).map_err(|exc| KaguyaError::Value(exc.to_string()))?;
    let text_config = TextDecodeConfig::new(encoding, policy)
        .map_err(|exc| KaguyaError::Value(exc.to_string()))?;
    let script = parse_script_with_text_config(&read_bytes(&positional[0])?, &text_config)?;
    if json_output {
        print_json(&script_json(&script))?;
        return Ok(0);
    }
    println!(
        "signature={} version={} code_size=0x{:X} instructions={}",
        script.signature,
        script.version,
        script.code_size,
        script.instructions.len()
    );
    for segment in &script.segments {
        println!(
            "  segment {} count={} offsets={:?}",
            segment.label, segment.count, segment.offsets
        );
    }
    println!(
        "  layers={} groups={} layer_region_start=0x{:X}",
        script.layers.len(),
        script.layer_groups.len(),
        script.layer_region_start
    );
    for group in &script.layer_groups {
        println!(
            "  layer_group[{:X}] relative={} records={}",
            group.offset, group.relative_offset, group.record_count
        );
    }
    for record in &script.layers {
        let extra = if let Some(trailer) = &record.trailer {
            let mut hex = String::new();
            for b in trailer {
                hex.push_str(&format!("{b:02x}"));
            }
            format!(" trailer={hex}")
        } else {
            let vals = record
                .values
                .map(|v| vec![v.0, v.1, v.2])
                .unwrap_or_default();
            format!(
                " mode={} constant={} values={vals:?}",
                record.mode.unwrap_or(0),
                record.constant.unwrap_or(0)
            )
        };
        println!(
            "  layer[{:X}] tag=0x{:04X} layer_group={} flags=0x{:04X} slot={} x={} y={} reserved={}{}",
            record.offset,
            record.tag,
            record.layer_group,
            record.flags,
            record.layer,
            record.x,
            record.y,
            record.reserved,
            extra
        );
    }
    if !script.diagnostics.is_empty() {
        println!("diagnostics:");
        print_diagnostics(&script.diagnostics);
    }
    if disasm {
        println!("--- disassembly ---");
        println!("{}", script.disassemble());
    }
    Ok(0)
}

#[allow(dead_code)]


fn parse_int_auto(text: &str) -> Option<i64> {
    let trimmed = text.trim();
    if let Some(hex) = trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        i64::from_str_radix(hex, 16).ok()
    } else if let Some(bin) = trimmed
        .strip_prefix("0b")
        .or_else(|| trimmed.strip_prefix("0B"))
    {
        i64::from_str_radix(bin, 2).ok()
    } else if let Some(oct) = trimmed
        .strip_prefix("0o")
        .or_else(|| trimmed.strip_prefix("0O"))
    {
        i64::from_str_radix(oct, 8).ok()
    } else {
        trimmed.parse::<i64>().ok()
    }
}

fn format_event_line(event: &crate::vm::Event) -> String {
    let prefix = format!("[{:06}] {}", event.tick, event.kind);
    let data = &event.data;
    match event.kind.as_str() {
        "text" => format!(
            "{prefix} speaker={:?} text={:?} command={}",
            data.get("speaker").and_then(Value::as_str),
            data.get("text").and_then(Value::as_str).unwrap_or(""),
            data.get("command_index")
                .and_then(Value::as_i64)
                .unwrap_or(-1)
        ),
        "menu" => format!(
            "{prefix} options={} command={}",
            data.get("options").cloned().unwrap_or(Value::Null),
            data.get("command_index")
                .and_then(Value::as_i64)
                .unwrap_or(-1)
        ),
        "choice" => format!(
            "{prefix} selected={} option={:?}",
            data.get("selected_index")
                .and_then(Value::as_i64)
                .unwrap_or(-1),
            data.get("selected_option")
                .and_then(Value::as_str)
                .unwrap_or("")
        ),
        "audio" => format!(
            "{prefix} {} {} file_index={} name={:?}",
            data.get("command").and_then(Value::as_str).unwrap_or(""),
            data.get("action").and_then(Value::as_str).unwrap_or(""),
            data.get("file_index").and_then(Value::as_i64).unwrap_or(-1),
            data.get("resolved_name")
                .or_else(|| data.get("name"))
                .and_then(Value::as_str)
                .unwrap_or("")
        ),
        "voice" => format!(
            "{prefix} file={:?} source={}",
            data.get("file").and_then(Value::as_str).unwrap_or(""),
            data.get("source").and_then(Value::as_str).unwrap_or("")
        ),
        "layer" => format!(
            "{prefix} group={} source={} slots={}",
            data.get("group_index")
                .and_then(Value::as_i64)
                .unwrap_or(-1),
            data.get("source").and_then(Value::as_str).unwrap_or(""),
            data.get("updated_slots").cloned().unwrap_or(Value::Null)
        ),
        "wait" => format!(
            "{prefix} frames={} state={}",
            data.get("frames").and_then(Value::as_i64).unwrap_or(0),
            data.get("wait_state").and_then(Value::as_i64).unwrap_or(0)
        ),
        "diagnostic" => format!(
            "{prefix} [{}/{}] {}",
            data.get("level").and_then(Value::as_str).unwrap_or(""),
            data.get("code").and_then(Value::as_str).unwrap_or(""),
            data.get("message").and_then(Value::as_str).unwrap_or("")
        ),
        "error" => format!(
            "{prefix} [{}] {}",
            data.get("code").and_then(Value::as_str).unwrap_or(""),
            data.get("message").and_then(Value::as_str).unwrap_or("")
        ),
        "program" => format!(
            "{prefix} id={} status={} action={}",
            data.get("program_id").and_then(Value::as_i64).unwrap_or(-1),
            data.get("status").and_then(Value::as_i64).unwrap_or(-1),
            data.get("action").and_then(Value::as_str).unwrap_or("")
        ),
        "controller_stub" => format!(
            "{prefix} status={} stubbed",
            data.get("status").and_then(Value::as_i64).unwrap_or(-1)
        ),
        _ => format!("{prefix} {data:?}"),
    }
}

fn parse_window_size(value: &str) -> Result<(i32, i32)> {
    let normalized = value.trim().to_lowercase().replace('x', "x");
    let Some((left, right)) = normalized.split_once('x') else {
        return Err(KaguyaError::Value(format!(
            "invalid --window-size value {value:?}; expected WIDTHxHEIGHT"
        )));
    };
    let width: i32 = left.trim().parse().map_err(|_| {
        KaguyaError::Value(format!(
            "invalid --window-size value {value:?}; expected WIDTHxHEIGHT"
        ))
    })?;
    let height: i32 = right.trim().parse().map_err(|_| {
        KaguyaError::Value(format!(
            "invalid --window-size value {value:?}; expected WIDTHxHEIGHT"
        ))
    })?;
    if width <= 0 || height <= 0 {
        return Err(KaguyaError::Value(format!(
            "invalid --window-size value {value:?}; dimensions must be positive"
        )));
    }
    Ok((width, height))
}

/// `ACTION:BUTTON` of `--mouse-click`.
fn parse_mouse_click(value: &str) -> Result<(ClickAction, u8)> {
    let invalid = || {
        KaguyaError::Value(format!(
            "invalid --mouse-click value {value:?}; expected ACTION:BUTTON, with ACTION \
             window-erase, save, load, skip or auto and BUTTON right, left, middle or none"
        ))
    };
    let (action, button) = value.split_once(':').ok_or_else(invalid)?;
    let action = ClickAction::ALL
        .into_iter()
        .find(|known| known.word() == action)
        .ok_or_else(invalid)?;
    let button = match button {
        "right" => MOUSE_SELECTOR_RIGHT,
        "left" => MOUSE_SELECTOR_LEFT,
        "middle" => MOUSE_SELECTOR_MIDDLE,
        "none" => 0,
        _ => return Err(invalid()),
    };
    Ok((action, button))
}

fn parse_preview_controller_status(value: &str) -> Result<i32> {
    let status: i32 = value.parse().map_err(|_| {
        KaguyaError::Value(format!(
            "invalid --preview-controller-status value {value:?}; expected 6, 8..13, 15 or 16 (controller status)"
        ))
    })?;
    if matches!(status, 6 | 8..=13 | 15 | 16) {
        Ok(status)
    } else {
        Err(KaguyaError::Value(format!(
            "invalid --preview-controller-status value {value:?}; expected 6, 8..13, 15 or 16 (statuses 0..5, 7 and 14 have no controller screen)"
        )))
    }
}

fn parse_replay_args(
    replay: Option<&str>,
    replay_script: Option<i32>,
    replay_offset: Option<i32>,
) -> Result<(Option<i32>, Option<i32>)> {
    let mut script = replay_script;
    let mut position = replay_offset;
    if let Some(value) = replay {
        if let Some((left, right)) = value.split_once(':') {
            let left_i = parse_int_auto(left).ok_or_else(|| {
                KaguyaError::Value(format!(
                    "invalid --replay value {value:?}; expected INDEX:POSITION"
                ))
            })?;
            let right_i = parse_int_auto(right).ok_or_else(|| {
                KaguyaError::Value(format!(
                    "invalid --replay value {value:?}; expected INDEX:POSITION"
                ))
            })?;
            script = Some(left_i as i32);
            position = Some(right_i as i32);
        } else {
            let left_i = parse_int_auto(value).ok_or_else(|| {
                KaguyaError::Value(format!(
                    "invalid --replay value {value:?}; expected INDEX:POSITION"
                ))
            })?;
            script = Some(left_i as i32);
            position = Some(0);
        }
    }
    if let Some(value) = replay_script {
        script = Some(value);
        position = Some(replay_offset.unwrap_or(0));
    }
    Ok((script, position))
}

fn print_play_help() {
    println!(
        "usage: kaguya-native play GAMEDIR [--script INDEX|NAME|PATH]\n\
         \x20       [--startup new|load] [--replay INDEX:POSITION]\n\
         \x20       [--replay-script INDEX] [--replay-position POS]\n\
         \x20       [--build-profile A|B|C|D] [--variable-layout old_a|old_b|new_cd]\n\
         \x20       [--encoding NAME] [--encoding-errors strict|replace|ignore]\n\
         \x20       [--seed N] [--text-delay N] [--stub-frames N]\n\
         \x20       [--variable-count N] [--menu-selected-index N]\n\
         \x20       [--window-size WIDTHxHEIGHT] [--fullscreen] [--title TITLE]\n\
         \x20       [--backend auto|synthetic] [--sdl-library PATH] [--frames N]\n\
         \x20       [--no-overlay] [--no-audio] [--volume 0.0-1.0]\n\
         \x20       [--font PATH | --no-font] [--font-size PX]\n\
         \x20       [--save-dir PATH] [--config PATH] [--no-config]\n\
         \x20       [--original-banner-hex HEX | --original-banner-file PATH]\n\
         \x20       [--original-save-export | --no-original-save-export]\n\
         \x20       [--original-delete]\n\
         \x20       [--auto] [--skip] [--auto-delay FRAMES] [--skip-delay FRAMES]\n\
         \x20       [--animation-fps FPS] [--mouse-click ACTION:BUTTON]...\n\
         \x20       [--preview-controller-status N] [--selection-pack PATH]\n\
         \x20       [--title-pack PATH] [--ui-pack PATH]\n\
         \x20       [--ui-label-overlay off|overrides|on|auto] [--ui-labels PATH]\n\
         \x20       [--state-save PATH] [--state-load PATH] [--verbose] [--json]\n\n\
         Play a game directory in an SDL3 window at 60 Hz with a\n\
         fixed 51-slot key table (Esc=0, Up/Down/Left/Right=1..4, Enter=5, Ctrl=6 held skip,\n\
         Backspace=7, Delete=8, PgUp/PgDn=9/10, Tab=11, F1..F4=14..17 music mode,\n\
         F5/F6=18/19 CG paging). Enter advances text/confirms; arrows navigate; Ctrl\n\
         held skips wait/text and suppresses other key states; Backspace opens the\n\
         modal backlog; Delete deletes slots; PgUp/PgDn change the page. In stories\n\
         and choice menus F5/F6 open the save/load screen, F7/F8 quick save/load, F9\n\
         the likability screen where the title has one, and F1..F4 and F12 do\n\
         nothing. On the save and load screens F5/F6 do nothing; they page only the\n\
         CG and Scene galleries. On the title menu F1..F4 open the music gallery.\n\
         F11 switches between window and full screen everywhere; F10 opens and closes\n\
         the system menu wherever Tab opens it. Ctrl suppresses both. Left/right\n\
         mouse clicks advance/cancel. Default `play GAMEDIR` opens a title/main menu\n\
         (New Game/Continue/CG placeholder/Replay placeholder/Music/Exit/Config);\n\
         explicit --script, --startup new|load, --replay and --state-load skip the\n\
         title menu and preserve their startup flow. Click preset 1 (the default) maps\n\
         right-click to window erase (ウィンドウ消去); Escape/Tab and F10/middle click\n\
         open the full system menu (Save/Load/Config/Backlog/Auto/Skip/Resume/Quit);\n\
         Tab switches save/load tabs (not a top-bar toggle). Enter/Space/left click\n\
         advances text and confirms; A/S toggle auto/skip; window close quits.\n\
         --animation-fps is still accepted but has no effect: animation files\n\
         carry their own timing.\n\n\
         --mouse-click ACTION:BUTTON assigns a mouse button to an action in the\n\
         story. ACTION is window-erase, save, load, skip or auto; BUTTON is\n\
         right, left, middle or none. Without the option the right button does\n\
         what env.ini sets, or erases the window.\n\
         \n\
         --preview-controller-status N (debug preview; N = 6, 8..13, 15 or 16) opens\n\
         the corresponding controller screen immediately using the existing\n\
         screen implementation, bypassing script startup/title gating for\n\
         inspection. Normal Enter/Space/Esc/click dismissal resumes the runtime.\n\
         Status 16 respects --build-profile (C page screen, D no-op; older A/B\n\
         profiles reject it); invalid N values and unsupported profiles error.\n\
         --selection-pack PATH optionally loads a JSON selection pack\n\
         (numeric variable role indices and/or asset selectors) for the build C/D\n\
         status-13 modal selection screen and its preview. The pack is not required:\n\
         without one, deterministic vrm.arc header/geometry discovery opens the\n\
         screen when usable assets resolve, with permissive generic fallback for\n\
         omitted title-specific variable roles (locks/equality icons remain\n\
         unknown). Missing pack selectors fall back to discovery. A script's\n\
         selection is never passed over: without usable pictures it is drawn with\n\
         plain controls, and when the layout cannot be told the player is offered\n\
         load or return to title.\n\n\
         One file may serve as selection, title and UI pack at once, and given\n\
         as --ui-pack alone it supplies all three: its title/name_dialog are\n\
         used unless a title pack is given, and, when it has a selection,\n\
         assets or five_card section, its selection data unless a selection\n\
         pack is given. An explicit pack replaces that data as a whole.\n\n\
         --title-pack PATH loads a JSON title/name pack (title menu\n\
         button/background/overlay selectors and name-dialog role/layout/mask/\n\
         field settings) for the stylized build-D title and character-name\n\
         screens. Missing or empty selectors fall back to deterministic vrm.arc\n\
         header/geometry discovery; when no pack or usable title assets exist,\n\
         the plain title placeholder remains available. Default\n\
         play launches show the stylized title screen when assets resolve and\n\
         gate New Game through the modal name dialog unless the profile skip\n\
         flag is set; names/skip persist in native_config.json.\n\n\
         --ui-pack PATH loads a schema_version 1 UI pack extending\n\
         the v5.8 title-pack contract with save_load/save_load_config sections\n\
         (layout, per-role/state asset selectors, state token vocabulary,\n\
         load-variant prefix and display labels; gallery/music sections are\n\
         preserved for later workers). Missing or empty selectors fall back to\n\
         deterministic vrm.arc header/geometry/alpha discovery and then to the\n\
         built-in stylized save/load layout; v5.8 games use the 50-page x 8\n\
         normal grid and 8-slot single-page quick/auto families. A config\n\
         ui_pack path is also accepted when --ui-pack is not supplied. Its\n\
         page_screen section supplies the gauge popup of script program 23\n\
         in newer titles; without it the script goes on and nothing changes.\n\
         While the popup is open only left click, Enter, Ctrl and skip mode\n\
         act.\n\n\
         --ui-label-overlay off|overrides|on|auto enables the engine-side\n\
         translated UI label overlay for title-menu buttons, the\n\
         character-name dialog and the v5.8 save/load screen labels\n\
         (default off = baked art untouched).\n\
         overrides overlays only roles with non-empty external/pack override\n\
         labels; on overlays all resolved roles using built-in English defaults\n\
         when no override is supplied; empty string explicitly opts a role out.\n\
         auto is accepted as an explicit reserved mode and deterministically uses\n\
         overrides semantics (no OCR/language detection). Precedence: CLI mode >\n\
         CLI --ui-labels > config ui_labels_file > title-pack\n\
         ui_label_overlay.mode > config ui_label_overlay > default off; per-role\n\
         labels: external JSON > pack ui_label_overlay role maps > pack\n\
         display_labels > built-in defaults. Runtime config keys\n\
         ui_label_overlay/ui_labels_file persist these settings.\n\
         --ui-labels PATH loads a JSON label file with flat role keys and/or\n\
         nested title/name_dialog/save_load role maps or save_load.<role>\n\
         dotted keys (empty string opts a role out).\n\n\
         --encoding NAME selects message.dat and script save-title text encoding\n\
         (default cp932; gbk, utf-8 and other WHATWG labels are accepted).\n\
         --encoding-errors strict|replace|ignore controls invalid sequences; the\n\
         default replace tolerates patched files with replacement characters and\n\
         diagnostics, while ignore skips invalid bytes and strict rejects them.\n\
         Optional sjis_ext.bin in GAMEDIR is auto-loaded and maps 81 01..81 NN to\n\
         UTF-16LE code units before CP932 decoding (unknown invalid pairs remain\n\
         tolerant replacements).\n\n\
         System menu:\n\
         Save/Load slots (own JSON snapshots under GAMEDIR/Save by default, or\n\
         --save-dir/$KAGUYA_SAVE_DIR), overwrite confirmation, Delete deletes the\n\
         selected slot, Config controls for audio, master/BGM/SE/voice volumes,\n\
         font toggle/size, overlay, text speed and auto wait (0..4), extra skip delay, animation FPS, Backlog\n\
         view, Auto/Skip toggles, Resume and Quit. Config persists to\n\
         Save/native_config.json (or --config PATH); --no-config disables it.\n\
         Original build-D/newer v5.8 save slots save%04d_%02d.dat/.bmp\n\
         (old wildcard save%04d_??.dat is not applicable to new builds),\n\
         qsave%02d.dat/.bmp and asave%02d.dat/.bmp are decoded read-only for\n\
         inspection/import; use `kaguya-native save inspect|dir` for structured\n\
         decoding. On v5.8 runtime saves a configured/discovered 32-byte banner\n\
         enables original-compatible .dat/.bmp export alongside authoritative\n\
         native JSON (--no-original-save-export disables it); only mapped slot\n\
         files are written and unrelated original files are left untouched.\n\
         unread.ini (read flags) is read at start and updated on every save\n\
         and on exit unless original export is disabled.\n\
         finfo.ini/env.ini/secret.ini/old-build sosf.ini and\n\
         global.ini (decoded read-only with params.dat picture key) are parsed for\n\
         diagnostics/seeding only; native_config.json plus native JSON slots\n\
         remain authoritative. sound tree volumes are converted in hundredths of a\n\
         decibel (configurable floor, -10000 mute sentinel, primary volume), with\n\
         independent per-channel summing (no DSP or crossfade). Text uses explicit\n\
         line feeds, the title's styles and font metrics. ANM/PL animation timing,\n\
         auto/skip timing, backlog and controller placeholders emit labeled\n\
         diagnostics.\n\
         \n\
         Requires libSDL3.so.0 at runtime (or --sdl-library PATH / \n\
         $KAGUYA_SDL3_LIBRARY). Use --backend synthetic for display-less smoke\n\
         tests and --frames N for an automated frame budget. Audio decodes Ogg\n\
         Vorbis via pure-Rust lewton and WAV via the built-in RIFF decoder and\n\
         plays through SDL3 streams, falling back to silent playback when no\n\
         device/library is available. Text uses pure-Rust fontdue with fonts from\n\
         --font/$KAGUYA_FONT, game-directory files, fontconfig or common system\n\
         paths; without a font the 5x7 bitmap fallback is kept."
    );
}

fn parse_original_banner_options(
    hex: Option<&str>,
    file: Option<&str>,
) -> Result<Option<[u8; ORIGINAL_SAVE_BANNER_LEN]>> {
    if hex.is_some() && file.is_some() {
        return Err(KaguyaError::Value(
            "--banner-hex and --banner-file are mutually exclusive".into(),
        ));
    }
    let bytes = if let Some(hex) = hex {
        Some(parse_hex_key(hex)?)
    } else if let Some(path) = file {
        Some(read_bytes(path)?)
    } else {
        None
    };
    match bytes {
        None => Ok(None),
        Some(bytes) => {
            if bytes.len() != ORIGINAL_SAVE_BANNER_LEN {
                return Err(KaguyaError::Value(format!(
                    "original save banner must be {ORIGINAL_SAVE_BANNER_LEN} bytes, got {}",
                    bytes.len()
                )));
            }
            let mut banner = [0u8; ORIGINAL_SAVE_BANNER_LEN];
            banner.copy_from_slice(&bytes);
            Ok(Some(banner))
        }
    }
}

fn parse_slot_family_arg(value: &str) -> Result<SlotFamily> {
    match value.trim().to_ascii_lowercase().as_str() {
        "normal" => Ok(SlotFamily::Normal),
        "quick" => Ok(SlotFamily::Quick),
        "auto" => Ok(SlotFamily::Auto),
        other => Err(KaguyaError::Value(format!(
            "invalid --family value {other:?}; expected normal, quick or auto"
        ))),
    }
}

fn parse_native_slot_filename(name: &str) -> Option<(SlotFamily, u32)> {
    let lower = name.to_ascii_lowercase();
    let stem = lower.strip_suffix(".json")?;
    for (prefix, family) in [
        ("slot_", SlotFamily::Normal),
        ("qslot_", SlotFamily::Quick),
        ("aslot_", SlotFamily::Auto),
    ] {
        if let Some(rest) = stem.strip_prefix(prefix) {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                let slot: u32 = rest.parse().ok()?;
                if slot > 0 {
                    return Some((family, slot));
                }
            }
        }
    }
    None
}

fn native_thumbnail_frame(path: &Path) -> Option<crate::render::FrameBuffer> {
    let data = fs::read(path).ok()?;
    let image = crate::save_load::decode_png_rgba(&data).ok()?;
    if image.width == 0 || image.height == 0 {
        return None;
    }
    let mut frame = crate::render::FrameBuffer::new_with_clear(
        image.width as i32,
        image.height as i32,
        [0, 0, 0, 255],
    )
    .ok()?;
    if frame.rgba.len() != image.rgba.len() {
        return None;
    }
    frame.rgba = image.rgba;
    Some(frame)
}

fn save_import_command(args: &[String]) -> Result<i32> {
    let mut json_output = false;
    let mut banner_hex: Option<String> = None;
    let mut banner_file: Option<String> = None;
    let mut save_dir: Option<String> = None;
    let mut family: Option<SlotFamily> = None;
    let mut slot: Option<u32> = None;
    let mut overwrite = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--overwrite" => overwrite = true,
            "--banner-hex" | "--original-banner-hex" => {
                banner_hex = Some(require_value(args, &mut i, "--banner-hex")?)
            }
            "--banner-file" | "--original-banner-file" => {
                banner_file = Some(require_value(args, &mut i, "--banner-file")?)
            }
            "--save-dir" => save_dir = Some(require_value(args, &mut i, "--save-dir")?),
            "--family" => {
                let raw = require_value(args, &mut i, "--family")?;
                family = Some(parse_slot_family_arg(&raw)?);
            }
            "--slot" => {
                let raw = require_value(args, &mut i, "--slot")?;
                let parsed: u32 = raw.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --slot value {raw:?}: {e}"))
                })?;
                slot = Some(parsed);
            }
            "--help" | "-h" => {
                println!(
                    "usage: kaguya-native save import GAMEDIR SRC_DAT --save-dir DIR --family F --slot N [--overwrite] [--banner-hex HEX|--banner-file PATH] [--json]"
                );
                return Ok(0);
            }
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!(
                    "unknown save import option {other:?}"
                )));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 2 {
        return Err(KaguyaError::Value(
            "save import requires GAMEDIR and SRC_DAT arguments".into(),
        ));
    }
    let family = family.ok_or_else(|| {
        KaguyaError::Value("save import requires --family normal|quick|auto".into())
    })?;
    let slot = slot
        .ok_or_else(|| KaguyaError::Value("save import requires --slot N".into()))?;
    if banner_hex.is_none() && banner_file.is_none() {
        if let Ok(env_banner) = std::env::var("KAGUYA_ORIGINAL_SAVE_BANNER_HEX") {
            if !env_banner.trim().is_empty() {
                banner_hex = Some(env_banner);
            }
        }
    }
    let banner = parse_original_banner_options(banner_hex.as_deref(), banner_file.as_deref())?;
    let game_dir = Path::new(&positional[0]);
    let src_path = Path::new(&positional[1]);
    let store = if let Some(dir) = save_dir.as_deref() {
        SaveStore::new(game_dir, Some(Path::new(dir)))
    } else {
        SaveStore::new(game_dir, None)
    };
    let operation = (|| -> Result<Value> {
        let game = Game::load(game_dir)?;
        let mut runtime = HeadlessRuntime::new(game, RuntimeOptions::default())?;
        let imported = store.import_original_save_to_native(
            src_path,
            banner.as_ref().map(|b| b.as_slice()),
            family,
            slot,
            overwrite,
            &mut runtime,
        )?;
        let mut value = imported.to_json();
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "events".into(),
                json!(runtime
                    .events()
                    .iter()
                    .map(crate::vm::Event::to_json)
                    .collect::<Vec<_>>()),
            );
            obj.insert(
                "diagnostics".into(),
                diagnostics_to_json(runtime.diagnostics()),
            );
        }
        Ok(value)
    })();
    match operation {
        Ok(value) => {
            if json_output {
                print_json(&value)?;
            } else {
                println!(
                    "imported {} -> {} slot {} native={} thumbnail_converted={} source_untouched=true",
                    value["source_filename"].as_str().unwrap_or("?"),
                    value["family"].as_str().unwrap_or("?"),
                    value["slot"],
                    value["native_json_path"].as_str().unwrap_or("?"),
                    value["thumbnail_converted"].as_bool().unwrap_or(false)
                );
            }
            Ok(0)
        }
        Err(exc) => {
            if json_output {
                print_json(&json!({
                    "action": "import_failed",
                    "imported": false,
                    "error": exc.to_string(),
                }))?;
            } else {
                eprintln!("error: {exc}");
            }
            Ok(1)
        }
    }
}

fn save_export_command(args: &[String]) -> Result<i32> {
    let mut json_output = false;
    let mut banner_hex: Option<String> = None;
    let mut banner_file: Option<String> = None;
    let mut out_dir: Option<String> = None;
    let mut family: Option<SlotFamily> = None;
    let mut slot: Option<u32> = None;
    let mut overwrite_original = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--overwrite-original" => overwrite_original = true,
            "--banner-hex" | "--original-banner-hex" => {
                banner_hex = Some(require_value(args, &mut i, "--banner-hex")?)
            }
            "--banner-file" | "--original-banner-file" => {
                banner_file = Some(require_value(args, &mut i, "--banner-file")?)
            }
            "--out-dir" => out_dir = Some(require_value(args, &mut i, "--out-dir")?),
            "--family" => {
                let raw = require_value(args, &mut i, "--family")?;
                family = Some(parse_slot_family_arg(&raw)?);
            }
            "--slot" => {
                let raw = require_value(args, &mut i, "--slot")?;
                let parsed: u32 = raw.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --slot value {raw:?}: {e}"))
                })?;
                slot = Some(parsed);
            }
            "--help" | "-h" => {
                println!(
                    "usage: kaguya-native save export GAMEDIR SRC_NATIVE_JSON --out-dir DIR [--family F --slot N] [--banner-hex HEX|--banner-file PATH] [--overwrite-original] [--json]"
                );
                return Ok(0);
            }
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!(
                    "unknown save export option {other:?}"
                )));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 2 {
        return Err(KaguyaError::Value(
            "save export requires GAMEDIR and SRC_NATIVE_JSON arguments".into(),
        ));
    }
    let out_dir = PathBuf::from(
        out_dir.ok_or_else(|| KaguyaError::Value("save export requires --out-dir DIR".into()))?,
    );
    if banner_hex.is_none() && banner_file.is_none() {
        if let Ok(env_banner) = std::env::var("KAGUYA_ORIGINAL_SAVE_BANNER_HEX") {
            if !env_banner.trim().is_empty() {
                banner_hex = Some(env_banner);
            }
        }
    }
    let banner = parse_original_banner_options(banner_hex.as_deref(), banner_file.as_deref())?;
    let game_dir = Path::new(&positional[0]);
    let src_path = Path::new(&positional[1]);
    let operation = (|| -> Result<(Value, bool)> {
        let text = fs::read_to_string(src_path).map_err(|exc| {
            KaguyaError::Value(format!(
                "could not read native slot {}: {exc}",
                src_path.display()
            ))
        })?;
        let raw_value: Value = serde_json::from_str(&text).map_err(|exc| {
            KaguyaError::Vm(format!("invalid native slot JSON {}: {exc}", src_path.display()))
        })?;
        let filename_hint = src_path
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(parse_native_slot_filename);
        let envelope_family = raw_value
            .get("family")
            .and_then(Value::as_str)
            .and_then(|value| parse_slot_family_arg(value).ok());
        let envelope_slot = raw_value
            .get("slot")
            .and_then(Value::as_u64)
            .and_then(|value| u32::try_from(value).ok());
        let resolved_family = family
            .or_else(|| filename_hint.map(|(f, _)| f))
            .or(envelope_family)
            .ok_or_else(|| {
                KaguyaError::Value("could not determine family; pass --family normal|quick|auto".into())
            })?;
        let resolved_slot = slot
            .or_else(|| filename_hint.map(|(_, s)| s))
            .or(envelope_slot)
            .ok_or_else(|| KaguyaError::Value("could not determine slot; pass --slot N".into()))?;
        let loaded = SaveStore::parse_slot_family_value(
            resolved_family,
            resolved_slot,
            &raw_value,
        )?;
        let mut runtime =
            HeadlessRuntime::new(Game::load(game_dir)?, RuntimeOptions::default())?;
        runtime.load_state_value(&loaded.state)?;
        let thumbnail = loaded
            .metadata
            .thumbnail
            .as_deref()
            .and_then(|name| {
                let candidate = src_path
                    .parent()
                    .filter(|parent| !parent.as_os_str().is_empty())
                    .map(|parent| parent.join(name))
                    .unwrap_or_else(|| PathBuf::from(name));
                native_thumbnail_frame(&candidate)
            });
        let store = SaveStore::new(game_dir, Some(&out_dir));
        let mut store = store;
        if let Some(banner) = banner {
            store.set_original_save_banner_with_source(banner, "cli");
        }
        store.original_save_overwrite = overwrite_original;
        let result = store.export_original_save_structured(
            &mut runtime,
            resolved_family,
            resolved_slot,
            &loaded.metadata,
            thumbnail.as_ref(),
            loaded.app_state.as_ref(),
        );
        for diagnostic in &result.diagnostics {
            runtime.vm.diagnostics.push(diagnostic.clone());
        }
        if result.blocked {
            runtime.vm.emit(
                "original_save_overwrite_blocked",
                Map::from_iter([
                    ("family".to_string(), json!(resolved_family.as_str())),
                    ("slot".to_string(), json!(resolved_slot)),
                    (
                        "reason".to_string(),
                        json!(result.message.clone().unwrap_or_default()),
                    ),
                    ("banner_source".to_string(), json!(result.banner_source)),
                ]),
            );
        }
        if result.action != "skipped_unsupported_profile" {
            let mut event_data = result
                .summary
                .as_object()
                .cloned()
                .unwrap_or_default();
            event_data.insert("action".into(), json!(result.action));
            event_data.insert("event_action".into(), json!(result.action));
            if let Some(message) = &result.message {
                event_data.insert("message".into(), json!(message));
                event_data.insert("reason".into(), json!(message));
            }
            runtime.vm.emit("original_save_export", event_data);
        }
        let mut value = result.to_json();
        if let Some(obj) = value.as_object_mut() {
            obj.insert(
                "events".into(),
                json!(runtime
                    .events()
                    .iter()
                    .map(crate::vm::Event::to_json)
                    .collect::<Vec<_>>()),
            );
        }
        Ok((value, result.exported))
    })();
    match operation {
        Ok((value, exported)) => {
            if json_output {
                print_json(&value)?;
            } else if exported {
                println!(
                    "exported native slot -> {} (dat={} bmp={} banner={} mtime_applied={})",
                    out_dir.display(),
                    value["dat_filename"].as_str().unwrap_or("?"),
                    value["bmp_filename"].as_str().unwrap_or("none"),
                    value["banner_source"].as_str().unwrap_or("?"),
                    value["mtime_applied"].as_bool().unwrap_or(false)
                );
            } else {
                eprintln!(
                    "export failed/blocked: {}",
                    value["message"].as_str().unwrap_or("unknown reason")
                );
            }
            Ok(if exported { 0 } else { 1 })
        }
        Err(exc) => {
            if json_output {
                print_json(&json!({
                    "action": "failed",
                    "exported": false,
                    "error": exc.to_string(),
                }))?;
            } else {
                eprintln!("error: {exc}");
            }
            Ok(1)
        }
    }
}

fn save_command(args: &[String]) -> Result<i32> {
    if args.is_empty() || args[0] == "--help" || args[0] == "-h" {
        println!(
            "usage: kaguya-native save <inspect|dir|import|export> ...\n\n\
             inspect FILE   decode original build-D save%04d_%02d.dat / qsaveNN.dat / asaveNN.dat\n\
             dir DIR        enumerate/decode original build-D saves in a Save directory\n\
             import GAMEDIR SRC_DAT --save-dir DIR --family F --slot N [--overwrite]\n\
             export GAMEDIR SRC_NATIVE_JSON --out-dir DIR [--family F --slot N] [--overwrite-original]\n\n\
             options:\n\
             \x20 --banner-hex HEX    expected 32-byte engine banner (hex)\n\
             \x20 --banner-file PATH  expected 32-byte engine banner raw file\n\
             \x20 --merged | --include-native  add merged native+original inventory/precedence diagnostics\n\
             \x20 --json              machine-readable JSON output\n\
             \x20 --output PATH       write inspect/dir JSON to PATH"
        );
        return Ok(if args.is_empty() { 2 } else { 0 });
    }
    let subcommand = args[0].as_str();
    if subcommand == "import" {
        return save_import_command(&args[1..]);
    }
    if subcommand == "export" {
        return save_export_command(&args[1..]);
    }
    if !matches!(subcommand, "inspect" | "dir") {
        return Err(KaguyaError::Value(format!(
            "unknown save subcommand {subcommand:?}; expected inspect, dir, import or export"
        )));
    }
    let mut json_output = false;
    let mut banner_hex: Option<String> = None;
    let mut banner_file: Option<String> = None;
    let mut output: Option<String> = None;
    let mut merged = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 1usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--merged" | "--include-native" => merged = true,
            "--banner-hex" => banner_hex = Some(require_value(args, &mut i, "--banner-hex")?),
            "--banner-file" => banner_file = Some(require_value(args, &mut i, "--banner-file")?),
            "--output" | "-o" => output = Some(require_value(args, &mut i, "--output")?),
            "--help" | "-h" => {
                println!(
                    "usage: kaguya-native save <inspect|dir> PATH [--banner-hex HEX|--banner-file PATH] [--merged|--include-native] [--json] [--output PATH]"
                );
                return Ok(0);
            }
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!("unknown save option {other:?}")));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 1 {
        return Err(KaguyaError::Value(format!(
            "save {subcommand} requires exactly one PATH argument"
        )));
    }
    let banner = parse_original_banner_options(
        banner_hex.as_deref(),
        banner_file.as_deref(),
    )?;
    let result = match subcommand {
        "inspect" => {
            let path = Path::new(&positional[0]);
            let filename = path
                .file_name()
                .and_then(|name| name.to_str())
                .ok_or_else(|| KaguyaError::Value("save path has no filename".into()))?;
            let location = parse_original_slot_filename(filename).ok_or_else(|| {
                KaguyaError::Value(format!(
                    "filename {filename:?} is not an original build-D save name"
                ))
            })?;
            let entry = read_original_save_entry(
                path,
                filename,
                location,
                banner.as_ref().map(|b| b.as_slice()),
            )?;
            let mut value = entry.to_json();
            if merged {
                let family = location.family;
                let slot = location.logical_slot;
                let native_filename = family.filename(slot);
                let native_path = path
                    .parent()
                    .map(|parent| parent.join(&native_filename));
                let native_present = native_path
                    .as_ref()
                    .map(|p| p.is_file())
                    .unwrap_or(false);
                if let Some(obj) = value.as_object_mut() {
                    obj.insert(
                        "native_slot".into(),
                        json!({
                            "filename": native_filename,
                            "present": native_present,
                            "precedence": if native_present { "native" } else { "original" },
                        }),
                    );
                }
            }
            value
        }
        "dir" => {
            let dir = Path::new(&positional[0]);
            let store = SaveStore::new(dir, Some(dir));
            let inspection = store.list_original_saves(banner.as_ref().map(|b| b.as_slice()));
            let mut value = inspection.to_json();
            if merged {
                let mut merged_slots: Vec<Value> = Vec::new();
                let mut precedence_diagnostics: Vec<Diagnostic> = Vec::new();
                for family in [SlotFamily::Normal, SlotFamily::Quick, SlotFamily::Auto] {
                    let (entries, diagnostics) =
                        store.list_merged_slots_for_family_v58(family, "is_new");
                    precedence_diagnostics.extend(diagnostics);
                    for entry in entries.into_iter().filter(|entry| entry.exists) {
                        let mut entry_json = entry.to_json();
                        if let Some(obj) = entry_json.as_object_mut() {
                            obj.insert("family".into(), json!(family.as_str()));
                        }
                        merged_slots.push(entry_json);
                    }
                }
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("merged_slots".into(), json!(merged_slots));
                    obj.insert(
                        "precedence_diagnostics".into(),
                        diagnostics_to_json(&precedence_diagnostics),
                    );
                }
            }
            value
        }
        _ => unreachable!(),
    };
    let text = serde_json::to_string_pretty(&result)
        .map_err(|e| KaguyaError::Value(format!("JSON serialization error: {e}")))?;
    if let Some(out) = &output {
        fs::write(out, &text)?;
    }
    if json_output || output.is_none() {
        if json_output {
            println!("{text}");
        } else {
            match subcommand {
                "inspect" => {
                    let dat = &result["dat"];
                    println!(
                        "file={} family={} logical_slot={} title={:?} comment={:?} seed=0x{:04X} script_index={} save_point_index={} variables={} command_ids={} timestamp={} thumbnail={}",
                        result["filename"].as_str().unwrap_or("?"),
                        result["family"].as_str().unwrap_or("?"),
                        result["logical_slot"],
                        dat["title"].as_str().unwrap_or(""),
                        dat["comment"].as_str().unwrap_or(""),
                        dat["seed"].as_u64().unwrap_or(0),
                        dat["script_index"],
                        dat["save_point_index"],
                        dat["variable_count"],
                        dat["command_count"],
                        result["timestamp_from_file_mtime"].as_str().unwrap_or("?"),
                        if result["thumbnail"].is_null() { "absent/invalid" } else { "ok" }
                    );
                }
                "dir" => {
                    println!(
                        "entries={} errors={} diagnostics={}",
                        result["entries"].as_array().map(|a| a.len()).unwrap_or(0),
                        result["errors"].as_array().map(|a| a.len()).unwrap_or(0),
                        result["diagnostics"].as_array().map(|a| a.len()).unwrap_or(0)
                    );
                    if let Some(entries) = result["entries"].as_array() {
                        for entry in entries {
                            println!(
                                "  {} {:?} logical={} script={} save_point={} vars={} ids={} thumb={} title={:?}",
                                entry["filename"].as_str().unwrap_or("?"),
                                entry["family"].as_str().unwrap_or("?"),
                                entry["logical_slot"],
                                entry["dat"]["script_index"],
                                entry["dat"]["save_point_index"],
                                entry["dat"]["variable_count"],
                                entry["dat"]["command_count"],
                                if entry["thumbnail"].is_null() { "absent/invalid" } else { "ok" },
                                entry["dat"]["title"].as_str().unwrap_or("")
                            );
                        }
                    }
                }
                _ => {}
            }
        }
    }
    Ok(0)
}

/// Where a game that cannot start tells the player so.
struct StartupFailureBox {
    real_window: bool,
    sdl_library: Option<String>,
    log_dir: PathBuf,
}

impl StartupFailureBox {
    fn show(&self, title: &str, error: &str) {
        let id = MessageId::Startup;
        crate::app::append_log_line(
            &self.log_dir,
            &format!("message={} screen=none then=close error={error:?}", id.id()),
        );
        if !self.real_window {
            return;
        }
        if let Ok(library) = SDL3::load(self.sdl_library.as_deref()) {
            let _ = Sdl::new(library).show_message_box(title, id.text());
        }
    }
}

fn play_command(args: &[String]) -> Result<i32> {
    let mut script_spec: Option<String> = None;
    let mut startup_mode = "new".to_string();
    let mut startup_explicit = false;
    let mut replay: Option<String> = None;
    let mut replay_script: Option<i32> = None;
    let mut replay_offset: Option<i32> = None;
    let mut build_profile: Option<String> = None;
    let mut variable_layout: Option<String> = None;
    let mut encoding = crate::message::DEFAULT_MESSAGE_ENCODING.to_string();
    let mut encoding_errors = "replace".to_string();
    let mut seed: u64 = 0;
    let mut text_delay: i32 = 0;
    let mut stub_frames: i32 = 1;
    let mut variable_count: Option<usize> = None;
    let mut menu_selected_index: i32 = 0;
    let mut window_size: Option<(i32, i32)> = None;
    let mut fullscreen = false;
    let mut title = "Kaguya Native".to_string();
    let mut backend = "auto".to_string();
    let mut sdl_library: Option<String> = None;
    let mut frames: Option<u64> = None;
    let mut no_overlay = false;
    let mut no_audio = false;
    let mut volume: f32 = 1.0;
    let mut volume_set = false;
    let mut font_path: Option<String> = None;
    let mut font_path_set = false;
    let mut no_font = false;
    let mut font_size: i32 = 12;
    let mut font_size_set = false;
    let mut save_dir: Option<String> = None;
    let mut config_path: Option<String> = None;
    let mut no_config = false;
    let mut auto_mode = false;
    let mut skip_mode = false;
    let mut auto_delay: Option<i32> = None;
    let mut skip_delay: Option<i32> = None;
    let mut animation_fps: Option<f64> = None;
    let mut click_overrides: Vec<(ClickAction, u8)> = Vec::new();
    let mut state_save: Option<String> = None;
    let mut state_load: Option<String> = None;
    let mut preview_controller_status: Option<i32> = None;
    let mut selection_pack_path: Option<String> = None;
    let mut title_pack_path: Option<String> = None;
    let mut ui_pack_path: Option<String> = None;
    let mut ui_label_overlay: Option<crate::ui_labels::UiLabelOverlayMode> = None;
    let mut ui_labels_path: Option<String> = None;
    let mut original_banner_hex: Option<String> = None;
    let mut original_banner_file: Option<String> = None;
    let mut original_save_export = true;
    let mut original_save_export_explicit = false;
    let mut original_save_delete = false;
    let mut original_save_delete_explicit = false;
    let mut verbose = false;
    let mut json_output = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--verbose" => verbose = true,
            "--fullscreen" => fullscreen = true,
            "--no-overlay" => no_overlay = true,
            "--no-audio" => no_audio = true,
            "--no-font" => no_font = true,
            "--help" | "-h" => {
                print_play_help();
                return Ok(0);
            }
            "--script" => script_spec = Some(require_value(args, &mut i, "--script")?),
            "--startup" => {
                let value = require_value(args, &mut i, "--startup")?;
                if value != "new" && value != "load" {
                    return Err(KaguyaError::Value(format!(
                        "invalid --startup value {value:?}; expected new or load"
                    )));
                }
                startup_mode = value;
                startup_explicit = true;
            }
            "--replay" => replay = Some(require_value(args, &mut i, "--replay")?),
            "--replay-script" => {
                let value = require_value(args, &mut i, "--replay-script")?;
                replay_script = Some(value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --replay-script value {value:?}: {e}"))
                })?);
            }
            "--replay-position" => {
                let value = require_value(args, &mut i, "--replay-position")?;
                replay_offset = Some(value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --replay-position value {value:?}: {e}"))
                })?);
            }
            "--build-profile" => {
                let value = require_value(args, &mut i, "--build-profile")?.to_uppercase();
                if !matches!(value.as_str(), "A" | "B" | "C" | "D") {
                    return Err(KaguyaError::Value(format!(
                        "invalid --build-profile value {value:?}; expected A, B, C or D"
                    )));
                }
                build_profile = Some(value);
            }
            "--variable-layout" => {
                let value = require_value(args, &mut i, "--variable-layout")?;
                if !matches!(value.as_str(), "old_a" | "old_b" | "new_cd") {
                    return Err(KaguyaError::Value(format!(
                        "invalid --variable-layout value {value:?}; expected old_a, old_b or new_cd"
                    )));
                }
                variable_layout = Some(value);
            }
            "--encoding" | "--message-encoding" => {
                encoding = require_value(args, &mut i, "--encoding")?
            }
            "--encoding-errors" | "--errors" => {
                encoding_errors = require_value(args, &mut i, "--encoding-errors")?
            }
            "--seed" => {
                let value = require_value(args, &mut i, "--seed")?;
                seed = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --seed value {value:?}: {e}"))
                })?;
            }
            "--text-delay" => {
                let value = require_value(args, &mut i, "--text-delay")?;
                text_delay = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --text-delay value {value:?}: {e}"))
                })?;
            }
            "--stub-frames" => {
                let value = require_value(args, &mut i, "--stub-frames")?;
                stub_frames = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --stub-frames value {value:?}: {e}"))
                })?;
            }
            "--variable-count" => {
                let value = require_value(args, &mut i, "--variable-count")?;
                let parsed: i64 = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --variable-count value {value:?}: {e}"))
                })?;
                if parsed <= 0 || parsed as usize > crate::variables::MAX_VARIABLE_COUNT {
                    return Err(KaguyaError::Value(format!(
                        "invalid variable array size: {parsed} (allowed 1..{})",
                        crate::variables::MAX_VARIABLE_COUNT
                    )));
                }
                variable_count = Some(parsed as usize);
            }
            "--menu-selected-index" => {
                let value = require_value(args, &mut i, "--menu-selected-index")?;
                menu_selected_index = value.parse().map_err(|e| {
                    KaguyaError::Value(format!(
                        "invalid --menu-selected-index value {value:?}: {e}"
                    ))
                })?;
            }
            "--window-size" => {
                let value = require_value(args, &mut i, "--window-size")?;
                window_size = Some(parse_window_size(&value)?);
            }
            "--title" => title = require_value(args, &mut i, "--title")?,
            "--backend" => {
                let value = require_value(args, &mut i, "--backend")?;
                if value != "auto" && value != "synthetic" {
                    return Err(KaguyaError::Value(format!(
                        "invalid --backend value {value:?}; expected auto or synthetic"
                    )));
                }
                backend = value;
            }
            "--sdl-library" => sdl_library = Some(require_value(args, &mut i, "--sdl-library")?),
            "--frames" => {
                let value = require_value(args, &mut i, "--frames")?;
                let parsed: i64 = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --frames value {value:?}: {e}"))
                })?;
                if parsed <= 0 {
                    return Err(KaguyaError::Value("--frames must be positive".into()));
                }
                frames = Some(parsed as u64);
            }
            "--volume" => {
                let value = require_value(args, &mut i, "--volume")?;
                volume = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --volume value {value:?}: {e}"))
                })?;
                if !(0.0..=1.0).contains(&volume) {
                    return Err(KaguyaError::Value(
                        "--volume must be between 0.0 and 1.0".into(),
                    ));
                }
                volume_set = true;
            }
            "--font" => {
                font_path = Some(require_value(args, &mut i, "--font")?);
                font_path_set = true;
            }
            "--font-size" => {
                let value = require_value(args, &mut i, "--font-size")?;
                font_size = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --font-size value {value:?}: {e}"))
                })?;
                if font_size <= 0 {
                    return Err(KaguyaError::Value("--font-size must be positive".into()));
                }
                font_size_set = true;
            }
            "--save-dir" => save_dir = Some(require_value(args, &mut i, "--save-dir")?),
            "--config" => config_path = Some(require_value(args, &mut i, "--config")?),
            "--no-config" => no_config = true,
            "--original-banner-hex" => {
                original_banner_hex =
                    Some(require_value(args, &mut i, "--original-banner-hex")?)
            }
            "--original-banner-file" => {
                original_banner_file =
                    Some(require_value(args, &mut i, "--original-banner-file")?)
            }
            "--no-original-save-export" => {
                original_save_export = false;
                original_save_export_explicit = true;
            }
            "--original-save-export" => {
                original_save_export = true;
                original_save_export_explicit = true;
            }
            "--original-delete" => {
                original_save_delete = true;
                original_save_delete_explicit = true;
            }
            "--no-original-delete" => {
                original_save_delete = false;
                original_save_delete_explicit = true;
            }
            "--auto" => auto_mode = true,
            "--skip" => skip_mode = true,
            "--auto-delay" => {
                let value = require_value(args, &mut i, "--auto-delay")?;
                let parsed: i32 = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --auto-delay value {value:?}: {e}"))
                })?;
                if parsed < 0 {
                    return Err(KaguyaError::Value(
                        "--auto-delay must be non-negative".into(),
                    ));
                }
                auto_delay = Some(parsed);
            }
            "--skip-delay" => {
                let value = require_value(args, &mut i, "--skip-delay")?;
                let parsed: i32 = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --skip-delay value {value:?}: {e}"))
                })?;
                if parsed < 0 {
                    return Err(KaguyaError::Value(
                        "--skip-delay must be non-negative".into(),
                    ));
                }
                skip_delay = Some(parsed);
            }
            "--animation-fps" => {
                let value = require_value(args, &mut i, "--animation-fps")?;
                let parsed: f64 = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --animation-fps value {value:?}: {e}"))
                })?;
                if !parsed.is_finite() || parsed <= 0.0 {
                    return Err(KaguyaError::Value(
                        "--animation-fps must be positive".into(),
                    ));
                }
                animation_fps = Some(parsed);
            }
            "--mouse-click" => {
                let value = require_value(args, &mut i, "--mouse-click")?;
                click_overrides.push(parse_mouse_click(&value)?);
            }
            "--preview-controller-status" => {
                let value = require_value(args, &mut i, "--preview-controller-status")?;
                preview_controller_status = Some(parse_preview_controller_status(&value)?);
            }
            "--selection-pack" => {
                selection_pack_path = Some(require_value(args, &mut i, "--selection-pack")?);
            }
            "--title-pack" => {
                title_pack_path = Some(require_value(args, &mut i, "--title-pack")?);
            }
            "--ui-pack" => {
                ui_pack_path = Some(require_value(args, &mut i, "--ui-pack")?);
            }
            "--ui-label-overlay" => {
                let value = require_value(args, &mut i, "--ui-label-overlay")?;
                let mode = crate::ui_labels::UiLabelOverlayMode::parse(&value).ok_or_else(|| {
                    KaguyaError::Value(format!(
                        "invalid --ui-label-overlay value {value:?}; expected off|overrides|on|auto"
                    ))
                })?;
                ui_label_overlay = Some(mode);
            }
            "--ui-labels" => {
                let value = require_value(args, &mut i, "--ui-labels")?;
                if value.trim().is_empty() {
                    return Err(KaguyaError::Value(
                        "--ui-labels requires a non-empty path".into(),
                    ));
                }
                ui_labels_path = Some(value);
            }
            "--state-save" | "--save-state" => {
                state_save = Some(require_value(args, &mut i, "--state-save")?)
            }
            "--state-load" | "--load-state" => {
                state_load = Some(require_value(args, &mut i, "--state-load")?)
            }
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!("unknown play option {other:?}")));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 1 {
        return Err(KaguyaError::Value(
            "play requires exactly one GAMEDIR argument".into(),
        ));
    }
    let game_dir = &positional[0];
    if let Some(save) = &state_save {
        if let Some(parent) = Path::new(save).parent() {
            if !parent.as_os_str().is_empty() && !parent.exists() {
                return Err(KaguyaError::Value(format!(
                    "state save directory does not exist: {}",
                    parent.display()
                )));
            }
        }
    }
    let (replay_script_opt, replay_offset_opt) =
        parse_replay_args(replay.as_deref(), replay_script, replay_offset)?;
    let error_policy = EncodingErrorPolicy::parse(&encoding_errors)
        .map_err(|exc| KaguyaError::Value(exc.to_string()))?;
    let text_config = TextDecodeConfig::new(encoding.clone(), error_policy)
        .map_err(|exc| KaguyaError::Value(exc.to_string()))?;
    let effective_animation_fps = animation_fps.unwrap_or(12.0);
    let runtime_options = RuntimeOptions {
        menu_inputs: Vec::new(),
        auto_menu_choice: None,
        text_delay_frames: text_delay,
        stub_status_frames: stub_frames,
        rng_seed: seed,
        variable_count,
        variable_layout: variable_layout.clone(),
        menu_selected_index,
        animation_fps: effective_animation_fps,
        message_encoding: text_config.encoding.clone(),
        encoding_error_policy: text_config.error_policy,
        options_bitmask: crate::audio::DEFAULT_OPTIONS_BITMASK,
        voice_repeat: false,
    };
    let startup = StartupOptions {
        script_spec: script_spec.clone(),
        startup_mode: startup_mode.clone(),
        replay_script: replay_script_opt,
        replay_offset: replay_offset_opt,
        build_profile: build_profile.clone(),
        variable_layout: variable_layout.clone(),
    };
    // Nothing but the title screen is asked for, so it can open even when the
    // start script cannot be loaded; New Game then says so.
    let title_only = !startup_explicit
        && script_spec.is_none()
        && replay.is_none()
        && replay_script_opt.is_none()
        && replay_offset_opt.is_none()
        && preview_controller_status.is_none();
    let load_game = || {
        Game::load_with_text_options(
            game_dir,
            variable_layout.as_deref(),
            build_profile.as_deref(),
            &text_config,
        )
    };
    let runtime = if let Some(load_path) = &state_load {
        load_game().and_then(|game| {
            let mut runtime = HeadlessRuntime::new(game, runtime_options)?;
            runtime.load_state(load_path)?;
            Ok(runtime)
        })
    } else {
        HeadlessRuntime::from_game_dir(game_dir, startup, runtime_options.clone()).or_else(
            |error| {
                if !title_only {
                    return Err(error);
                }
                eprintln!("[play] start script unavailable: {error}");
                HeadlessRuntime::new(load_game()?, runtime_options)
            },
        )
    };
    let failure_box = StartupFailureBox {
        real_window: backend != "synthetic",
        sdl_library: sdl_library.clone(),
        log_dir: save_dir
            .clone()
            .map(PathBuf::from)
            .unwrap_or_else(|| SaveStore::new(Path::new(game_dir), None).save_dir),
    };
    let runtime = runtime.inspect_err(|error| failure_box.show(&title, &error.to_string()))?;

    let mut runtime = runtime;
    for (action, button) in &click_overrides {
        runtime.click_assignments.set(*action, *button);
    }
    let runtime = runtime;
    let sdl = if backend == "synthetic" {
        let size = window_size.unwrap_or_else(|| {
            runtime.game().params.screen_size()
        });
        Sdl::new(SyntheticSDL3::new(size))
    } else {
        let library =
            SDL3::load(sdl_library.as_deref()).map_err(|e| KaguyaError::Value(e.to_string()))?;
        Sdl::new(library)
    };
    let mut explicit_config_fields = Vec::new();
    if no_audio {
        explicit_config_fields.push("audio".to_string());
    }
    if volume_set {
        explicit_config_fields.push("volume".to_string());
    }
    if no_font || font_path_set {
        explicit_config_fields.push("font".to_string());
    }
    if font_path_set {
        explicit_config_fields.push("font_path".to_string());
    }
    if font_size_set {
        explicit_config_fields.push("font_size".to_string());
    }
    if no_overlay {
        explicit_config_fields.push("overlay".to_string());
    }
    if auto_delay.is_some() {
        explicit_config_fields.push("auto_delay".to_string());
    }
    if skip_delay.is_some() {
        explicit_config_fields.push("skip_delay".to_string());
    }
    if animation_fps.is_some() {
        explicit_config_fields.push("animation_fps".to_string());
    }
    if ui_label_overlay.is_some() {
        explicit_config_fields.push("ui_label_overlay".to_string());
    }
    if ui_labels_path.is_some() {
        explicit_config_fields.push("ui_labels".to_string());
    }
    if original_save_export_explicit {
        explicit_config_fields.push("original_save_export".to_string());
    }
    if original_save_delete_explicit {
        explicit_config_fields.push("original_save_delete".to_string());
    }
    let mut original_banner_source: Option<String> = if original_banner_hex
        .is_some()
        || original_banner_file.is_some()
    {
        Some("cli".to_string())
    } else {
        None
    };
    if original_banner_hex.is_none() && original_banner_file.is_none() {
        if let Ok(env_banner) = std::env::var("KAGUYA_ORIGINAL_SAVE_BANNER_HEX") {
            if !env_banner.trim().is_empty() {
                original_banner_hex = Some(env_banner);
                original_banner_source = Some("env".to_string());
            }
        }
    }
    let original_save_banner = parse_original_banner_options(
        original_banner_hex.as_deref(),
        original_banner_file.as_deref(),
    )?;
    let show_title_menu = !startup_explicit
        && script_spec.is_none()
        && replay.is_none()
        && replay_script.is_none()
        && replay_offset.is_none()
        && state_load.is_none()
        && preview_controller_status.is_none();
    let selection_pack = match selection_pack_path.as_deref() {
        Some(path) => Some(
            crate::selection::SelectionPack::load_file(path)
                .map_err(KaguyaError::Value)?,
        ),
        None => None,
    };
    let title_pack = match title_pack_path.as_deref() {
        Some(path) => Some(
            crate::title::TitlePack::load_file(path).map_err(KaguyaError::Value)?,
        ),
        None => None,
    };
    let ui_pack = match ui_pack_path.as_deref() {
        Some(path) => Some(
            crate::ui_pack::UiPack::load_file(path).map_err(KaguyaError::Value)?,
        ),
        None => None,
    };
    let options = PlayOptions {
        title,
        window_size,
        fullscreen,
        overlay: !no_overlay,
        max_frames: frames,
        state_save: state_save.clone(),
        audio: !no_audio,
        volume,
        font: !no_font,
        font_path,
        font_size,
        save_dir,
        config_path,
        config_enabled: !no_config,
        auto_mode,
        skip_mode,
        auto_delay_frames: auto_delay.unwrap_or(-1),
        skip_delay_frames: skip_delay.unwrap_or(0),
        animation_fps: effective_animation_fps,
        explicit_config_fields,
        show_title_menu,
        original_save_banner,
        original_save_export,
        original_save_delete,
        original_save_banner_source: original_banner_source,
        selection_pack,
        selection_pack_path,
        title_pack,
        title_pack_path,
        ui_pack,
        ui_pack_path,
        ui_label_overlay,
        ui_labels_path,
        ..PlayOptions::default()
    };
    let title = options.title.clone();
    let mut app = InteractiveApp::new(runtime, sdl, options).map_err(|error| {
        failure_box.show(&title, &error);
        KaguyaError::Value(error)
    })?;
    app = app.with_log_to_stderr(verbose);
    if let Some(status) = preview_controller_status {
        app.preview_controller_status(status)
            .map_err(KaguyaError::Value)?;
    }
    let result = app.run();
    if json_output {
        let output = json!({
            "run": result.as_json(),
            "state": app.runtime.state_summary(),
            "logs": app.logs,
            "diagnostics": diagnostics_to_json(app.runtime.diagnostics()),
            "events": app.runtime.events().iter().map(crate::vm::Event::to_json).collect::<Vec<_>>(),
            "save_dir": app.save_store.save_dir.to_string_lossy(),
            "config_path": app.config_path.to_string_lossy(),
            "config_enabled": app.config_enabled,
            "original_slots": app
                .save_store
                .list_original_saves(None)
                .to_json(),
            "original_save_export": app.save_store.original_save_export,
            "original_save_delete": app.save_store.original_save_delete,
            "original_banner_source": app.original_banner_source,
            "original_banner_available": app.original_banner_available,
            "original_export": {
                "enabled": app.save_store.original_save_export,
                "delete_enabled": app.save_store.original_save_delete,
                "banner_source": app.original_banner_source,
                "banner_available": app.original_banner_available,
                "overwrite_default": app.save_store.original_save_overwrite,
            },
            "slots": if app.save_load_uses_v58() {
                    app.save_store.list_slots()
                } else {
                    app.save_store
                        .list_slots_for_family_v57(crate::persistence::SlotFamily::Normal)
                }
                .into_iter()
                .filter(|entry| entry.exists)
                .map(|entry| json!({
                    "slot": entry.slot,
                    "error": entry.error,
                    "metadata": entry.metadata.map(|meta| meta.to_json()),
                }))
                .collect::<Vec<_>>(),
            "system": {
                "auto_mode": app.auto_mode,
                "skip_mode": app.skip_mode,
                "backlog_entries": app.backlog.len(),
                "read_signatures": app.read_signatures.len(),
                "animation_fps": app.animation_fps,
                "audio": app.options.audio,
                "volume": app.options.volume,
                "font": app.options.font,
                "font_size": app.options.font_size,
                "overlay": app.options.overlay,
                "auto_delay_frames": (app.auto_delay_frames >= 0).then_some(app.auto_delay_frames),
                "skip_delay_frames": app.skip_delay_frames,
                "title_menu_active": app.title_menu_active,
                "title_menu_selected": app.title_menu_selected,
                "title_menu_options": app.title_menu_options,
                "title_menu_message": app.title_menu_message,
                "title_screen_mode": app
                    .title_screen
                    .as_ref()
                    .map(|screen| screen.mode.as_str())
                    .unwrap_or("plain_placeholder"),
                "title_pack_path": app.title_pack_path,
                "ui_label_overlay_mode": app.ui_label_overlay.mode.as_str(),
                "ui_label_overlay_effective_mode": app.ui_label_overlay.effective_mode.as_str(),
                "ui_label_overlay_built_in_defaults": app.ui_label_overlay.built_in_defaults,
                "ui_labels_path": app.ui_label_overlay.labels_file.clone(),
                "ui_label_overlay_title_labels": app.ui_label_overlay.title_labels.clone(),
                "ui_label_overlay_name_dialog_labels": app.ui_label_overlay.name_dialog_labels.clone(),
                "ui_label_overlay_save_load_labels": app.ui_label_overlay.save_load_labels.clone(),
                "title_screen": app.title_screen.as_ref().map(|screen| json!({
                    "mode": screen.mode.as_str(),
                    "background": screen.assets.background.as_ref().map(|a| a.label().to_string()),
                    "family_prefix": screen.assets.family_prefix,
                    "name_family_prefix": screen.name_assets.family_prefix,
                    "buttons": screen.assets.buttons.iter().map(|(role, button)| json!({
                        "role": role,
                        "id": button.id,
                        "rect": [button.rect.x, button.rect.y, button.rect.width, button.rect.height],
                        "states": {
                            "off": button.states.off.as_ref().map(|a| a.label().to_string()),
                            "lock": button.states.lock.as_ref().map(|a| a.label().to_string()),
                            "target": button.states.target.as_ref().map(|a| a.label().to_string()),
                            "click": button.states.click.as_ref().map(|a| a.label().to_string()),
                        }
                    })).collect::<Vec<_>>(),
                })),
                "title_hits": app.last_title_hits.len(),
                "name_dialog_active": app.name_dialog.is_some(),
                "name_dialog_hits": app.last_name_dialog_hits.len(),
                "name_dialog": app.name_dialog.as_ref().map(|dialog| json!({
                    "mask": dialog.mask,
                    "family_enabled": dialog.family_enabled,
                    "given_enabled": dialog.given_enabled,
                    "active_field": dialog.active_field,
                    "family_text": dialog.family_text,
                    "given_text": dialog.given_text,
                    "family_limit": dialog.limits[0],
                    "given_limit": dialog.limits[1],
                    "radio_value": dialog.radio_value(),
                    "result": dialog.result,
                    "latched_key": dialog.latched_key,
                    "controls_destroyed": dialog.controls_destroyed,
                    "context_flag": dialog.context_flag,
                })),
                "given_name": app.player_profile.given_name,
                "family_name": app.player_profile.family_name,
                "name_registration_skip": app.player_profile.name_registration_skip,
                "preview_controller_status": preview_controller_status,
                "controller_screen_active": app.controller_screen_active,
                "controller_screen_status": app.controller_screen_status,
                "controller_screen_kind": app.controller_screen_kind.map(|kind| kind.as_str()),
                "selection_active": app.selection_active(),
                "selection_preview": app.selection_preview,
                "selection_hits": app.last_selection_hits.len(),
                "selection_advisory": app
                    .runtime
                    .selection_advisory
                    .clone()
                    .unwrap_or(Value::Null),
                "message_window_erased": app.message_window_erased,
                "save_load_screen": app.save_load_state.to_json(),
                "save_load_tab": app.save_load_tab.as_str(),
                "save_load_page": app.save_load_page.page(),
                "save_load_error_prompt": app.save_load_error_prompt,
                "ui_pack_path": app.ui_pack_path,
                "save_load_stylized": app.save_load_stylized(),
                "save_load_screen_ready": app.save_load_screen.is_some(),
                "save_load_hits": app.last_save_load_hits.len(),
                "save_load_popup_open": app.save_load_popup.is_some(),
                "save_load_from_title": app.save_load_from_title,
                "save_load_assets": app.save_load_screen.as_ref().map(|screen| json!({
                    "resolved": screen.assets.assets.len(),
                    "load_prefix": screen.assets.load_prefix,
                    "load_prefix_disabled": screen.assets.load_prefix_disabled,
                    "override_roles": screen.assets.override_roles.len(),
                    "discovered_roles": screen.assets.discovered_roles.len(),
                    "unresolved_roles": screen.assets.unresolved_roles,
                    "ambiguous_roles": screen.assets.ambiguous_roles,
                })),
                "backlog_modal_active": app.runtime.backlog_modal.active,
                "backlog_modal_state": app.runtime.backlog_modal.state,
                "backlog_composition": {
                    "whole_set_call": app.backlog_composition.whole_set_call,
                    "range_start": app.backlog_composition.range_start,
                    "range_end": app.backlog_composition.range_end,
                    "scroll_offset": app.backlog_composition.scroll_offset,
                },
                "title_scene_state": app.runtime.title_screen.state,
                "map_scene_state": app.runtime.map_screen_state.state,
                "click_preset": app.runtime.click_assignments.preset,
                "click_marker": app.runtime.click_assignments.preset_marker,
                "command_strip_active": app.command_strip_active,
                "command_strip_hovered": app.command_strip.hovered_slot,
                "command_strip_active_slot": app.command_strip.active_slot,
            },
        });
        print_json(&output)?;
    } else {
        println!(
            "reason={} frames={} steps={} ticks={} elapsed={:.3}s avg_fps={:.2} script={:?} pc=0x{:X}",
            result.reason,
            result.frames,
            result.steps,
            result.ticks,
            result.elapsed,
            result.average_fps,
            result.script_name,
            result.pc.unwrap_or(0)
        );
        if let Some(error) = &result.error {
            println!("error: {error}");
        }
    }
    if let Some(error) = &result.error {
        eprintln!("error: {error}");
    }
    if result.reason == "error" || result.error.is_some() {
        Ok(1)
    } else {
        Ok(0)
    }
}

fn run_command(args: &[String]) -> Result<i32> {
    let mut script_spec: Option<String> = None;
    let mut startup_mode = "new".to_string();
    let mut replay: Option<String> = None;
    let mut replay_script: Option<i32> = None;
    let mut replay_offset: Option<i32> = None;
    let mut build_profile: Option<String> = None;
    let mut variable_layout: Option<String> = None;
    let mut encoding = crate::message::DEFAULT_MESSAGE_ENCODING.to_string();
    let mut encoding_errors = "replace".to_string();
    let mut steps: i64 = 100000;
    let mut time_limit: Option<f64> = None;
    let mut json_output = false;
    let mut frame_out: Option<String> = None;
    let mut choices_raw = String::new();
    let mut auto_choice: i32 = 0;
    let mut no_auto_choice = false;
    let mut seed: u64 = 0;
    let mut text_delay: i32 = 0;
    let mut stub_frames: i32 = 1;
    let mut variable_count: Option<usize> = None;
    let mut menu_selected_index: i32 = 0;
    let mut no_overlay = false;
    let mut save_state_path: Option<String> = None;
    let mut load_state_path: Option<String> = None;
    let mut preview_controller_status: Option<i32> = None;
    let mut save_dir: Option<String> = None;
    let mut original_banner_hex: Option<String> = None;
    let mut original_banner_file: Option<String> = None;
    let mut original_save_export = true;
    let mut original_save_delete = false;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0usize;
    while i < args.len() {
        match args[i].as_str() {
            "--json" => json_output = true,
            "--no-auto-choice" => no_auto_choice = true,
            "--no-overlay" => no_overlay = true,
            "--save-dir" => save_dir = Some(require_value(args, &mut i, "--save-dir")?),
            "--original-banner-hex" => {
                original_banner_hex =
                    Some(require_value(args, &mut i, "--original-banner-hex")?)
            }
            "--original-banner-file" => {
                original_banner_file =
                    Some(require_value(args, &mut i, "--original-banner-file")?)
            }
            "--original-save-export" => original_save_export = true,
            "--no-original-save-export" => original_save_export = false,
            "--original-delete" => original_save_delete = true,
            "--no-original-delete" => original_save_delete = false,
            "--preview-controller-status" => {
                let value = require_value(args, &mut i, "--preview-controller-status")?;
                preview_controller_status = Some(parse_preview_controller_status(&value)?);
            }
            "--help" | "-h" => {
                println!(
                    "usage: kaguya-native run GAMEDIR [--script INDEX|NAME|PATH]\n\
                     \x20       [--startup new|load] [--replay INDEX:POSITION]\n\
                     \x20       [--replay-script INDEX] [--replay-position POS]\n\
                     \x20       [--build-profile A|B|C|D] [--variable-layout old_a|old_b|new_cd]\n\
                     \x20       [--encoding NAME] [--encoding-errors strict|replace|ignore]\n\
                     \x20       [--steps N] [--time-limit SECONDS] [--choices 0,1]\n\
                     \x20       [--auto-choice N | --no-auto-choice] [--seed N]\n\
                     \x20       [--text-delay N] [--stub-frames N] [--variable-count N]\n\
                     \x20       [--menu-selected-index N] [--frame-out PNG] [--no-overlay]\n\
                     \x20       [--preview-controller-status N] [--save-state PATH] [--load-state PATH] [--json]\n\
                     \x20       [--save-dir PATH] [--original-banner-hex HEX | --original-banner-file PATH]\n\
                     \x20       [--original-save-export | --no-original-save-export] [--original-delete]\n\
                     \x20       N = 6, 8..13, 15 or 16 (debug preview event/diagnostic; status 16 respects build profile)"
                );
                return Ok(0);
            }
            "--script" => script_spec = Some(require_value(args, &mut i, "--script")?),
            "--startup" => {
                let value = require_value(args, &mut i, "--startup")?;
                if value != "new" && value != "load" {
                    return Err(KaguyaError::Value(format!(
                        "invalid --startup value {value:?}; expected new or load"
                    )));
                }
                startup_mode = value;
            }
            "--replay" => replay = Some(require_value(args, &mut i, "--replay")?),
            "--replay-script" => {
                let value = require_value(args, &mut i, "--replay-script")?;
                replay_script = Some(value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --replay-script value {value:?}: {e}"))
                })?);
            }
            "--replay-position" => {
                let value = require_value(args, &mut i, "--replay-position")?;
                replay_offset = Some(value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --replay-position value {value:?}: {e}"))
                })?);
            }
            "--build-profile" => {
                build_profile = Some(require_value(args, &mut i, "--build-profile")?.to_uppercase())
            }
            "--variable-layout" => {
                variable_layout = Some(require_value(args, &mut i, "--variable-layout")?)
            }
            "--encoding" | "--message-encoding" => {
                encoding = require_value(args, &mut i, "--encoding")?
            }
            "--encoding-errors" | "--errors" => {
                encoding_errors = require_value(args, &mut i, "--encoding-errors")?
            }
            "--steps" => {
                let value = require_value(args, &mut i, "--steps")?;
                steps = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --steps value {value:?}: {e}"))
                })?;
            }
            "--time-limit" => {
                let value = require_value(args, &mut i, "--time-limit")?;
                time_limit = Some(value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --time-limit value {value:?}: {e}"))
                })?);
            }
            "--frame-out" => frame_out = Some(require_value(args, &mut i, "--frame-out")?),
            "--choices" => choices_raw = require_value(args, &mut i, "--choices")?,
            "--auto-choice" => {
                let value = require_value(args, &mut i, "--auto-choice")?;
                auto_choice = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --auto-choice value {value:?}: {e}"))
                })?;
            }
            "--seed" => {
                let value = require_value(args, &mut i, "--seed")?;
                seed = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --seed value {value:?}: {e}"))
                })?;
            }
            "--text-delay" => {
                let value = require_value(args, &mut i, "--text-delay")?;
                text_delay = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --text-delay value {value:?}: {e}"))
                })?;
            }
            "--stub-frames" => {
                let value = require_value(args, &mut i, "--stub-frames")?;
                stub_frames = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --stub-frames value {value:?}: {e}"))
                })?;
            }
            "--variable-count" => {
                let value = require_value(args, &mut i, "--variable-count")?;
                let parsed: i64 = value.parse().map_err(|e| {
                    KaguyaError::Value(format!("invalid --variable-count value {value:?}: {e}"))
                })?;
                if parsed <= 0 || parsed as usize > crate::variables::MAX_VARIABLE_COUNT {
                    return Err(KaguyaError::Value(format!(
                        "invalid variable array size: {parsed} (allowed 1..{})",
                        crate::variables::MAX_VARIABLE_COUNT
                    )));
                }
                variable_count = Some(parsed as usize);
            }
            "--menu-selected-index" => {
                let value = require_value(args, &mut i, "--menu-selected-index")?;
                menu_selected_index = value.parse().map_err(|e| {
                    KaguyaError::Value(format!(
                        "invalid --menu-selected-index value {value:?}: {e}"
                    ))
                })?;
            }
            "--save-state" => save_state_path = Some(require_value(args, &mut i, "--save-state")?),
            "--load-state" => load_state_path = Some(require_value(args, &mut i, "--load-state")?),
            other if other.starts_with('-') => {
                return Err(KaguyaError::Value(format!("unknown run option {other:?}")));
            }
            other => positional.push(other.to_string()),
        }
        i += 1;
    }
    if positional.len() != 1 {
        return Err(KaguyaError::Value(
            "run requires exactly one GAMEDIR argument".into(),
        ));
    }
    if steps <= 0 {
        return Err(KaguyaError::Value("--steps must be positive".into()));
    }
    if let Some(limit) = time_limit {
        if !limit.is_finite() || limit < 0.0 {
            return Err(KaguyaError::Value(
                "--time-limit must be finite and non-negative".into(),
            ));
        }
    }
    let mut choices: Vec<i32> = Vec::new();
    for part in choices_raw.split(',') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        let value = parse_int_auto(part)
            .ok_or_else(|| KaguyaError::Value(format!("invalid --choices entry {part:?}")))?;
        choices.push(value as i32);
    }
    let auto_choice_opt = if no_auto_choice {
        None
    } else {
        Some(auto_choice)
    };
    let mut replay_script_opt = replay_script;
    let mut replay_offset_opt = replay_offset;
    if let Some(value) = replay {
        if let Some((left, right)) = value.split_once(':') {
            let left_i = parse_int_auto(left).ok_or_else(|| {
                KaguyaError::Value(format!(
                    "invalid --replay value {value:?}; expected INDEX:POSITION"
                ))
            })?;
            let right_i = parse_int_auto(right).ok_or_else(|| {
                KaguyaError::Value(format!(
                    "invalid --replay value {value:?}; expected INDEX:POSITION"
                ))
            })?;
            replay_script_opt = Some(left_i as i32);
            replay_offset_opt = Some(right_i as i32);
        } else {
            let left_i = parse_int_auto(&value).ok_or_else(|| {
                KaguyaError::Value(format!(
                    "invalid --replay value {value:?}; expected INDEX:POSITION"
                ))
            })?;
            replay_script_opt = Some(left_i as i32);
            replay_offset_opt = Some(0);
        }
    }
    if replay_script.is_some() && replay_offset_opt.is_none() {
        replay_offset_opt = Some(0);
    }
    if original_banner_hex.is_none() && original_banner_file.is_none() {
        if let Ok(env_banner) = std::env::var("KAGUYA_ORIGINAL_SAVE_BANNER_HEX") {
            if !env_banner.trim().is_empty() {
                original_banner_hex = Some(env_banner);
            }
        }
    }
    let original_save_banner = parse_original_banner_options(
        original_banner_hex.as_deref(),
        original_banner_file.as_deref(),
    )?;
    let error_policy = EncodingErrorPolicy::parse(&encoding_errors)
        .map_err(|exc| KaguyaError::Value(exc.to_string()))?;
    let text_config = TextDecodeConfig::new(encoding.clone(), error_policy)
        .map_err(|exc| KaguyaError::Value(exc.to_string()))?;
    let runtime_options = RuntimeOptions {
        menu_inputs: choices,
        auto_menu_choice: auto_choice_opt,
        text_delay_frames: text_delay,
        stub_status_frames: stub_frames,
        rng_seed: seed,
        variable_count,
        variable_layout: variable_layout.clone(),
        menu_selected_index,
        animation_fps: 12.0,
        message_encoding: text_config.encoding.clone(),
        encoding_error_policy: text_config.error_policy,
        options_bitmask: crate::audio::DEFAULT_OPTIONS_BITMASK,
        voice_repeat: false,
    };
    let startup = StartupOptions {
        script_spec: script_spec.clone(),
        startup_mode: startup_mode.clone(),
        replay_script: replay_script_opt,
        replay_offset: replay_offset_opt,
        build_profile: build_profile.clone(),
        variable_layout: variable_layout.clone(),
    };
    let game_dir = &positional[0];
    let mut runtime = if let Some(load_path) = &load_state_path {
        let game = Game::load_with_text_options(
            game_dir,
            variable_layout.as_deref(),
            build_profile.as_deref(),
            &text_config,
        )?;
        let mut runtime = HeadlessRuntime::new(game, runtime_options)?;
        runtime.load_state(load_path)?;
        runtime
    } else {
        HeadlessRuntime::from_game_dir(game_dir, startup, runtime_options)?
    };
    if let Some(status) = preview_controller_status {
        runtime.preview_controller_status(status)?;
    }
    let result = runtime.run(steps as u64, time_limit)?;
    let mut frame_info: Option<Value> = None;
    if let Some(frame_path) = &frame_out {
        let (frame, mut render_diags) = runtime.render_to_png(frame_path, !no_overlay)?;
        runtime.vm.diagnostics.append(&mut render_diags);
        frame_info = Some(json!({
            "path": frame_path,
            "width": frame.width,
            "height": frame.height,
            "overlay": !no_overlay,
            "diagnostics": diagnostics_to_json(&render_diags),
        }));
    }
    if let Some(save_path) = &save_state_path {
        runtime.save_state(save_path)?;
    }
    if json_output {
        let output = json!({
            "preview_controller_status": preview_controller_status,
            "run": result.as_json(),
            "state": runtime.state_summary(),
            "events": runtime.events().iter().map(crate::vm::Event::to_json).collect::<Vec<_>>(),
            "diagnostics": diagnostics_to_json(runtime.diagnostics()),
            "frame": frame_info,
            "save_dir": save_dir,
            "original_save_export": original_save_export,
            "original_save_delete": original_save_delete,
            "original_save_banner_available": original_save_banner.is_some(),
        });
        print_json(&output)?;
    } else {
        println!(
            "reason={} steps={} ticks={} time={:.3}s ended={} script={:?} pc=0x{:X}",
            result.reason,
            result.steps,
            result.ticks,
            result.time,
            result.ended,
            runtime.vm.script_name,
            runtime.vm.pc
        );
        if let Some(error) = &result.error {
            println!("error: {error}");
        }
        for event in runtime.events() {
            if event.kind != "diagnostic"
                || matches!(
                    event.data.get("level").and_then(Value::as_str),
                    Some("warning") | Some("error")
                )
            {
                println!("{}", format_event_line(event));
            }
        }
        if let Some(frame) = &frame_info {
            if let Some(diags) = frame.get("diagnostics").and_then(Value::as_array) {
                for diag in diags {
                    let code = diag.get("code").and_then(Value::as_str).unwrap_or("");
                    let message = diag.get("message").and_then(Value::as_str).unwrap_or("");
                    println!("  [info/{code}]: {message}");
                }
            }
            if let Some(path) = &frame_out {
                println!("wrote frame {path}");
            }
        }
        if let Some(path) = &save_state_path {
            println!("saved state {path}");
        }
    }
    if result.reason == "error" || result.error.is_some() {
        Ok(1)
    } else {
        Ok(0)
    }
}
