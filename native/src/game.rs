//! Game data directory loader, manifest-driven archive discovery and asset resolver.

use std::cell::RefCell;
use std::fs::{self, File};
use std::path::{Component, Path, PathBuf};
use std::rc::Rc;

use crate::alp::{Animation, Image, decode_image, parse_animation};
use crate::binary::{Diagnostic, KaguyaError, Result, info, warn};
use crate::cache::ByteCache;
use crate::link6::{Archive, ArchiveEntry, extract_entry, list_archive};
use crate::message::{
    MessageFile, SJIS_EXT_FILENAME, TextDecodeConfig, parse_message_file_with_text_config,
    parse_sjis_extension_table, validate_encoding_label,
};
use crate::params::{FileEntry, FileKind, ParamsFile, parse_params};
use crate::scr::{MAX_SCRIPT_BYTES, Script, parse_script_with_text_config_and_audio_counts};
use crate::screen_assets::entry_stem;
use crate::variables::{BUILD_TO_LAYOUT, VariableLayout, layout_for_build, variable_layout};

/// A position read from the params file as a signed index; one too large for
/// that is outside every table, as -1 is.
pub(crate) fn table_position(position: u32) -> i32 {
    i32::try_from(position).unwrap_or(-1)
}

pub const STARTUP_ROLE_INDICES: [(&str, usize); 6] = [
    ("empty", 0),
    ("unused_stub", 1),
    ("prologue", 2),
    ("initial_settings", 3),
    ("normal_start", 4),
    ("load_wrapper", 5),
];

pub const GAME_START_INDICES: [(&str, usize); 4] = [("A", 19), ("B", 14), ("C", 17), ("D", 14)];
pub const MAX_PARAMS_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_MESSAGE_FILE_BYTES: u64 = 128 * 1024 * 1024;
pub const MAX_SCRIPT_FILE_BYTES: u64 = MAX_SCRIPT_BYTES as u64;
pub const MAX_SJIS_EXT_BYTES: u64 = 1024 * 1024;
const IMAGE_CACHE_BYTES: usize = 256 * 1024 * 1024;
const ANIMATION_CACHE_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone)]
pub struct ArchiveSource {
    pub path: PathBuf,
    pub name: String,
    pub archive: Archive,
    pub listed_name: Option<String>,
    pub source_label: Option<String>,
}

#[derive(Debug, Clone)]
pub struct ResolvedFile {
    pub files_index: i32,
    pub file_entry: Option<FileEntry>,
    pub name: String,
    pub kind: String,
    pub syntax: String,
    pub archive_label: Option<String>,
    pub archive_path: Option<PathBuf>,
    pub archive_index: Option<usize>,
    pub entry_index: Option<usize>,
    pub path: Option<PathBuf>,
    pub resolved_name: Option<String>,
    pub diagnostics: Vec<Diagnostic>,
}

impl ResolvedFile {
    fn empty(files_index: i32, file_entry: Option<FileEntry>, name: String) -> Self {
        Self {
            files_index,
            file_entry,
            name,
            kind: "empty".into(),
            syntax: "empty".into(),
            archive_label: None,
            archive_path: None,
            archive_index: None,
            entry_index: None,
            path: None,
            resolved_name: None,
            diagnostics: Vec::new(),
        }
    }

    fn missing(
        files_index: i32,
        file_entry: Option<FileEntry>,
        name: String,
        syntax: &str,
    ) -> Self {
        Self {
            files_index,
            file_entry,
            name,
            kind: "missing".into(),
            syntax: syntax.into(),
            archive_label: None,
            archive_path: None,
            archive_index: None,
            entry_index: None,
            path: None,
            resolved_name: None,
            diagnostics: Vec::new(),
        }
    }

    pub fn entry<'a>(&self, game: &'a Game) -> Option<&'a ArchiveEntry> {
        let archive_index = self.archive_index?;
        let entry_index = self.entry_index?;
        game.archive_sources
            .get(archive_index)?
            .archive
            .entries
            .get(entry_index)
    }

    /// The fixed position of a file table kind 2 entry, signed as stored.
    pub fn kind2_position(&self) -> Option<(i32, i32)> {
        match &self.file_entry {
            Some(FileEntry {
                kind: FileKind::Kind2 { value_1, value_2, .. },
                ..
            }) => Some((*value_1 as i32, *value_2 as i32)),
            _ => None,
        }
    }
}

#[derive(Debug, Clone)]
pub struct AudioInfo {
    pub file_index: i32,
    pub name: String,
    pub kind: String,
    pub resolved_name: Option<String>,
    pub format: Option<String>,
    pub diagnostics: Vec<Diagnostic>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScriptEntryInfo {
    pub archive: String,
    pub entry: String,
    pub entry_index: usize,
}

#[derive(Debug, Clone)]
pub struct Game {
    pub root: PathBuf,
    pub params: ParamsFile,
    pub messages: MessageFile,
    pub archive_sources: Vec<ArchiveSource>,
    pub diagnostics: Vec<Diagnostic>,
    pub build_profile: String,
    pub script_max_minor: Option<u8>,
    pub variable_layout: VariableLayout,
    pub variable_layout_name: String,
    pub text_config: TextDecodeConfig,
    image_cache: RefCell<ByteCache<String, Rc<Image>>>,
    /// `None` marks an asset that is not an animation file.
    animation_cache: RefCell<ByteCache<String, Option<Rc<Animation>>>>,
}

fn load_sjis_extension_table(
    game_dir: &Path,
    configured: &TextDecodeConfig,
    diagnostics: &mut Vec<Diagnostic>,
) -> Result<Vec<u16>> {
    if !configured.extension_table.is_empty() {
        return Ok(configured.extension_table.clone());
    }
    let path = game_dir.join(SJIS_EXT_FILENAME);
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let metadata = fs::metadata(&path)?;
    if metadata.len() > MAX_SJIS_EXT_BYTES {
        diagnostics.push(warn(
            "message.extension_table_invalid",
            format!(
                "{SJIS_EXT_FILENAME} is too large ({} bytes; safety limit {MAX_SJIS_EXT_BYTES}); table ignored",
                metadata.len()
            ),
            None,
        ));
        return Ok(Vec::new());
    }
    let raw = match fs::read(&path) {
        Ok(raw) => raw,
        Err(exc) => {
            diagnostics.push(warn(
                "message.extension_table_invalid",
                format!("could not read {SJIS_EXT_FILENAME}: {exc}; table ignored"),
                None,
            ));
            return Ok(Vec::new());
        }
    };
    match parse_sjis_extension_table(&raw, false) {
        Ok(table) => {
            if raw.len() % 2 != 0 || raw.is_empty() {
                diagnostics.push(warn(
                    "message.extension_table_invalid",
                    format!(
                        "{SJIS_EXT_FILENAME} has {} byte(s); expected an even, non-empty UTF-16LE table; table ignored",
                        raw.len()
                    ),
                    None,
                ));
                return Ok(Vec::new());
            }
            let mut pairs = Vec::new();
            for (index, unit) in table
                .iter()
                .enumerate()
                .take(16)
                .filter(|(index, _)| *index < 255)
            {
                pairs.push(format!("81{:02X}->U+{unit:04X}", index + 1));
            }
            if table.len() > 16 {
                pairs.push(format!("... {} more", table.len() - 16));
            }
            diagnostics.push(info(
                "message.extension_table_loaded",
                format!(
                    "loaded {SJIS_EXT_FILENAME}: {} UTF-16LE code unit(s) mapping 81 01..81 {:02X} ({}); applied before CP932 decoding",
                    table.len(),
                    table.len().min(255),
                    pairs.join(", ")
                ),
                None,
            ));
            if table.len() > 255 {
                diagnostics.push(warn(
                    "message.extension_table_truncated",
                    format!(
                        "{SJIS_EXT_FILENAME} has {} entries; only 81 01..81 FF (255 entries) can map two-byte pairs",
                        table.len()
                    ),
                    None,
                ));
            }
            Ok(table)
        }
        Err(exc) => {
            diagnostics.push(warn(
                "message.extension_table_invalid",
                format!(
                    "{SJIS_EXT_FILENAME} could not be parsed ({exc}); table ignored and tolerant CP932 fallback remains active"
                ),
                None,
            ));
            Ok(Vec::new())
        }
    }
}

fn read_file_bounded(path: &Path, max_bytes: u64, what: &str) -> Result<Vec<u8>> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > max_bytes {
        return Err(KaguyaError::GameLoad(format!(
            "{what} {} is too large ({} bytes; safety limit {max_bytes})",
            path.display(),
            metadata.len()
        )));
    }
    fs::read(path).map_err(KaguyaError::from)
}

