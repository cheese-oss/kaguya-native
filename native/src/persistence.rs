//! Own-format save slots, slot metadata and native config persistence.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use encoding_rs::SHIFT_JIS;
use serde_json::{Map, Value, json};

use crate::variables::ScriptVariable;
use crate::binary::{
    ByteReader, Diagnostic, KaguyaError, Result, check_count, format_error, info, json_hex, warn,
};
use crate::original_save::{
    OriginalSaveDat, OriginalSaveEntry, OriginalSaveFileError, OriginalSaveLoadInfo,
    ORIGINAL_SAVE_BANNER_LEN, ORIGINAL_SAVE_MAX_DAT_BYTES, ORIGINAL_SAVE_VARIABLE_COUNT,
    decode_original_cp932, encode_original_bmp_frame, encode_original_cp932,
    encode_original_save_dat, original_slot_bmp_filename, original_slot_dat_filename,
    original_slot_location, parse_original_slot_filename,
    parse_original_save_dat_with_banner, read_original_save_entry,
    read_original_save_entry_with_timezone, resolve_modal_export_save_point_offset,
    resolve_original_export_save_point,
};
use crate::gallery::GalleryUnlockState;
use crate::render::FrameBuffer;
use crate::runtime::HeadlessRuntime;

pub const MAX_SLOTS: u32 = 20;
/// v5.7 screen: slots on one normal page, and in each quick/auto family.
pub const V57_PAGE_SLOTS: u32 = 6;
/// v5.7 screen: page numbers run 1..=1000.
pub const V57_MAX_PAGE: u32 = 1000;

/// Highest logical slot of a family in a v5.7 game. Normal slot `n` is
/// component `(n - 1) % 6 + 1` of page `(n - 1) / 6 + 1`.
pub fn v57_max_slots_for_family(family: SlotFamily) -> u32 {
    match family {
        SlotFamily::Normal => V57_MAX_PAGE * V57_PAGE_SLOTS,
        SlotFamily::Quick | SlotFamily::Auto => V57_PAGE_SLOTS,
    }
}
/// v5.8 capacities: normal 50 pages x 8 rows; quick/auto 8 single-page
/// family slots. Legacy `MAX_SLOTS` remains for old-call APIs.
pub const V58_NORMAL_MAX_SLOTS: u32 = 400;
pub const V58_QUICK_AUTO_MAX_SLOTS: u32 = 8;

pub fn v58_max_slots_for_family(family: SlotFamily) -> u32 {
    match family {
        SlotFamily::Normal => V58_NORMAL_MAX_SLOTS,
        SlotFamily::Quick | SlotFamily::Auto => V58_QUICK_AUTO_MAX_SLOTS,
    }
}
pub const SLOT_FORMAT: &str = "kaguya-headless-slot-v1";
pub const CONFIG_FORMAT: &str = "kaguya-native-config-v1";
/// Native config schema version written by current builds (3). Versions 1 and
/// 2 saved a default of 2 skip-delay frames, which loads as 0 so that skip
/// passes one line per update. Keys that are no longer used, such as
/// `auto_delay_frames`, `auto_mode` and `skip_mode`, are ignored in any version.
pub const CONFIG_VERSION: u32 = 3;
pub const SAVE_DIR_ENV: &str = "KAGUYA_SAVE_DIR";
pub const CONFIG_FILE_NAME: &str = "native_config.json";
pub const MAX_STATE_FILE_BYTES: u64 = 64 * 1024 * 1024;
pub const LEGACY_NORMAL_SLOT_PATTERN: &str = "save%04d_??.dat";
pub const LEGACY_NORMAL_SLOT_COMPONENT_PATTERN: &str = "save%04d_%02d.dat";
pub const LEGACY_NORMAL_SLOT_COMPONENTS: u32 = 6;
pub const LEGACY_QUICK_SLOT_PATTERN: &str = "qsave%02d.dat";
pub const LEGACY_AUTO_SLOT_PATTERN: &str = "asave%02d.dat";
pub const LEGACY_NORMAL_BASE_PREFIX: &str = "save%04d_";
pub const LEGACY_TIMESTAMP_FORMAT: &str = "%02d/%02d/%02d %02d:%02d";
pub const LEGACY_NORMAL_SLOT_INDEX_GUARD: u32 = 1001;
pub const LEGACY_FINFO_FILENAME: &str = "finfo.ini";
pub const LEGACY_ENV_FILENAME: &str = "env.ini";
pub const LEGACY_UNREAD_FILENAME: &str = "unread.ini";
pub const LEGACY_SECRET_FILENAME: &str = "secret.ini";
pub const LEGACY_GLOBAL_FILENAME: &str = "global.ini";
pub const LEGACY_CONFIG_FILENAMES: [&str; 5] = [
    "env.ini",
    "global.ini",
    "secret.ini",
    "unread.ini",
    "sosf.ini",
];
pub const MAX_LEGACY_FINFO_BYTES: u64 = 64 * 1024 * 1024;
pub const MAX_LEGACY_CONFIG_BYTES: u64 = 4 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SlotFamily {
    Normal,
    Quick,
    Auto,
}

impl SlotFamily {
    pub fn original_pattern(self) -> &'static str {
        match self {
            SlotFamily::Normal => LEGACY_NORMAL_SLOT_PATTERN,
            SlotFamily::Quick => LEGACY_QUICK_SLOT_PATTERN,
            SlotFamily::Auto => LEGACY_AUTO_SLOT_PATTERN,
        }
    }
    pub fn own_prefix(self) -> &'static str {
        match self {
            SlotFamily::Normal => "slot_",
            SlotFamily::Quick => "qslot_",
            SlotFamily::Auto => "aslot_",
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            SlotFamily::Normal => "normal",
            SlotFamily::Quick => "quick",
            SlotFamily::Auto => "auto",
        }
    }
    pub fn filename(self, slot: u32) -> String {
        format!("{}{:04}.json", self.own_prefix(), slot)
    }
    pub fn thumbnail_filename(self, slot: u32) -> String {
        format!("{}{:04}.png", self.own_prefix(), slot)
    }
}

/// Format the save timestamp pattern `%02d/%02d/%02d %02d:%02d`.
pub fn format_legacy_timestamp(
    year: i32,
    month: i32,
    day: i32,
    hour: i32,
    minute: i32,
) -> String {
    format!("{year:02}/{month:02}/{day:02} {hour:02}:{minute:02}")
}

/// Format full-year local date/time fields as `YY/MM/DD HH:MM` (year mod 100,
/// zero-padded two-digit fields, seconds truncated).
pub fn format_local_datetime_parts(
    year: i32,
    month: i32,
    day: i32,
    hour: i32,
    minute: i32,
) -> String {
    format_legacy_timestamp(
        year.rem_euclid(100),
        month,
        day,
        hour,
        minute,
    )
}

#[cfg(unix)]
mod local_time_ffi {
    use std::ffi::{c_char, c_int, c_long};

    #[repr(C)]
    pub struct Tm {
        pub tm_sec: c_int,
        pub tm_min: c_int,
        pub tm_hour: c_int,
        pub tm_mday: c_int,
        pub tm_mon: c_int,
        pub tm_year: c_int,
        pub tm_wday: c_int,
        pub tm_yday: c_int,
        pub tm_isdst: c_int,
        pub tm_gmtoff: c_long,
        pub tm_zone: *const c_char,
    }

    unsafe extern "C" {
        pub fn tzset();
        pub fn localtime_r(timep: *const i64, result: *mut Tm) -> *mut Tm;
        pub fn mktime(timeptr: *mut Tm) -> c_long;
    }

    pub fn local_ymdhm_to_unix(
        year: i32,
        month: i32,
        day: i32,
        hour: i32,
        minute: i32,
    ) -> Option<i64> {
        // SAFETY: `tzset` refreshes libc timezone state from `TZ`/system
        // zoneinfo; `mktime` consumes the initialized caller-owned `Tm` and
        // returns -1 only on conversion failure for our valid calendar fields.
        unsafe {
            tzset();
            let mut tm: Tm = std::mem::zeroed();
            tm.tm_year = year - 1900;
            tm.tm_mon = month - 1;
            tm.tm_mday = day;
            tm.tm_hour = hour;
            tm.tm_min = minute;
            tm.tm_sec = 0;
            tm.tm_isdst = -1;
            let result = mktime(&mut tm);
            if result == -1 {
                // Validate the round trip so legitimate pre-epoch times do not
                // get rejected while invalid dates do.
                let mut check: Tm = std::mem::zeroed();
                if localtime_r(&result, &mut check).is_null()
                    || check.tm_year != tm.tm_year
                    || check.tm_mon != tm.tm_mon
                    || check.tm_mday != tm.tm_mday
                    || check.tm_hour != tm.tm_hour
                    || check.tm_min != tm.tm_min
                {
                    return None;
                }
            }
            Some(result as i64)
        }
    }

    pub fn local_ymdhm(seconds: i64) -> Option<(i32, i32, i32, i32, i32)> {
        // SAFETY: `tzset` updates libc's timezone state from the host
        // environment (`TZ`/system zoneinfo); `localtime_r` writes into the
        // zero-initialized caller-owned `Tm` and is thread-safe.
        unsafe {
            tzset();
            let mut tm: Tm = std::mem::zeroed();
            if localtime_r(&seconds, &mut tm).is_null() {
                return None;
            }
            Some((
                tm.tm_year + 1900,
                tm.tm_mon + 1,
                tm.tm_mday,
                tm.tm_hour,
                tm.tm_min,
            ))
        }
    }
}

fn civil_ymdhm_from_unix(seconds: i64) -> (i32, i32, i32, i32, i32) {
    let days = seconds.div_euclid(86_400);
    let secs_of_day = seconds.rem_euclid(86_400);
    let hour = (secs_of_day / 3600) as i32;
    let minute = ((secs_of_day % 3600) / 60) as i32;
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let mut year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    if month <= 2 {
        year += 1;
    }
    (year as i32, month as i32, day as i32, hour, minute)
}

/// Convert a UTC Unix timestamp with an explicit local offset (seconds east of
/// UTC) to the `YY/MM/DD HH:MM` display format. Pure helper for deterministic
/// timezone tests without mutating process-global `TZ`.
pub fn format_unix_timestamp_with_offset(seconds: i64, offset_seconds: i64) -> String {
    let (year, month, day, hour, minute) =
        civil_ymdhm_from_unix(seconds.saturating_add(offset_seconds));
    format_local_datetime_parts(year, month, day, hour, minute)
}

/// Convert Unix seconds to local-time `YY/MM/DD HH:MM` using the host OS
/// timezone database (`localtime_r`, honoring `TZ`). Falls back to UTC only if
/// libc localtime conversion is unavailable.
pub fn format_unix_timestamp_local(seconds: i64) -> String {
    #[cfg(unix)]
    if let Some((year, month, day, hour, minute)) = local_time_ffi::local_ymdhm(seconds) {
        return format_local_datetime_parts(year, month, day, hour, minute);
    }
    format_unix_timestamp_with_offset(seconds, 0)
}

/// Current host local wall-clock timestamp formatted `YY/MM/DD HH:MM`.
pub fn current_local_timestamp() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs() as i64)
        .unwrap_or(0);
    format_unix_timestamp_local(seconds)
}

/// Current host local wall-clock timestamp with an injectable epoch override
/// for deterministic tests.
pub fn current_local_timestamp_at(epoch_seconds: Option<i64>) -> String {
    match epoch_seconds {
        Some(seconds) => format_unix_timestamp_local(seconds),
        None => current_local_timestamp(),
    }
}

fn days_in_month(year: i32, month: i32) -> Option<u32> {
    let days = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap { 29 } else { 28 }
        }
        _ => return None,
    };
    Some(days)
}

/// Strictly parse the native stored timestamp `YY/MM/DD HH:MM` (2-digit year
/// convention `2000 + YY`) with calendar and clock range validation.
pub fn parse_stored_timestamp(date: &str) -> Option<(i32, i32, i32, i32, i32)> {
    let bytes = date.as_bytes();
    if bytes.len() != 14 {
        return None;
    }
    let digit = |index: usize| -> Option<i32> {
        let b = *bytes.get(index)?;
        if b.is_ascii_digit() {
            Some(i32::from(b - b'0'))
        } else {
            None
        }
    };
    if bytes[2] != b'/' || bytes[5] != b'/' || bytes[8] != b' ' || bytes[11] != b':' {
        return None;
    }
    let yy = digit(0)? * 10 + digit(1)?;
    let month = digit(3)? * 10 + digit(4)?;
    let day = digit(6)? * 10 + digit(7)?;
    let hour = digit(9)? * 10 + digit(10)?;
    let minute = digit(12)? * 10 + digit(13)?;
    let year = 2000 + yy;
    if !(1..=12).contains(&month) {
        return None;
    }
    let max_day = days_in_month(year, month)?;
    if day < 1 || day > max_day as i32 {
        return None;
    }
    if !(0..=23).contains(&hour) || !(0..=59).contains(&minute) {
        return None;
    }
    Some((year, month, day, hour, minute))
}

/// Strict syntax/range validator for stored native `metadata.date` values.
pub fn is_valid_stored_timestamp(date: &str) -> bool {
    parse_stored_timestamp(date).is_some()
}

