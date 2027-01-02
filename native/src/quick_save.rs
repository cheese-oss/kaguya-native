//! Title quick-load cursor, older-title `sosf.ini` state and quick-save
//! helpers.
//!
//! The quick-save `.dat` payload itself uses the same build-D/newer
//! container implemented in [`crate::original_save`]. This module adds the
//! title-version slot rules, strict header comparison, startup newest-valid
//! cursor scan and the older-title `sosf.ini` cursor file.

use crate::player_messages::MessageId;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use crate::binary::{Result, format_error};
use crate::original_save::{
    OriginalSaveDat, encode_original_save_dat, parse_original_save_dat,
    parse_original_save_dat_any_banner,
};
use crate::persistence::parse_sosf_ini;

pub const QUICK_SAVE_HEADER_LEN: usize = 32;
pub const QUICK_SAVE_BLOCK1_LEN: usize = 2056;
pub const QUICK_SAVE_VARIABLE_COUNT: usize = 512;
pub const QUICK_SAVE_MAX_DAT_BYTES: u64 = 64 * 1024 * 1024;
pub const NEWER_QUICK_SLOT_COUNT: u32 = 8;
pub const OLDER_QUICK_SLOT_COUNT: u32 = 6;
pub const QUICK_LOAD_CONFIRM_ENV_OFFSET_FROM_END: usize = 20;
pub const TITLE_TRANSITION_FRAMES: i32 = 15;

/// Number of quick slots for a params version (v05.8 newer -> 8, older -> 6).
pub fn quick_slot_count(version: (u8, u8)) -> u32 {
    if version >= (5, 8) {
        NEWER_QUICK_SLOT_COUNT
    } else {
        OLDER_QUICK_SLOT_COUNT
    }
}

/// True for newer titles whose params file starts with v05.8 or later.
pub fn is_newer_title(version: (u8, u8)) -> bool {
    version >= (5, 8)
}

/// Quick-load key F8 is only known on newer titles; older titles ignore it.
pub fn quick_load_key_supported(version: (u8, u8)) -> bool {
    is_newer_title(version)
}

/// Zero-based quick slot number -> `qsaveNN.dat`.
pub fn quick_slot_filename(slot_zero_based: u32, version: (u8, u8)) -> Result<String> {
    let count = quick_slot_count(version);
    if slot_zero_based >= count {
        return Err(format_error(format!(
            "quick slot {slot_zero_based} is outside 0..={} for params v{}.{}",
            count.saturating_sub(1),
            version.0,
            version.1
        )));
    }
    Ok(format!("qsave{:02}.dat", slot_zero_based + 1))
}

/// Zero-based quick slot number -> optional `qsaveNN.bmp` thumbnail name.
pub fn quick_slot_thumbnail_filename(slot_zero_based: u32, version: (u8, u8)) -> Result<String> {
    Ok(quick_slot_filename(slot_zero_based, version)?.replace(".dat", ".bmp"))
}

/// Fallback banner used only when writing a fresh quick save
/// and neither configuration nor any existing compatible `.dat` supplied one.
/// Reading still pins whatever header is present/configured at startup.
pub fn default_quick_save_header() -> [u8; QUICK_SAVE_HEADER_LEN] {
    let mut out = [0u8; QUICK_SAVE_HEADER_LEN];
    let text = b"KAGUYA-NATIVE-QUICK-SAVE-HDR";
    out[..text.len()].copy_from_slice(text);
    out
}

/// Parse a quick-save `.dat`, requiring a byte-for-byte header match.
pub fn parse_quick_save_dat(
    data: &[u8],
    expected_header: &[u8; QUICK_SAVE_HEADER_LEN],
) -> Result<OriginalSaveDat> {
    parse_original_save_dat(data, expected_header)
}

/// Encode a quick-save `.dat` (XOR key is the seed's lowest byte).
pub fn encode_quick_save_dat(dat: &OriginalSaveDat) -> Result<Vec<u8>> {
    encode_original_save_dat(dat)
}

/// Read and validate one quick-save `.dat` file.
pub fn read_quick_save_dat(
    path: &Path,
    expected_header: &[u8; QUICK_SAVE_HEADER_LEN],
) -> Result<OriginalSaveDat> {
    let metadata = fs::metadata(path)?;
    if metadata.len() > QUICK_SAVE_MAX_DAT_BYTES {
        return Err(format_error(format!(
            "quick save {} is {} bytes; safety limit is {QUICK_SAVE_MAX_DAT_BYTES}",
            path.display(),
            metadata.len()
        )));
    }
    let bytes = fs::read(path)?;
    parse_quick_save_dat(&bytes, expected_header)
}