fn archive_key_from_listed_name(listed_name: &str) -> String {
    let name = listed_name
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(listed_name)
        .to_string();
    if name.len() >= 4 && name.as_bytes()[name.len() - 4..].eq_ignore_ascii_case(b".arc") {
        name[..name.len() - 4].to_string()
    } else {
        name
    }
}

fn is_safe_relative_path(name: &str) -> bool {
    let normalized = name.replace('\\', "/");
    let path = Path::new(&normalized);
    if path.is_absolute() {
        return false;
    }
    path.components()
        .all(|component| matches!(component, Component::Normal(_) | Component::CurDir))
}

fn path_is_inside(path: &Path, root: &Path) -> bool {
    match (path.canonicalize(), root.canonicalize()) {
        (Ok(p), Ok(r)) => p.starts_with(r),
        _ => false,
    }
}

fn detect_max_script_minor(sources: &[ArchiveSource]) -> Option<u8> {
    let mut maximum: Option<u8> = None;
    for source in sources {
        for entry in &source.archive.entries {
            if !entry.name.to_lowercase().ends_with(".scr") {
                continue;
            }
            let Ok(data) = entry.read_prefix(12) else {
                continue;
            };
            if data.len() >= 12
                && data.starts_with(b"[SCR-Ver5.")
                && data[11] == b']'
                && data[10].is_ascii_digit()
            {
                let minor = data[10] - b'0';
                maximum = Some(maximum.map_or(minor, |m| m.max(minor)));
            }
        }
    }
    maximum
}

impl Game {
    pub fn load(root: impl AsRef<Path>) -> Result<Self> {
        Self::load_with_options(root, None, None)
    }

    pub fn load_with_options(
        root: impl AsRef<Path>,
        variable_layout_name: Option<&str>,
        build_profile: Option<&str>,
    ) -> Result<Self> {
        let text_config = TextDecodeConfig::default();
        Self::load_with_text_options(root, variable_layout_name, build_profile, &text_config)
    }