fn civil_days_from_ymd(year: i32, month: i32, day: i32) -> i64 {
    let y = i64::from(year) - if month <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = i64::from(month) + if month > 2 { -3 } else { 9 };
    let doy = (153 * mp + 2) / 5 + i64::from(day) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Convert a stored native `YY/MM/DD HH:MM` local timestamp to Unix seconds
/// using an explicit offset east of UTC. Pure helper for deterministic tests.
pub fn stored_timestamp_to_epoch_with_offset(date: &str, offset_seconds: i64) -> Option<i64> {
    let (year, month, day, hour, minute) = parse_stored_timestamp(date)?;
    let days = civil_days_from_ymd(year, month, day);
    Some(
        days.saturating_mul(86_400)
            + i64::from(hour) * 3600
            + i64::from(minute) * 60
            - offset_seconds,
    )
}

/// Convert a stored native `YY/MM/DD HH:MM` timestamp interpreted in the host
/// local timezone (`TZ`/system zoneinfo) to Unix seconds.
pub fn stored_timestamp_to_epoch_local(date: &str) -> Option<i64> {
    let (year, month, day, hour, minute) = parse_stored_timestamp(date)?;
    #[cfg(unix)]
    if let Some(seconds) = local_time_ffi::local_ymdhm_to_unix(year, month, day, hour, minute) {
        return Some(seconds);
    }
    stored_timestamp_to_epoch_with_offset(date, 0)
}

/// Set a file's access/modification time to exact Unix seconds.
#[cfg(unix)]
pub fn set_file_mtime_unix(path: &Path, seconds: i64) -> Result<()> {
    use std::ffi::{CString, c_char, c_int, c_long};

    #[repr(C)]
    struct Timespec {
        tv_sec: c_long,
        tv_nsec: c_long,
    }
    unsafe extern "C" {
        fn utimensat(
            dirfd: c_int,
            pathname: *const c_char,
            times: *const Timespec,
            flags: c_int,
        ) -> c_int;
    }
    let c_path = CString::new(path.to_string_lossy().as_bytes())
        .map_err(|_| format_error("path contains interior NUL; cannot set mtime"))?;
    let times = [
        Timespec {
            tv_sec: seconds as c_long,
            tv_nsec: 0,
        },
        Timespec {
            tv_sec: seconds as c_long,
            tv_nsec: 0,
        },
    ];
    // SAFETY: `c_path` and `times` are valid for the duration of the call;
    // AT_FDCWD is -100 on Linux.
    let result = unsafe { utimensat(-100, c_path.as_ptr(), times.as_ptr(), 0) };
    if result != 0 {
        return Err(KaguyaError::Value(format!(
            "utimensat failed for {}: {}",
            path.display(),
            std::io::Error::last_os_error()
        )));
    }
    Ok(())
}

#[cfg(not(unix))]
pub fn set_file_mtime_unix(_path: &Path, _seconds: i64) -> Result<()> {
    Err(format_error(
        "setting original save mtime is unsupported on this platform",
    ))
}

pub fn legacy_normal_slot_base_prefix(slot: u32) -> String {
    format!("save{slot:04}_")
}

pub fn legacy_pattern_summary() -> Value {
    json!({
        "normal_pattern": LEGACY_NORMAL_SLOT_PATTERN,
        "quick_pattern": LEGACY_QUICK_SLOT_PATTERN,
        "auto_pattern": LEGACY_AUTO_SLOT_PATTERN,
        "normal_base_prefix": LEGACY_NORMAL_BASE_PREFIX,
        "timestamp_format": LEGACY_TIMESTAMP_FORMAT,
        "normal_slot_index_guard": LEGACY_NORMAL_SLOT_INDEX_GUARD,
        "finfo_ini": LEGACY_FINFO_FILENAME,
        "config_files": LEGACY_CONFIG_FILENAMES,
        "original_payload_encoding": "unsupported",
        "native_slot_format": SLOT_FORMAT,
    })
}

fn decode_legacy_cp932(bytes: &[u8]) -> String {
    let (decoded, _) = SHIFT_JIS.decode_without_bom_handling(bytes);
    decoded.into_owned()
}

/// Key-byte function `K(j)`: `picture key[j]` with `0x00` substituted by
/// `0xFF`.
pub fn picture_key_byte_zero_substituted(key: &[u8], index: usize) -> Option<u8> {
    key.get(index).map(|byte| if *byte == 0 { 0xFF } else { *byte })
}

/// Decode a 64-byte `global.ini` (32 little-endian u16 words) using the
/// zero-substituted picture key slices (`K(i)` low, `K(L/2+i)` high).
pub fn decode_global_word(key: &[u8], index: usize) -> Option<u16> {
    let low = u16::from(picture_key_byte_zero_substituted(key, index)?);
    let half = key.len() / 2;
    let high = u16::from(picture_key_byte_zero_substituted(key, half + index)?);
    Some(low | (high << 8))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FinfoLayout {
    V57Old,
    V58New,
}

impl FinfoLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::V57Old => "v57_old",
            Self::V58New => "v58_new",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinfoEntry {
    pub name: String,
    pub data_offset: u32,
    pub payload_size: u32,
    pub flags: u16,
    pub marker: Option<u8>,
    pub reserved: Option<u32>,
}

impl FinfoEntry {
    pub fn to_json(&self) -> Value {
        json!({
            "name": self.name,
            "data_offset": self.data_offset,
            "payload_size": self.payload_size,
            "flags": self.flags,
            "marker": self.marker,
            "reserved": self.reserved,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinfoArchive {
    pub archive_label: String,
    pub key: Option<String>,
    pub entry_region_bytes: u32,
    pub entry_count: u32,
    pub archive_mtime: u64,
    pub archive_size: u64,
    pub format_version: u32,
    pub entries: Vec<FinfoEntry>,
}

impl FinfoArchive {
    pub fn to_json(&self) -> Value {
        json!({
            "archive_label": self.archive_label,
            "key": self.key,
            "entry_region_bytes": self.entry_region_bytes,
            "entry_count": self.entry_count,
            "archive_mtime": self.archive_mtime,
            "archive_size": self.archive_size,
            "format_version": self.format_version,
            "entries": self.entries.iter().map(FinfoEntry::to_json).collect::<Vec<_>>(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FinfoIni {
    pub layout: FinfoLayout,
    pub total_entry_count: u32,
    pub archives: Vec<FinfoArchive>,
}

impl FinfoIni {
    pub fn to_json(&self) -> Value {
        json!({
            "layout": self.layout.as_str(),
            "total_entry_count": self.total_entry_count,
            "archive_count": self.archives.len(),
            "archives": self.archives.iter().map(FinfoArchive::to_json).collect::<Vec<_>>(),
        })
    }
}

fn parse_finfo_old(data: &[u8]) -> Result<FinfoIni> {
    let mut reader = ByteReader::new(data, 0);
    let total_entry_count = reader.u32("finfo total entry count")?;
    let mut archives = Vec::new();
    let mut sum_entries: u64 = 0;
    while !reader.eof() {
        let archive_label_len = reader.u8("finfo old archive name length")? as usize;
        let name_raw = reader.read(archive_label_len, "finfo old archive name")?;
        let archive_label = decode_legacy_cp932(name_raw);
        let key_len = reader.u8("finfo old archive key length")? as usize;
        let key_raw = reader.read(key_len, "finfo old archive key")?;
        let key = Some(decode_legacy_cp932(key_raw));
        let entry_region_bytes = reader.u32("finfo old entry region bytes")?;
        let entry_count = reader.u32("finfo old entry count")?;
        let archive_mtime = reader.u64("finfo old archive mtime")?;
        let archive_size = u64::from(reader.u32("finfo old archive size")?);
        let format_version = reader.u32("finfo old format version")?;
        if format_version != 6 {
            return Err(format_error(format!(
                "finfo old archive {archive_label:?} format version {format_version}, expected 6"
            )));
        }
        check_count(
            i64::from(entry_count),
            12,
            reader.remaining(),
            "finfo old entries",
        )?;
        let region_start = reader.offset();
        let mut entries = Vec::with_capacity(entry_count as usize);
        for _ in 0..entry_count {
            let name_len = reader.u16("finfo old entry name length")? as usize;
            let raw_name = reader.read(name_len, "finfo old entry name")?;
            let name = decode_legacy_cp932(raw_name);
            let data_offset = reader.u32("finfo old entry payload offset")?;
            let payload_size = reader.u32("finfo old entry payload size")?;
            let flags = reader.u16("finfo old entry flags")?;
            entries.push(FinfoEntry {
                name,
                data_offset,
                payload_size,
                flags,
                marker: None,
                reserved: None,
            });
        }
        let consumed = reader.offset().saturating_sub(region_start);
        if consumed != entry_region_bytes as usize {
            return Err(format_error(format!(
                "finfo old archive {archive_label:?} entry region consumed {consumed} bytes, declared {entry_region_bytes}"
            )));
        }
        sum_entries = sum_entries.saturating_add(u64::from(entry_count));
        archives.push(FinfoArchive {
            archive_label,
            key,
            entry_region_bytes,
            entry_count,
            archive_mtime,
            archive_size,
            format_version,
            entries,
        });
    }
    if sum_entries != u64::from(total_entry_count) {
        return Err(format_error(format!(
            "finfo old total entry count {total_entry_count} does not match summed archive entries {sum_entries}"
        )));
    }
    Ok(FinfoIni {
        layout: FinfoLayout::V57Old,
        total_entry_count,
        archives,
    })
}

fn parse_finfo_new(data: &[u8]) -> Result<FinfoIni> {
    let mut reader = ByteReader::new(data, 0);
    let total_entry_count = reader.u32("finfo total entry count")?;
    let mut archives = Vec::new();
    let mut sum_entries: u64 = 0;
    while !reader.eof() {
        let archive_label_len = reader.u8("finfo new archive name length")? as usize;
        let name_raw = reader.read(archive_label_len, "finfo new archive name")?;
        let archive_label = decode_legacy_cp932(name_raw);
        let archive_mtime = reader.u64("finfo new archive mtime")?;
        let archive_size = reader.u64("finfo new archive size")?;
        let format_version = reader.u32("finfo new format version")?;
        if format_version != 6 {
            return Err(format_error(format!(
                "finfo new archive {archive_label:?} format version {format_version}, expected 6"
            )));
        }
        let entry_count = reader.u32("finfo new entry count")?;
        let entry_region_bytes = reader.u32("finfo new entry region bytes")?;
        check_count(
            i64::from(entry_count),
            17,
            reader.remaining(),
            "finfo new entries",
        )?;
        let region_start = reader.offset();
        let mut entries = Vec::with_capacity(entry_count as usize);
        for _ in 0..entry_count {
            let marker = reader.u8("finfo new entry marker")?;
            let name_len = reader.u16("finfo new entry name length")? as usize;
            let raw_name = reader.read(name_len, "finfo new entry name")?;
            let name = decode_legacy_cp932(raw_name);
            let data_offset = reader.u32("finfo new entry payload offset")?;
            let reserved = reader.u32("finfo new entry reserved")?;
            let payload_size = reader.u32("finfo new entry payload size")?;
            let flags = reader.u16("finfo new entry flags")?;
            entries.push(FinfoEntry {
                name,
                data_offset,
                payload_size,
                flags,
                marker: Some(marker),
                reserved: Some(reserved),
            });
        }
        let consumed = reader.offset().saturating_sub(region_start);
        if consumed != entry_region_bytes as usize {
            return Err(format_error(format!(
                "finfo new archive {archive_label:?} entry region consumed {consumed} bytes, declared {entry_region_bytes}"
            )));
        }
        sum_entries = sum_entries.saturating_add(u64::from(entry_count));
        archives.push(FinfoArchive {
            archive_label,
            key: None,
            entry_region_bytes,
            entry_count,
            archive_mtime,
            archive_size,
            format_version,
            entries,
        });
    }
    if sum_entries != u64::from(total_entry_count) {
        return Err(format_error(format!(
            "finfo new total entry count {total_entry_count} does not match summed archive entries {sum_entries}"
        )));
    }
    Ok(FinfoIni {
        layout: FinfoLayout::V58New,
        total_entry_count,
        archives,
    })
}

/// Parse `finfo.ini` v5.7-old and v5.8-new archive-index cache layouts.
pub fn parse_finfo_ini(data: &[u8]) -> Result<FinfoIni> {
    match parse_finfo_old(data) {
        Ok(parsed) => Ok(parsed),
        Err(old_err) => match parse_finfo_new(data) {
            Ok(parsed) => Ok(parsed),
            Err(new_err) => Err(format_error(format!(
                "finfo.ini matched neither known layout (v5.7-old: {old_err}; v5.8-new: {new_err})"
            ))),
        },
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnreadLayout {
    Old2Section,
    New3Section,
}

impl UnreadLayout {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Old2Section => "old_2_section",
            Self::New3Section => "new_3_section",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnreadFlags {
    pub command_read: Vec<u8>,
    pub choice_read: Vec<u8>,
    pub message_read: Vec<u8>,
    pub layout: UnreadLayout,
    /// Old builds have only two flag sections; their table mapping is not
    /// known, so this records that the first two sections were interpreted as
    /// command/choice with message left empty.
    pub old_section_mapping_unknown: bool,
}

impl UnreadFlags {
    pub fn command_count(&self) -> usize {
        self.command_read.len()
    }
    pub fn choice_count(&self) -> usize {
        self.choice_read.len()
    }
    pub fn message_count(&self) -> usize {
        self.message_read.len()
    }
    pub fn command_is_read(&self, index: usize) -> bool {
        self.command_read.get(index).copied().unwrap_or(0) != 0
    }
    pub fn to_json(&self) -> Value {
        json!({
            "layout": self.layout.as_str(),
            "section_count": if self.layout == UnreadLayout::New3Section { 3 } else { 2 },
            "old_section_mapping_unknown": self.old_section_mapping_unknown,
            "command_count": self.command_read.len(),
            "choice_count": self.choice_read.len(),
            "message_count": self.message_read.len(),
            "command_read_count": self.command_read.iter().filter(|v| **v != 0).count(),
            "choice_read_count": self.choice_read.iter().filter(|v| **v != 0).count(),
            "message_read_count": self.message_read.iter().filter(|v| **v != 0).count(),
        })
    }
}

fn validate_read_flags(bytes: &[u8], what: &str) -> Result<()> {
    if let Some((index, value)) = bytes.iter().enumerate().find(|(_, value)| **value > 1) {
        return Err(format_error(format!(
            "{what} entry {index} has non-boolean value {value}"
        )));
    }
    Ok(())
}

fn parse_unread_section(reader: &mut ByteReader<'_>, what: &str) -> Result<Vec<u8>> {
    let count = reader.u32(&format!("unread {what} count"))?;
    check_count(
        i64::from(count),
        1,
        reader.remaining(),
        &format!("unread {what} flags"),
    )?;
    let bytes = reader
        .read(count as usize, &format!("unread {what} flags"))?
        .to_vec();
    validate_read_flags(&bytes, &format!("unread {what}"))?;
    Ok(bytes)
}

/// Parse `unread.ini` raw `u32 count + count bytes` sections: old A/B use two
/// sections and new C/D use three sections; no magic/checksum exists.
pub fn parse_unread_ini(data: &[u8]) -> Result<UnreadFlags> {
    let mut reader = ByteReader::new(data, 0);
    let command_read = parse_unread_section(&mut reader, "command")?;
    let choice_read = parse_unread_section(&mut reader, "choice")?;
    if reader.eof() {
        return Ok(UnreadFlags {
            command_read,
            choice_read,
            message_read: Vec::new(),
            layout: UnreadLayout::Old2Section,
            old_section_mapping_unknown: true,
        });
    }
    let message_read = parse_unread_section(&mut reader, "message")?;
    if !reader.eof() {
        return Err(format_error(format!(
            "unread.ini has {} trailing byte(s) after flag sections",
            reader.remaining()
        )));
    }
    Ok(UnreadFlags {
        command_read,
        choice_read,
        message_read,
        layout: UnreadLayout::New3Section,
        old_section_mapping_unknown: false,
    })
}

impl UnreadFlags {
    /// Nonzero section-0 entries in ascending command-ID order.
    pub fn read_command_ids(&self) -> Vec<u32> {
        self.command_read
            .iter()
            .enumerate()
            .filter_map(|(index, value)| {
                (*value != 0)
                    .then(|| u32::try_from(index).ok())
                    .flatten()
            })
            .collect()
    }
}

/// Encode `unread.ini` raw `u32 count + bytes` sections for either
/// the old 2-section or new 3-section layout. Flags must be 0/1.
pub fn encode_unread_ini(flags: &UnreadFlags, layout: UnreadLayout) -> Result<Vec<u8>> {
    for (name, bytes) in [
        ("command", flags.command_read.as_slice()),
        ("choice", flags.choice_read.as_slice()),
        ("message", flags.message_read.as_slice()),
    ] {
        validate_read_flags(bytes, &format!("unread {name}"))?;
    }
    let mut out = Vec::new();
    let sections: Vec<&[u8]> = match layout {
        UnreadLayout::Old2Section => vec![
            flags.command_read.as_slice(),
            flags.choice_read.as_slice(),
        ],
        UnreadLayout::New3Section => vec![
            flags.command_read.as_slice(),
            flags.choice_read.as_slice(),
            flags.message_read.as_slice(),
        ],
    };
    for section in sections {
        let count = u32::try_from(section.len())
            .map_err(|_| format_error("unread.ini section length exceeds u32"))?;
        out.extend_from_slice(&count.to_le_bytes());
        out.extend_from_slice(section);
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecretIni {
    /// Raw serialized stream bytes for secret objects in registry order.
    pub array1: Vec<u8>,
    pub array2: Vec<u8>,
    /// Decoded boolean truth flags for the two streams (keyed when a picture key
    /// was supplied; otherwise best-effort raw nonzero markers).
    pub flags1: Vec<bool>,
    pub flags2: Vec<bool>,
    pub keyed_decode: bool,
}

impl SecretIni {
    pub fn to_json(&self) -> Value {
        json!({
            "count1": self.array1.len(),
            "count2": self.array2.len(),
            "flags1_true": self.flags1.iter().filter(|v| **v).count(),
            "flags2_true": self.flags2.iter().filter(|v| **v).count(),
            "keyed_decode": self.keyed_decode,
            "array1_nonzero": self.array1.iter().filter(|v| **v != 0).count(),
            "array2_nonzero": self.array2.iter().filter(|v| **v != 0).count(),
            "array1": self.array1,
            "array2": self.array2,
            "flags1": self.flags1,
            "flags2": self.flags2,
            "meaning_unknown": true,
        })
    }
}

fn decode_secret_stream(raw: &[u8], key: Option<&[u8]>) -> Vec<bool> {
    match key {
        Some(key) => raw
            .iter()
            .enumerate()
            .map(|(index, byte)| {
                *byte != 0
                    && picture_key_byte_zero_substituted(key, index)
                        .map(|expected| *byte == expected)
                        .unwrap_or(false)
            })
            .collect(),
        None => raw.iter().map(|byte| *byte != 0).collect(),
    }
}

/// Parse `secret.ini` two keyed flag streams (`u32 count + bytes`
/// each). Without a key, truth flags are best-effort raw nonzero markers.
pub fn parse_secret_ini(data: &[u8]) -> Result<SecretIni> {
    parse_secret_ini_with_key(data, None)
}

/// Parse `secret.ini` and decode truth flags using the zero-substituted picture key
/// (`K(base+i)`, base=0).
pub fn parse_secret_ini_with_key(data: &[u8], key: Option<&[u8]>) -> Result<SecretIni> {
    let mut reader = ByteReader::new(data, 0);
    let count1 = reader.u32("secret.ini count1")?;
    check_count(
        i64::from(count1),
        1,
        reader.remaining(),
        "secret.ini array1",
    )?;
    let array1 = reader.read(count1 as usize, "secret.ini array1")?.to_vec();
    let count2 = reader.u32("secret.ini count2")?;
    check_count(
        i64::from(count2),
        1,
        reader.remaining(),
        "secret.ini array2",
    )?;
    let array2 = reader.read(count2 as usize, "secret.ini array2")?.to_vec();
    if !reader.eof() {
        return Err(format_error(format!(
            "secret.ini has {} trailing byte(s) after two keyed streams",
            reader.remaining()
        )));
    }
    let flags1 = decode_secret_stream(&array1, key);
    let flags2 = decode_secret_stream(&array2, key);
    Ok(SecretIni {
        array1,
        array2,
        flags1,
        flags2,
        keyed_decode: key.is_some(),
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyGlobalIni {
    pub words: Vec<u16>,
}

impl LegacyGlobalIni {
    pub fn to_json(&self) -> Value {
        json!({
            "word_count": self.words.len(),
            "words": self.words,
            "non_zero_words": self.words.iter().filter(|w| **w != 0).count(),
            "word_meanings_unknown": true,
        })
    }
}

/// Decode the 64-byte `global.ini` 32-word table using the
/// zero-substituted picture key low/high slices (`K(i)` / `K(L/2+i)`).
pub fn parse_global_ini(data: &[u8], picture_key: &[u8]) -> Result<LegacyGlobalIni> {
    if data.len() != 64 {
        return Err(format_error(format!(
            "global.ini must be exactly 64 bytes (32 u16 words), got {}",
            data.len()
        )));
    }
    if picture_key.len() < 64 || picture_key.len() % 2 != 0 {
        return Err(format_error(format!(
            "global.ini picture key length {} must be even and at least 64 bytes for the XOR mapping",
            picture_key.len()
        )));
    }
    let mut words = Vec::with_capacity(32);
    for index in 0..32usize {
        let raw = u16::from_le_bytes([data[index * 2], data[index * 2 + 1]]);
        let key_word = decode_global_word(picture_key, index).ok_or_else(|| {
            format_error(format!("global.ini picture key slice unavailable at word {index}"))
        })?;
        words.push(raw ^ key_word);
    }
    Ok(LegacyGlobalIni { words })
}

/// Encode 32 words with the global.ini XOR transform (for synthetic
/// round-trip validation/tests only; native persistence never writes this file).
pub fn encode_global_ini(words: &[u16; 32], picture_key: &[u8]) -> Result<Vec<u8>> {
    if picture_key.len() < 64 || picture_key.len() % 2 != 0 {
        return Err(format_error(format!(
            "global.ini picture key length {} must be even and at least 64 bytes",
            picture_key.len()
        )));
    }
    let mut out = Vec::with_capacity(64);
    for (index, word) in words.iter().enumerate() {
        let key_word = decode_global_word(picture_key, index).unwrap();
        out.extend_from_slice(&(word ^ key_word).to_le_bytes());
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacySaveFileState {
    pub fields: [u32; 7],
    pub slots: Vec<u16>,
}

impl LegacySaveFileState {
    pub fn to_json(&self) -> Value {
        json!({
            "fields": self.fields,
            "slot_count": self.slots.len(),
            "slots": self.slots,
            "field_meanings_unknown": true,
            "old_build_only": true,
        })
    }
}

/// Parse old-build `sosf.ini`: seven raw u32 fields followed
/// by a counted u16 vector (`28 + 4 + 2*count` bytes). New builds do not
/// persist this file.
pub fn parse_sosf_ini(data: &[u8]) -> Result<LegacySaveFileState> {
    let mut reader = ByteReader::new(data, 0);
    let mut fields = [0u32; 7];
    for (index, field) in fields.iter_mut().enumerate() {
        *field = reader.u32(&format!("sosf.ini field +0x{:02X}", 4 + index * 4))?;
    }
    let count = reader.u32("sosf.ini u16 vector count")?;
    check_count(
        i64::from(count),
        2,
        reader.remaining(),
        "sosf.ini u16 vector",
    )?;
    let mut slots = Vec::with_capacity(count as usize);
    for _ in 0..count {
        slots.push(reader.u16("sosf.ini u16 vector entry")?);
    }
    if !reader.eof() {
        return Err(format_error(format!(
            "sosf.ini has {} trailing byte(s) after u16 vector",
            reader.remaining()
        )));
    }
    Ok(LegacySaveFileState { fields, slots })
}

/// Encode old-build `sosf.ini` (little-endian).
pub fn encode_sosf_ini(state: &LegacySaveFileState) -> Result<Vec<u8>> {
    let count = u32::try_from(state.slots.len())
        .map_err(|_| format_error("sosf.ini slot vector length exceeds u32"))?;
    let mut out = Vec::with_capacity(32 + state.slots.len() * 2);
    for field in state.fields {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out.extend_from_slice(&count.to_le_bytes());
    for slot in &state.slots {
        out.extend_from_slice(&slot.to_le_bytes());
    }
    Ok(out)
}

pub const ENV_INI_MAX_BYTES: usize = 64 * 1024;
pub const ENV_DEFAULT_TEXT_SPEED: i32 = 2;
pub const ENV_DEFAULT_OPTIONS_BITMASK: u32 = 1;
pub const ENV_DEFAULT_AUTO_WAIT: i32 = 1;
pub const ENV_DEFAULT_WINDOW_TRANSPARENCY: i32 = 166;
pub const ENV_DEFAULT_ALTERNATE_TRANSPARENCY: i32 = 102;
pub const ENV_DEFAULT_UNREAD_COLOR: [u8; 3] = [255, 255, 255];
pub const ENV_DEFAULT_READ_COLOR: [u8; 3] = [245, 255, 99];
pub const ENV_DEFAULT_EFFECT_SPEED: i32 = 2;
pub const ENV_DEFAULT_MOVIE_VOLUME: i32 = 50;
pub const ENV_DEFAULT_RIGHT_MOUSE_ACTION: i32 = 1;

/// Effective (validated/defaulted) values of the env.ini options section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnvSettings {
    pub text_speed: i32,
    pub options_bitmask: u32,
    pub auto_wait: i32,
    pub skip_name_entry: bool,
    pub given_name: String,
    pub family_name: String,
    pub window_color: [u8; 3],
    pub window_transparency: i32,
    pub alternate_window_color: [u8; 3],
    pub alternate_window_transparency: i32,
    pub text_shadow: bool,
    pub text_anti_aliasing: bool,
    pub unread_text_color: [u8; 3],
    pub read_text_color: [u8; 3],
    pub animations: bool,
    pub choice_animations: bool,
    pub screen_effects: bool,
    pub effect_speed: i32,
    pub voice_repeat: bool,
    pub save_thumbnails: bool,
    pub save_history: bool,
    pub auto_save_choices: bool,
    pub confirm_quick_save: bool,
    pub confirm_quick_load: bool,
    pub confirm_leave: bool,
    pub movies_disabled: bool,
    pub movie_sound_muted: bool,
    pub movie_volume: i32,
    pub right_mouse_action: i32,
}

impl Default for EnvSettings {
    fn default() -> Self {
        Self {
            text_speed: ENV_DEFAULT_TEXT_SPEED,
            options_bitmask: ENV_DEFAULT_OPTIONS_BITMASK,
            auto_wait: ENV_DEFAULT_AUTO_WAIT,
            skip_name_entry: false,
            given_name: String::new(),
            family_name: String::new(),
            window_color: [255, 255, 255],
            window_transparency: ENV_DEFAULT_WINDOW_TRANSPARENCY,
            alternate_window_color: [255, 255, 255],
            alternate_window_transparency: ENV_DEFAULT_ALTERNATE_TRANSPARENCY,
            text_shadow: true,
            text_anti_aliasing: true,
            unread_text_color: ENV_DEFAULT_UNREAD_COLOR,
            read_text_color: ENV_DEFAULT_READ_COLOR,
            animations: true,
            choice_animations: true,
            screen_effects: true,
            effect_speed: ENV_DEFAULT_EFFECT_SPEED,
            voice_repeat: false,
            save_thumbnails: true,
            save_history: true,
            auto_save_choices: true,
            confirm_quick_save: false,
            confirm_quick_load: false,
            confirm_leave: true,
            movies_disabled: false,
            movie_sound_muted: false,
            movie_volume: ENV_DEFAULT_MOVIE_VOLUME,
            right_mouse_action: ENV_DEFAULT_RIGHT_MOUSE_ACTION,
        }
    }
}

impl EnvSettings {
    /// Progress step per frame for the stored effect speed.
    pub fn effect_speed_step(&self) -> i32 {
        match self.effect_speed {
            1 => 8,
            2 => 16,
            3 => 32,
            _ => 4,
        }
    }

    /// The system settings slider stores `3 - speed`; position is clamped to
    /// the displayable 0..3 range for out-of-range stored values.
    pub fn effect_speed_slider_position(&self) -> i32 {
        3 - self.effect_speed.clamp(0, 3)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyEnvMaster {
    pub label: String,
    pub label_raw: Vec<u8>,
    pub flag: u8,
    pub volume: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyEnvSubentry {
    pub label: String,
    pub label_raw: Vec<u8>,
    pub flag: u8,
    pub value: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyEnvCharacterGroup {
    pub flag: u8,
    pub name: String,
    pub name_raw: Vec<u8>,
    pub inner_flag: u8,
    pub subentries: Vec<LegacyEnvSubentry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyEnvEffect {
    pub name: String,
    pub name_raw: Vec<u8>,
    pub flag: u8,
    pub value: i32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyEnvTail {
    /// Three `u32` words at T+0: text speed, options bitmask, auto wait.
    pub head_words: [u32; 3],
    /// `u8` at T+12: skip the name-entry screen.
    pub skip_name_entry: u8,
    /// Variable-length CP932 given name at T+13 (raw bytes kept for writer).
    pub given_name: String,
    pub given_name_raw: Vec<u8>,
    /// Variable-length CP932 family name.
    pub family_name: String,
    pub family_name_raw: Vec<u8>,
    /// Two `i32` values at U+0: window colour and window transparency.
    pub window_style: [i32; 2],
    /// Two `i32` values at U+8: alternate colour and transparency.
    pub alternate_window_style: [i32; 2],
    /// `u8, u8` at U+16: text shadow and text anti-aliasing.
    pub text_effects: u16,
    /// `u16` reserved at U+18.
    pub reserved_after_text_effects: u16,
    /// `i32` at U+20: unread/normal text colour bytes.
    pub unread_text_color: u32,
    /// `i32` at U+24: already-read text colour bytes.
    pub read_text_color: u32,
    /// Four bytes at U+28..U+31: unknown switch, animations,
    /// choice animations, screen effects.
    pub animation_switches: [u8; 4],
    /// `i32` at U+32: effect speed.
    pub effect_speed: i32,
    /// `u8` at U+36: voice repeat.
    pub voice_repeat: u8,
    /// Three bytes at U+37..U+39: save thumbnails, save history,
    /// auto-save when choices appear.
    pub save_switches: [u8; 3],
    /// Ten bytes at U+40..U+49: unknown switches and quick save/load
    /// confirmations.
    pub confirm_switches: [u8; 10],
    /// `u8` reserved at U+50.
    pub reserved_before_movie: u8,
    /// `u8` movies disabled and `u8` movie sound muted at U+51..U+52.
    pub movie_switches: u16,
    /// `u16` reserved at U+53.
    pub reserved_after_movie: u16,
    /// `i32` at U+55: movie volume.
    pub movie_volume: i32,
    /// `i32` at U+59: right mouse button action.
    pub right_mouse_action: i32,
}

impl LegacyEnvTail {
    pub fn to_json(&self) -> Value {
        json!({
            "head_words": self.head_words,
            "skip_name_entry": self.skip_name_entry,
            "given_name": self.given_name,
            "family_name": self.family_name,
            "window_style": self.window_style,
            "alternate_window_style": self.alternate_window_style,
            "text_effects": self.text_effects,
            "reserved_after_text_effects": self.reserved_after_text_effects,
            "unread_text_color": self.unread_text_color,
            "read_text_color": self.read_text_color,
            "animation_switches": self.animation_switches,
            "effect_speed": self.effect_speed,
            "voice_repeat": self.voice_repeat,
            "save_switches": self.save_switches,
            "confirm_switches": self.confirm_switches,
            "reserved_before_movie": self.reserved_before_movie,
            "movie_switches": self.movie_switches,
            "reserved_after_movie": self.reserved_after_movie,
            "movie_volume": self.movie_volume,
            "right_mouse_action": self.right_mouse_action,
        })
    }
}

fn env_color_or_default(raw: i32, default: [u8; 3]) -> [u8; 3] {
    if raw == -1 {
        return [255, 255, 255];
    }
    let bytes = raw.to_le_bytes();
    if bytes[3] == 0 {
        [bytes[0], bytes[1], bytes[2]]
    } else {
        default
    }
}

fn env_range_or_default(value: i32, min: i32, max: i32, default: i32) -> i32 {
    if (min..=max).contains(&value) {
        value
    } else {
        default
    }
}

fn env_master_category(label: &str) -> Option<&'static str> {
    let text = label.trim();
    let lower = text.to_lowercase();
    if matches!(lower.as_str(), "bgm" | "music" | "音楽" | "楽曲") {
        return Some("bgm");
    }
    if matches!(lower.as_str(), "voice" | "音声" | "ボイス") {
        return Some("voice");
    }
    if matches!(lower.as_str(), "se" | "効果音" | "effect" | "sound" | "effects") {
        return Some("se");
    }
    if lower.contains("bgm") || lower.contains("music") || text.contains('曲') {
        Some("bgm")
    } else if lower.contains("voice") || lower.contains("ボイス") || text.contains('声') {
        Some("voice")
    } else if lower == "se"
        || lower.contains("effect")
        || lower.contains("sound")
        || text.contains("効果")
    {
        Some("se")
    } else {
        None
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegacyEnvIni {
    /// Raw 12-byte header copied from the file (bytes 0..11); offsets 0..2,
    /// 4..8 and 8..12 are validated constants, bytes 2..4 are preserved.
    pub header: [u8; 12],
    pub record_count: u32,
    /// `record_count` raw 16-byte extra blocks (`4 x u32` each).
    pub records: Vec<[u32; 4]>,
    pub masters: Vec<LegacyEnvMaster>,
    pub character_section_flag: u8,
    pub character_groups: Vec<LegacyEnvCharacterGroup>,
    pub effects: Vec<LegacyEnvEffect>,
    /// Parsed structured options section (variable length because it contains
    /// two NUL-terminated strings).
    pub tail: LegacyEnvTail,
    /// Exact options-section bytes as stored in the file, preserved verbatim.
    pub raw_tail: Vec<u8>,
    /// The two tail string labels, retained for title-data diagnostics.
    pub tail_strings: Vec<String>,
    /// Absolute file offset of the options section (T).
    pub options_offset: usize,
    /// Length of the options section in bytes (78 + given + family).
    pub options_length: usize,
}

impl LegacyEnvIni {
    pub fn master_entry_for(&self, category: &str) -> Option<&LegacyEnvMaster> {
        let wanted = match category.to_lowercase().as_str() {
            "bgm" | "music" => "bgm",
            "se" | "effect" | "effects" | "sound" => "se",
            "voice" => "voice",
            _ => return None,
        };
        self.masters
            .iter()
            .find(|master| env_master_category(&master.label) == Some(wanted))
    }

    pub fn master_volumes(&self) -> (Option<i32>, Option<i32>, Option<i32>) {
        let mut bgm = None;
        let mut se = None;
        let mut voice = None;
        for master in &self.masters {
            match env_master_category(&master.label) {
                Some("bgm") if bgm.is_none() => bgm = Some(master.volume),
                Some("se") if se.is_none() => se = Some(master.volume),
                Some("voice") if voice.is_none() => voice = Some(master.volume),
                _ => {}
            }
        }
        if bgm.is_none() && se.is_none() && voice.is_none() && self.masters.len() == 3 {
            // The sample order is BGM/effect/voice; label names are title
            // data, so keep this positional fallback explicit.
            bgm = Some(self.masters[0].volume);
            se = Some(self.masters[1].volume);
            voice = Some(self.masters[2].volume);
        }
        (bgm, se, voice)
    }

    pub fn tail_contains_string(&self, text: &str) -> bool {
        self.tail_strings.iter().any(|candidate| candidate == text)
    }

    /// Parse-only candidate mapping for the build-D env.ini tail prefix:
    /// the leading `u8` is the skip-name flag and the two following NUL-terminated strings
    /// are given then family names.
    pub fn tail_profile_candidates(&self) -> (u8, String, String) {
        (
            self.tail.skip_name_entry,
            self.tail.given_name.clone(),
            self.tail.family_name.clone(),
        )
    }

    /// Effective semantic values with out-of-range defaults applied.
    pub fn effective_settings(&self) -> EnvSettings {
        let tail = &self.tail;
        // Kept as stored: a value outside 0 to 4 shows whole lines at once.
        let text_speed = tail.head_words[0] as i32;
        let auto_wait = env_range_or_default(
            tail.head_words[2] as i32,
            0,
            4,
            ENV_DEFAULT_AUTO_WAIT,
        );
        let window_transparency = env_range_or_default(
            tail.window_style[1],
            0,
            255,
            ENV_DEFAULT_WINDOW_TRANSPARENCY,
        );
        let alternate_window_transparency = env_range_or_default(
            tail.alternate_window_style[1],
            0,
            255,
            ENV_DEFAULT_ALTERNATE_TRANSPARENCY,
        );
        // The stored right-mouse action is kept as-is, including 0 and values
        // outside 1..5 (which mean no action). The default 1 applies only when
        // the field or file is absent.
        let right_mouse_action = tail.right_mouse_action;
        EnvSettings {
            text_speed,
            options_bitmask: tail.head_words[1],
            auto_wait,
            skip_name_entry: tail.skip_name_entry != 0,
            given_name: tail.given_name.clone(),
            family_name: tail.family_name.clone(),
            window_color: env_color_or_default(tail.window_style[0], [255, 255, 255]),
            window_transparency,
            alternate_window_color: env_color_or_default(tail.alternate_window_style[0], [255, 255, 255]),
            alternate_window_transparency,
            text_shadow: tail.text_effects as u8 != 0,
            text_anti_aliasing: (tail.text_effects >> 8) as u8 != 0,
            unread_text_color: env_color_or_default(
                tail.unread_text_color as i32,
                ENV_DEFAULT_UNREAD_COLOR,
            ),
            read_text_color: env_color_or_default(tail.read_text_color as i32, ENV_DEFAULT_READ_COLOR),
            animations: tail.animation_switches[1] != 0,
            choice_animations: tail.animation_switches[2] != 0,
            screen_effects: tail.animation_switches[3] != 0,
            // Effect speed is kept even when out of range; it behaves as step 4.
            effect_speed: tail.effect_speed,
            voice_repeat: tail.voice_repeat != 0,
            save_thumbnails: tail.save_switches[0] != 0,
            save_history: tail.save_switches[1] != 0,
            auto_save_choices: tail.save_switches[2] != 0,
            confirm_quick_save: tail.confirm_switches[2] != 0,
            confirm_quick_load: tail.confirm_switches[3] != 0,
            confirm_leave: tail.confirm_switches[6] != 0,
            movies_disabled: tail.movie_switches as u8 != 0,
            movie_sound_muted: (tail.movie_switches >> 8) as u8 != 0,
            movie_volume: tail.movie_volume.clamp(0, 100),
            right_mouse_action,
        }
    }

    pub fn text_speed(&self) -> i32 {
        self.effective_settings().text_speed
    }
    pub fn options_bitmask(&self) -> u32 {
        self.tail.head_words[1]
    }
    pub fn auto_wait(&self) -> i32 {
        self.effective_settings().auto_wait
    }
    pub fn skip_name_entry(&self) -> bool {
        self.tail.skip_name_entry != 0
    }
    pub fn given_name(&self) -> &str {
        &self.tail.given_name
    }
    pub fn family_name(&self) -> &str {
        &self.tail.family_name
    }
    pub fn window_color(&self) -> [u8; 3] {
        self.effective_settings().window_color
    }
    pub fn window_transparency(&self) -> i32 {
        self.effective_settings().window_transparency
    }
    pub fn alternate_window_color(&self) -> [u8; 3] {
        self.effective_settings().alternate_window_color
    }
    pub fn alternate_window_transparency(&self) -> i32 {
        self.effective_settings().alternate_window_transparency
    }
    pub fn text_shadow(&self) -> bool {
        self.effective_settings().text_shadow
    }
    pub fn text_anti_aliasing(&self) -> bool {
        self.effective_settings().text_anti_aliasing
    }
    pub fn unread_text_color(&self) -> [u8; 3] {
        self.effective_settings().unread_text_color
    }
    pub fn read_text_color(&self) -> [u8; 3] {
        self.effective_settings().read_text_color
    }
    pub fn animations(&self) -> bool {
        self.effective_settings().animations
    }
    pub fn choice_animations(&self) -> bool {
        self.effective_settings().choice_animations
    }
    pub fn screen_effects(&self) -> bool {
        self.effective_settings().screen_effects
    }
    pub fn effect_speed(&self) -> i32 {
        self.effective_settings().effect_speed
    }
    pub fn effect_speed_step(&self) -> i32 {
        self.effective_settings().effect_speed_step()
    }
    pub fn effect_speed_slider_position(&self) -> i32 {
        self.effective_settings().effect_speed_slider_position()
    }
    pub fn voice_repeat(&self) -> bool {
        self.effective_settings().voice_repeat
    }
    pub fn save_thumbnails(&self) -> bool {
        self.effective_settings().save_thumbnails
    }
    pub fn save_history(&self) -> bool {
        self.effective_settings().save_history
    }
    pub fn auto_save_choices(&self) -> bool {
        self.effective_settings().auto_save_choices
    }
    pub fn confirm_quick_save(&self) -> bool {
        self.effective_settings().confirm_quick_save
    }
    pub fn confirm_quick_load(&self) -> bool {
        self.effective_settings().confirm_quick_load
    }
    pub fn confirm_leave(&self) -> bool {
        self.effective_settings().confirm_leave
    }
    pub fn movies_disabled(&self) -> bool {
        self.effective_settings().movies_disabled
    }
    pub fn movie_sound_muted(&self) -> bool {
        self.effective_settings().movie_sound_muted
    }
    pub fn movie_volume(&self) -> i32 {
        self.effective_settings().movie_volume
    }
    pub fn right_mouse_action(&self) -> i32 {
        self.effective_settings().right_mouse_action
    }

    /// Serialize while preserving every unknown/reserved byte and list order.
    /// Unchanged strings are written from their original raw bytes, so invalid
    /// CP932 sequences keep their exact bytes; changed strings are re-encoded.
    pub fn to_bytes(&self) -> Result<Vec<u8>> {
        let mut out = Vec::with_capacity(self.options_offset + self.options_length);
        out.extend_from_slice(&self.header);
        out.extend_from_slice(&(self.records.len() as u32).to_le_bytes());
        for record in &self.records {
            for word in record {
                out.extend_from_slice(&word.to_le_bytes());
            }
        }
        out.extend_from_slice(&(self.masters.len() as u32).to_le_bytes());
        for master in &self.masters {
            write_env_cp932_string(&mut out, &master.label_raw, &master.label);
            out.push(master.flag);
            out.extend_from_slice(&master.volume.to_le_bytes());
        }
        out.push(self.character_section_flag);
        out.extend_from_slice(&(self.character_groups.len() as u32).to_le_bytes());
        for group in &self.character_groups {
            out.push(group.flag);
            write_env_cp932_string(&mut out, &group.name_raw, &group.name);
            out.push(group.inner_flag);
            out.extend_from_slice(&(group.subentries.len() as u32).to_le_bytes());
            for subentry in &group.subentries {
                write_env_cp932_string(
                    &mut out,
                    &subentry.label_raw,
                    &subentry.label,
                );
                out.push(subentry.flag);
                out.extend_from_slice(&subentry.value.to_le_bytes());
            }
        }
        out.extend_from_slice(&(self.effects.len() as u32).to_le_bytes());
        for effect in &self.effects {
            write_env_cp932_string(&mut out, &effect.name_raw, &effect.name);
            out.push(effect.flag);
            out.extend_from_slice(&effect.value.to_le_bytes());
        }
        let tail = &self.tail;
        for word in tail.head_words {
            out.extend_from_slice(&word.to_le_bytes());
        }
        out.push(tail.skip_name_entry);
        write_env_cp932_string(&mut out, &tail.given_name_raw, &tail.given_name);
        write_env_cp932_string(&mut out, &tail.family_name_raw, &tail.family_name);
        for value in tail.window_style {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for value in tail.alternate_window_style {
            out.extend_from_slice(&value.to_le_bytes());
        }
        out.extend_from_slice(&tail.text_effects.to_le_bytes());
        out.extend_from_slice(&tail.reserved_after_text_effects.to_le_bytes());
        out.extend_from_slice(&tail.unread_text_color.to_le_bytes());
        out.extend_from_slice(&tail.read_text_color.to_le_bytes());
        out.extend_from_slice(&tail.animation_switches);
        out.extend_from_slice(&tail.effect_speed.to_le_bytes());
        out.push(tail.voice_repeat);
        out.extend_from_slice(&tail.save_switches);
        out.extend_from_slice(&tail.confirm_switches);
        out.push(tail.reserved_before_movie);
        out.extend_from_slice(&tail.movie_switches.to_le_bytes());
        out.extend_from_slice(&tail.reserved_after_movie.to_le_bytes());
        out.extend_from_slice(&tail.movie_volume.to_le_bytes());
        out.extend_from_slice(&tail.right_mouse_action.to_le_bytes());
        Ok(out)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "header": json_hex(&self.header),
            "record_count": self.record_count,
            "records": self.records,
            "masters": self.masters.iter().map(|m| json!({
                "label": m.label, "flag": m.flag, "volume": m.volume
            })).collect::<Vec<_>>(),
            "character_section_flag": self.character_section_flag,
            "character_groups": self.character_groups.iter().map(|g| json!({
                "flag": g.flag,
                "name": g.name,
                "inner_flag": g.inner_flag,
                "subentries": g.subentries.iter().map(|s| json!({
                    "label": s.label, "flag": s.flag, "value": s.value
                })).collect::<Vec<_>>(),
            })).collect::<Vec<_>>(),
            "effects": self.effects.iter().map(|e| json!({
                "name": e.name, "flag": e.flag, "value": e.value
            })).collect::<Vec<_>>(),
            "tail": self.tail.to_json(),
            "tail_length": self.raw_tail.len(),
            "options_offset": self.options_offset,
            "options_length": self.options_length,
            "tail_strings": self.tail_strings,
            "profile_skip_candidate": self.tail.skip_name_entry,
            "profile_given_candidate": self.tail.given_name,
            "profile_family_candidate": self.tail.family_name,
            "effective": {
                "text_speed": self.effective_settings().text_speed,
                "options_bitmask": self.options_bitmask(),
                "auto_wait": self.effective_settings().auto_wait,
                "skip_name_entry": self.skip_name_entry(),
                "given_name": self.given_name(),
                "family_name": self.family_name(),
                "window_color": self.window_color(),
                "window_transparency": self.window_transparency(),
                "alternate_window_color": self.alternate_window_color(),
                "alternate_window_transparency": self.alternate_window_transparency(),
                "text_shadow": self.text_shadow(),
                "text_anti_aliasing": self.text_anti_aliasing(),
                "unread_text_color": self.unread_text_color(),
                "read_text_color": self.read_text_color(),
                "animations": self.animations(),
                "choice_animations": self.choice_animations(),
                "screen_effects": self.screen_effects(),
                "effect_speed": self.effect_speed(),
                "effect_speed_step": self.effect_speed_step(),
                "effect_speed_slider_position": self.effect_speed_slider_position(),
                "voice_repeat": self.voice_repeat(),
                "save_thumbnails": self.save_thumbnails(),
                "save_history": self.save_history(),
                "auto_save_choices": self.auto_save_choices(),
                "confirm_quick_save": self.confirm_quick_save(),
                "confirm_quick_load": self.confirm_quick_load(),
                "confirm_leave": self.confirm_leave(),
                "movies_disabled": self.movies_disabled(),
                "movie_sound_muted": self.movie_sound_muted(),
                "movie_volume": self.movie_volume(),
                "right_mouse_action": self.right_mouse_action(),
            },
            "tail_semantics_unknown": false,
        })
    }
}

fn write_env_cp932_string(out: &mut Vec<u8>, raw: &[u8], text: &str) {
    if decode_legacy_cp932(raw) == text {
        out.extend_from_slice(raw);
    } else {
        let (encoded, _, _) = SHIFT_JIS.encode(text);
        out.extend_from_slice(encoded.as_ref());
    }
    out.push(0);
}

fn read_env_cp932_string(
    reader: &mut ByteReader<'_>,
    what: &str,
) -> Result<(Vec<u8>, String)> {
    let mut raw = Vec::new();
    loop {
        if reader.eof() {
            return Err(format_error(format!(
                "unterminated {what} at offset 0x{:X}",
                reader.offset()
            )));
        }
        let byte = reader.u8(what)?;
        if byte == 0 {
            break;
        }
        raw.push(byte);
    }
    let text = decode_legacy_cp932(&raw);
    Ok((raw, text))
}

fn parse_env_tail(reader: &mut ByteReader<'_>) -> Result<(LegacyEnvTail, Vec<u8>)> {
    let start = reader.offset();
    let tail_source = reader.remaining_slice();
    let head_words = [
        reader.u32("env.ini text speed")?,
        reader.u32("env.ini options bitmask")?,
        reader.u32("env.ini auto-advance wait")?,
    ];
    let skip_name_entry = reader.u8("env.ini skip name entry")?;
    let (given_name_raw, given_name) =
        read_env_cp932_string(reader, "env.ini protagonist given name")?;
    let (family_name_raw, family_name) =
        read_env_cp932_string(reader, "env.ini protagonist family name")?;
    let window_style = [
        reader.i32("env.ini window colour")?,
        reader.i32("env.ini window transparency")?,
    ];
    let alternate_window_style = [
        reader.i32("env.ini alternate window colour")?,
        reader.i32("env.ini alternate window transparency")?,
    ];
    let text_effects = reader.u16("env.ini text shadow/anti-aliasing")?;
    let reserved_after_text_effects = reader.u16("env.ini reserved U+18")?;
    let unread_text_color = reader.u32("env.ini unread text colour")?;
    let read_text_color = reader.u32("env.ini already-read text colour")?;
    let raw4_slice = reader.read(4, "env.ini text/window switches")?;
    let mut animation_switches = [0u8; 4];
    animation_switches.copy_from_slice(raw4_slice);
    let effect_speed = reader.i32("env.ini effect speed")?;
    let voice_repeat = reader.u8("env.ini voice repeat")?;
    let raw3_slice = reader.read(3, "env.ini save switches")?;
    let mut save_switches = [0u8; 3];
    save_switches.copy_from_slice(raw3_slice);
    let raw10_slice = reader.read(10, "env.ini option switches")?;
    let mut confirm_switches = [0u8; 10];
    confirm_switches.copy_from_slice(raw10_slice);
    let reserved_before_movie = reader.u8("env.ini reserved U+50")?;
    let movie_switches = reader.u16("env.ini movie switches")?;
    let reserved_after_movie = reader.u16("env.ini reserved U+53")?;
    let movie_volume = reader.i32("env.ini movie volume")?;
    let right_mouse_action = reader.i32("env.ini right mouse action")?;
    let consumed = reader.offset().saturating_sub(start);
    if consumed > tail_source.len() {
        return Err(format_error("env.ini options section runs past end of file"));
    }
    let raw = tail_source[..consumed].to_vec();
    Ok((
        LegacyEnvTail {
            head_words,
            skip_name_entry,
            given_name,
            given_name_raw,
            family_name,
            family_name_raw,
            window_style,
            alternate_window_style,
            text_effects,
            reserved_after_text_effects,
            unread_text_color,
            read_text_color,
            animation_switches,
            effect_speed,
            voice_repeat,
            save_switches,
            confirm_switches,
            reserved_before_movie,
            movie_switches,
            reserved_after_movie,
            movie_volume,
            right_mouse_action,
        },
        raw,
    ))
}

/// Parse `env.ini` sequentially. A valid file ends exactly after the last
/// options field; bad files are rejected so callers apply no values.
pub fn parse_env_ini(data: &[u8]) -> Result<LegacyEnvIni> {
    if data.len() > ENV_INI_MAX_BYTES {
        return Err(format_error(format!(
            "env.ini is {} bytes; maximum supported size is {ENV_INI_MAX_BYTES}",
            data.len()
        )));
    }
    let mut reader = ByteReader::new(data, 0);
    let header_slice = reader.read(12, "env.ini header")?;
    let mut header = [0u8; 12];
    header.copy_from_slice(header_slice);
    if header[0..2] != [0x00, 0x01] {
        return Err(format_error(format!(
            "env.ini header constants at offset 0 differ: {:02X} {:02X}",
            header[0], header[1]
        )));
    }
    if u32::from_le_bytes(header[4..8].try_into().unwrap()) != 1 {
        return Err(format_error(
            "env.ini header constant at offset 4 differs from 1",
        ));
    }
    if u32::from_le_bytes(header[8..12].try_into().unwrap()) != 1 {
        return Err(format_error(
            "env.ini header constant at offset 8 differs from 1",
        ));
    }
    let record_count = reader.u32("env.ini extra block count")?;
    check_count(
        i64::from(record_count),
        16,
        reader.remaining(),
        "env.ini extra blocks",
    )?;
    let mut records = Vec::with_capacity(record_count as usize);
    for _ in 0..record_count {
        records.push([
            reader.u32("env.ini extra block word 0")?,
            reader.u32("env.ini extra block word 1")?,
            reader.u32("env.ini extra block word 2")?,
            reader.u32("env.ini extra block word 3")?,
        ]);
    }
    let master_count = reader.u32("env.ini master count")?;
    check_count(
        i64::from(master_count),
        6,
        reader.remaining(),
        "env.ini master entries",
    )?;
    let mut masters = Vec::with_capacity(master_count as usize);
    for _ in 0..master_count {
        let (label_raw, label) = read_env_cp932_string(&mut reader, "env.ini master label")?;
        let flag = reader.u8("env.ini master mute flag")?;
        let volume = reader.i32("env.ini master volume")?;
        masters.push(LegacyEnvMaster {
            label,
            label_raw,
            flag,
            volume,
        });
    }
    let character_section_flag = reader.u8("env.ini character-table flag")?;
    let character_group_count = reader.u32("env.ini character group count")?;
    check_count(
        i64::from(character_group_count),
        7,
        reader.remaining(),
        "env.ini character groups",
    )?;
    let mut character_groups = Vec::with_capacity(character_group_count as usize);
    for _ in 0..character_group_count {
        let flag = reader.u8("env.ini character group flag")?;
        let (name_raw, name) =
            read_env_cp932_string(&mut reader, "env.ini character group name")?;
        let inner_flag = reader.u8("env.ini character shown flag")?;
        let subentry_count = reader.u32("env.ini character entry count")?;
        check_count(
            i64::from(subentry_count),
            6,
            reader.remaining(),
            "env.ini character subentries",
        )?;
        let mut subentries = Vec::with_capacity(subentry_count as usize);
        for _ in 0..subentry_count {
            let (label_raw, label) =
                read_env_cp932_string(&mut reader, "env.ini character entry label")?;
            let sub_flag = reader.u8("env.ini character entry mute flag")?;
            let value = reader.i32("env.ini character entry volume")?;
            subentries.push(LegacyEnvSubentry {
                label,
                label_raw,
                flag: sub_flag,
                value,
            });
        }
        character_groups.push(LegacyEnvCharacterGroup {
            flag,
            name,
            name_raw,
            inner_flag,
            subentries,
        });
    }
    let effect_type_count = reader.u32("env.ini effect type count")?;
    check_count(
        i64::from(effect_type_count),
        6,
        reader.remaining(),
        "env.ini effect types",
    )?;
    let mut effects = Vec::with_capacity(effect_type_count as usize);
    for _ in 0..effect_type_count {
        let (name_raw, name) =
            read_env_cp932_string(&mut reader, "env.ini effect type name")?;
        let flag = reader.u8("env.ini effect type mute flag")?;
        let value = reader.i32("env.ini effect type volume")?;
        effects.push(LegacyEnvEffect {
            name,
            name_raw,
            flag,
            value,
        });
    }
    let options_offset = reader.offset();
    let (tail, raw_tail) = parse_env_tail(&mut reader)?;
    if !reader.eof() {
        return Err(format_error(format!(
            "env.ini has {} trailing byte(s) after options section",
            reader.remaining()
        )));
    }
    let options_length = raw_tail.len();
    let tail_strings = vec![tail.given_name.clone(), tail.family_name.clone()];
    Ok(LegacyEnvIni {
        header,
        record_count,
        records,
        masters,
        character_section_flag,
        character_groups,
        effects,
        tail,
        raw_tail,
        tail_strings,
        options_offset,
        options_length,
    })
}

static ENV_WRITE_COUNTER: std::sync::atomic::AtomicU64 =
    std::sync::atomic::AtomicU64::new(0);

/// Write env.ini through a temporary file in the same directory and rename.
/// An existing file that fails to parse is never overwritten.
pub fn write_env_ini_atomic(path: &Path, env: &LegacyEnvIni) -> Result<()> {
    if path.exists() {
        let existing = fs::read(path)?;
        if let Err(exc) = parse_env_ini(&existing) {
            return Err(format_error(format!(
                "refusing to overwrite env.ini that failed to parse: {exc}"
            )));
        }
    }
    let bytes = env.to_bytes()?;
    if bytes.len() > ENV_INI_MAX_BYTES {
        return Err(format_error(format!(
            "env.ini output is {} bytes; maximum supported size is {ENV_INI_MAX_BYTES}",
            bytes.len()
        )));
    }
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let counter = ENV_WRITE_COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = path
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("env.ini");
    let tmp = path.with_file_name(format!(
        ".{name}.{}.{}.tmp",
        std::process::id(),
        counter
    ));
    fs::write(&tmp, &bytes)?;
    if let Err(exc) = fs::rename(&tmp, path) {
        let _ = fs::remove_file(&tmp);
        return Err(exc.into());
    }
    Ok(())
}

impl LegacyEnvIni {
    pub fn write_to_path(&self, path: &Path) -> Result<()> {
        write_env_ini_atomic(path, self)
    }
}

/// Symmetric alias for `parse_env_ini`: encode an env.ini value to bytes.
pub fn encode_env_ini(env: &LegacyEnvIni) -> Result<Vec<u8>> {
    env.to_bytes()
}

/// Symmetric alias for `parse_env_ini`: atomically write an env.ini file.
pub fn write_env_ini(path: &Path, env: &LegacyEnvIni) -> Result<()> {
    write_env_ini_atomic(path, env)
}

#[derive(Debug, Clone, Default)]
pub struct LegacyPersistenceInspection {
    pub finfo: Option<FinfoIni>,
    pub finfo_error: Option<String>,
    pub env: Option<LegacyEnvIni>,
    pub env_error: Option<String>,
    pub unread: Option<UnreadFlags>,
    pub unread_error: Option<String>,
    pub secret: Option<SecretIni>,
    pub secret_error: Option<String>,
    pub global: Option<LegacyGlobalIni>,
    pub global_present: bool,
    pub global_size: Option<usize>,
    pub global_error: Option<String>,
    pub sosf: Option<LegacySaveFileState>,
    pub sosf_error: Option<String>,
    pub original_saves: Vec<OriginalSaveEntry>,
    pub original_save_errors: Vec<OriginalSaveFileError>,
    pub diagnostics: Vec<Diagnostic>,
}

impl LegacyPersistenceInspection {
    pub fn to_json(&self) -> Value {
        json!({
            "finfo": self.finfo.as_ref().map(FinfoIni::to_json),
            "finfo_error": self.finfo_error,
            "env": self.env.as_ref().map(LegacyEnvIni::to_json),
            "env_error": self.env_error,
            "unread": self.unread.as_ref().map(UnreadFlags::to_json),
            "unread_error": self.unread_error,
            "secret": self.secret.as_ref().map(SecretIni::to_json),
            "secret_error": self.secret_error,
            "global": self.global.as_ref().map(LegacyGlobalIni::to_json),
            "global_ini_present": self.global_present,
            "global_ini_size": self.global_size,
            "global_ini_error": self.global_error,
            "sosf": self.sosf.as_ref().map(LegacySaveFileState::to_json),
            "sosf_error": self.sosf_error,
            "original_saves": self.original_saves.iter().map(OriginalSaveEntry::to_json).collect::<Vec<_>>(),
            "original_save_errors": self.original_save_errors.iter().map(OriginalSaveFileError::to_json).collect::<Vec<_>>(),
            "diagnostics": crate::binary::diagnostics_to_json(&self.diagnostics),
        })
    }
}

fn read_optional_bounded(path: &Path, max: u64, what: &str) -> Result<Option<Vec<u8>>> {
    if !path.is_file() {
        return Ok(None);
    }
    let metadata = fs::metadata(path)?;
    if metadata.len() > max {
        return Err(KaguyaError::Value(format!(
            "{what} is too large ({} bytes; safety limit {max})",
            metadata.len()
        )));
    }
    Ok(Some(fs::read(path)?))
}

fn unread_read_signatures_impl(
    game: &crate::game::Game,
    flags: &UnreadFlags,
    first: &str,
    last: &str,
) -> BTreeSet<String> {
    let decode = |raw: Option<&Vec<u8>>, fallback: &str| -> String {
        match raw {
            Some(raw) => crate::message::decode_message_text_with_name_expansion(
                raw,
                &game.text_config,
                first,
                last,
            )
            .unwrap_or_else(|_| fallback.to_string()),
            None => fallback.to_string(),
        }
    };
    let mut signatures = BTreeSet::new();
    for (command_index, read) in flags.command_read.iter().enumerate() {
        if *read == 0 {
            continue;
        }
        let Some(command) = game.messages.commands.get(command_index) else {
            continue;
        };
        let speaker = if command.name_index >= 0 {
            let idx = command.name_index as usize;
            game.messages
                .names
                .get(idx)
                .map(|name| decode(game.messages.name_raw.get(idx), name))
                .unwrap_or_default()
        } else {
            String::new()
        };
        if command.params.len() > 1 {
            signatures.insert(format!("row|{command_index}"));
        }
        for &param in &command.params {
            let Some(message) = game.messages.messages.get(param.max(0) as usize) else {
                continue;
            };
            if message.text.is_empty() && speaker.is_empty() {
                continue;
            }
            let text = decode(Some(&message.text_raw), &message.text);
            signatures.insert(format!("{command_index}|{speaker}|{text}"));
        }
    }
    signatures
}

/// Read-only seeding helper: convert `unread.ini` command read flags
/// into native text signatures compatible with `InteractiveApp` read gating.
pub fn unread_read_signatures(game: &crate::game::Game, flags: &UnreadFlags) -> BTreeSet<String> {
    let first = game.params.given_name.as_str();
    let last = game.params.family_name.as_str();
    unread_read_signatures_impl(game, flags, first, last)
}

/// Same as `unread_read_signatures` with explicit profile given/family names
/// used for raw `F0 40`/`F0 41` expansion.
pub fn unread_read_signatures_with_names(
    game: &crate::game::Game,
    flags: &UnreadFlags,
    first_name: &str,
    last_name: &str,
) -> BTreeSet<String> {
    unread_read_signatures_impl(game, flags, first_name, last_name)
}
/// Convert an imported original-save block-2 command-ID snapshot into native
/// text signatures using the same mapping as the command-flag table of
/// `unread.ini`.
pub fn command_ids_read_signatures(
    game: &crate::game::Game,
    command_ids: &[u32],
) -> BTreeSet<String> {
    let max = command_ids
        .iter()
        .copied()
        .max()
        .and_then(|value| usize::try_from(value).ok());
    let Some(max) = max else {
        return BTreeSet::new();
    };
    let mut command_read = vec![0u8; max.saturating_add(1)];
    for id in command_ids {
        if let Ok(index) = usize::try_from(*id) {
            if let Some(slot) = command_read.get_mut(index) {
                *slot = 1;
            }
        }
    }
    let flags = UnreadFlags {
        command_read,
        choice_read: Vec::new(),
        message_read: Vec::new(),
        layout: UnreadLayout::New3Section,
        old_section_mapping_unknown: false,
    };
    let first = game.params.given_name.as_str();
    let last = game.params.family_name.as_str();
    unread_read_signatures_impl(game, &flags, first, last)
}

#[derive(Debug, Clone, PartialEq)]
pub struct SlotMetadata {
    pub slot: u32,
    pub title: String,
    /// Captured live displayed message body (comment/caption); `None`/empty
    /// means no stored comment and display falls back to `title`.
    pub comment: Option<String>,
    pub date: String,
    pub place: Option<String>,
    pub script_index: Option<i32>,
    pub script_name: Option<String>,
    pub pc: Option<usize>,
    pub position: Option<usize>,
    pub tick: i64,
    pub time: f64,
    pub thumbnail: Option<String>,
    pub save_point: Option<i64>,
}

/// Shared card/confirm caption resolver: comment when non-empty, else title.
/// Emptiness is tested without trimming so leading/trailing whitespace is
/// preserved verbatim.
pub fn resolve_display_caption<'a>(comment: &'a str, title: &'a str) -> &'a str {
    if !comment.is_empty() { comment } else { title }
}

impl SlotMetadata {
    pub fn display_caption(&self) -> &str {
        resolve_display_caption(
            self.comment.as_deref().unwrap_or(""),
            self.title.as_str(),
        )
    }

    /// Map a decoded original `.dat` entry to native slot metadata, preserving
    /// block-0 first string as `title` and second string as `comment`.
    pub fn from_original_entry(entry: &OriginalSaveEntry, slot: u32) -> Self {
        Self {
            slot,
            title: entry.dat.title.clone(),
            comment: if entry.dat.comment.is_empty() {
                None
            } else {
                Some(entry.dat.comment.clone())
            },
            date: entry.timestamp.clone(),
            place: None,
            script_index: Some(entry.dat.script_index as i32),
            script_name: None,
            pc: None,
            position: Some(entry.dat.save_point_index as usize),
            tick: 0,
            time: 0.0,
            thumbnail: if entry.thumbnail.is_some() {
                Some(format!("{}.bmp", entry.stem))
            } else {
                None
            },
            save_point: Some(i64::from(entry.dat.save_point_index)),
        }
    }

    pub fn to_json(&self) -> Value {
        json!({
            "slot": self.slot,
            "title": self.title,
            "comment": self.comment.clone().unwrap_or_default(),
            "date": self.date,
            "place": self.place,
            "script_index": self.script_index,
            "script_name": self.script_name,
            "pc": self.pc,
            "position": self.position,
            "tick": self.tick,
            "time": self.time,
            "thumbnail": self.thumbnail,
            "save_point": self.save_point,
        })
    }

    pub fn from_json(value: &Value, default_slot: u32) -> Self {
        Self {
            slot: value
                .get("slot")
                .and_then(Value::as_u64)
                .unwrap_or(u64::from(default_slot)) as u32,
            title: value
                .get("title")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            comment: value
                .get("comment")
                .and_then(Value::as_str)
                .filter(|comment| !comment.is_empty())
                .map(|comment| comment.to_string()),
            date: value
                .get("date")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string(),
            place: value
                .get("place")
                .and_then(Value::as_str)
                .map(|s| s.to_string()),
            script_index: value
                .get("script_index")
                .and_then(Value::as_i64)
                .map(|v| v as i32),
            script_name: value
                .get("script_name")
                .and_then(Value::as_str)
                .map(|s| s.to_string()),
            pc: value.get("pc").and_then(Value::as_u64).map(|v| v as usize),
            position: value
                .get("position")
                .and_then(Value::as_u64)
                .map(|v| v as usize),
            tick: value.get("tick").and_then(Value::as_i64).unwrap_or(0),
            time: value.get("time").and_then(Value::as_f64).unwrap_or(0.0),
            thumbnail: value
                .get("thumbnail")
                .and_then(Value::as_str)
                .map(|s| s.to_string()),
            save_point: value.get("save_point").and_then(Value::as_i64),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotOrigin {
    Native,
    Original,
}

impl SlotOrigin {
    pub fn as_str(self) -> &'static str {
        match self {
            SlotOrigin::Native => "native",
            SlotOrigin::Original => "original",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlotThumbnailKind {
    NativePng,
    OriginalBmp,
    Missing,
}

impl SlotThumbnailKind {
    pub fn as_str(self) -> &'static str {
        match self {
            SlotThumbnailKind::NativePng => "native_png",
            SlotThumbnailKind::OriginalBmp => "original_bmp",
            SlotThumbnailKind::Missing => "missing",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct SlotEntry {
    pub slot: u32,
    pub exists: bool,
    pub metadata: Option<SlotMetadata>,
    pub error: Option<String>,
    /// Optional metadata NEW marker (`is_new` or configured flag key).
    pub is_new: bool,
    /// Source backing this card; native JSON wins when both exist.
    pub origin: SlotOrigin,
    /// Original build-D slots are read-only in the default policy.
    pub read_only: bool,
    /// True when a valid build-D original `.dat` exists at this slot.
    pub original_present: bool,
    /// Preview source kind for the card/confirm thumbnail.
    pub thumbnail_kind: SlotThumbnailKind,
}

impl SlotEntry {
    pub fn empty(slot: u32) -> Self {
        Self {
            slot,
            exists: false,
            metadata: None,
            error: None,
            is_new: false,
            origin: SlotOrigin::Native,
            read_only: false,
            original_present: false,
            thumbnail_kind: SlotThumbnailKind::Missing,
        }
    }

    pub fn is_original_only(&self) -> bool {
        self.exists && self.origin == SlotOrigin::Original && self.metadata.is_some()
    }

    pub fn to_json(&self) -> Value {
        json!({
            "slot": self.slot,
            "exists": self.exists,
            "origin": self.origin.as_str(),
            "read_only": self.read_only,
            "original_present": self.original_present,
            "thumbnail_kind": self.thumbnail_kind.as_str(),
            "is_new": self.is_new,
            "error": self.error,
            "metadata": self.metadata.as_ref().map(SlotMetadata::to_json),
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LoadedSlot {
    pub metadata: SlotMetadata,
    pub state: Value,
    pub app_state: Option<Value>,
}

#[derive(Debug, Clone, Default)]
pub struct OriginalSaveInspection {
    pub entries: Vec<OriginalSaveEntry>,
    pub errors: Vec<OriginalSaveFileError>,
    pub diagnostics: Vec<Diagnostic>,
}

impl OriginalSaveInspection {
    pub fn to_json(&self) -> Value {
        json!({
            "entries": self.entries.iter().map(OriginalSaveEntry::to_json).collect::<Vec<_>>(),
            "errors": self.errors.iter().map(OriginalSaveFileError::to_json).collect::<Vec<_>>(),
            "diagnostics": crate::binary::diagnostics_to_json(&self.diagnostics),
        })
    }
}

#[derive(Debug, Clone)]
pub struct OriginalExportResult {
    pub exported: bool,
    pub blocked: bool,
    pub action: String,
    pub message: Option<String>,
    pub banner_source: String,
    pub dat_path: Option<PathBuf>,
    pub bmp_path: Option<PathBuf>,
    pub summary: Value,
    pub diagnostics: Vec<Diagnostic>,
}

impl OriginalExportResult {
    pub fn to_json(&self) -> Value {
        let mut value = self.summary.clone();
        if let Some(obj) = value.as_object_mut() {
            obj.insert("exported".into(), json!(self.exported));
            obj.insert("blocked".into(), json!(self.blocked));
            obj.insert("action".into(), json!(self.action));
            obj.insert("message".into(), json!(self.message));
            obj.insert("banner_source".into(), json!(self.banner_source));
            obj.insert(
                "diagnostics".into(),
                crate::binary::diagnostics_to_json(&self.diagnostics),
            );
        }
        value
    }
}

#[derive(Debug, Clone)]
pub struct OriginalDeleteResult {
    pub deleted: bool,
    pub blocked_read_only: bool,
    pub removed_files: Vec<String>,
}

impl OriginalDeleteResult {
    pub fn to_json(&self) -> Value {
        json!({
            "deleted": self.deleted,
            "blocked_read_only": self.blocked_read_only,
            "removed_files": self.removed_files,
        })
    }
}

#[derive(Debug, Clone)]
pub struct OriginalImportResult {
    pub entry: OriginalSaveEntry,
    pub metadata: SlotMetadata,
    pub target_family: SlotFamily,
    pub target_slot: u32,
    pub native_json_path: PathBuf,
    pub native_thumbnail_path: Option<PathBuf>,
    pub source_filename: String,
    pub source_path: PathBuf,
    pub thumbnail_converted: bool,
}

impl OriginalImportResult {
    pub fn to_json(&self) -> Value {
        json!({
            "action": "imported",
            "source_path": self.source_path.to_string_lossy(),
            "source_filename": self.source_filename,
            "family": self.target_family.as_str(),
            "slot": self.target_slot,
            "native_json_path": self.native_json_path.to_string_lossy(),
            "native_thumbnail_path": self.native_thumbnail_path.as_ref().map(|p| p.to_string_lossy().to_string()),
            "thumbnail_converted": self.thumbnail_converted,
            "source_untouched": true,
            "metadata": self.metadata.to_json(),
            "original_timestamp": self.entry.timestamp,
            "original_location": {
                "family": self.entry.location.family.as_str(),
                "page": self.entry.location.page,
                "slot": self.entry.location.slot,
                "logical_slot": self.entry.location.logical_slot,
            },
        })
    }
}

fn original_export_failure(
    action: &str,
    message: String,
    family: SlotFamily,
    slot: u32,
    banner_source: &str,
    blocked: bool,
    extra: Value,
    diagnostics: Vec<Diagnostic>,
) -> OriginalExportResult {
    let mut summary = json!({
        "action": action,
        "family": family.as_str(),
        "slot": slot,
        "message": message,
        "banner_source": banner_source,
        "exported": false,
        "blocked": blocked,
        "native_json_authoritative": true,
    });
    if let (Some(obj), Some(extra_obj)) = (summary.as_object_mut(), extra.as_object()) {
        for (key, value) in extra_obj {
            obj.insert(key.clone(), value.clone());
        }
    }
    OriginalExportResult {
        exported: false,
        blocked,
        action: action.to_string(),
        message: Some(message),
        banner_source: banner_source.to_string(),
        dat_path: None,
        bmp_path: None,
        summary,
        diagnostics,
    }
}

#[derive(Debug, Clone)]
pub struct SaveStore {
    pub game_root: PathBuf,
    pub save_dir: PathBuf,
    /// Optional explicit 32-byte build-D engine banner for original sidecar
    /// export. If `None`, export attempts to discover it from an existing
    /// parseable original `.dat` in `save_dir`.
    pub original_save_banner: Option<[u8; 32]>,
    /// Source label for `original_save_banner` (`cli`/`env`/`config`/...).
    pub original_save_banner_source: Option<String>,
    /// When true (default), build-D/new-family v5.8 runtime saves also write
    /// the mapped original `.dat` (+ `.bmp` when a frame is provided)
    /// alongside authoritative native JSON.
    pub original_save_export: bool,
    /// Explicit permission to overwrite existing original `.dat`/`.bmp` files.
    /// Default false: conflicts are blocked unless a UI confirmation or CLI
    /// flag grants one-action permission.
    pub original_save_overwrite: bool,
    /// Whether UI/CLI may delete original `.dat`/`.bmp` files (default false,
    /// read-only original policy).
    pub original_save_delete: bool,
    /// Deterministic test hook for exported 15-bit seed.
    pub original_save_seed: Option<u32>,
    /// Deterministic test hook for local-time/fallback clock epoch seconds.
    pub original_save_clock_epoch: Option<i64>,
    /// Deterministic test hook for local timezone offset east of UTC.
    pub original_timezone_offset: Option<i64>,
}

impl SaveStore {
    pub fn new(game_root: &Path, save_dir_override: Option<&Path>) -> Self {
        let env_override = std::env::var(SAVE_DIR_ENV)
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from);
        let save_dir = if let Some(path) = save_dir_override {
            path.to_path_buf()
        } else if let Some(path) = env_override {
            path
        } else {
            game_root.join("Save")
        };
        Self {
            game_root: game_root.to_path_buf(),
            save_dir,
            original_save_banner: None,
            original_save_banner_source: None,
            original_save_export: true,
            original_save_overwrite: false,
            original_save_delete: false,
            original_save_seed: None,
            original_save_clock_epoch: None,
            original_timezone_offset: None,
        }
    }

    pub fn set_original_save_banner(&mut self, banner: [u8; 32]) {
        self.original_save_banner = Some(banner);
    }

    pub fn set_original_save_banner_with_source(&mut self, banner: [u8; 32], source: &str) {
        self.original_save_banner = Some(banner);
        self.original_save_banner_source = Some(source.to_string());
    }

    pub fn with_original_save_banner(mut self, banner: [u8; 32]) -> Self {
        self.original_save_banner = Some(banner);
        self
    }

    pub fn config_path(&self) -> PathBuf {
        self.save_dir.join(CONFIG_FILE_NAME)
    }

    pub fn ensure_dir(&self) -> Result<()> {
        fs::create_dir_all(&self.save_dir)?;
        Ok(())
    }

    pub fn original_dat_path_for(&self, family: SlotFamily, slot: u32) -> Result<PathBuf> {
        Ok(self
            .save_dir
            .join(original_slot_dat_filename(family, slot)?))
    }

    pub fn original_bmp_path_for(&self, family: SlotFamily, slot: u32) -> Result<PathBuf> {
        Ok(self
            .save_dir
            .join(original_slot_bmp_filename(family, slot)?))
    }

    /// Enumerate and decode existing build-D original `.dat` slots (with
    /// optional `.bmp` sidecars) read-only. If `expected_banner` is provided,
    /// the 32-byte build-D banner must match fatally.
    pub fn list_original_saves(
        &self,
        expected_banner: Option<&[u8]>,
    ) -> OriginalSaveInspection {
        let mut candidates: Vec<(String, std::path::PathBuf)> = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.save_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.to_ascii_lowercase().ends_with(".dat") {
                    continue;
                }
                if parse_original_slot_filename(&name).is_some() {
                    candidates.push((name, entry.path()));
                }
            }
        }
        candidates.sort_by(|(name_a, _), (name_b, _)| {
            let loc_a = parse_original_slot_filename(name_a).unwrap();
            let loc_b = parse_original_slot_filename(name_b).unwrap();
            let fam_rank = |family: SlotFamily| match family {
                SlotFamily::Normal => 0u8,
                SlotFamily::Quick => 1,
                SlotFamily::Auto => 2,
            };
            (
                fam_rank(loc_a.family),
                loc_a.logical_slot,
                name_a.to_ascii_lowercase(),
            )
                .cmp(&(
                    fam_rank(loc_b.family),
                    loc_b.logical_slot,
                    name_b.to_ascii_lowercase(),
                ))
        });
        let mut inspection = OriginalSaveInspection::default();
        let expected_valid = expected_banner.map(|b| b.len() == ORIGINAL_SAVE_BANNER_LEN);
        if expected_banner.is_some() && expected_valid != Some(true) {
            inspection.diagnostics.push(warn(
                "persistence.original_save_banner_invalid",
                format!(
                    "expected original save banner must be {ORIGINAL_SAVE_BANNER_LEN} bytes; original slot listing skipped banner comparison"
                ),
                None,
            ));
        }
        let banner_to_use = if expected_valid == Some(true) {
            expected_banner
        } else {
            None
        };
        for (name, path) in candidates {
            let location = parse_original_slot_filename(&name).unwrap();
            match read_original_save_entry_with_timezone(
                &path,
                &name,
                location,
                banner_to_use,
                self.original_timezone_offset,
            ) {
                Ok(entry) => {
                    inspection.diagnostics.push(info(
                        "persistence.original_save_parsed",
                        format!(
                            "decoded original build-D save {} ({:?} slot {}, logical {}): title={:?}, script_index={}, save_point_index={}, variables={}, command_ids={}, timestamp={} (file mtime), thumbnail={}",
                            entry.filename,
                            entry.location.family.as_str(),
                            entry.location.slot,
                            entry.location.logical_slot,
                            entry.dat.title,
                            entry.dat.script_index,
                            entry.dat.save_point_index,
                            ORIGINAL_SAVE_VARIABLE_COUNT,
                            entry.dat.command_ids.len(),
                            entry.timestamp,
                            if entry.thumbnail.is_some() { "ok" } else { "absent/invalid" }
                        ),
                        None,
                    ));
                    if let Some(err) = &entry.thumbnail_error {
                        inspection.diagnostics.push(warn(
                            "persistence.original_save_bmp_invalid",
                            format!(
                                "original save {} has an unusable preview BMP ({err}); .dat game state remains valid",
                                entry.filename
                            ),
                            None,
                        ));
                    }
                    inspection.entries.push(entry);
                }
                Err(exc) => {
                    inspection.diagnostics.push(warn(
                        "persistence.original_save_invalid",
                        format!(
                            "could not decode original build-D save {name}: {exc}; ignored"
                        ),
                        None,
                    ));
                    inspection.errors.push(OriginalSaveFileError {
                        filename: name,
                        message: exc.to_string(),
                    });
                }
            }
        }
        inspection
    }

    pub fn read_original_save_by_location(
        &self,
        family: SlotFamily,
        slot: u32,
        expected_banner: Option<&[u8]>,
    ) -> Result<OriginalSaveEntry> {
        let location = original_slot_location(family, slot)?;
        let name = original_slot_dat_filename(family, slot)?;
        let path = self.save_dir.join(&name);
        read_original_save_entry_with_timezone(
            &path,
            &name,
            location,
            expected_banner,
            self.original_timezone_offset,
        )
    }

    fn validate_slot(slot: u32) -> Result<()> {
        if slot == 0 || slot > MAX_SLOTS {
            return Err(KaguyaError::Value(format!(
                "save slot {slot} is outside 1..={MAX_SLOTS}"
            )));
        }
        Ok(())
    }

    fn validate_slot_with_capacity(family: SlotFamily, slot: u32, capacity: u32) -> Result<()> {
        if slot == 0 || slot > capacity {
            return Err(KaguyaError::Value(format!(
                "{} save slot {slot} is outside 1..={capacity}",
                family.as_str()
            )));
        }
        Ok(())
    }

    pub fn slot_path(&self, slot: u32) -> Result<PathBuf> {
        self.slot_path_for(SlotFamily::Normal, slot)
    }

    pub fn slot_path_for(&self, family: SlotFamily, slot: u32) -> Result<PathBuf> {
        Self::validate_slot(slot)?;
        Ok(self.save_dir.join(family.filename(slot)))
    }

    pub fn slot_path_for_v58(&self, family: SlotFamily, slot: u32) -> Result<PathBuf> {
        Self::validate_slot_with_capacity(family, slot, v58_max_slots_for_family(family))?;
        Ok(self.save_dir.join(family.filename(slot)))
    }

    pub fn slot_thumbnail_path(&self, slot: u32) -> Result<PathBuf> {
        self.slot_thumbnail_path_for(SlotFamily::Normal, slot)
    }

    pub fn slot_thumbnail_path_for(&self, family: SlotFamily, slot: u32) -> Result<PathBuf> {
        Self::validate_slot(slot)?;
        Ok(self.save_dir.join(family.thumbnail_filename(slot)))
    }

    pub fn slot_thumbnail_path_for_v58(&self, family: SlotFamily, slot: u32) -> Result<PathBuf> {
        Self::validate_slot_with_capacity(family, slot, v58_max_slots_for_family(family))?;
        Ok(self.save_dir.join(family.thumbnail_filename(slot)))
    }

    pub fn save_slot_family(
        &self,
        family: SlotFamily,
        slot: u32,
        state: &Value,
        metadata: SlotMetadata,
        app_state: Option<&Value>,
        thumbnail: Option<&FrameBuffer>,
    ) -> Result<SlotMetadata> {
        Self::validate_slot(slot)?;
        self.save_slot_family_impl(family, slot, state, metadata, app_state, thumbnail)
    }

    pub fn save_slot_family_v58(
        &self,
        family: SlotFamily,
        slot: u32,
        state: &Value,
        metadata: SlotMetadata,
        app_state: Option<&Value>,
        thumbnail: Option<&FrameBuffer>,
    ) -> Result<SlotMetadata> {
        Self::validate_slot_with_capacity(family, slot, v58_max_slots_for_family(family))?;
        self.save_slot_family_impl(family, slot, state, metadata, app_state, thumbnail)
    }

    fn save_slot_family_impl(
        &self,
        family: SlotFamily,
        slot: u32,
        state: &Value,
        mut metadata: SlotMetadata,
        app_state: Option<&Value>,
        thumbnail: Option<&FrameBuffer>,
    ) -> Result<SlotMetadata> {
        self.ensure_dir()?;
        metadata.slot = slot;
        let png_path = self.save_dir.join(family.thumbnail_filename(slot));
        if let Some(frame) = thumbnail {
            frame.to_png(&png_path)?;
            metadata.thumbnail = Some(family.thumbnail_filename(slot));
        } else if png_path.exists() {
            let _ = fs::remove_file(&png_path);
            metadata.thumbnail = None;
        } else {
            metadata.thumbnail = None;
        }
        let mut envelope = Map::new();
        envelope.insert("format".into(), json!(SLOT_FORMAT));
        envelope.insert("slot".into(), json!(slot));
        envelope.insert("family".into(), json!(family.as_str()));
        envelope.insert("metadata".into(), metadata.to_json());
        envelope.insert("state".into(), state.clone());
        if let Some(app_state) = app_state {
            envelope.insert("app".into(), app_state.clone());
        }
        let text = serde_json::to_string_pretty(&Value::Object(envelope))
            .map_err(|e| KaguyaError::Value(format!("slot serialization failed: {e}")))?;
        let path = self.save_dir.join(family.filename(slot));
        let tmp = self.save_dir.join(format!(
            ".{}_{:04}.{}.tmp",
            family.own_prefix().trim_end_matches('_'),
            slot,
            std::process::id()
        ));
        fs::write(&tmp, text)?;
        if let Err(exc) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(exc.into());
        }
        Ok(metadata)
    }

    pub fn save_slot(
        &self,
        slot: u32,
        state: &Value,
        metadata: SlotMetadata,
        app_state: Option<&Value>,
        thumbnail: Option<&FrameBuffer>,
    ) -> Result<SlotMetadata> {
        self.save_slot_family(
            SlotFamily::Normal,
            slot,
            state,
            metadata,
            app_state,
            thumbnail,
        )
    }

    pub fn save_runtime_slot_family(
        &self,
        family: SlotFamily,
        runtime: &mut HeadlessRuntime,
        slot: u32,
        thumbnail: Option<&FrameBuffer>,
        app_state: Option<&Value>,
    ) -> Result<SlotMetadata> {
        let mut metadata = metadata_from_runtime(runtime, slot);
        apply_generated_title(&mut metadata, family, slot);
        self.save_runtime_slot_family_with_metadata(
            family,
            runtime,
            slot,
            metadata,
            thumbnail,
            app_state,
        )
    }

    /// Save a runtime slot using caller-supplied metadata (for example exact
    /// pending-confirm title/comment/timestamp captured when the dialog was
    /// opened) instead of recomputing metadata at accept time.
    pub fn save_runtime_slot_family_with_metadata(
        &self,
        family: SlotFamily,
        runtime: &mut HeadlessRuntime,
        slot: u32,
        metadata: SlotMetadata,
        thumbnail: Option<&FrameBuffer>,
        app_state: Option<&Value>,
    ) -> Result<SlotMetadata> {
        let state = runtime.snapshot();
        let saved = self.save_slot_family(family, slot, &state, metadata, app_state, thumbnail)?;
        if self.original_save_export {
            self.maybe_export_original_save(
                runtime,
                family,
                slot,
                &saved,
                thumbnail,
                app_state,
            );
        }
        Ok(saved)
    }

    pub fn save_runtime_slot_family_v58(
        &self,
        family: SlotFamily,
        runtime: &mut HeadlessRuntime,
        slot: u32,
        thumbnail: Option<&FrameBuffer>,
        app_state: Option<&Value>,
    ) -> Result<SlotMetadata> {
        let mut metadata = metadata_from_runtime(runtime, slot);
        apply_generated_title(&mut metadata, family, slot);
        self.save_runtime_slot_family_v58_with_metadata(
            family,
            runtime,
            slot,
            metadata,
            thumbnail,
            app_state,
        )
    }

    pub fn save_runtime_slot_family_v58_with_metadata(
        &self,
        family: SlotFamily,
        runtime: &mut HeadlessRuntime,
        slot: u32,
        metadata: SlotMetadata,
        thumbnail: Option<&FrameBuffer>,
        app_state: Option<&Value>,
    ) -> Result<SlotMetadata> {
        let state = runtime.snapshot();
        let saved =
            self.save_slot_family_v58(family, slot, &state, metadata, app_state, thumbnail)?;
        if self.original_save_export {
            self.maybe_export_original_save(
                runtime,
                family,
                slot,
                &saved,
                thumbnail,
                app_state,
            );
        }
        Ok(saved)
    }

    pub fn discover_original_export_banner(&self) -> Option<([u8; 32], String)> {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.save_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.to_ascii_lowercase().ends_with(".dat")
                    && parse_original_slot_filename(&name).is_some()
                {
                    candidates.push(entry.path());
                }
            }
        }
        candidates.sort();
        for path in candidates {
            let metadata = match fs::metadata(&path) {
                Ok(metadata) if metadata.len() <= ORIGINAL_SAVE_MAX_DAT_BYTES => metadata,
                _ => continue,
            };
            let _ = metadata;
            let data = match fs::read(&path) {
                Ok(data) if data.len() >= ORIGINAL_SAVE_BANNER_LEN => data,
                _ => continue,
            };
            let mut banner = [0u8; ORIGINAL_SAVE_BANNER_LEN];
            banner.copy_from_slice(&data[..ORIGINAL_SAVE_BANNER_LEN]);
            if parse_original_save_dat_with_banner(&data, Some(&banner)).is_ok() {
                let source = path
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or("existing_original_save")
                    .to_string();
                return Some((banner, source));
            }
        }
        None
    }

    /// Report the banner source that would be used for export without
    /// modifying any files: explicit/configured, discovered filename, or
    /// unavailable.
    pub fn describe_original_banner_source(&self) -> (String, bool) {
        if self.original_save_banner.is_some() {
            let source = self
                .original_save_banner_source
                .clone()
                .unwrap_or_else(|| "configured".into());
            return (source, true);
        }
        match self.discover_original_export_banner() {
            Some((_, filename)) => (filename, true),
            None => ("unavailable".into(), false),
        }
    }

    fn original_export_command_ids(
        &self,
        app_state: Option<&Value>,
    ) -> (Vec<u32>, &'static str) {
        if let Some(app_state) = app_state {
            if let Some(items) = app_state.get("read_command_ids").and_then(Value::as_array) {
                let mut seen = BTreeSet::new();
                let mut out = Vec::new();
                for item in items {
                    if let Some(id) = item.as_u64().and_then(|v| u32::try_from(v).ok()) {
                        if seen.insert(id) {
                            out.push(id);
                        }
                    }
                }
                return (out, "app_state.read_command_ids");
            }
            if let Some(items) = app_state.get("read_signatures").and_then(Value::as_array) {
                let mut ids = BTreeSet::new();
                for item in items {
                    let Some(signature) = item.as_str() else {
                        continue;
                    };
                    let Some(prefix) = signature.split('|').next() else {
                        continue;
                    };
                    if let Ok(id) = prefix.parse::<u32>() {
                        ids.insert(id);
                    }
                }
                return (ids.into_iter().collect(), "app_state.read_signatures");
            }
        }
        if let Ok(Some(flags)) = self.read_legacy_unread() {
            return (flags.read_command_ids(), "unread.ini_section0");
        }
        (Vec::new(), "empty_unavailable")
    }

    fn original_export_seed(&self, family: SlotFamily, slot: u32) -> u32 {
        self.original_save_seed
            .unwrap_or_else(|| choose_original_seed(family, slot))
    }

    /// Validate and write original build-D `.dat`/`.bmp` bytes for a runtime
    /// save. All bytes are validated/encoded before any target file is
    /// touched; both temp files are staged before renames; existing target
    /// originals are never overwritten unless `original_save_overwrite` is set.
    pub fn export_original_save_structured(
        &self,
        runtime: &mut HeadlessRuntime,
        family: SlotFamily,
        slot: u32,
        metadata: &SlotMetadata,
        thumbnail: Option<&FrameBuffer>,
        app_state: Option<&Value>,
    ) -> OriginalExportResult {
        let version = runtime.vm.game.params.version;
        let profile = runtime.vm.game.build_profile.as_str();
        if version < (5, 8) && !matches!(profile, "C" | "D" | "C/D") {
            return original_export_failure(
                "skipped_unsupported_profile",
                format!(
                    "original export skipped: profile {profile:?} version {:?} is not v5.8/new-family",
                    version
                ),
                family,
                slot,
                "unavailable",
                false,
                Value::Null,
                Vec::new(),
            );
        }
        let Some((banner, banner_source)) = (self
            .original_save_banner
            .map(|banner| {
                (
                    banner,
                    self.original_save_banner_source
                        .clone()
                        .unwrap_or_else(|| "configured".into()),
                )
            }))
            .or_else(|| self.discover_original_export_banner())
        else {
            let diag = warn(
                "original_save.export_banner_unavailable",
                format!(
                    "native save kept for {} slot {slot}; original build-D .dat/.bmp export skipped because no 32-byte engine banner was configured and no existing parseable original save could provide one",
                    family.as_str()
                ),
                None,
            );
            return original_export_failure(
                "skipped_banner_unavailable",
                "banner unavailable".into(),
                family,
                slot,
                "unavailable",
                false,
                Value::Null,
                vec![diag],
            );
        };
        let location = match original_slot_location(family, slot) {
            Ok(location) => location,
            Err(exc) => {
                return original_export_failure(
                    "failed",
                    exc.to_string(),
                    family,
                    slot,
                    &banner_source,
                    false,
                    Value::Null,
                    vec![warn(
                        "original_save.export_failed",
                        format!(
                            "native save kept authoritative; original build-D sidecar export failed for {} slot {slot}: {exc}",
                            family.as_str()
                        ),
                        None,
                    )],
                );
            }
        };
        let dat_filename = original_slot_dat_filename(family, slot).unwrap();
        let bmp_filename = original_slot_bmp_filename(family, slot).unwrap();
        let dat_path = self.save_dir.join(&dat_filename);
        let bmp_path = self.save_dir.join(&bmp_filename);
        if !self.original_save_overwrite && (dat_path.exists() || bmp_path.exists()) {
            let reason = format!(
                "existing original file(s) at target {} slot {slot} ({}{}) and overwrite was not confirmed",
                family.as_str(),
                if dat_path.exists() { &dat_filename } else { "" },
                if bmp_path.exists() {
                    if dat_path.exists() {
                        format!(", {bmp_filename}")
                    } else {
                        bmp_filename.clone()
                    }
                } else {
                    String::new()
                }
            );
            let diagnostics = vec![
                warn(
                    "original_save.export_conflict_blocked",
                    format!(
                        "native save kept authoritative; original build-D export blocked for {} slot {slot}: {reason}",
                        family.as_str()
                    ),
                    None,
                ),
                warn(
                    "original_save.original_overwrite_not_confirmed",
                    format!(
                        "refusing to overwrite existing original build-D file(s) for {} slot {slot} without explicit overwrite permission",
                        family.as_str()
                    ),
                    None,
                ),
            ];
            return original_export_failure(
                "blocked_conflict",
                reason,
                family,
                slot,
                &banner_source,
                true,
                json!({
                    "dat_filename": dat_filename,
                    "bmp_filename": bmp_filename,
                    "existing_dat": dat_path.exists(),
                    "existing_bmp": bmp_path.exists(),
                }),
                diagnostics,
            );
        }
        let build_and_write = (|| -> Result<(Value, Vec<Diagnostic>)> {
            let script_index_i32 = runtime.vm.script_index.ok_or_else(|| {
                format_error("cannot export original save: runtime has no active script_index")
            })?;
            let script_index = u32::try_from(script_index_i32).map_err(|_| {
                format_error(format!(
                    "cannot export original save: negative script_index {script_index_i32}"
                ))
            })?;
            let file_count = runtime
                .vm
                .game
                .params
                .file_table.len();
            if script_index as usize >= file_count {
                return Err(format_error(format!(
                    "cannot export original save: Files index {script_index} outside Files table length {file_count}"
                )));
            }
            let mut script_diags = Vec::new();
            let script = runtime
                .vm
                .game
                .load_script_by_files_index(script_index_i32, Some(&mut script_diags))
                .map_err(|exc| {
                    format_error(format!(
                        "cannot export original save: could not load Files[{script_index}]: {exc}"
                    ))
                })?;
            let offsets = script
                .segment("[SAVE]")
                .map(|segment| segment.offsets.clone())
                .unwrap_or_default();
            let restart_index = ScriptVariable::ResumePosition.index(&runtime.vm.vars.layout) as i32;
            let resume_position = if restart_index >= 0 {
                runtime.vm.vars.get(i64::from(restart_index)).ok()
            } else if runtime.vm.vars.layout.name == "new_cd" {
                runtime.vm.vars.get(54).ok()
            } else {
                None
            };
            let mut effective_restart = resume_position;
            let mut effective_position = runtime.vm.current_position;
            // The picture prompt records the last text line; a script
            // without one falls back to its last save point.
            let prompt_without_line = runtime
                .vm
                .current_menu
                .as_ref()
                .is_some_and(|menu| crate::picture_choice::buttons_of(menu).is_some())
                && !resume_position.is_some_and(|v| offsets.contains(&(v as u32)));
            if runtime.selection_menu.entered || runtime.map_call_active || prompt_without_line {
                if let Some(pos) = resolve_modal_export_save_point_offset(
                    &offsets,
                    runtime.vm.last_save_point_position,
                    runtime.vm.current_position,
                ) {
                    effective_restart = Some(pos as i32);
                    effective_position = pos as usize;
                }
            }
            // A choice is saved as itself, not as the text line before it.
            let mut export_family = family;
            if let Some(pos) = runtime
                .vm
                .shown_choice_offset()
                .filter(|&pos| offsets.contains(&(pos as u32)))
            {
                effective_restart = Some(pos as i32);
                effective_position = pos;
                export_family = SlotFamily::Normal;
            }
            let resolution = resolve_original_export_save_point(
                &offsets,
                effective_restart,
                effective_position,
                export_family,
            )
            .map_err(|exc| {
                format_error(format!(
                    "cannot export original save: {exc} (script_index={script_index}, resume_position={resume_position:?}, current_position=0x{:X})",
                    runtime.vm.current_position
                ))
            })?;
            let snapshot = runtime.vm.vars.snapshot();
            let mut variables = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
            let copied = snapshot.len().min(ORIGINAL_SAVE_VARIABLE_COUNT);
            variables[..copied].copy_from_slice(&snapshot[..copied]);
            let variables_padded = snapshot.len() < ORIGINAL_SAVE_VARIABLE_COUNT;
            let variables_truncated = snapshot.len() > ORIGINAL_SAVE_VARIABLE_COUNT;
            let truncated_nonzero = snapshot
                .iter()
                .skip(ORIGINAL_SAVE_VARIABLE_COUNT)
                .any(|value| *value != 0);
            let title = metadata.title.as_str();
            let comment = metadata.comment.as_deref().unwrap_or("");
            let (title_raw, title_encode_errors) = encode_original_cp932(title);
            let (comment_raw, comment_encode_errors) = encode_original_cp932(comment);
            let cp932_had_errors = title_encode_errors || comment_encode_errors;
            let (command_ids, command_ids_source) =
                self.original_export_command_ids(app_state);
            let seed = self.original_export_seed(family, slot);
            let dat = OriginalSaveDat {
                banner,
                seed,
                title: decode_original_cp932(&title_raw),
                comment: decode_original_cp932(&comment_raw),
                title_raw,
                comment_raw,
                script_index,
                save_point_index: resolution.save_point_index,
                variables,
                command_ids,
            };
            let dat_bytes = encode_original_save_dat(&dat)?;
            let bmp_bytes = match thumbnail {
                Some(frame) => Some(encode_original_bmp_frame(frame)?),
                None => None,
            };
            let dat_overwritten = dat_path.exists();
            let bmp_overwritten =
                bmp_bytes.as_ref().map(|_| bmp_path.exists()).unwrap_or(false);
            self.ensure_dir()?;
            let dat_tmp = self
                .save_dir
                .join(format!(".{dat_filename}.{}.tmp", std::process::id()));
            let bmp_tmp = bmp_bytes.as_ref().map(|_| {
                self.save_dir
                    .join(format!(".{bmp_filename}.{}.tmp", std::process::id()))
            });
            if let Err(exc) = fs::write(&dat_tmp, &dat_bytes) {
                let _ = fs::remove_file(&dat_tmp);
                return Err(exc.into());
            }
            if let (Some(bytes), Some(tmp)) = (&bmp_bytes, &bmp_tmp) {
                if let Err(exc) = fs::write(tmp, bytes) {
                    let _ = fs::remove_file(tmp);
                    let _ = fs::remove_file(&dat_tmp);
                    return Err(exc.into());
                }
            }
            if let Err(exc) = fs::rename(&dat_tmp, &dat_path) {
                let _ = fs::remove_file(&dat_tmp);
                if let Some(tmp) = &bmp_tmp {
                    let _ = fs::remove_file(tmp);
                }
                return Err(exc.into());
            }
            let mut wrote_bmp = false;
            if let (Some(bytes), Some(tmp)) = (&bmp_bytes, &bmp_tmp) {
                let _ = bytes;
                if let Err(exc) = fs::rename(tmp, &bmp_path) {
                    let _ = fs::remove_file(tmp);
                    let mut partial_diags = Vec::new();
                    partial_diags.push(warn(
                        "original_save.export_partial_swap",
                        format!(
                            "original export for {} slot {slot} renamed .dat before failing to rename .bmp: {exc}; report partial swap and verify the pair",
                            family.as_str()
                        ),
                        None,
                    ));
                    return Err(KaguyaError::Value(format!(
                        "partial swap: .dat written but .bmp rename failed: {exc}{}",
                        if partial_diags.is_empty() { "" } else { " (partial-swap diagnostic emitted)" }
                    )));
                }
                wrote_bmp = true;
            }
            let _ = wrote_bmp;
            let mut extra_diags: Vec<Diagnostic> = Vec::new();
            let mut mtime_applied = false;
            let mut mtime_unix: Option<i64> = None;
            let mut mtime_source = "filesystem_write_current";
            let mtime_target = if parse_stored_timestamp(&metadata.date).is_some() {
                self.original_timezone_offset
                    .map(|offset| stored_timestamp_to_epoch_with_offset(&metadata.date, offset))
                    .unwrap_or_else(|| stored_timestamp_to_epoch_local(&metadata.date))
            } else {
                None
            };
            match mtime_target {
                Some(epoch) => match set_file_mtime_unix(&dat_path, epoch) {
                    Ok(()) => {
                        mtime_applied = true;
                        mtime_unix = Some(epoch);
                        mtime_source = "stored_native_date";
                        extra_diags.push(info(
                            "original_save.mtime_applied",
                            format!(
                                "set exported {} mtime from native metadata.date {:?} to Unix epoch {epoch}",
                                dat_filename, metadata.date
                            ),
                            None,
                        ));
                    }
                    Err(exc) => {
                        extra_diags.push(warn(
                            "original_save.mtime_set_failed",
                            format!(
                                "exported {} but could not set mtime from native metadata.date {:?}: {exc}; using filesystem write time",
                                dat_filename, metadata.date
                            ),
                            None,
                        ));
                    }
                },
                None => {
                    extra_diags.push(warn(
                        "original_save.mtime_set_failed",
                        format!(
                            "native metadata.date {:?} is absent/invalid or cannot be converted in the configured local timezone; exported {} falls back to current write time",
                            metadata.date, dat_filename
                        ),
                        None,
                    ));
                    if let Some(epoch) = self.original_save_clock_epoch {
                        match set_file_mtime_unix(&dat_path, epoch) {
                            Ok(()) => {
                                mtime_applied = true;
                                mtime_unix = Some(epoch);
                                mtime_source = "filesystem_write_current";
                            }
                            Err(exc) => {
                                extra_diags.push(warn(
                                    "original_save.mtime_set_failed",
                                    format!(
                                        "could not apply injected fallback write-time mtime {epoch} to {}: {exc}",
                                        dat_filename
                                    ),
                                    None,
                                ));
                            }
                        }
                    }
                }
            }
            let summary = json!({
                "action": "exported",
                "family": family.as_str(),
                "slot": slot,
                "page": location.page,
                "row": location.slot,
                "logical_slot": location.logical_slot,
                "dat_filename": dat_filename,
                "bmp_filename": if bmp_bytes.is_some() { Some(bmp_filename) } else { None },
                "banner_source": banner_source,
                "seed": seed,
                "script_index": script_index,
                "save_point_index": resolution.save_point_index,
                "save_table_index": if resolution.auto_adjusted {
                    resolution.save_point_index.saturating_sub(1)
                } else {
                    resolution.save_point_index
                },
                "resume_offset": resolution.resume_offset,
                "resume_position": resume_position,
                "current_position": runtime.vm.current_position,
                "matched_resume_position": resolution.matched_resume_position,
                "auto_adjusted": resolution.auto_adjusted,
                "auto_relation_unknown": resolution.auto_adjusted,
                "variable_count": ORIGINAL_SAVE_VARIABLE_COUNT,
                "runtime_variable_count": snapshot.len(),
                "variables_padded": variables_padded,
                "variables_truncated": variables_truncated,
                "truncated_nonzero_variables": truncated_nonzero,
                "command_ids_count": dat.command_ids.len(),
                "command_ids_source": command_ids_source,
                "read_command_ids": dat.command_ids,
                "title": dat.title,
                "comment": dat.comment,
                "cp932_had_errors": cp932_had_errors,
                "thumbnail_written": bmp_bytes.is_some(),
                "dat_overwritten": dat_overwritten,
                "bmp_overwritten": bmp_overwritten,
                "native_json_authoritative": true,
                "mtime_source": mtime_source,
                "mtime_applied": mtime_applied,
                "mtime_unix": mtime_unix,
                "dat_path": dat_path.to_string_lossy(),
                "bmp_path": if bmp_bytes.is_some() { Some(bmp_path.to_string_lossy().to_string()) } else { None::<String> },
            });
            let mut diagnostics = extra_diags;
            diagnostics.push(info(
                "original_save.exported",
                format!(
                    "native save kept authoritative and exported original build-D {} slot {slot} sidecar {}{} ({}; script_index={}, save_point_index={}, vars={}, command_ids={}, banner={})",
                    family.as_str(),
                    dat_filename,
                    if bmp_bytes.is_some() { " + .bmp" } else { " (no .bmp: thumbnail frame unavailable)" },
                    command_ids_source,
                    script_index,
                    resolution.save_point_index,
                    ORIGINAL_SAVE_VARIABLE_COUNT,
                    dat.command_ids.len(),
                    banner_source
                ),
                None,
            ));
            if truncated_nonzero {
                diagnostics.push(warn(
                    "original_save.variables_truncated",
                    "runtime has more than 512 variables with nonzero values beyond index 511; original build-D export truncated to the fixed 512-variable array",
                    None,
                ));
            }
            if !resolution.matched_resume_position {
                diagnostics.push(warn(
                    "original_save.position_fallback",
                    format!(
                        "original export save_point_index resolved from current_position 0x{:X} because resume_position did not match a [SAVE] entry",
                        runtime.vm.current_position
                    ),
                    None,
                ));
            }
            if resolution.auto_adjusted {
                diagnostics.push(info(
                    "original_save.auto_save_w1_unknown",
                    format!(
                        "original auto-save export stored one-past save_point_index {} from the SAVE[w1-1]==resume_position relation; exact original auto-save replay conversion remains unknown",
                        resolution.save_point_index
                    ),
                    None,
                ));
            }
            if cp932_had_errors {
                diagnostics.push(warn(
                    "original_save.cp932_replacement",
                    "original export title/comment contained characters unrepresentable in CP932; tolerant encoding fallback was used",
                    None,
                ));
            }
            Ok((summary, diagnostics))
        })();
        match build_and_write {
            Ok((summary, diagnostics)) => OriginalExportResult {
                exported: true,
                blocked: false,
                action: "exported".into(),
                message: None,
                banner_source,
                dat_path: Some(dat_path),
                bmp_path: if summary["thumbnail_written"].as_bool().unwrap_or(false) {
                    Some(bmp_path)
                } else {
                    None
                },
                summary,
                diagnostics,
            },
            Err(exc) => {
                let mut diagnostics = vec![warn(
                    "original_save.export_failed",
                    format!(
                        "native save kept authoritative; original build-D sidecar export failed for {} slot {slot}: {exc}",
                        family.as_str()
                    ),
                    None,
                )];
                if exc.to_string().contains("partial swap") {
                    diagnostics.push(warn(
                        "original_save.export_partial_swap",
                        format!(
                            "original export for {} slot {slot} failed mid-rename: {exc}",
                            family.as_str()
                        ),
                        None,
                    ));
                }
                original_export_failure(
                    "failed",
                    exc.to_string(),
                    family,
                    slot,
                    &banner_source,
                    false,
                    Value::Null,
                    diagnostics,
                )
            }
        }
    }

    fn maybe_export_original_save(
        &self,
        runtime: &mut HeadlessRuntime,
        family: SlotFamily,
        slot: u32,
        metadata: &SlotMetadata,
        thumbnail: Option<&FrameBuffer>,
        app_state: Option<&Value>,
    ) {
        let result = self.export_original_save_structured(
            runtime,
            family,
            slot,
            metadata,
            thumbnail,
            app_state,
        );
        for diagnostic in &result.diagnostics {
            runtime.vm.diagnostics.push(diagnostic.clone());
        }
        if result.action == "skipped_unsupported_profile" {
            return;
        }
        if result.blocked {
            runtime.vm.emit(
                "original_save_overwrite_blocked",
                Map::from_iter([
                    ("family".to_string(), json!(family.as_str())),
                    ("slot".to_string(), json!(slot)),
                    (
                        "reason".to_string(),
                        json!(result.message.clone().unwrap_or_default()),
                    ),
                    ("banner_source".to_string(), json!(result.banner_source)),
                ]),
            );
        }
        let mut event_data = result
            .summary
            .as_object()
            .cloned()
            .unwrap_or_default();
        if result.action != "exported" {
            event_data.insert("action".into(), json!(result.action));
            event_data.insert("exported".into(), json!(false));
            event_data.insert("blocked".into(), json!(result.blocked));
            event_data.insert(
                "message".into(),
                json!(result.message.clone().unwrap_or_default()),
            );
            event_data.insert(
                "reason".into(),
                json!(result.message.clone().unwrap_or_default()),
            );
            event_data.insert("family".into(), json!(family.as_str()));
            event_data.insert("slot".into(), json!(slot));
        }
        event_data.insert("event_action".into(), json!(result.action));
        runtime.vm.emit("original_save_export", event_data);
    }

    pub fn save_runtime_slot(
        &self,
        runtime: &mut HeadlessRuntime,
        slot: u32,
        thumbnail: Option<&FrameBuffer>,
        app_state: Option<&Value>,
    ) -> Result<SlotMetadata> {
        self.save_runtime_slot_family(SlotFamily::Normal, runtime, slot, thumbnail, app_state)
    }

    pub fn load_slot(&self, slot: u32) -> Result<LoadedSlot> {
        self.load_slot_family(SlotFamily::Normal, slot)
    }

    pub fn load_slot_family(&self, family: SlotFamily, slot: u32) -> Result<LoadedSlot> {
        let path = self.slot_path_for(family, slot)?;
        self.load_slot_family_path(family, slot, &path)
    }

    pub fn load_slot_family_v58(&self, family: SlotFamily, slot: u32) -> Result<LoadedSlot> {
        let path = self.slot_path_for_v58(family, slot)?;
        self.load_slot_family_path(family, slot, &path)
    }

    fn load_slot_family_path(
        &self,
        family: SlotFamily,
        slot: u32,
        path: &Path,
    ) -> Result<LoadedSlot> {
        let path = path.to_path_buf();
        let text = fs::read_to_string(&path)
            .map_err(|exc| KaguyaError::Value(format!("could not read save slot {slot}: {exc}")))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|exc| KaguyaError::Vm(format!("invalid save slot {slot} JSON: {exc}")))?;
        let mut loaded = Self::parse_slot_family_value(family, slot, &value)?;
        apply_timestamp_display_fallback(&mut loaded.metadata, &path);
        Ok(loaded)
    }

    pub fn parse_slot_family_value(
        family: SlotFamily,
        slot: u32,
        value: &Value,
    ) -> Result<LoadedSlot> {
        let Some(obj) = value.as_object() else {
            return Err(KaguyaError::Vm(format!(
                "save slot {slot} must be a JSON object"
            )));
        };
        if obj.get("format").and_then(Value::as_str) != Some(SLOT_FORMAT) {
            return Err(KaguyaError::Vm(format!(
                "unsupported save slot format in slot {slot}"
            )));
        }
        let stored_slot = obj.get("slot").and_then(Value::as_u64).unwrap_or(0);
        if stored_slot != u64::from(slot) {
            return Err(KaguyaError::Vm(format!(
                "save slot {slot} envelope declares slot {stored_slot}"
            )));
        }
        if let Some(stored_family) = obj.get("family").and_then(Value::as_str) {
            if stored_family != family.as_str() {
                return Err(KaguyaError::Vm(format!(
                    "save slot {slot} envelope declares family {stored_family:?}, expected {:?}",
                    family.as_str()
                )));
            }
        }
        let metadata = obj
            .get("metadata")
            .map(|m| SlotMetadata::from_json(m, slot))
            .unwrap_or_else(|| SlotMetadata::from_json(&json!({}), slot));
        let state = obj
            .get("state")
            .cloned()
            .ok_or_else(|| KaguyaError::Vm(format!("save slot {slot} has no state payload")))?;
        if state.get("format").and_then(Value::as_str) != Some("kaguya-headless-state-v1") {
            return Err(KaguyaError::Vm(format!(
                "save slot {slot} state payload has unsupported format"
            )));
        }
        let app_state = obj.get("app").cloned().filter(|v| !v.is_null());
        Ok(LoadedSlot {
            metadata,
            state,
            app_state,
        })
    }

    /// Import/load an original build-D `.dat` slot into the native runtime
    /// (direct reconstruction fallback; see runtime diagnostics for unknown
    /// original replay semantics).
    pub fn load_original_save_into_runtime(
        &self,
        family: SlotFamily,
        slot: u32,
        expected_banner: Option<&[u8]>,
        runtime: &mut HeadlessRuntime,
    ) -> Result<(OriginalSaveEntry, OriginalSaveLoadInfo)> {
        let entry = self.read_original_save_by_location(family, slot, expected_banner)?;
        let info = runtime.load_original_save_dat(&entry.dat, family)?;
        Ok((entry, info))
    }

    pub fn load_original_save_path_into_runtime(
        &self,
        path: &Path,
        expected_banner: Option<&[u8]>,
        runtime: &mut HeadlessRuntime,
    ) -> Result<(OriginalSaveEntry, OriginalSaveLoadInfo)> {
        let filename = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format_error("original save path has no UTF-8 filename"))?;
        let location = parse_original_slot_filename(filename).ok_or_else(|| {
            format_error(format!(
                "filename {filename:?} is not a build-D original save slot name"
            ))
        })?;
        let entry = read_original_save_entry(path, filename, location, expected_banner)?;
        let info = runtime.load_original_save_dat(&entry.dat, location.family)?;
        Ok((entry, info))
    }

    /// Import a validated build-D original save into a native v5.8 JSON slot
    /// (plus PNG preview when a valid BMP sidecar exists). Never modifies the
    /// source original files and refuses to replace an existing native slot
    /// unless `overwrite_native` is true.
    pub fn import_original_save_to_native(
        &self,
        source_path: &Path,
        expected_banner: Option<&[u8]>,
        target_family: SlotFamily,
        target_slot: u32,
        overwrite_native: bool,
        runtime: &mut HeadlessRuntime,
    ) -> Result<OriginalImportResult> {
        let source_filename = source_path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| format_error("original save source path has no UTF-8 filename"))?
            .to_string();
        let source_location = parse_original_slot_filename(&source_filename).ok_or_else(|| {
            format_error(format!(
                "filename {source_filename:?} is not a build-D original save slot name"
            ))
        })?;
        let target_json_path = self.slot_path_for_v58(target_family, target_slot)?;
        if target_json_path.is_file() && !overwrite_native {
            return Err(KaguyaError::Value(format!(
                "native save slot {} {} already exists; refusing to overwrite without explicit --overwrite",
                target_family.as_str(),
                target_slot
            )));
        }
        let entry = read_original_save_entry_with_timezone(
            source_path,
            &source_filename,
            source_location,
            expected_banner,
            self.original_timezone_offset,
        )?;
        runtime.load_original_save_dat(&entry.dat, source_location.family)?;
        let mut metadata = SlotMetadata::from_original_entry(&entry, target_slot);
        metadata.script_index = Some(entry.dat.script_index as i32);
        metadata.position = Some(entry.dat.save_point_index as usize);
        metadata.save_point = Some(i64::from(entry.dat.save_point_index));
        let mut thumbnail_frame: Option<FrameBuffer> = None;
        if entry.thumbnail.is_some() {
            let bmp_path = source_path.with_extension("bmp");
            if let Ok(bytes) = fs::read(&bmp_path) {
                match crate::original_save::parse_original_bmp(&bytes)
                    .and_then(|bmp| bmp.to_frame_buffer())
                {
                    Ok(frame) => thumbnail_frame = Some(frame),
                    Err(exc) => {
                        runtime.vm.add_diagnostic(
                            "persistence.original_save_bmp_invalid",
                            format!(
                                "original save {} preview BMP could not be converted during import: {exc}; native slot created without PNG preview",
                                source_filename
                            ),
                            "warning",
                            Map::new(),
                        );
                    }
                }
            }
        }
        let state = runtime.snapshot();
        let app_state = json!({
            "read_command_ids": entry.dat.command_ids,
            "original_import_source": source_filename,
        });
        let saved = self.save_slot_family_v58(
            target_family,
            target_slot,
            &state,
            metadata,
            Some(&app_state),
            thumbnail_frame.as_ref(),
        )?;
        let native_thumbnail_path = saved
            .thumbnail
            .as_ref()
            .and_then(|_| self.slot_thumbnail_path_for_v58(target_family, target_slot).ok());
        runtime.vm.add_diagnostic(
            "app.original_slot_imported",
            format!(
                "imported original build-D save {} into native {} slot {target_slot} (title={:?}, date={}, script_index={}, save_point_index={}, thumbnail_converted={}); source original left untouched",
                source_filename,
                target_family.as_str(),
                saved.title,
                saved.date,
                entry.dat.script_index,
                entry.dat.save_point_index,
                thumbnail_frame.is_some()
            ),
            "info",
            Map::new(),
        );
        runtime.vm.emit(
            "original_save_imported",
            Map::from_iter([
                ("source".to_string(), json!(source_path.to_string_lossy())),
                ("source_filename".to_string(), json!(source_filename)),
                ("target".to_string(), json!(target_json_path.to_string_lossy())),
                ("family".to_string(), json!(target_family.as_str())),
                ("slot".to_string(), json!(target_slot)),
                ("mode".to_string(), json!("native_snapshot")),
                ("source_untouched".to_string(), json!(true)),
                (
                    "thumbnail_converted".to_string(),
                    json!(thumbnail_frame.is_some()),
                ),
            ]),
        );
        Ok(OriginalImportResult {
            entry,
            metadata: saved,
            target_family,
            target_slot,
            native_json_path: target_json_path,
            native_thumbnail_path,
            source_filename,
            source_path: source_path.to_path_buf(),
            thumbnail_converted: thumbnail_frame.is_some(),
        })
    }

    pub fn load_runtime_slot_family(
        &self,
        family: SlotFamily,
        runtime: &mut HeadlessRuntime,
        slot: u32,
    ) -> Result<LoadedSlot> {
        let loaded = self.load_slot_family(family, slot)?;
        load_slot_state(runtime, &loaded)?;
        Ok(loaded)
    }

    pub fn load_runtime_slot_family_v58(
        &self,
        family: SlotFamily,
        runtime: &mut HeadlessRuntime,
        slot: u32,
    ) -> Result<LoadedSlot> {
        let native_path = self.slot_path_for_v58(family, slot)?;
        if !native_path.is_file() {
            let original_path = self.original_dat_path_for(family, slot)?;
            if original_path.is_file() {
                let expected_banner = self.original_save_banner.as_ref().map(|b| b.as_slice());
                let (entry, _info) = self.load_original_save_into_runtime(
                    family,
                    slot,
                    expected_banner,
                    runtime,
                )?;
                let metadata = SlotMetadata::from_original_entry(&entry, slot);
                let state = runtime.snapshot();
                return Ok(LoadedSlot {
                    metadata,
                    state,
                    app_state: None,
                });
            }
        }
        let loaded = self.load_slot_family_v58(family, slot)?;
        load_slot_state(runtime, &loaded)?;
        Ok(loaded)
    }

    pub fn load_runtime_slot(
        &self,
        runtime: &mut HeadlessRuntime,
        slot: u32,
    ) -> Result<LoadedSlot> {
        self.load_runtime_slot_family(SlotFamily::Normal, runtime, slot)
    }

    pub fn delete_slot(&self, slot: u32) -> Result<bool> {
        self.delete_slot_family(SlotFamily::Normal, slot)
    }

    pub fn delete_slot_family(&self, family: SlotFamily, slot: u32) -> Result<bool> {
        let path = self.slot_path_for(family, slot)?;
        let thumb = self.slot_thumbnail_path_for(family, slot)?;
        self.delete_slot_paths(&path, &thumb)
    }

    pub fn delete_slot_family_v58(&self, family: SlotFamily, slot: u32) -> Result<bool> {
        let path = self.slot_path_for_v58(family, slot)?;
        let thumb = self.slot_thumbnail_path_for_v58(family, slot)?;
        self.delete_slot_paths(&path, &thumb)
    }

    fn delete_slot_paths(&self, path: &Path, thumb: &Path) -> Result<bool> {
        let mut existed = false;
        if path.exists() {
            fs::remove_file(path)?;
            existed = true;
        }
        if thumb.exists() {
            fs::remove_file(thumb)?;
            existed = true;
        }
        Ok(existed)
    }

    /// Remove only the matching build-D `.dat` and optional `.bmp` files for a
    /// logical slot/family. Never touches unrelated names.
    pub fn delete_original_slot_files(
        &self,
        family: SlotFamily,
        slot: u32,
    ) -> Result<OriginalDeleteResult> {
        let _ = original_slot_location(family, slot)?;
        let mut removed_files = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.save_dir) {
            let mut candidates: Vec<(String, PathBuf)> = Vec::new();
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let Some(location) = parse_original_slot_filename(&name) else {
                    continue;
                };
                if location.family == family && location.logical_slot == slot {
                    candidates.push((name, entry.path()));
                }
            }
            candidates.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
            for (name, path) in candidates {
                if path.is_file() {
                    fs::remove_file(&path)?;
                    removed_files.push(name);
                }
            }
        }
        Ok(OriginalDeleteResult {
            deleted: !removed_files.is_empty(),
            blocked_read_only: false,
            removed_files,
        })
    }

    /// Guarded original delete honoring `original_save_delete` (default false
    /// read-only policy).
    pub fn delete_original_save_family(
        &self,
        family: SlotFamily,
        slot: u32,
    ) -> Result<OriginalDeleteResult> {
        if !self.original_save_delete {
            let _ = original_slot_location(family, slot)?;
            return Ok(OriginalDeleteResult {
                deleted: false,
                blocked_read_only: true,
                removed_files: Vec::new(),
            });
        }
        self.delete_original_slot_files(family, slot)
    }

    pub fn list_slots(&self) -> Vec<SlotEntry> {
        self.list_slots_for_family(SlotFamily::Normal)
    }

    pub fn list_slots_for_family(&self, family: SlotFamily) -> Vec<SlotEntry> {
        self.list_slots_for_family_with_capacity(family, MAX_SLOTS, "is_new")
    }

    pub fn list_slots_for_family_v58(&self, family: SlotFamily) -> Vec<SlotEntry> {
        self.list_slots_for_family_v58_with_new_key(family, "is_new")
    }

    pub fn list_slots_for_family_v58_with_new_key(
        &self,
        family: SlotFamily,
        new_flag_key: &str,
    ) -> Vec<SlotEntry> {
        let key = if new_flag_key.trim().is_empty() {
            "is_new"
        } else {
            new_flag_key
        };
        self.list_slots_for_family_with_capacity(
            family,
            v58_max_slots_for_family(family),
            key,
        )
    }

    fn list_slots_for_family_with_capacity(
        &self,
        family: SlotFamily,
        capacity: u32,
        new_flag_key: &str,
    ) -> Vec<SlotEntry> {
        self.list_slots_for_family_with_capacity_diagnostics(family, capacity, new_flag_key)
            .0
    }

    fn list_slots_for_family_with_capacity_diagnostics(
        &self,
        family: SlotFamily,
        capacity: u32,
        new_flag_key: &str,
    ) -> (Vec<SlotEntry>, Vec<Diagnostic>) {
        let mut diagnostics = Vec::new();
        let mut original_by_slot: std::collections::BTreeMap<u32, OriginalSaveEntry> =
            std::collections::BTreeMap::new();
        if capacity == v58_max_slots_for_family(family) && capacity != MAX_SLOTS {
            let expected_banner = self.original_save_banner.as_ref().map(|b| b.as_slice());
            let inspection = self.list_original_saves(expected_banner);
            diagnostics.extend(inspection.diagnostics);
            for entry in inspection.entries {
                if entry.location.family != family {
                    continue;
                }
                let slot = entry.location.logical_slot;
                if slot == 0 || slot > capacity {
                    continue;
                }
                if original_by_slot.contains_key(&slot) {
                    diagnostics.push(warn(
                        "persistence.original_save_duplicate_slot",
                        format!(
                            "multiple original build-D files map to {} slot {slot}; keeping first deterministic entry and ignoring {}",
                            family.as_str(),
                            entry.filename
                        ),
                        None,
                    ));
                    continue;
                }
                original_by_slot.insert(slot, entry);
            }
        }
        let mut entries = Vec::new();
        for slot in 1..=capacity {
            let path = if capacity == MAX_SLOTS {
                match self.slot_path_for(family, slot) {
                    Ok(path) => path,
                    Err(_) => continue,
                }
            } else {
                match self.slot_path_for_v58(family, slot) {
                    Ok(path) => path,
                    Err(_) => continue,
                }
            };
            let original_entry = original_by_slot.remove(&slot);
            let original_present = original_entry.is_some();
            if !path.is_file() {
                if let Some(original) = original_entry {
                    let metadata = SlotMetadata::from_original_entry(&original, slot);
                    let thumbnail_kind = if original.thumbnail.is_some() {
                        SlotThumbnailKind::OriginalBmp
                    } else {
                        SlotThumbnailKind::Missing
                    };
                    entries.push(SlotEntry {
                        slot,
                        exists: true,
                        metadata: Some(metadata),
                        error: None,
                        is_new: false,
                        origin: SlotOrigin::Original,
                        read_only: true,
                        original_present: true,
                        thumbnail_kind,
                    });
                } else {
                    entries.push(SlotEntry::empty(slot));
                }
                continue;
            }
            if original_present {
                if let Some(original) = &original_entry {
                    diagnostics.push(info(
                        "persistence.original_save_precedence_native",
                        format!(
                            "native JSON slot {} {} is authoritative over original build-D save {}; native metadata/preview/load/delete defaults preserved and original files remain untouched",
                            family.as_str(),
                            slot,
                            original.filename
                        ),
                        None,
                    ));
                }
            }
            entries.push(self.native_slot_entry(
                family,
                slot,
                &path,
                new_flag_key,
                original_present,
            ));
        }
        (entries, diagnostics)
    }

    /// The list entry of an existing native slot file.
    fn native_slot_entry(
        &self,
        family: SlotFamily,
        slot: u32,
        path: &Path,
        new_flag_key: &str,
        original_present: bool,
    ) -> SlotEntry {
        let parsed = fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok());
        let is_new = parsed
            .as_ref()
            .and_then(|value| {
                value
                    .get("metadata")
                    .and_then(|m| m.get(new_flag_key))
                    .and_then(Value::as_bool)
            })
            .unwrap_or(false);
        let loaded = match parsed {
            Some(value) => Self::parse_slot_family_value(family, slot, &value),
            None => self.load_slot_family_path(family, slot, path),
        };
        match loaded {
            Ok(mut loaded) => {
                apply_timestamp_display_fallback(&mut loaded.metadata, path);
                SlotEntry {
                    slot,
                    exists: true,
                    metadata: Some(loaded.metadata),
                    error: None,
                    is_new,
                    origin: SlotOrigin::Native,
                    read_only: false,
                    original_present,
                    thumbnail_kind: SlotThumbnailKind::NativePng,
                }
            }
            Err(exc) => SlotEntry {
                slot,
                exists: true,
                metadata: None,
                error: Some(exc.to_string()),
                is_new,
                origin: SlotOrigin::Native,
                read_only: false,
                original_present,
                thumbnail_kind: SlotThumbnailKind::Missing,
            },
        }
    }

    /// The existing slots of a v5.7 family in slot order. Only files that are
    /// there are listed; slots past the family's last one are left alone.
    pub fn list_slots_for_family_v57(&self, family: SlotFamily) -> Vec<SlotEntry> {
        let Ok(dir) = fs::read_dir(&self.save_dir) else {
            return Vec::new();
        };
        let mut slots: Vec<u32> = dir
            .flatten()
            .filter_map(|entry| {
                let name = entry.file_name();
                let name = name.to_str()?;
                let digits = name
                    .strip_prefix(family.own_prefix())?
                    .strip_suffix(".json")?;
                let slot: u32 = digits.parse().ok()?;
                ((1..=v57_max_slots_for_family(family)).contains(&slot)
                    && name == family.filename(slot)
                    && entry.path().is_file())
                .then_some(slot)
            })
            .collect();
        slots.sort_unstable();
        slots
            .into_iter()
            .map(|slot| {
                let path = self.save_dir.join(family.filename(slot));
                self.native_slot_entry(family, slot, &path, "is_new", false)
            })
            .collect()
    }

    pub fn slot_path_for_v57(&self, family: SlotFamily, slot: u32) -> Result<PathBuf> {
        Self::validate_slot_with_capacity(family, slot, v57_max_slots_for_family(family))?;
        Ok(self.save_dir.join(family.filename(slot)))
    }

    pub fn slot_thumbnail_path_for_v57(&self, family: SlotFamily, slot: u32) -> Result<PathBuf> {
        Self::validate_slot_with_capacity(family, slot, v57_max_slots_for_family(family))?;
        Ok(self.save_dir.join(family.thumbnail_filename(slot)))
    }

    pub fn save_runtime_slot_family_v57_with_metadata(
        &self,
        family: SlotFamily,
        runtime: &mut HeadlessRuntime,
        slot: u32,
        metadata: SlotMetadata,
        thumbnail: Option<&FrameBuffer>,
        app_state: Option<&Value>,
    ) -> Result<SlotMetadata> {
        Self::validate_slot_with_capacity(family, slot, v57_max_slots_for_family(family))?;
        let state = runtime.snapshot();
        let saved =
            self.save_slot_family_impl(family, slot, &state, metadata, app_state, thumbnail)?;
        if self.original_save_export {
            self.maybe_export_original_save(
                runtime, family, slot, &saved, thumbnail, app_state,
            );
        }
        Ok(saved)
    }

    pub fn load_runtime_slot_family_v57(
        &self,
        family: SlotFamily,
        runtime: &mut HeadlessRuntime,
        slot: u32,
    ) -> Result<LoadedSlot> {
        let path = self.slot_path_for_v57(family, slot)?;
        let loaded = self.load_slot_family_path(family, slot, &path)?;
        load_slot_state(runtime, &loaded)?;
        Ok(loaded)
    }

    pub fn delete_slot_family_v57(&self, family: SlotFamily, slot: u32) -> Result<bool> {
        let path = self.slot_path_for_v57(family, slot)?;
        let thumb = self.slot_thumbnail_path_for_v57(family, slot)?;
        self.delete_slot_paths(&path, &thumb)
    }

    /// Merged native+original inventory for one v5.8 family with precedence
    /// diagnostics. Native JSON wins; original-only slots are read-only.
    pub fn list_merged_slots_for_family_v58(
        &self,
        family: SlotFamily,
        new_flag_key: &str,
    ) -> (Vec<SlotEntry>, Vec<Diagnostic>) {
        let key = if new_flag_key.trim().is_empty() {
            "is_new"
        } else {
            new_flag_key
        };
        self.list_slots_for_family_with_capacity_diagnostics(
            family,
            v58_max_slots_for_family(family),
            key,
        )
    }

    /// Update an optional boolean metadata flag in an existing slot envelope
    /// without changing the authoritative state payload (used for NEW marker
    /// semantics keyed by `save_load_config.new_flag_key`).
    pub fn set_slot_metadata_flag_v58(
        &self,
        family: SlotFamily,
        slot: u32,
        key: &str,
        value: bool,
    ) -> Result<()> {
        let key = if key.trim().is_empty() { "is_new" } else { key.trim() };
        let path = self.slot_path_for_v58(family, slot)?;
        let text = fs::read_to_string(&path)?;
        let mut value_json: Value = serde_json::from_str(&text)
            .map_err(|e| KaguyaError::Vm(format!("invalid save slot {slot} JSON: {e}")))?;
        let Some(root) = value_json.as_object_mut() else {
            return Ok(());
        };
        let metadata = root
            .entry("metadata".to_string())
            .or_insert_with(|| Value::Object(Map::new()));
        if !metadata.is_object() {
            *metadata = Value::Object(Map::new());
        }
        if let Some(map) = metadata.as_object_mut() {
            map.insert(key.to_string(), Value::Bool(value));
        }
        let serialized = serde_json::to_string_pretty(&value_json)
            .map_err(|e| KaguyaError::Value(format!("slot serialization failed: {e}")))?;
        let tmp = path.with_extension(format!("json.{}.tmp", std::process::id()));
        fs::write(&tmp, serialized)?;
        if let Err(exc) = fs::rename(&tmp, &path) {
            let _ = fs::remove_file(&tmp);
            return Err(exc.into());
        }
        Ok(())
    }

    pub fn slot_metadata_flag_v58(
        &self,
        family: SlotFamily,
        slot: u32,
        key: &str,
    ) -> Result<bool> {
        let key = if key.trim().is_empty() { "is_new" } else { key.trim() };
        let path = self.slot_path_for_v58(family, slot)?;
        let text = fs::read_to_string(&path)?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| KaguyaError::Vm(format!("invalid save slot {slot} JSON: {e}")))?;
        Ok(value
            .get("metadata")
            .and_then(|m| m.get(key))
            .and_then(Value::as_bool)
            .unwrap_or(false))
    }

    pub fn finfo_ini_present(&self) -> bool {
        self.save_dir.join(LEGACY_FINFO_FILENAME).is_file()
    }

    pub fn read_legacy_env(&self) -> Result<Option<LegacyEnvIni>> {
        match read_optional_bounded(
            &self.save_dir.join(LEGACY_ENV_FILENAME),
            MAX_LEGACY_CONFIG_BYTES,
            LEGACY_ENV_FILENAME,
        )? {
            Some(bytes) => parse_env_ini(&bytes).map(Some),
            None => Ok(None),
        }
    }

    /// Atomically write env.ini in the save directory, preserving unknown and
    /// reserved bytes from the parsed value. Refuses to overwrite a bad file.
    pub fn write_legacy_env(&self, env: &LegacyEnvIni) -> Result<()> {
        write_env_ini_atomic(&self.save_dir.join(LEGACY_ENV_FILENAME), env)
    }

    pub fn read_legacy_unread(&self) -> Result<Option<UnreadFlags>> {
        match read_optional_bounded(
            &self.save_dir.join(LEGACY_UNREAD_FILENAME),
            MAX_LEGACY_CONFIG_BYTES,
            LEGACY_UNREAD_FILENAME,
        )? {
            Some(bytes) => parse_unread_ini(&bytes).map(Some),
            None => Ok(None),
        }
    }

    pub fn read_legacy_secret(&self, picture_key: Option<&[u8]>) -> Result<Option<SecretIni>> {
        match read_optional_bounded(
            &self.save_dir.join(LEGACY_SECRET_FILENAME),
            MAX_LEGACY_CONFIG_BYTES,
            LEGACY_SECRET_FILENAME,
        )? {
            Some(bytes) => parse_secret_ini_with_key(&bytes, picture_key).map(Some),
            None => Ok(None),
        }
    }

    pub fn read_legacy_global(&self, picture_key: &[u8]) -> Result<Option<LegacyGlobalIni>> {
        match read_optional_bounded(
            &self.save_dir.join(LEGACY_GLOBAL_FILENAME),
            MAX_LEGACY_CONFIG_BYTES,
            LEGACY_GLOBAL_FILENAME,
        )? {
            Some(bytes) => parse_global_ini(&bytes, picture_key).map(Some),
            None => Ok(None),
        }
    }

    pub fn read_legacy_sosf(&self) -> Result<Option<LegacySaveFileState>> {
        match read_optional_bounded(
            &self.save_dir.join("sosf.ini"),
            MAX_LEGACY_CONFIG_BYTES,
            "sosf.ini",
        )? {
            Some(bytes) => parse_sosf_ini(&bytes).map(Some),
            None => Ok(None),
        }
    }

    /// Inspect original save/config helper files read-only and report
    /// structured parse results plus bounded diagnostics. Native JSON slots and
    /// `native_config.json` remain authoritative; build-D original `.dat`/`.bmp`
    /// slots are decoded read-only, and `global.ini` decoding requires
    /// `params.dat` `picture key` (use `inspect_legacy_files_with_picture_key`).
    pub fn inspect_legacy_files(&self) -> LegacyPersistenceInspection {
        self.inspect_legacy_files_with_picture_key(None)
    }

    /// Like `inspect_legacy_files`, supplying the game's `params.dat` `picture key`
    /// so `global.ini` and keyed `secret.ini` truth flags can be decoded
    /// read-only. Original slot banners are decoded/preserved without
    /// comparison in this no-banner helper.
    pub fn inspect_legacy_files_with_picture_key(
        &self,
        picture_key: Option<&[u8]>,
    ) -> LegacyPersistenceInspection {
        self.inspect_legacy_files_with_options(picture_key, None)
    }

    pub fn inspect_legacy_files_with_picture_key_and_banner(
        &self,
        picture_key: Option<&[u8]>,
        expected_banner: Option<&[u8]>,
    ) -> LegacyPersistenceInspection {
        self.inspect_legacy_files_with_options(picture_key, expected_banner)
    }

    pub fn inspect_legacy_files_with_options(
        &self,
        picture_key: Option<&[u8]>,
        expected_banner: Option<&[u8]>,
    ) -> LegacyPersistenceInspection {
        let mut inspection = LegacyPersistenceInspection::default();
        let mut config_summary: Vec<String> = Vec::new();
        let mut errors: Vec<String> = Vec::new();
        let mut any_config_seen = false;

        let env_path = self.save_dir.join(LEGACY_ENV_FILENAME);
        if env_path.is_file() {
            any_config_seen = true;
            match read_optional_bounded(&env_path, MAX_LEGACY_CONFIG_BYTES, LEGACY_ENV_FILENAME) {
                Ok(Some(bytes)) => match parse_env_ini(&bytes) {
                    Ok(parsed) => {
                        let (bgm, se, voice) = parsed.master_volumes();
                        let message = format!(
                            "parsed env.ini: extra_blocks={}, masters={} (bgm={bgm:?}, se={se:?}, voice={voice:?}), character_groups={}, effects={}, options_section={} byte(s) at offset {}, names={:?}/{:?}",
                            parsed.record_count,
                            parsed.masters.len(),
                            parsed.character_groups.len(),
                            parsed.effects.len(),
                            parsed.options_length,
                            parsed.options_offset,
                            parsed.tail.given_name,
                            parsed.tail.family_name
                        );
                        inspection.diagnostics.push(info(
                            "persistence.env_ini_parsed",
                            message,
                            None,
                        ));
                        config_summary.push("env.ini (read-only parsed)".into());
                        inspection.env = Some(parsed);
                    }
                    Err(exc) => {
                        errors.push(format!("env.ini: {exc}"));
                        inspection.env_error = Some(exc.to_string());
                    }
                },
                Ok(None) => {}
                Err(exc) => {
                    errors.push(format!("env.ini: {exc}"));
                    inspection.env_error = Some(exc.to_string());
                }
            }
        }

        let unread_path = self.save_dir.join(LEGACY_UNREAD_FILENAME);
        if unread_path.is_file() {
            any_config_seen = true;
            match read_optional_bounded(
                &unread_path,
                MAX_LEGACY_CONFIG_BYTES,
                LEGACY_UNREAD_FILENAME,
            ) {
                Ok(Some(bytes)) => match parse_unread_ini(&bytes) {
                    Ok(parsed) => {
                        let message = format!(
                            "parsed unread.ini raw flag tables: layout={} sections, command={}, choice={}, message={} flag(s); read counts=({}, {}, {}); which tables the old-build 2-section mapping corresponds to is unknown",
                            parsed.layout.as_str(),
                            parsed.command_count(),
                            parsed.choice_count(),
                            parsed.message_count(),
                            parsed.command_read.iter().filter(|v| **v != 0).count(),
                            parsed.choice_read.iter().filter(|v| **v != 0).count(),
                            parsed.message_read.iter().filter(|v| **v != 0).count()
                        );
                        inspection.diagnostics.push(info(
                            "persistence.unread_ini_parsed",
                            message,
                            None,
                        ));
                        config_summary.push("unread.ini (read-only parsed)".into());
                        inspection.unread = Some(parsed);
                    }
                    Err(exc) => {
                        errors.push(format!("unread.ini: {exc}"));
                        inspection.unread_error = Some(exc.to_string());
                    }
                },
                Ok(None) => {}
                Err(exc) => {
                    errors.push(format!("unread.ini: {exc}"));
                    inspection.unread_error = Some(exc.to_string());
                }
            }
        }

        let secret_path = self.save_dir.join(LEGACY_SECRET_FILENAME);
        if secret_path.is_file() {
            any_config_seen = true;
            match read_optional_bounded(
                &secret_path,
                MAX_LEGACY_CONFIG_BYTES,
                LEGACY_SECRET_FILENAME,
            ) {
                Ok(Some(bytes)) => match parse_secret_ini_with_key(&bytes, picture_key) {
                    Ok(parsed) => {
                        let message = format!(
                            "parsed secret.ini two keyed flag streams: count1={}, count2={}, keyed_decode={}, flags_true=({}, {}), raw_nonzero=({}, {}); flag meanings are unknown",
                            parsed.array1.len(),
                            parsed.array2.len(),
                            parsed.keyed_decode,
                            parsed.flags1.iter().filter(|v| **v).count(),
                            parsed.flags2.iter().filter(|v| **v).count(),
                            parsed.array1.iter().filter(|v| **v != 0).count(),
                            parsed.array2.iter().filter(|v| **v != 0).count()
                        );
                        inspection.diagnostics.push(info(
                            "persistence.secret_ini_parsed",
                            message,
                            None,
                        ));
                        config_summary.push(format!(
                            "secret.ini (read-only parsed, keyed_decode={})",
                            parsed.keyed_decode
                        ));
                        inspection.secret = Some(parsed);
                    }
                    Err(exc) => {
                        errors.push(format!("secret.ini: {exc}"));
                        inspection.secret_error = Some(exc.to_string());
                    }
                },
                Ok(None) => {}
                Err(exc) => {
                    errors.push(format!("secret.ini: {exc}"));
                    inspection.secret_error = Some(exc.to_string());
                }
            }
        }

        let sosf_path = self.save_dir.join("sosf.ini");
        if sosf_path.is_file() {
            any_config_seen = true;
            match read_optional_bounded(
                &sosf_path,
                MAX_LEGACY_CONFIG_BYTES,
                "sosf.ini",
            ) {
                Ok(Some(bytes)) => match parse_sosf_ini(&bytes) {
                    Ok(parsed) => {
                        let message = format!(
                            "parsed old-build sosf.ini read-only: fields={:?}, u16 slots={} (e.g. {:?}); new builds do not persist sosf.ini and it is not used for native save menus",
                            parsed.fields,
                            parsed.slots.len(),
                            parsed.slots.first()
                        );
                        inspection.diagnostics.push(info(
                            "persistence.sosf_ini_parsed",
                            message,
                            None,
                        ));
                        config_summary
                            .push("sosf.ini (old-build read-only parsed)".into());
                        inspection.sosf = Some(parsed);
                    }
                    Err(exc) => {
                        errors.push(format!("sosf.ini: {exc}"));
                        inspection.sosf_error = Some(exc.to_string());
                        inspection.diagnostics.push(warn(
                            "persistence.sosf_ini_invalid",
                            format!("Save/sosf.ini could not be parsed read-only: {exc}; ignored"),
                            None,
                        ));
                    }
                },
                Ok(None) => {}
                Err(exc) => {
                    errors.push(format!("sosf.ini: {exc}"));
                    inspection.sosf_error = Some(exc.to_string());
                    inspection.diagnostics.push(warn(
                        "persistence.sosf_ini_invalid",
                        format!("Save/sosf.ini was not loaded ({exc}); ignored"),
                        None,
                    ));
                }
            }
        }

        let finfo_path = self.save_dir.join(LEGACY_FINFO_FILENAME);
        if finfo_path.is_file() {
            match read_optional_bounded(&finfo_path, MAX_LEGACY_FINFO_BYTES, LEGACY_FINFO_FILENAME)
            {
                Ok(Some(bytes)) => match parse_finfo_ini(&bytes) {
                    Ok(parsed) => {
                        inspection.diagnostics.push(info(
                            "persistence.finfo_ini_parsed",
                            format!(
                                "parsed finfo.ini layout={} total_entries={} archives={}; cache is rebuildable and ignored for asset resolution",
                                parsed.layout.as_str(),
                                parsed.total_entry_count,
                                parsed.archives.len()
                            ),
                            None,
                        ));
                        inspection.finfo = Some(parsed);
                    }
                    Err(exc) => {
                        inspection.finfo_error = Some(exc.to_string());
                        inspection.diagnostics.push(warn(
                            "persistence.finfo_ini_unreadable",
                            format!(
                                "Save/finfo.ini could not be parsed as a v5.7-old or v5.8-new index ({exc}); ignored (archives are rebuilt by scanning installs)"
                            ),
                            None,
                        ));
                    }
                },
                Ok(None) => {}
                Err(exc) => {
                    inspection.finfo_error = Some(exc.to_string());
                    inspection.diagnostics.push(warn(
                        "persistence.finfo_ini_unreadable",
                        format!("Save/finfo.ini was not loaded ({exc}); ignored"),
                        None,
                    ));
                }
            }
        }

        let global_path = self.save_dir.join(LEGACY_GLOBAL_FILENAME);
        if global_path.is_file() {
            any_config_seen = true;
            inspection.global_present = true;
            let size = fs::metadata(&global_path).ok().map(|m| m.len() as usize);
            inspection.global_size = size;
            match picture_key {
                Some(key) => {
                    match read_optional_bounded(
                        &global_path,
                        MAX_LEGACY_CONFIG_BYTES,
                        LEGACY_GLOBAL_FILENAME,
                    ) {
                        Ok(Some(bytes)) => match parse_global_ini(&bytes, key) {
                            Ok(parsed) => {
                                inspection.diagnostics.push(info(
                                    "persistence.global_ini_parsed",
                                    format!(
                                        "parsed global.ini 32-word XOR table with params.dat picture key (zero-substituted low/high slices): non_zero_words={}, words={:?}; word meanings are unknown and the original file is not rewritten",
                                        parsed.words.iter().filter(|w| **w != 0).count(),
                                        parsed.words
                                    ),
                                    None,
                                ));
                                config_summary
                                    .push("global.ini (read-only decoded with picture key)".into());
                                inspection.global = Some(parsed);
                            }
                            Err(exc) => {
                                errors.push(format!("global.ini: {exc}"));
                                inspection.global_error = Some(exc.to_string());
                                inspection.diagnostics.push(warn(
                                    "persistence.global_ini_invalid",
                                    format!(
                                        "Save/global.ini present ({} byte(s)) could not be decoded with params.dat picture key: {exc}; ignored",
                                        size.unwrap_or(0)
                                    ),
                                    None,
                                ));
                            }
                        },
                        Ok(None) => {}
                        Err(exc) => {
                            errors.push(format!("global.ini: {exc}"));
                            inspection.global_error = Some(exc.to_string());
                            inspection.diagnostics.push(warn(
                                "persistence.global_ini_invalid",
                                format!("Save/global.ini was not loaded ({exc}); ignored"),
                                None,
                            ));
                        }
                    }
                }
                None => {
                    let message = format!(
                        "Save/global.ini present ({} byte(s)); the 32-word little-endian XOR decode requires params.dat picture key (zero-substituted low/high halves), so read-only decoding was skipped",
                        size.unwrap_or(0)
                    );
                    inspection.global_error = Some("params.dat picture key unavailable".into());
                    inspection.diagnostics.push(warn(
                        "persistence.global_ini_key_unavailable",
                        message,
                        None,
                    ));
                    config_summary.push("global.ini (picture key unavailable, not decoded)".into());
                }
            }
        }

        // Decode build-D original save slots read-only and retain structured
        // entries/errors. Valid parseable files are not listed as unsupported.
        let original_inspection = self.list_original_saves(expected_banner);
        let valid_original_names: BTreeSet<String> = original_inspection
            .entries
            .iter()
            .map(|entry| entry.filename.to_ascii_lowercase())
            .collect();
        inspection.diagnostics.extend(original_inspection.diagnostics.clone());
        inspection.original_saves = original_inspection.entries;
        inspection.original_save_errors = original_inspection.errors;

        // Scan original slot filename families for diagnostics only.
        let mut normal = Vec::new();
        let mut quick_auto = Vec::new();
        let mut unsupported_config_names = Vec::new();
        if let Ok(entries) = fs::read_dir(&self.save_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let lower = name.to_lowercase();
                if lower == LEGACY_FINFO_FILENAME
                    || lower == LEGACY_ENV_FILENAME
                    || lower == LEGACY_UNREAD_FILENAME
                    || lower == LEGACY_SECRET_FILENAME
                    || lower == LEGACY_GLOBAL_FILENAME
                    || lower == "sosf.ini"
                {
                    continue;
                }
                if LEGACY_CONFIG_FILENAMES
                    .iter()
                    .any(|candidate| candidate.eq_ignore_ascii_case(&lower))
                {
                    unsupported_config_names.push(name.clone());
                    errors.push(format!("{name} (unsupported)"));
                } else if lower.ends_with(".dat")
                    && lower.starts_with("save")
                    && lower.contains('_')
                {
                    if !valid_original_names.contains(&lower) {
                        normal.push(name);
                    }
                } else if lower.ends_with(".dat")
                    && (lower.starts_with("qsave") || lower.starts_with("asave"))
                {
                    if !valid_original_names.contains(&lower) {
                        quick_auto.push(name);
                    }
                }
            }
        }
        normal.sort();
        quick_auto.sort();
        unsupported_config_names.sort();
        if !normal.is_empty() {
            inspection.diagnostics.push(warn(
                "persistence.legacy_normal_slots_unparsed",
                format!(
                    "found {} original-style normal slot file(s) matching old wildcard {} / canonical {} (components 01..{}; e.g. {:?}); these were not parsed; using native single-file JSON slots",
                    normal.len(),
                    LEGACY_NORMAL_SLOT_PATTERN,
                    LEGACY_NORMAL_SLOT_COMPONENT_PATTERN,
                    LEGACY_NORMAL_SLOT_COMPONENTS,
                    normal.first()
                ),
                None,
            ));
        }
        if !quick_auto.is_empty() {
            inspection.diagnostics.push(warn(
                "persistence.legacy_quick_auto_slots_unparsed",
                format!(
                    "found {} original-style quick/auto slot file(s) matching {} / {} (indices 01..06 plus optional .bmp sidecars); these were not parsed",
                    quick_auto.len(),
                    LEGACY_QUICK_SLOT_PATTERN,
                    LEGACY_AUTO_SLOT_PATTERN
                ),
                None,
            ));
        }
        if any_config_seen || !config_summary.is_empty() || !errors.is_empty() {
            let mut summary = config_summary;
            summary.extend(errors);
            inspection.diagnostics.push(warn(
                "persistence.legacy_config_note",
                format!(
                    "original-style save/config files are handled read-only (native_config.json and native JSON slots remain authoritative; original formats are never written/overwritten during inspection; v5.8 native runtime saves may export mapped companion sidecars only when configured): [{}]",
                    summary.join("; ")
                ),
                None,
            ));
        }
        if !unsupported_config_names.is_empty() {
            inspection.diagnostics.push(warn(
                "persistence.legacy_config_unknown_names",
                format!(
                    "unrecognized original-style config file(s): {:?}; ignored",
                    unsupported_config_names
                ),
                None,
            ));
        }
        inspection
    }

    /// Report original filename families, parsed helper files and
    /// ignored original payload files found in the save directory.
    pub fn collect_legacy_diagnostics(&self) -> Vec<Diagnostic> {
        self.inspect_legacy_files().diagnostics
    }

    pub fn collect_legacy_diagnostics_with_picture_key(
        &self,
        picture_key: Option<&[u8]>,
    ) -> Vec<Diagnostic> {
        self.inspect_legacy_files_with_picture_key(picture_key).diagnostics
    }

}

fn choose_original_seed(family: SlotFamily, slot: u32) -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    let family_tag = match family {
        SlotFamily::Normal => 1u128,
        SlotFamily::Quick => 2,
        SlotFamily::Auto => 3,
    };
    let mixed = nanos
        ^ ((std::process::id() as u128) << 32)
        ^ ((slot as u128) << 16)
        ^ family_tag;
    let mut x = (mixed as u64) ^ ((mixed >> 64) as u64);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    x = x.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    x ^= x >> 33;
    (x & 0x7FFF) as u32
}

/// Normalize a live displayed message body as the stored comment contract:
/// skip lone CR bytes, turn LF/CRLF into internal CRLF, drop trailing line
/// terminator(s), preserve every other character verbatim (no trimming,
/// wrapping or joining). Returns `None` when no non-empty text remains.
pub fn normalize_comment_text(text: &str) -> Option<String> {
    let chars: Vec<char> = text.chars().filter(|ch| *ch != '\r').collect();
    let mut out = String::new();
    for ch in chars {
        if ch == '\n' {
            out.push_str("\r\n");
        } else {
            out.push(ch);
        }
    }
    while out.ends_with("\r\n") {
        out.truncate(out.len() - 2);
    }
    if out.is_empty() { None } else { Some(out) }
}

/// Capture the live displayed subtitle/message body only (never speaker/name
/// or the save-title fallback). Returns `None` when no active message text is
/// displayed.
pub fn live_comment_from_runtime(runtime: &HeadlessRuntime) -> Option<String> {
    let text = runtime
        .vm
        .current_text
        .as_ref()?
        .get("text")?
        .as_str()?;
    normalize_comment_text(text)
}

/// A quick or auto save stores the generated title of its slot and an empty
/// comment. Only the file gets them; the current title stays as it is.
pub fn apply_generated_title(metadata: &mut SlotMetadata, family: SlotFamily, slot: u32) {
    let prefix = match family {
        SlotFamily::Normal => return,
        SlotFamily::Quick => "クイックセーブ",
        SlotFamily::Auto => "オートセーブ",
    };
    metadata.title = format!("{prefix}{slot:02}");
    metadata.comment = None;
}

/// Restore the state of an own-format slot. As with any loaded slot, the stored
/// title becomes the current title; a slot that lost its title leaves the
/// current title as it was.
pub fn load_slot_state(runtime: &mut HeadlessRuntime, loaded: &LoadedSlot) -> Result<()> {
    let previous = runtime.vm.save_metadata.get("title").cloned();
    runtime.load_state_value(&loaded.state)?;
    let title = if loaded.metadata.title.is_empty() {
        previous
    } else {
        Some(Value::String(loaded.metadata.title.clone()))
    };
    if let Some(object) = runtime.vm.save_metadata.as_object_mut() {
        object.insert("title".into(), title.unwrap_or(Value::Null));
    }
    Ok(())
}

/// Capture slot metadata using the current host local wall-clock timestamp.
pub fn metadata_from_runtime(runtime: &mut HeadlessRuntime, slot: u32) -> SlotMetadata {
    metadata_from_runtime_with_epoch(runtime, slot, None)
}

/// Capture slot metadata with an optional injectable clock epoch (Unix
/// seconds) for deterministic tests. The timestamp is always formatted in the
/// host local timezone (`YY/MM/DD HH:MM`), never from script date variables or
/// runtime tick.
///
/// Title and comment are those of a normal save: the current title, kept as it
/// is, and the body of the current message. Without a current message the last
/// body displayed since the game was started or loaded counts, else the title.
/// Quick and auto saves pass the result through [`apply_generated_title`].
pub fn metadata_from_runtime_with_epoch(
    runtime: &mut HeadlessRuntime,
    slot: u32,
    epoch_seconds: Option<i64>,
) -> SlotMetadata {
    let title = runtime
        .vm
        .save_metadata
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let comment = live_comment_from_runtime(runtime)
        .or_else(|| {
            let body = runtime.vm.last_message_body.as_deref()?;
            normalize_comment_text(body)
        })
        .or_else(|| Some(title.clone()).filter(|title| !title.is_empty()));
    let date_text = current_local_timestamp_at(epoch_seconds);
    let place = runtime.vm.variable(ScriptVariable::Place).ok()
        .filter(|value| *value >= 0)
        .map(|value| value.to_string());
    let save_point = runtime
        .vm
        .save_metadata
        .get("point_value")
        .and_then(Value::as_i64);
    SlotMetadata {
        slot,
        title,
        comment,
        date: date_text,
        place,
        script_index: runtime.vm.script_index,
        script_name: runtime.vm.script_name.clone(),
        pc: Some(runtime.vm.pc),
        position: Some(runtime.vm.current_position),
        tick: runtime.tick,
        time: runtime.tick as f64 / 60.0,
        thumbnail: None,
        save_point,
    }
}

fn apply_timestamp_display_fallback(metadata: &mut SlotMetadata, path: &Path) {
    if is_valid_stored_timestamp(&metadata.date) {
        return;
    }
    let fallback = fs::metadata(path)
        .ok()
        .and_then(|info| info.modified().ok())
        .and_then(|modified| modified.duration_since(UNIX_EPOCH).ok())
        .map(|duration| format_unix_timestamp_local(duration.as_secs() as i64));
    match fallback {
        Some(timestamp) => metadata.date = timestamp,
        None => {
            eprintln!(
                "kaguya-native: save slot {} has invalid stored date {:?} and unreadable mtime; using 00/00/00 00:00",
                path.display(),
                metadata.date
            );
            metadata.date = "00/00/00 00:00".into();
        }
    }
}

fn decode_config_hex(text: &str) -> std::result::Result<Vec<u8>, String> {
    let bytes = text.as_bytes();
    if bytes.len() % 2 != 0 {
        return Err("odd hex length".into());
    }
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let s = std::str::from_utf8(pair).map_err(|_| "non-UTF8 hex".to_string())?;
        let byte = u8::from_str_radix(s, 16)
            .map_err(|_| format!("invalid hex byte {s:?}"))?;
        out.push(byte);
    }
    Ok(out)
}

#[derive(Debug, Clone, PartialEq)]
pub struct GameConfig {
    pub config_version: u32,
    pub audio: bool,
    pub volume: f32,
    pub bgm_volume: Option<i32>,
    pub se_volume: Option<i32>,
    pub voice_volume: Option<i32>,
    /// Audio/voice/effect options bitmask; `None` defers to env.ini or the
    /// default of 1 (bit 0: skip only already-read lines).
    pub options_bitmask: Option<u32>,
    /// Replay the current line's voice when it stops (settings `voice_repeat`).
    pub voice_repeat: Option<bool>,
    pub font: bool,
    pub font_path: Option<String>,
    pub font_size: i32,
    pub overlay: bool,
    /// Text speed and auto-advance wait (0 to 4); unset follows env.ini.
    pub text_speed: Option<i32>,
    pub auto_wait: Option<i32>,
    pub skip_delay_frames: i32,
    pub animation_fps: f64,
    /// Effect options; `None` defers to env.ini or the default.
    pub effect_speed: Option<i32>,
    pub animations: Option<bool>,
    pub choice_animations: Option<bool>,
    pub screen_effects: Option<bool>,
    pub auto_save_choices: Option<bool>,
    /// Message-window transparency preferences (percent view plus optional
    /// exact raw stored subtraction byte for lossless slider persistence).
    pub main_transparency: Option<i32>,
    pub second_transparency: Option<i32>,
    pub main_transparency_stored: Option<i32>,
    pub second_transparency_stored: Option<i32>,
    pub read_text: BTreeSet<String>,
    /// Read command IDs in the order they were first read.
    pub read_order: Vec<u32>,
    /// Displayed message entries, for `unread.ini`.
    pub read_messages: BTreeSet<usize>,
    /// Global profile given/family names and name-dialog skip flag. `None`
    /// names fall back to immutable `params.dat` defaults on first run.
    pub given_name: Option<String>,
    pub family_name: Option<String>,
    pub name_registration_skip: bool,
    /// UI label overlay mode (`off`/`overrides`/`on`/`auto`).
    pub ui_label_overlay: Option<String>,
    /// Optional external translated UI labels JSON path.
    pub ui_labels_file: Option<String>,
    /// Optional UI/save-load pack JSON path.
    pub ui_pack: Option<String>,
    /// Config key used for gallery unlock state (pack config override,
    /// default `gallery_unlocks`).
    pub gallery_unlocks_key: String,
    /// Stable keyed gallery unlock state.
    pub gallery_unlocks: GalleryUnlockState,
    /// Persisted original build-D sidecar export toggle (default true).
    pub original_save_export: bool,
    /// Optional configured original save banner sources (exactly one valid).
    pub original_save_banner_hex: Option<String>,
    pub original_save_banner_file: Option<String>,
    /// Explicit opt-in to delete original `.dat`/`.bmp` files (default false).
    pub original_save_delete: bool,
    /// Persisted v5.7 normal-save page list (including empty added pages).
    pub save_load_v57_pages: Vec<u32>,
    /// Remembered v5.7 Save-mode selected page (1..=1000) and tab window.
    pub save_load_v57_save_page: Option<u32>,
    pub save_load_v57_save_window: Option<usize>,
    /// Remembered v5.7 Load-mode (normal category) page and tab window.
    pub save_load_v57_load_page: Option<u32>,
    pub save_load_v57_load_window: Option<usize>,
}

impl Default for GameConfig {
    fn default() -> Self {
        Self {
            config_version: CONFIG_VERSION,
            audio: true,
            volume: 1.0,
            bgm_volume: None,
            se_volume: None,
            voice_volume: None,
            options_bitmask: None,
            voice_repeat: None,
            font: true,
            font_path: None,
            font_size: 12,
            overlay: true,
            text_speed: None,
            auto_wait: None,
            skip_delay_frames: 0,
            animation_fps: 12.0,
            effect_speed: None,
            animations: None,
            choice_animations: None,
            screen_effects: None,
            auto_save_choices: None,
            main_transparency: None,
            second_transparency: None,
            main_transparency_stored: None,
            second_transparency_stored: None,
            read_text: BTreeSet::new(),
            read_order: Vec::new(),
            read_messages: BTreeSet::new(),
            given_name: None,
            family_name: None,
            name_registration_skip: false,
            ui_label_overlay: None,
            ui_labels_file: None,
            ui_pack: None,
            gallery_unlocks_key: "gallery_unlocks".into(),
            gallery_unlocks: GalleryUnlockState::default(),
            original_save_export: true,
            original_save_banner_hex: None,
            original_save_banner_file: None,
            original_save_delete: false,
            save_load_v57_pages: Vec::new(),
            save_load_v57_save_page: None,
            save_load_v57_save_window: None,
            save_load_v57_load_page: None,
            save_load_v57_load_window: None,
        }
    }
}

impl GameConfig {
    /// Import parsed `env.ini` defaults into native config fields that are
    /// still unset; explicit native config values always win.
    pub fn apply_legacy_env_defaults(&mut self, env: &LegacyEnvIni) -> bool {
        let settings = env.effective_settings();
        let (fallback_bgm, fallback_se, fallback_voice) = env.master_volumes();
        let bgm = env
            .master_entry_for("bgm")
            .map(|entry| entry.volume)
            .or(fallback_bgm);
        let se = env
            .master_entry_for("se")
            .map(|entry| entry.volume)
            .or(fallback_se);
        let voice = env
            .master_entry_for("voice")
            .map(|entry| entry.volume)
            .or(fallback_voice);
        let mut changed = false;
        if self.bgm_volume.is_none() {
            if let Some(value) = bgm {
                self.bgm_volume = Some(value.clamp(0, 100));
                changed = true;
            }
        }
        if self.se_volume.is_none() {
            if let Some(value) = se {
                self.se_volume = Some(value.clamp(0, 100));
                changed = true;
            }
        }
        if self.voice_volume.is_none() {
            if let Some(value) = voice {
                self.voice_volume = Some(value.clamp(0, 100));
                changed = true;
            }
        }
        if self.options_bitmask.is_none() {
            self.options_bitmask = Some(settings.options_bitmask);
            changed = true;
        }
        if self.voice_repeat.is_none() {
            self.voice_repeat = Some(settings.voice_repeat);
            changed = true;
        }
        if self.text_speed.is_none() {
            self.text_speed = Some(settings.text_speed);
            changed = true;
        }
        if self.auto_wait.is_none() {
            self.auto_wait = Some(settings.auto_wait);
            changed = true;
        }
        if self.effect_speed.is_none() {
            self.effect_speed = Some(settings.effect_speed);
            changed = true;
        }
        if self.animations.is_none() {
            self.animations = Some(settings.animations);
            changed = true;
        }
        if self.choice_animations.is_none() {
            self.choice_animations = Some(settings.choice_animations);
            changed = true;
        }
        if self.screen_effects.is_none() {
            self.screen_effects = Some(settings.screen_effects);
            changed = true;
        }
        if self.auto_save_choices.is_none() {
            self.auto_save_choices = Some(settings.auto_save_choices);
            changed = true;
        }
        if self.main_transparency.is_none() && self.main_transparency_stored.is_none() {
            self.main_transparency = Some(crate::ui::transparency_percent_from_raw(
                settings.window_transparency,
            ));
            self.main_transparency_stored = Some(settings.window_transparency);
            changed = true;
        }
        if self.second_transparency.is_none() && self.second_transparency_stored.is_none() {
            self.second_transparency = Some(crate::ui::transparency_percent_from_raw(
                settings.alternate_window_transparency,
            ));
            self.second_transparency_stored = Some(settings.alternate_window_transparency);
            changed = true;
        }
        if self.given_name.is_none() && !settings.given_name.is_empty() {
            self.given_name = Some(settings.given_name.clone());
            changed = true;
        }
        if self.family_name.is_none() && !settings.family_name.is_empty() {
            self.family_name = Some(settings.family_name.clone());
            changed = true;
        }
        if !self.name_registration_skip && settings.skip_name_entry {
            self.name_registration_skip = true;
            changed = true;
        }
        changed
    }

    pub fn to_json(&self) -> Value {
        let mut value = json!({
            "format": CONFIG_FORMAT,
            "config_version": self.config_version,
            "audio": self.audio,
            "volume": self.volume,
            "bgm_volume": self.bgm_volume,
            "se_volume": self.se_volume,
            "voice_volume": self.voice_volume,
            "options_bitmask": self.options_bitmask,
            "voice_repeat": self.voice_repeat,
            "font": self.font,
            "font_path": self.font_path,
            "font_size": self.font_size,
            "overlay": self.overlay,
            "text_speed": self.text_speed,
            "auto_wait": self.auto_wait,
            "skip_delay_frames": self.skip_delay_frames,
            "animation_fps": self.animation_fps,
            "effect_speed": self.effect_speed,
            "animations": self.animations,
            "choice_animations": self.choice_animations,
            "screen_effects": self.screen_effects,
            "auto_save_choices": self.auto_save_choices,
            "main_transparency": self.main_transparency,
            "second_transparency": self.second_transparency,
            "main_transparency_stored": self.main_transparency_stored,
            "second_transparency_stored": self.second_transparency_stored,
            "read_text": self.read_text.iter().cloned().collect::<Vec<_>>(),
            "read_order": self.read_order,
            "read_messages": self.read_messages,
            "given_name": self.given_name,
            "family_name": self.family_name,
            "name_registration_skip": self.name_registration_skip,
            "ui_label_overlay": self.ui_label_overlay,
            "ui_labels_file": self.ui_labels_file,
            "ui_pack": self.ui_pack,
            "original_save_export": self.original_save_export,
            "original_save_banner_hex": self.original_save_banner_hex,
            "original_save_banner_file": self.original_save_banner_file,
            "original_save_delete": self.original_save_delete,
            "save_load_v57_pages": self.save_load_v57_pages,
            "save_load_v57_save_page": self.save_load_v57_save_page,
            "save_load_v57_save_window": self.save_load_v57_save_window,
            "save_load_v57_load_page": self.save_load_v57_load_page,
            "save_load_v57_load_window": self.save_load_v57_load_window,
        });
        if let Some(obj) = value.as_object_mut() {
            let key = if self.gallery_unlocks_key.trim().is_empty() {
                "gallery_unlocks"
            } else {
                self.gallery_unlocks_key.trim()
            };
            obj.insert(key.to_string(), self.gallery_unlocks.to_json());
        }
        value
    }

    /// Read an unlock state stored under a custom top-level config key when a
    /// title pack overrides `gallery.config.unlocks_key`.
    pub fn apply_gallery_unlocks_from_config_value(
        &mut self,
        config_value: Option<&Value>,
        key: &str,
    ) {
        let key = if key.trim().is_empty() {
            "gallery_unlocks"
        } else {
            key.trim()
        };
        self.gallery_unlocks_key = key.to_string();
        if let Some(value) = config_value.and_then(|value| value.get(key)) {
            let (state, _warnings) = GalleryUnlockState::from_json_value(value);
            self.gallery_unlocks = state;
        }
    }

    pub fn from_json(value: &Value) -> Result<Self> {
        Ok(Self::from_json_with_warnings(value)?.0)
    }

    /// Parse config while reporting ignorable warnings for invalid new
    /// optional fields (mutually conflicting/invalid banner config values).
    pub fn from_json_with_warnings(value: &Value) -> Result<(Self, Vec<String>)> {
        let Some(obj) = value.as_object() else {
            return Err(KaguyaError::Vm("config must be a JSON object".into()));
        };
        if obj.get("format").and_then(Value::as_str) != Some(CONFIG_FORMAT) {
            return Err(KaguyaError::Vm("unsupported native config format".into()));
        }
        let mut obj = obj.clone();
        crate::legacy_keys::upgrade_names(&mut obj);
        let mut warnings: Vec<String> = Vec::new();
        let raw_version = obj
            .get("config_version")
            .and_then(Value::as_u64)
            .unwrap_or(1) as u32;
        let mut config = Self::default();
        config.config_version = CONFIG_VERSION;
        macro_rules! bool_field {
            ($name:ident) => {
                if let Some(v) = obj.get(stringify!($name)).and_then(Value::as_bool) {
                    config.$name = v;
                }
            };
        }
        macro_rules! i32_field {
            ($name:ident) => {
                if let Some(v) = obj.get(stringify!($name)).and_then(Value::as_i64) {
                    config.$name = v as i32;
                }
            };
        }
        bool_field!(audio);
        bool_field!(font);
        bool_field!(overlay);
        bool_field!(original_save_export);
        bool_field!(original_save_delete);
        i32_field!(font_size);
        i32_field!(skip_delay_frames);
        if let Some(volume) = obj.get("volume").and_then(Value::as_f64) {
            config.volume = volume.clamp(0.0, 1.0) as f32;
        }
        if let Some(fps) = obj.get("animation_fps").and_then(Value::as_f64) {
            if fps > 0.0 {
                config.animation_fps = fps;
            }
        }
        let int = |key: &str| {
            obj.get(key)
                .and_then(Value::as_i64)
                .map(|value| i32::try_from(value).unwrap_or(-1))
        };
        config.text_speed = int("text_speed");
        config.auto_wait = int("auto_wait");
        config.effect_speed = obj
            .get("effect_speed")
            .and_then(Value::as_i64)
            .map(|speed| i32::try_from(speed).unwrap_or(-1));
        config.animations = obj.get("animations").and_then(Value::as_bool);
        config.choice_animations = obj.get("choice_animations").and_then(Value::as_bool);
        config.screen_effects = obj.get("screen_effects").and_then(Value::as_bool);
        config.auto_save_choices = obj.get("auto_save_choices").and_then(Value::as_bool);
        if let Some(path) = obj.get("font_path").and_then(Value::as_str) {
            config.font_path = Some(path.to_string());
        }
        if let Some(value) = obj.get("main_transparency").and_then(Value::as_i64) {
            config.main_transparency = Some((value as i32).clamp(0, 100));
        }
        if let Some(value) = obj.get("second_transparency").and_then(Value::as_i64) {
            config.second_transparency = Some((value as i32).clamp(0, 100));
        }
        if let Some(value) = obj
            .get("main_transparency_stored")
            .and_then(Value::as_i64)
        {
            config.main_transparency_stored = Some((value as i32).clamp(0, 255));
        }
        if let Some(value) = obj
            .get("second_transparency_stored")
            .and_then(Value::as_i64)
        {
            config.second_transparency_stored = Some((value as i32).clamp(0, 255));
        }
        for field in ["bgm_volume", "se_volume", "voice_volume"] {
            let value = obj
                .get(field)
                .and_then(Value::as_i64)
                .map(|v| v.clamp(0, 100) as i32);
            match field {
                "bgm_volume" => config.bgm_volume = value,
                "se_volume" => config.se_volume = value,
                _ => config.voice_volume = value,
            }
        }
        if let Some(value) = obj
            .get("options_bitmask")
            .or_else(|| obj.get("options"))
            .and_then(Value::as_i64)
        {
            config.options_bitmask = Some(value as u32);
        }
        if let Some(flag) = obj.get("voice_repeat") {
            config.voice_repeat = match flag {
                Value::Bool(v) => Some(*v),
                Value::Number(n) => Some(n.as_i64().map(|v| v != 0).unwrap_or(false)),
                _ => None,
            };
        }
        if let Some(items) = obj.get("read_text").and_then(Value::as_array) {
            config.read_text = items
                .iter()
                .filter_map(Value::as_str)
                .map(|s| s.to_string())
                .collect();
        }
        if let Some(items) = obj.get("read_messages").and_then(Value::as_array) {
            config.read_messages = items
                .iter()
                .filter_map(Value::as_u64)
                .filter_map(|index| usize::try_from(index).ok())
                .collect();
        }
        if let Some(items) = obj.get("read_order").and_then(Value::as_array) {
            config.read_order = items
                .iter()
                .filter_map(Value::as_u64)
                .filter_map(|id| u32::try_from(id).ok())
                .collect();
        }
        if let Some(name) = obj.get("given_name").and_then(Value::as_str) {
            config.given_name = Some(name.to_string());
        }
        if let Some(name) = obj.get("family_name").and_then(Value::as_str) {
            config.family_name = Some(name.to_string());
        }
        match obj.get("name_registration_skip") {
            Some(Value::Bool(flag)) => config.name_registration_skip = *flag,
            Some(Value::Number(n)) => {
                config.name_registration_skip = n.as_i64().map(|v| v != 0).unwrap_or(false);
            }
            _ => {}
        }
        if let Some(mode) = obj.get("ui_label_overlay").and_then(Value::as_str) {
            let trimmed = mode.trim();
            if !trimmed.is_empty() {
                config.ui_label_overlay = Some(trimmed.to_string());
            }
        }
        if let Some(path) = obj.get("ui_labels_file").and_then(Value::as_str) {
            let trimmed = path.trim();
            if !trimmed.is_empty() {
                config.ui_labels_file = Some(trimmed.to_string());
            }
        }
        if let Some(path) = obj.get("ui_pack").and_then(Value::as_str) {
            let trimmed = path.trim();
            if !trimmed.is_empty() {
                config.ui_pack = Some(trimmed.to_string());
            }
        }
        if let Some(value) = obj.get("gallery_unlocks") {
            let (state, _warnings) = GalleryUnlockState::from_json_value(value);
            config.gallery_unlocks = state;
        }
        let raw_hex = obj
            .get("original_save_banner_hex")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        let raw_file = obj
            .get("original_save_banner_file")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_string);
        match (raw_hex, raw_file) {
            (Some(_), Some(_)) => warnings.push(
                "original_save_banner_hex and original_save_banner_file are mutually exclusive in config; both ignored"
                    .into(),
            ),
            (Some(hex), None) => match decode_config_hex(&hex) {
                Ok(bytes) if bytes.len() == ORIGINAL_SAVE_BANNER_LEN => {
                    config.original_save_banner_hex = Some(hex);
                }
                Ok(bytes) => warnings.push(format!(
                    "original_save_banner_hex in config decodes to {} bytes, expected {ORIGINAL_SAVE_BANNER_LEN}; ignored",
                    bytes.len()
                )),
                Err(exc) => warnings.push(format!(
                    "original_save_banner_hex in config is invalid ({exc}); ignored"
                )),
            },
            (None, Some(path)) => {
                config.original_save_banner_file = Some(path);
            }
            (None, None) => {}
        }
        if let Some(items) = obj.get("save_load_v57_pages").and_then(Value::as_array) {
            let mut pages: BTreeSet<u32> = BTreeSet::new();
            for item in items {
                if let Some(page) = item.as_u64() {
                    if (1..=1000).contains(&page) {
                        pages.insert(page as u32);
                    }
                }
            }
            config.save_load_v57_pages = pages.into_iter().collect();
        }
        let page_field = |key: &str| {
            obj.get(key)
                .and_then(Value::as_u64)
                .filter(|value| (1..=1000).contains(value))
                .map(|value| value as u32)
        };
        let window_field = |key: &str| {
            obj.get(key)
                .and_then(Value::as_u64)
                .and_then(|value| usize::try_from(value).ok())
                .map(|value| value.min(1000))
        };
        config.save_load_v57_save_page = page_field("save_load_v57_save_page");
        config.save_load_v57_save_window = window_field("save_load_v57_save_window");
        config.save_load_v57_load_page = page_field("save_load_v57_load_page");
        config.save_load_v57_load_window = window_field("save_load_v57_load_window");
        if config.font_size <= 0 {
            config.font_size = 12;
        }
        // Configs before version 3 saved the old default of 2 skip frames per
        // line; without an explicit choice skip passes one line per update.
        if raw_version < 3 && config.skip_delay_frames == 2 {
            config.skip_delay_frames = 0;
        }
        config.skip_delay_frames = config.skip_delay_frames.max(0);
        Ok((config, warnings))
    }

    pub fn load(path: &Path) -> Result<Self> {
        Ok(Self::load_with_warnings(path)?.0)
    }

    pub fn load_with_warnings(path: &Path) -> Result<(Self, Vec<String>)> {
        let text = fs::read_to_string(path).map_err(|exc| {
            KaguyaError::Value(format!("could not read config {}: {exc}", path.display()))
        })?;
        let value: Value = serde_json::from_str(&text).map_err(|exc| {
            KaguyaError::Vm(format!("invalid config JSON {}: {exc}", path.display()))
        })?;
        Self::from_json_with_warnings(&value)
    }

    pub fn load_optional(path: &Path) -> Result<Option<Self>> {
        Ok(Self::load_optional_with_warnings(path)?.map(|(config, _)| config))
    }

    pub fn load_optional_with_warnings(path: &Path) -> Result<Option<(Self, Vec<String>)>> {
        if !path.is_file() {
            return Ok(None);
        }
        Self::load_with_warnings(path).map(Some)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)?;
            }
        }
        let text = serde_json::to_string_pretty(&self.to_json())
            .map_err(|e| KaguyaError::Value(format!("config serialization failed: {e}")))?;
        fs::write(path, text)?;
        Ok(())
    }
}