/// Atomically write a quick-save `.dat` through a same-directory temporary.
pub fn write_quick_save_dat_atomic(path: &Path, dat: &OriginalSaveDat) -> Result<()> {
    let bytes = encode_quick_save_dat(dat)?;
    if bytes.len() as u64 > QUICK_SAVE_MAX_DAT_BYTES {
        return Err(format_error(format!(
            "quick save output is {} bytes; safety limit is {QUICK_SAVE_MAX_DAT_BYTES}",
            bytes.len()
        )));
    }
    if let Ok(metadata) = fs::metadata(path) {
        if metadata.is_dir() {
            return Err(format_error(format!(
                "quick save target {} is a directory",
                path.display()
            )));
        }
        if metadata.permissions().readonly() {
            return Err(format_error(format!(
                "quick save target {} is read-only",
                path.display()
            )));
        }
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("qsave.dat");
    let tmp = path.with_file_name(format!(".{name}.{}.tmp", std::process::id()));
    if let Err(exc) = fs::write(&tmp, &bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(exc.into());
    }
    if let Err(exc) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(exc.into());
    }
    Ok(())
}

/// Discover an engine header from the first fully parseable quick slot in the
/// save directory. Used at startup when no configured header is available.
pub fn discover_quick_header(
    save_dir: &Path,
    version: (u8, u8),
) -> Option<[u8; QUICK_SAVE_HEADER_LEN]> {
    let count = quick_slot_count(version);
    for slot in 0..count {
        let filename = quick_slot_filename(slot, version).ok()?;
        let path = save_dir.join(filename);
        let metadata = match fs::metadata(&path) {
            Ok(metadata) if metadata.len() <= QUICK_SAVE_MAX_DAT_BYTES => metadata,
            _ => continue,
        };
        let _ = metadata;
        let bytes = match fs::read(&path) {
            Ok(bytes) if bytes.len() >= QUICK_SAVE_HEADER_LEN => bytes,
            _ => continue,
        };
        let mut header = [0u8; QUICK_SAVE_HEADER_LEN];
        header.copy_from_slice(&bytes[..QUICK_SAVE_HEADER_LEN]);
        if parse_original_save_dat_any_banner(&bytes).is_ok() {
            return Some(header);
        }
    }
    None
}

/// Startup cursor rule: read every quick slot strictly, count
/// only completely valid files with the pinned header, and pick the latest
/// modification time; exact ties keep the lowest slot number.
pub fn scan_latest_quick_slot(
    save_dir: &Path,
    version: (u8, u8),
    expected_header: &[u8; QUICK_SAVE_HEADER_LEN],
) -> Option<u32> {
    let count = quick_slot_count(version);
    let mut best: Option<(u32, SystemTime)> = None;
    for slot in 0..count {
        let Ok(filename) = quick_slot_filename(slot, version) else {
            continue;
        };
        let path = save_dir.join(filename);
        let metadata = match fs::metadata(&path) {
            Ok(metadata) if metadata.len() <= QUICK_SAVE_MAX_DAT_BYTES => metadata,
            _ => continue,
        };
        let modified = match metadata.modified() {
            Ok(time) => time,
            Err(_) => continue,
        };
        if read_quick_save_dat(&path, expected_header).is_err() {
            continue;
        }
        match &best {
            Some((best_slot, best_time)) => {
                if modified > *best_time
                    || (modified == *best_time && slot < *best_slot)
                {
                    best = Some((slot, modified));
                }
            }
            None => best = Some((slot, modified)),
        }
    }
    best.map(|(slot, _)| slot)
}

/// Quick-save rotation: `none -> 0`, otherwise advance by one wrapping after
/// the last slot.
pub fn next_quick_slot(current: Option<u32>, slot_count: u32) -> Option<u32> {
    if slot_count == 0 {
        return None;
    }
    Some(match current {
        None => 0,
        Some(slot) => (slot + 1) % slot_count,
    })
}

/// Parse/encode helpers for older-title `sosf.ini` cursor state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SosfIniState {
    /// Signed quick-save cursor, -1 = none.
    pub quick_cursor: i32,
    /// Signed auto-save cursor, -1 = none.
    pub auto_cursor: i32,
    /// Five other 4-byte values at offsets 8..27, preserved verbatim.
    pub other_fields: [u32; 5],
    /// Counted 2-byte values preserved verbatim.
    pub slots: Vec<u16>,
}

impl SosfIniState {
    pub fn rebuilt(quick_cursor: Option<u32>) -> Self {
        Self {
            quick_cursor: quick_cursor.map(|slot| slot as i32).unwrap_or(-1),
            auto_cursor: -1,
            other_fields: [0; 5],
            slots: Vec::new(),
        }
    }

    pub fn quick_cursor_slot(&self) -> Option<u32> {
        if self.quick_cursor < 0 {
            None
        } else {
            Some(self.quick_cursor as u32)
        }
    }