    pub fn load_with_text_options(
        root: impl AsRef<Path>,
        variable_layout_name: Option<&str>,
        build_profile: Option<&str>,
        text_config: &TextDecodeConfig,
    ) -> Result<Self> {
        validate_encoding_label(&text_config.encoding)?;
        let game_dir = root.as_ref().to_path_buf();
        if !game_dir.is_dir() {
            return Err(KaguyaError::GameLoad(format!(
                "game directory does not exist: {}",
                game_dir.display()
            )));
        }
        let params_path = game_dir.join("params.dat");
        let message_path = game_dir.join("message.dat");
        if !params_path.is_file() {
            return Err(KaguyaError::GameLoad(format!(
                "missing params.dat in {}",
                game_dir.display()
            )));
        }
        if !message_path.is_file() {
            return Err(KaguyaError::GameLoad(format!(
                "missing message.dat in {}",
                game_dir.display()
            )));
        }
        let params_raw = read_file_bounded(&params_path, MAX_PARAMS_FILE_BYTES, "params.dat")?;
        let params = parse_params(&params_raw)
            .map_err(|e| KaguyaError::GameLoad(format!("failed to parse params.dat: {e}")))?;
        let mut diagnostics = Vec::new();
        diagnostics.extend(params.diagnostics.clone());
        let mut effective_text_config = text_config.clone();
        effective_text_config.extension_table =
            load_sjis_extension_table(&game_dir, text_config, &mut diagnostics)?;
        let message_raw = read_file_bounded(&message_path, MAX_MESSAGE_FILE_BYTES, "message.dat")?;
        let messages =
            parse_message_file_with_text_config(&message_raw, &effective_text_config, true)
                .map_err(|e| KaguyaError::GameLoad(format!("failed to parse message.dat: {e}")))?;
        diagnostics.extend(messages.diagnostics.clone());
        let mut sources: Vec<ArchiveSource> = Vec::new();
        let listed_archives = params.archives.clone();
        if !listed_archives.is_empty() {
            let mut manifest_paths: Vec<PathBuf> = Vec::new();
            for record in listed_archives {
                let (listed_name, source_label) = (record.file_name, record.medium_label);
                if !is_safe_relative_path(&listed_name) {
                    diagnostics.push(warn(
                        "game.listed_archive_invalid",
                        format!(
                            "listed archive name {listed_name:?} escapes the game directory; ignored"
                        ),
                        None,
                    ));
                    continue;
                }
                let relative_name = listed_name.replace('\\', "/");
                let arc_path = game_dir.join(relative_name);
                if !arc_path.is_file() {
                    diagnostics.push(warn(
                        "game.listed_archive_missing",
                        format!(
                            "archive {listed_name:?} is listed in the params archive list but is not present on disk"
                        ),
                        None,
                    ));
                    continue;
                }
                let resolved = arc_path.canonicalize().unwrap_or_else(|_| arc_path.clone());
                manifest_paths.push(resolved);
                let file = match File::open(&arc_path) {
                    Ok(file) => file,
                    Err(exc) => {
                        diagnostics.push(warn(
                            "game.archive_load_failed",
                            format!("could not parse archive {}: {exc}", arc_path.display()),
                            None,
                        ));
                        continue;
                    }
                };
                let archive = match list_archive(file, &arc_path) {
                    Ok(archive) => archive,
                    Err(exc) => {
                        diagnostics.push(warn(
                            "game.archive_load_failed",
                            format!(
                                "could not parse archive {}: {exc}",
                                arc_path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
                            ),
                            None,
                        ));
                        continue;
                    }
                };
                diagnostics.extend(archive.diagnostics.clone());
                let archive_key = archive_key_from_listed_name(&listed_name);
                if sources.iter().any(|existing| existing.name == archive_key) {
                    diagnostics.push(warn(
                        "game.ambiguous_name",
                        format!(
                            "the params archive list has a duplicate archive basename {archive_key:?} ({listed_name:?}); lookup uses first in manifest order"
                        ),
                        None,
                    ));
                }
                sources.push(ArchiveSource {
                    path: arc_path,
                    name: archive_key,
                    archive,
                    listed_name: Some(listed_name),
                    source_label: Some(source_label),
                });
            }
            if let Ok(entries) = fs::read_dir(&game_dir) {
                let mut on_disk: Vec<PathBuf> = Vec::new();
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file()
                        && path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .map(|s| s.ends_with(".arc"))
                            .unwrap_or(false)
                    {
                        on_disk.push(path);
                    }
                }
                on_disk.sort_by_key(|p| {
                    p.file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_lowercase()
                });
                for arc_path in on_disk {
                    let resolved = arc_path.canonicalize().unwrap_or_else(|_| arc_path.clone());
                    if !manifest_paths.contains(&resolved) {
                        diagnostics.push(info(
                            "game.archive_not_in_manifest",
                            format!(
                                "on-disk archive {:?} is not in the params archive list; ignored",
                                arc_path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
                            ),
                            None,
                        ));
                    }
                }
            }
        } else {
            let mut on_disk: Vec<PathBuf> = Vec::new();
            if let Ok(entries) = fs::read_dir(&game_dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_file()
                        && path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .map(|s| s.ends_with(".arc"))
                            .unwrap_or(false)
                    {
                        on_disk.push(path);
                    }
                }
            }
            on_disk.sort_by_key(|p| {
                p.file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_lowercase()
            });
            for arc_path in on_disk {
                let file = match File::open(&arc_path) {
                    Ok(file) => file,
                    Err(exc) => {
                        diagnostics.push(warn(
                            "game.archive_load_failed",
                            format!("could not parse archive {}: {exc}", arc_path.display()),
                            None,
                        ));
                        continue;
                    }
                };
                let archive = match list_archive(file, &arc_path) {
                    Ok(archive) => archive,
                    Err(exc) => {
                        diagnostics.push(warn(
                            "game.archive_load_failed",
                            format!("could not parse archive {}: {exc}", arc_path.display()),
                            None,
                        ));
                        continue;
                    }
                };
                diagnostics.extend(archive.diagnostics.clone());
                let name = arc_path
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("")
                    .to_string();
                sources.push(ArchiveSource {
                    path: arc_path,
                    name,
                    archive,
                    listed_name: None,
                    source_label: None,
                });
            }
        }
        let script_max_minor = detect_max_script_minor(&sources);
        let explicit_layout = match variable_layout_name {
            Some(name) if !name.is_empty() => Some(variable_layout(name)?),
            _ => None,
        };
        let profile_raw = build_profile.map(|s| s.trim().to_uppercase());
        let profile = profile_raw.filter(|p| !p.is_empty());
        let profile_layout = match profile.as_deref() {
            Some(p) => layout_for_build(p)?,
            None => None,
        };
        if let Some(p) = profile.as_deref() {
            if !BUILD_TO_LAYOUT.iter().any(|(build, _)| *build == p) {
                return Err(KaguyaError::Value(format!(
                    "unknown build profile: {build_profile:?}"
                )));
            }
        }
        let layout = if let Some(layout) = explicit_layout {
            layout
        } else if let Some(layout) = profile_layout {
            layout
        } else if params.version >= (5, 8) || script_max_minor.map(|m| m >= 3).unwrap_or(false) {
            variable_layout("new_cd")?
        } else if script_max_minor.map(|m| m >= 2).unwrap_or(false) {
            variable_layout("old_a")?
        } else if script_max_minor == Some(1) {
            variable_layout("old_b")?
        } else if params.version >= (5, 8) {
            variable_layout("new_cd")?
        } else {
            variable_layout("old_a")?
        };
        let detected_build = if let Some(p) = profile
            .clone()
            .filter(|p| BUILD_TO_LAYOUT.iter().any(|(build, _)| build == p))
        {
            p
        } else if layout.name == "old_a" {
            "A".into()
        } else if layout.name == "old_b" {
            "B".into()
        } else {
            "C/D".into()
        };
        Ok(Game {
            root: game_dir,
            params,
            messages,
            archive_sources: sources,
            diagnostics,
            build_profile: detected_build,
            script_max_minor,
            variable_layout_name: layout.name.clone(),
            variable_layout: layout,
            text_config: effective_text_config,
            image_cache: RefCell::new(ByteCache::new(IMAGE_CACHE_BYTES)),
            animation_cache: RefCell::new(ByteCache::new(ANIMATION_CACHE_BYTES)),
        })
    }

    fn find_archive(
        &self,
        tag: &str,
        diagnostics: &mut Vec<Diagnostic>,
        reference: Option<&str>,
    ) -> Option<usize> {
        let matches: Vec<usize> = self
            .archive_sources
            .iter()
            .enumerate()
            .filter(|(_, source)| source.name == tag)
            .map(|(i, _)| i)
            .collect();
        if matches.is_empty() {
            return None;
        }
        if matches.len() > 1 {
            let ref_note = reference
                .map(|r| format!(" for reference {r:?}"))
                .unwrap_or_default();
            let first = &self.archive_sources[matches[0]];
            diagnostics.push(warn(
                "game.ambiguous_name",
                format!(
                    "archive tag {tag:?}{ref_note} matches {} installed archives; using the first in manifest order ({:?})",
                    matches.len(),
                    first.path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
                ),
                None,
            ));
        }
        Some(matches[0])
    }

    fn resolve_non_colon_name(
        &self,
        name: &str,
        diagnostics: &mut Vec<Diagnostic>,
        files_index: i32,
        file_entry: Option<FileEntry>,
    ) -> ResolvedFile {
        let mut missing_tag: Option<String> = None;
        if let Some(dot) = name.rfind('.') {
            let stem = &name[..dot];
            let tag = &name[dot + 1..];
            if let Some(source_idx) = self.find_archive(tag, diagnostics, Some(name)) {
                let source = &self.archive_sources[source_idx];
                let matches: Vec<usize> = source
                    .archive
                    .entries
                    .iter()
                    .filter(|entry| entry_stem(&entry.name) == stem)
                    .map(|entry| entry.index)
                    .collect();
                if !matches.is_empty() {
                    if matches.len() > 1 {
                        diagnostics.push(warn(
                            "game.ambiguous_name",
                            format!(
                                "archive {:?} has {} entries with duplicate extensionless stem {stem:?} for reference {name:?}; v5.7/v5.8 bare lookup takes the first in entry order",
                                source.path.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
                                matches.len()
                            ),
                            None,
                        ));
                    }
                    let entry = &source.archive.entries[matches[0]];
                    return ResolvedFile {
                        files_index,
                        file_entry,
                        name: name.into(),
                        kind: "archive".into(),
                        syntax: "v57_tag".into(),
                        archive_label: Some(source.name.clone()),
                        archive_path: Some(source.path.clone()),
                        archive_index: Some(source_idx),
                        entry_index: Some(entry.index),
                        path: None,
                        resolved_name: Some(entry.name.clone()),
                        diagnostics: Vec::new(),
                    };
                }
                diagnostics.push(warn(
                    "game.entry_not_found",
                    format!(
                        "archive {:?} has no entry with extensionless stem {stem:?} for reference {name:?}",
                        source.path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
                    ),
                    None,
                ));
            } else {
                missing_tag = Some(tag.to_string());
            }
        }
        let normalized = name.replace('\\', "/");
        if is_safe_relative_path(&normalized) {
            let loose_path = self.root.join(&normalized);
            if loose_path.is_file() && path_is_inside(&loose_path, &self.root) {
                return ResolvedFile {
                    files_index,
                    file_entry,
                    name: name.into(),
                    kind: "loose".into(),
                    syntax: "loose".into(),
                    archive_label: None,
                    archive_path: None,
                    archive_index: None,
                    entry_index: None,
                    path: Some(loose_path),
                    resolved_name: Some(name.into()),
                    diagnostics: Vec::new(),
                };
            }
        }
        if let Some(tag) = missing_tag {
            diagnostics.push(warn(
                "game.archive_not_found",
                format!("archive tag {tag:?} for Files entry {name:?} is not installed"),
                None,
            ));
        }
        diagnostics.push(warn(
            "game.asset_not_found",
            format!("Files name {name:?} could not be resolved to a loose file or archive entry"),
            None,
        ));
        ResolvedFile::missing(files_index, file_entry, name.into(), "unresolved")
    }

    fn resolve_raw_name(
        &self,
        name: &str,
        diagnostics: &mut Vec<Diagnostic>,
        files_index: i32,
        file_entry: Option<FileEntry>,
    ) -> ResolvedFile {
        if name.is_empty() {
            return ResolvedFile::empty(files_index, file_entry, String::new());
        }
        if let Some((arch_tag, rest)) = name.split_once(':') {
            let entry_path = if rest.starts_with('\\') || rest.starts_with('/') {
                &rest[1..]
            } else {
                rest
            };
            let Some(source_idx) = self.find_archive(arch_tag, diagnostics, Some(name)) else {
                diagnostics.push(warn(
                    "game.archive_not_found",
                    format!("archive {arch_tag:?} for Files entry {name:?} was not found"),
                    None,
                ));
                return ResolvedFile::missing(files_index, file_entry, name.into(), "v58_colon");
            };
            let source = &self.archive_sources[source_idx];
            let matches: Vec<usize> = source
                .archive
                .entries
                .iter()
                .filter(|entry| entry.name == entry_path)
                .map(|entry| entry.index)
                .collect();
            if matches.is_empty() {
                diagnostics.push(warn(
                    "game.entry_not_found",
                    format!(
                        "archive {:?} has no entry with exact full name {entry_path:?} for reference {name:?}",
                        source.path.file_name().and_then(|s| s.to_str()).unwrap_or("?")
                    ),
                    None,
                ));
                return ResolvedFile {
                    files_index,
                    file_entry,
                    name: name.into(),
                    kind: "missing".into(),
                    syntax: "v58_colon".into(),
                    archive_label: Some(source.name.clone()),
                    archive_path: Some(source.path.clone()),
                    archive_index: Some(source_idx),
                    entry_index: None,
                    path: None,
                    resolved_name: None,
                    diagnostics: Vec::new(),
                };
            }
            if matches.len() > 1 {
                diagnostics.push(warn(
                    "game.ambiguous_name",
                    format!(
                        "archive {:?} has {} duplicate entries with exact full name {entry_path:?}; using the first in entry order",
                        source.path.file_name().and_then(|s| s.to_str()).unwrap_or("?"),
                        matches.len()
                    ),
                    None,
                ));
            }
            let entry = &source.archive.entries[matches[0]];
            return ResolvedFile {
                files_index,
                file_entry,
                name: name.into(),
                kind: "archive".into(),
                syntax: "v58_colon".into(),
                archive_label: Some(source.name.clone()),
                archive_path: Some(source.path.clone()),
                archive_index: Some(source_idx),
                entry_index: Some(entry.index),
                path: None,
                resolved_name: Some(entry.name.clone()),
                diagnostics: Vec::new(),
            };
        }
        self.resolve_non_colon_name(name, diagnostics, files_index, file_entry)
    }

    pub fn resolve_name(
        &self,
        name: &str,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> ResolvedFile {
        let mut local_diags = Vec::new();
        let mut resolved = self.resolve_raw_name(name, &mut local_diags, -1, None);
        resolved.diagnostics = local_diags;
        if let Some(out) = diagnostics {
            out.extend(resolved.diagnostics.clone());
        }
        resolved
    }

    /// Resolve a sound/voice logical name using the two logical-name rules,
    /// with a lenient archive basename/stem fallback for legacy names such as
    /// bare `v1.ogg` stored in a differently named voice archive.
    pub fn resolve_sound_name(
        &self,
        name: &str,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> ResolvedFile {
        let mut local_diags = Vec::new();
        let mut resolved = self.resolve_raw_name(name, &mut local_diags, -1, None);
        if resolved.kind != "archive" && resolved.kind != "loose" {
            let normalized_target = name
                .replace('\\', "/")
                .rsplit('/')
                .next()
                .unwrap_or(name)
                .to_lowercase();
            let target_stem = normalized_target
                .split_once('.')
                .map(|(stem, _)| stem.to_string())
                .unwrap_or_else(|| normalized_target.clone());
            'scan: for (archive_index, source) in self.archive_sources.iter().enumerate() {
                for (entry_index, entry) in source.archive.entries.iter().enumerate() {
                    let base = entry
                        .name
                        .replace('\\', "/")
                        .rsplit('/')
                        .next()
                        .unwrap_or(&entry.name)
                        .to_lowercase();
                    let stem = base
                        .split_once('.')
                        .map(|(s, _)| s.to_string())
                        .unwrap_or_else(|| base.clone());
                    if base == normalized_target
                        || (stem == target_stem && base.ends_with(".ogg"))
                        || (base == format!("{target_stem}.ogg"))
                    {
                        resolved = ResolvedFile {
                            files_index: -1,
                            file_entry: None,
                            name: name.into(),
                            kind: "archive".into(),
                            syntax: "sound_name_scan".into(),
                            archive_label: Some(source.name.clone()),
                            archive_path: Some(source.path.clone()),
                            archive_index: Some(archive_index),
                            entry_index: Some(entry_index),
                            path: None,
                            resolved_name: Some(entry.name.clone()),
                            diagnostics: Vec::new(),
                        };
                        break 'scan;
                    }
                }
            }
        }
        resolved.diagnostics = local_diags;
        if let Some(out) = diagnostics {
            out.extend(resolved.diagnostics.clone());
        }
        resolved
    }

    pub fn audio_info_for_name(&self, name: &str) -> AudioInfo {
        let resolved = self.resolve_sound_name(name, None);
        self.audio_info_for_resolved(-1, resolved)
    }

    fn audio_info_for_resolved(&self, files_index: i32, resolved: ResolvedFile) -> AudioInfo {
        let mut local_diags = resolved.diagnostics.clone();
        let mut info_obj = AudioInfo {
            file_index: files_index,
            name: resolved.name.clone(),
            kind: resolved.kind.clone(),
            resolved_name: resolved.resolved_name.clone(),
            format: None,
            diagnostics: Vec::new(),
        };
        if resolved.kind == "archive" || resolved.kind == "loose" {
            let flagged = resolved
                .entry(self)
                .map(|entry| entry.compressed() || entry.encrypted())
                .unwrap_or(false);
            if flagged {
                local_diags.push(warn(
                    "game.audio_entry_flagged",
                    format!(
                        "audio asset {:?} is flagged compressed or encrypted; refused without opening",
                        resolved.name
                    ),
                    None,
                ));
            } else {
                // Only the magic is needed; entries are unflagged here.
                let head = match resolved.entry(self) {
                    Some(entry) if resolved.kind == "archive" => {
                        entry.read_prefix(4).map(|data| data.into_owned())
                    }
                    _ => self.read_asset(&resolved, &mut local_diags),
                };
                match head {
                    Ok(data) => {
                        if data.len() >= 4 && &data[..4] == b"OggS" {
                            info_obj.format = Some("ogg".into());
                        } else if data.len() >= 4 && &data[..4] == b"RIFF" {
                            info_obj.format = Some("wav".into());
                        } else if data.len() < 4 {
                            info_obj.format = Some("unknown".into());
                            local_diags.push(info(
                                "game.audio_format_unknown",
                                format!(
                                    "audio asset {:?} is shorter than 4 bytes; cannot be played",
                                    resolved.name
                                ),
                                None,
                            ));
                        } else {
                            info_obj.format = Some("unknown".into());
                            local_diags.push(info(
                                "game.audio_format_unknown",
                                format!(
                                    "audio asset {:?} begins with unknown magic; expected OggS or RIFF",
                                    resolved.name
                                ),
                                None,
                            ));
                        }
                    }
                    Err(exc) => {
                        local_diags.push(warn(
                            "game.audio_read_failed",
                            format!("could not read audio asset {:?}: {exc}", resolved.name),
                            None,
                        ));
                    }
                }
            }
        }
        info_obj.diagnostics = local_diags;
        info_obj
    }

    pub fn resolve_file(
        &self,
        files_index: i32,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> ResolvedFile {
        let files = &self.params.file_table;
        if files_index < 0 || files_index as usize >= files.len() {
            let mut resolved =
                ResolvedFile::missing(files_index, None, String::new(), "unresolved");
            resolved.diagnostics.push(warn(
                "game.files_index_out_of_range",
                format!("Files index {files_index} is outside the Files table"),
                None,
            ));
            if let Some(out) = diagnostics {
                out.extend(resolved.diagnostics.clone());
            }
            return resolved;
        }
        let file_entry = files[files_index as usize].clone();
        let mut local_diags = Vec::new();
        let mut resolved = match &file_entry.kind {
            FileKind::Plain => self.resolve_raw_name(
                &file_entry.name,
                &mut local_diags,
                files_index,
                Some(file_entry.clone()),
            ),
            FileKind::List(group) => {
                let mut resolved = ResolvedFile {
                    files_index,
                    file_entry: Some(file_entry.clone()),
                    name: file_entry.name.clone(),
                    kind: "missing".into(),
                    syntax: "alternatives".into(),
                    archive_label: None,
                    archive_path: None,
                    archive_index: None,
                    entry_index: None,
                    path: None,
                    resolved_name: None,
                    diagnostics: Vec::new(),
                };
                let mut failed_diags = Vec::new();
                for candidate in group {
                    let mut candidate_diags = Vec::new();
                    let attempt = self.resolve_raw_name(
                        candidate,
                        &mut candidate_diags,
                        files_index,
                        Some(file_entry.clone()),
                    );
                    if attempt.kind != "missing" && attempt.kind != "empty" {
                        local_diags.extend(candidate_diags);
                        local_diags.push(info(
                            "game.file_alternatives_selection",
                            format!(
                                "Files {files_index} is a FileEntry; selected first resolvable alternative {candidate:?} (selection semantics unknown)"
                            ),
                            None,
                        ));
                        resolved = ResolvedFile {
                            files_index,
                            file_entry: Some(file_entry.clone()),
                            name: file_entry.name.clone(),
                            kind: attempt.kind,
                            syntax: format!("alternatives:{}", attempt.syntax),
                            archive_label: attempt.archive_label,
                            archive_path: attempt.archive_path,
                            archive_index: attempt.archive_index,
                            entry_index: attempt.entry_index,
                            path: attempt.path,
                            resolved_name: attempt.resolved_name,
                            diagnostics: Vec::new(),
                        };
                        break;
                    }
                    failed_diags.extend(candidate_diags);
                }
                if resolved.kind == "missing" {
                    local_diags.extend(failed_diags);
                    local_diags.push(warn(
                        "game.file_alternatives_unresolved",
                        format!(
                            "none of the {} alternatives in Files {files_index} resolved",
                            group.len()
                        ),
                        None,
                    ));
                }
                resolved
            }
            FileKind::Kind2 { name: extra_name, .. } => {
                let mut resolved = self.resolve_raw_name(
                    extra_name,
                    &mut local_diags,
                    files_index,
                    Some(file_entry.clone()),
                );
                if resolved.kind != "missing" && resolved.kind != "empty" {
                    local_diags.push(info(
                        "game.exception_position",
                        format!(
                            "Files {files_index} type 2 resolved via fixed-position name {extra_name:?}"
                        ),
                        None,
                    ));
                    resolved.syntax = "type2_exception".into();
                }
                resolved
            }
            FileKind::Kind3 { .. } => {
                local_diags.push(warn(
                    "game.invalid_file_type",
                    format!("Files {files_index} has kind 3, whose meaning is unknown"),
                    None,
                ));
                ResolvedFile::missing(
                    files_index,
                    Some(file_entry.clone()),
                    file_entry.name.clone(),
                    "unresolved",
                )
            }
        };
        resolved.diagnostics = local_diags;
        if let Some(out) = diagnostics {
            out.extend(resolved.diagnostics.clone());
        }
        resolved
    }

    pub fn read_asset(
        &self,
        resolved: &ResolvedFile,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<Vec<u8>> {
        if resolved.kind == "loose" {
            let path = resolved.path.as_ref().ok_or_else(|| {
                KaguyaError::AssetResolution(format!("missing loose path for {:?}", resolved.name))
            })?;
            return fs::read(path).map_err(|exc| {
                KaguyaError::AssetResolution(format!(
                    "failed to read loose file {}: {exc}",
                    path.display()
                ))
            });
        }
        if resolved.kind == "archive" {
            let archive_index = resolved.archive_index.ok_or_else(|| {
                KaguyaError::AssetResolution(format!(
                    "incomplete archive reference for {:?}",
                    resolved.name
                ))
            })?;
            let entry_index = resolved.entry_index.ok_or_else(|| {
                KaguyaError::AssetResolution(format!(
                    "incomplete archive reference for {:?}",
                    resolved.name
                ))
            })?;
            let source = self.archive_sources.get(archive_index).ok_or_else(|| {
                KaguyaError::AssetResolution("archive source index out of range".into())
            })?;
            let entry = source.archive.entries.get(entry_index).ok_or_else(|| {
                KaguyaError::AssetResolution("archive entry index out of range".into())
            })?;
            let encrypted = entry.encrypted();
            let mut local_diags = Vec::new();
            match extract_entry(
                &source.archive,
                entry_index,
                self.params.picture_key(),
                &mut local_diags,
                64 * 1024 * 1024,
            ) {
                Ok(data) => {
                    diagnostics.extend(local_diags);
                    Ok(data)
                }
                Err(exc) => {
                    let encrypted_note = if encrypted { " encrypted" } else { "" };
                    Err(KaguyaError::AssetResolution(format!(
                        "failed to extract{encrypted_note} entry {:?} from {}.arc: {exc}",
                        resolved.name, source.name
                    )))
                }
            }
        } else if resolved.kind == "empty" {
            Err(KaguyaError::AssetResolution(format!(
                "Files entry {} has an empty name",
                resolved.files_index
            )))
        } else {
            Err(KaguyaError::AssetResolution(format!(
                "Files entry {} ({:?}) could not be resolved",
                resolved.files_index, resolved.name
            )))
        }
    }

    pub(crate) fn image_cache_key(resolved: &ResolvedFile) -> String {
        let mut key = if let (Some(archive), Some(entry)) =
            (resolved.archive_index, resolved.entry_index)
        {
            format!("A:{archive}:{entry}")
        } else if let Some(path) = &resolved.path {
            format!("L:{}", path.display())
        } else {
            format!("M:{}:{}", resolved.files_index, resolved.name)
        };
        if let Some((x, y)) = resolved.kind2_position() {
            key.push_str(&format!("|K2:{x},{y}"));
        }
        key
    }

    pub fn get_image(
        &self,
        resolved: &ResolvedFile,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<Rc<Image>> {
        let cache_key = Self::image_cache_key(resolved);
        let cached = self.image_cache.borrow_mut().get(&cache_key);
        if let Some(cached) = cached {
            diagnostics.extend(cached.diagnostics.clone());
            return Ok(cached);
        }
        let mut local_diags = Vec::new();
        let data = self.read_asset(resolved, &mut local_diags)?;
        if data.len() >= 4 && &data[..2] == b"AN" {
            let anim = parse_animation(&data, true).map_err(|exc| {
                KaguyaError::AssetResolution(format!(
                    "failed to decode animation {:?}: {exc}",
                    resolved.name
                ))
            })?;
            let frame = anim.frames.first().ok_or_else(|| {
                KaguyaError::AssetResolution(format!("animation {:?} has no frames", resolved.name))
            })?;
            let rgba = frame.rgba.clone().ok_or_else(|| {
                KaguyaError::AssetResolution(format!(
                    "animation {:?} frame decode failed",
                    resolved.name
                ))
            })?;
            let mut img_diags = anim.diagnostics.clone();
            img_diags.push(info(
                "render.animation_frame0",
                format!(
                    "animation {:?} drawn as a still image (frame 0) outside the scene layers",
                    resolved.name
                ),
                None,
            ));
            let (base_x, base_y) = resolved
                .kind2_position()
                .unwrap_or((anim.base_offset_x.unwrap_or(0), anim.base_offset_y.unwrap_or(0)));
            let (offset_x, offset_y) = (base_x + frame.delta_x, base_y + frame.delta_y);
            let image = Image {
                format: anim.magic,
                width: frame.width,
                height: frame.height,
                rgba,
                offset_x,
                offset_y,
                positioned: true,
                bits_per_pixel: Some((frame.channels as i32) * 8),
                header_bits_per_pixel: None,
                diagnostics: img_diags,
            };
            diagnostics.extend(local_diags);
            diagnostics.extend(image.diagnostics.clone());
            return Ok(self.cache_image(cache_key, image));
        }
        if data.len() >= 4 && &data[..2] == b"PL" {
            return Err(KaguyaError::AssetResolution(format!(
                "PL animation {:?} has no known frame layout",
                resolved.name
            )));
        }
        let mut image = decode_image(&data).map_err(|exc| {
            KaguyaError::AssetResolution(format!(
                "failed to decode image {:?}: {exc}",
                resolved.name
            ))
        })?;
        if let Some((x, y)) = resolved.kind2_position() {
            image.offset_x = x;
            image.offset_y = y;
            image.positioned = true;
        }
        diagnostics.extend(local_diags);
        diagnostics.extend(image.diagnostics.clone());
        Ok(self.cache_image(cache_key, image))
    }

    fn cache_image(&self, key: String, image: Image) -> Rc<Image> {
        let bytes = image.rgba.len();
        let image = Rc::new(image);
        self.image_cache
            .borrow_mut()
            .insert(key, Rc::clone(&image), bytes);
        image
    }

    /// Marks the start of a drawn frame: pictures used in it or in the one
    /// before are not dropped from the cache.
    pub fn begin_frame(&self) {
        self.image_cache.borrow_mut().begin_frame();
        self.animation_cache.borrow_mut().begin_frame();
    }

    /// Override the byte limits of the decoded image and animation caches.
    #[doc(hidden)]
    pub fn set_cache_limits(&self, images: usize, animations: usize) {
        self.image_cache.borrow_mut().set_limit(images);
        self.animation_cache.borrow_mut().set_limit(animations);
    }

    /// Bytes held by the decoded image and animation caches.
    #[doc(hidden)]
    pub fn cache_usage(&self) -> (usize, usize) {
        (
            self.image_cache.borrow().used_bytes(),
            self.animation_cache.borrow().used_bytes(),
        )
    }

    /// The parsed animation behind an asset, or `None` if it is not an ANM
    /// file.
    pub fn get_animation(
        &self,
        resolved: &ResolvedFile,
        diagnostics: &mut Vec<Diagnostic>,
    ) -> Result<Option<Rc<Animation>>> {
        let cache_key = Self::image_cache_key(resolved);
        if let Some(cached) = self.animation_cache.borrow_mut().get(&cache_key) {
            return Ok(cached);
        }
        let mut local_diags = Vec::new();
        let data = self.read_asset(resolved, &mut local_diags)?;
        if !(data.len() >= 4 && &data[..2] == b"AN") {
            self.animation_cache
                .borrow_mut()
                .insert(cache_key, None, 0);
            return Ok(None);
        }
        let anim = Rc::new(parse_animation(&data, true).map_err(|exc| {
            KaguyaError::AssetResolution(format!(
                "failed to decode animation {:?}: {exc}",
                resolved.name
            ))
        })?);
        diagnostics.extend(local_diags);
        diagnostics.extend(anim.diagnostics.clone());
        let bytes = anim
            .frames
            .iter()
            .filter_map(|frame| frame.rgba.as_ref())
            .map(Vec::len)
            .sum();
        self.animation_cache
            .borrow_mut()
            .insert(cache_key, Some(Rc::clone(&anim)), bytes);
        Ok(Some(anim))
    }

    pub fn resolve_layer_group(
        &self,
        map_index: i32,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> Vec<ResolvedFile> {
        if map_index < 0 || map_index as usize >= self.params.layer_group_table.len() {
            if let Some(out) = diagnostics {
                out.push(warn(
                    "game.layer_group_index_out_of_range",
                    format!("layer group index {map_index} is outside the layer group table"),
                    None,
                ));
            }
            return Vec::new();
        }
        let mut out = Vec::new();
        let mut local = Vec::new();
        for &index in &self.params.layer_group_table[map_index as usize] {
            out.push(self.resolve_file(table_position(index), Some(&mut local)));
        }
        if let Some(target) = diagnostics {
            target.extend(local);
        }
        out
    }

    pub fn resolve_cg_group(
        &self,
        spec: GroupSpec<'_>,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> Vec<Vec<ResolvedFile>> {
        self.resolve_group(&self.params.picture_groups, spec, diagnostics)
    }

    pub fn resolve_bg_group(
        &self,
        spec: GroupSpec<'_>,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> Vec<Vec<ResolvedFile>> {
        self.resolve_group(&self.params.background_groups, spec, diagnostics)
    }

    fn resolve_group(
        &self,
        groups: &[crate::params::Group],
        spec: GroupSpec<'_>,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> Vec<Vec<ResolvedFile>> {
        let group = match spec {
            GroupSpec::Index(index) => {
                if index >= 0 && (index as usize) < groups.len() {
                    Some(&groups[index as usize])
                } else {
                    None
                }
            }
            GroupSpec::Name(name) => groups.iter().find(|g| g.name == name),
        };
        let Some(group) = group else {
            if let Some(out) = diagnostics {
                out.push(warn(
                    "game.group_not_found",
                    format!("group {:?} was not found", spec),
                    None,
                ));
            }
            return Vec::new();
        };
        let mut out = Vec::new();
        let mut local = Vec::new();
        for &item in &group.items {
            let mut map_diags = Vec::new();
            out.push(self.resolve_layer_group(table_position(item), Some(&mut map_diags)));
            local.extend(map_diags);
        }
        if let Some(target) = diagnostics {
            target.extend(local);
        }
        out
    }

    pub fn resolve_named_position(&self, spec: GroupSpec<'_>) -> Option<&crate::params::NamedPosition> {
        match spec {
            GroupSpec::Index(index) => {
                if index >= 0 {
                    self.params.named_positions.get(index as usize)
                } else {
                    None
                }
            }
            GroupSpec::Name(name) => self
                .params
                .named_positions
                .iter()
                .find(|label| label.name == name),
        }
    }

    pub fn audio_info(
        &self,
        files_index: i32,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> AudioInfo {
        let mut local_diags = Vec::new();
        let resolved = self.resolve_file(files_index, Some(&mut local_diags));
        let mut info_obj = self.audio_info_for_resolved(files_index, resolved);
        if !local_diags.is_empty() {
            let mut merged = local_diags;
            merged.extend(info_obj.diagnostics.clone());
            info_obj.diagnostics = merged;
        }
        if let Some(out) = diagnostics {
            out.extend(info_obj.diagnostics.clone());
        }
        info_obj
    }

    pub fn list_scripts(&self) -> Vec<ScriptEntryInfo> {
        let mut scripts = Vec::new();
        for source in &self.archive_sources {
            for entry in &source.archive.entries {
                if entry.name.to_lowercase().ends_with(".scr") {
                    scripts.push(ScriptEntryInfo {
                        archive: source.name.clone(),
                        entry: entry.name.clone(),
                        entry_index: entry.index,
                    });
                }
            }
        }
        scripts
    }

    pub fn script_name_for_files_index(&self, files_index: i32) -> String {
        let resolved = self.resolve_file(files_index, None);
        resolved
            .resolved_name
            .or_else(|| Some(resolved.name))
            .unwrap_or_default()
    }

    pub fn load_script_by_files_index(
        &self,
        files_index: i32,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> Result<Script> {
        let mut local_diags = Vec::new();
        let resolved = self.resolve_file(files_index, Some(&mut local_diags));
        if resolved.kind != "archive" && resolved.kind != "loose" {
            return Err(KaguyaError::AssetResolution(format!(
                "script Files index {files_index} ({:?}) could not be resolved",
                resolved.name
            )));
        }
        if resolved.kind == "loose" {
            if let Some(path) = &resolved.path {
                let metadata = fs::metadata(path)?;
                if metadata.len() > MAX_SCRIPT_FILE_BYTES {
                    return Err(KaguyaError::AssetResolution(format!(
                        "script {:?} is too large ({} bytes; safety limit {MAX_SCRIPT_FILE_BYTES})",
                        resolved.name,
                        metadata.len()
                    )));
                }
            }
        }
        let data = self.read_asset(&resolved, &mut local_diags)?;
        if data.len() > MAX_SCRIPT_BYTES {
            return Err(KaguyaError::AssetResolution(format!(
                "script {:?} is too large ({} bytes; safety limit {MAX_SCRIPT_BYTES})",
                resolved.name,
                data.len()
            )));
        }
        let layout = self.params.audio_bank_layout();
        let script = parse_script_with_text_config_and_audio_counts(
            &data,
            &self.text_config,
            Some((
                layout.character_loop_channels as usize,
                layout.effect_loop_channels as usize,
            )),
        )
        .map_err(|exc| {
            KaguyaError::AssetResolution(format!(
                "failed to parse script {:?}: {exc}",
                resolved.name
            ))
        })?;
        if let Some(out) = diagnostics {
            out.extend(local_diags);
        }
        Ok(script)
    }

    pub fn load_script_by_entry_name(
        &self,
        entry_name: &str,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> Result<(Script, usize, ArchiveEntry)> {
        let mut candidates: Vec<(usize, usize)> = Vec::new();
        for (source_index, source) in self.archive_sources.iter().enumerate() {
            for entry in &source.archive.entries {
                if entry.name == entry_name {
                    candidates.push((source_index, entry.index));
                }
            }
        }
        if candidates.len() != 1 {
            return Err(KaguyaError::AssetResolution(format!(
                "script entry {entry_name:?} matched {} archive entries",
                candidates.len()
            )));
        }
        let (source_index, entry_index) = candidates[0];
        let source = &self.archive_sources[source_index];
        let entry = source.archive.entries[entry_index].clone();
        let resolved = ResolvedFile {
            files_index: -1,
            file_entry: None,
            name: entry_name.into(),
            kind: "archive".into(),
            syntax: "script_entry".into(),
            archive_label: Some(source.name.clone()),
            archive_path: Some(source.path.clone()),
            archive_index: Some(source_index),
            entry_index: Some(entry_index),
            path: None,
            resolved_name: Some(entry.name.clone()),
            diagnostics: Vec::new(),
        };
        let mut local_diags = Vec::new();
        let data = self.read_asset(&resolved, &mut local_diags)?;
        if data.len() > MAX_SCRIPT_BYTES {
            return Err(KaguyaError::AssetResolution(format!(
                "script {:?} is too large ({} bytes; safety limit {MAX_SCRIPT_BYTES})",
                entry.name,
                data.len()
            )));
        }
        let layout = self.params.audio_bank_layout();
        let script = parse_script_with_text_config_and_audio_counts(
            &data,
            &self.text_config,
            Some((
                layout.character_loop_channels as usize,
                layout.effect_loop_channels as usize,
            )),
        )
        .map_err(|exc| {
            KaguyaError::AssetResolution(format!("failed to parse script {:?}: {exc}", entry.name))
        })?;
        if let Some(out) = diagnostics {
            out.extend(local_diags);
        }
        Ok((script, source_index, entry))
    }

    pub fn load_script_file(
        &self,
        path: impl AsRef<Path>,
        _diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> Result<Script> {
        let path = path.as_ref();
        let metadata = fs::metadata(path)?;
        if metadata.len() > MAX_SCRIPT_FILE_BYTES {
            return Err(KaguyaError::AssetResolution(format!(
                "script {} is too large ({} bytes; safety limit {MAX_SCRIPT_FILE_BYTES})",
                path.display(),
                metadata.len()
            )));
        }
        let data = fs::read(path)?;
        let layout = self.params.audio_bank_layout();
        parse_script_with_text_config_and_audio_counts(
            &data,
            &self.text_config,
            Some((
                layout.character_loop_channels as usize,
                layout.effect_loop_channels as usize,
            )),
        )
    }

    pub fn startup_script_index(&self, role: &str) -> Option<i32> {
        if role == "game_start" {
            return self.game_start_script_index(None);
        }
        let (_, index) = STARTUP_ROLE_INDICES
            .iter()
            .find(|(name, _)| *name == role)?;
        let file_count = self.params.file_table.len();
        if *index >= file_count {
            return None;
        }
        Some(*index as i32)
    }

    fn resolve_script_index_if_script(&self, index: i32) -> bool {
        self.load_script_by_files_index(index, None).is_ok()
    }

    pub fn game_start_script_index(&self, build_profile: Option<&str>) -> Option<i32> {
        let file_count = self.params.file_table.len() as i32;
        let profile = build_profile.unwrap_or(&self.build_profile).to_uppercase();
        if let Some((_, index)) = GAME_START_INDICES.iter().find(|(k, _)| *k == profile) {
            if (*index as i32) < file_count {
                return Some(*index as i32);
            }
            return None;
        }
        let candidates = [17i32, 14, 19];
        for idx in candidates {
            if idx < file_count && self.resolve_script_index_if_script(idx) {
                return Some(idx);
            }
        }
        None
    }

    pub fn load_script_for_role(
        &self,
        role: &str,
        diagnostics: Option<&mut Vec<Diagnostic>>,
        build_profile: Option<&str>,
    ) -> Result<(Script, i32, String)> {
        let index = if role == "game_start" {
            self.game_start_script_index(build_profile)
        } else {
            self.startup_script_index(role)
        };
        let count = self.params.file_table.len() as i32;
        let Some(index) = index.filter(|&i| i >= 0 && i < count) else {
            return Err(KaguyaError::AssetResolution(format!(
                "startup role {role:?} Files index is not available in this game"
            )));
        };
        let script = self.load_script_by_files_index(index, diagnostics)?;
        let name = self.script_name_for_files_index(index);
        Ok((script, index, name))
    }

    pub fn default_script_spec(&self) -> Result<(String, Option<i32>, Option<String>)> {
        if let Some(role_index) = self.startup_script_index("normal_start") {
            if self.load_script_by_files_index(role_index, None).is_ok() {
                return Ok((
                    "files_index".into(),
                    Some(role_index),
                    Some(self.script_name_for_files_index(role_index)),
                ));
            }
        }
        let file_count = self.params.file_table.len();
        for label in &self.params.named_positions {
            if (label.script_number as usize) < file_count {
                if self
                    .load_script_by_files_index(table_position(label.script_number), None)
                    .is_ok()
                {
                    return Ok((
                        "files_index".into(),
                        Some(table_position(label.script_number)),
                        Some(label.name.clone()),
                    ));
                }
            }
        }
        let scripts = self.list_scripts();
        if let Some(first) = scripts.first() {
            return Ok(("entry".into(), None, Some(first.entry.clone())));
        }
        for (index, entry) in self.params.file_table.iter().enumerate() {
            if entry.name.to_lowercase().ends_with(".scr") {
                return Ok((
                    "files_index".into(),
                    Some(index as i32),
                    Some(entry.name.clone()),
                ));
            }
        }
        Err(KaguyaError::GameLoad(
            "no script could be located in the game directory".into(),
        ))
    }

    pub fn files_index_for_entry_name(
        &self,
        entry_name: &str,
        source_name: Option<&str>,
    ) -> Option<i32> {
        let files = &self.params.file_table;
        for index in 0..files.len() {
            let resolved = self.resolve_file(index as i32, None);
            if resolved.kind != "archive" {
                continue;
            }
            let entry = resolved.entry(self)?;
            if entry.name.to_lowercase() != entry_name.to_lowercase() {
                continue;
            }
            if let Some(source_name) = source_name {
                if resolved.archive_label.as_deref() != Some(source_name) {
                    continue;
                }
            }
            return Some(index as i32);
        }
        None
    }

    pub fn load_script_spec(
        &self,
        spec: &str,
        diagnostics: Option<&mut Vec<Diagnostic>>,
    ) -> Result<(Script, Option<i32>, String)> {
        if spec.chars().all(|c| c.is_ascii_digit()) && !spec.is_empty() {
            let index = spec
                .parse::<i32>()
                .map_err(|e| KaguyaError::Value(format!("invalid Files index {spec:?}: {e}")))?;
            let script = self.load_script_by_files_index(index, diagnostics)?;
            let name = self.script_name_for_files_index(index);
            return Ok((script, Some(index), name));
        }
        let candidate = Path::new(spec);
        let mut file_path: Option<PathBuf> = None;
        if candidate.is_file() {
            file_path = Some(candidate.to_path_buf());
        } else if !candidate.is_absolute() {
            let rooted = self.root.join(candidate);
            if rooted.is_file() {
                file_path = Some(rooted);
            }
        }
        if let Some(path) = file_path {
            let script = self.load_script_file(&path, diagnostics)?;
            let name = path
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or(spec)
                .to_string();
            return Ok((script, None, name));
        }
        let (script, source_index, entry) = self.load_script_by_entry_name(spec, diagnostics)?;
        let source_name = self.archive_sources[source_index].name.clone();
        let files_index = self.files_index_for_entry_name(&entry.name, Some(&source_name));
        Ok((script, files_index, entry.name))
    }
}

#[derive(Debug, Clone, Copy)]
pub enum GroupSpec<'a> {
    Index(i32),
    Name(&'a str),
}