    pub fn set_quick_cursor(&mut self, cursor: Option<u32>) {
        self.quick_cursor = cursor.map(|slot| slot as i32).unwrap_or(-1);
    }
}

/// Parse `sosf.ini` keeping signed cursors and preserving all other fields.
pub fn parse_sosf_ini_state(data: &[u8]) -> Result<SosfIniState> {
    let raw = parse_sosf_ini(data)?;
    Ok(SosfIniState {
        quick_cursor: raw.fields[0] as i32,
        auto_cursor: raw.fields[1] as i32,
        other_fields: [
            raw.fields[2],
            raw.fields[3],
            raw.fields[4],
            raw.fields[5],
            raw.fields[6],
        ],
        slots: raw.slots,
    })
}

/// Encode older-title `sosf.ini` exactly (little-endian, 28 bytes + count +
/// `2*n` bytes).
pub fn encode_sosf_ini_state(state: &SosfIniState) -> Result<Vec<u8>> {
    let count = u32::try_from(state.slots.len())
        .map_err(|_| format_error("sosf.ini slot vector length exceeds u32"))?;
    let body = 28usize
        .checked_add(4)
        .and_then(|n| n.checked_add(state.slots.len().checked_mul(2)?))
        .ok_or_else(|| format_error("sosf.ini size overflow"))?;
    let mut out = Vec::with_capacity(body);
    out.extend_from_slice(&state.quick_cursor.to_le_bytes());
    out.extend_from_slice(&state.auto_cursor.to_le_bytes());
    for field in state.other_fields {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&count.to_le_bytes());
    for slot in &state.slots {
        out.extend_from_slice(&slot.to_le_bytes());
    }
    Ok(out)
}

/// Read `sosf.ini`; missing file returns `Ok(None)`, malformed file `Err`.
pub fn read_sosf_ini_state(save_dir: &Path) -> Result<Option<SosfIniState>> {
    let path = save_dir.join("sosf.ini");
    let metadata = match fs::metadata(&path) {
        Ok(metadata) => metadata,
        Err(exc) if exc.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(exc) => return Err(exc.into()),
    };
    if metadata.len() > 4 * 1024 * 1024 {
        return Err(format_error(format!(
            "sosf.ini is {} bytes; safety limit is 4 MiB",
            metadata.len()
        )));
    }
    let bytes = fs::read(&path)?;
    parse_sosf_ini_state(&bytes).map(Some)
}

/// Atomically write `sosf.ini` (used at exit for older titles).
pub fn write_sosf_ini_atomic(path: &Path, state: &SosfIniState) -> Result<()> {
    let bytes = encode_sosf_ini_state(state)?;
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let tmp = path.with_file_name(format!(
        ".sosf.ini.{}.tmp",
        std::process::id()
    ));
    if let Err(exc) = fs::write(&tmp, &bytes) {
        let _ = fs::remove_file(&tmp);
        return Err(exc.into());
    }
    if let Err(exc) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(exc.into());
    }
    Ok(())
}

/// Read the quick-load confirmation flag position from an `env.ini` byte
/// slice without constructing a whole parsed settings object. Returns false
/// when the file is missing/short (default off).
pub fn quick_load_confirmation_from_env_bytes(data: &[u8]) -> bool {
    if data.len() < QUICK_LOAD_CONFIRM_ENV_OFFSET_FROM_END {
        return false;
    }
    data[data.len() - QUICK_LOAD_CONFIRM_ENV_OFFSET_FROM_END] != 0
}

/// Return all existing quick-save `.dat`/`.bmp` paths for a version.
pub fn quick_save_paths(save_dir: &Path, version: (u8, u8)) -> Vec<PathBuf> {
    let count = quick_slot_count(version);
    let mut paths = Vec::new();
    for slot in 0..count {
        if let Ok(dat) = quick_slot_filename(slot, version) {
            paths.push(save_dir.join(dat));
        }
        if let Ok(bmp) = quick_slot_thumbnail_filename(slot, version) {
            paths.push(save_dir.join(bmp));
        }
    }
    paths
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QuickLoadError {
    NoQuickSave,
    QuickLoadFailed(String),
}

impl QuickLoadError {
    pub fn message(&self) -> &str {
        match self {
            Self::NoQuickSave => MessageId::QuickNone.text(),
            Self::QuickLoadFailed(_) => MessageId::QuickLoad.text(),
        }
    }

    pub fn detail(&self) -> Option<&str> {
        match self {
            Self::NoQuickSave => None,
            Self::QuickLoadFailed(detail) => Some(detail),
        }
    }

    pub fn code(&self) -> &'static str {
        match self {
            Self::NoQuickSave => "no_quick_save",
            Self::QuickLoadFailed(_) => "quick_load_failed",
        }
    }
}
