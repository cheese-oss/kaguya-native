//! Audio decoding, asset loading, mixing and output backends.

use crate::cache::ByteCache;
use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::io::Cursor;
use std::rc::Rc;
use std::time::Instant;

use crate::binary::{Diagnostic, info, warn};
use crate::game::Game;
use crate::message::MessageFile;
use crate::params::{ParamsFile, SettingsNode};
use crate::vm::Event;

pub const DEFAULT_SAMPLE_RATE: u32 = 48_000;
pub const DEFAULT_CHANNELS: u16 = 2;
/// Target SDL/native output lookahead. Kept inside the practical
/// 50-150 ms window to absorb ~22 ms render frames without unbounded latency.
pub const AUDIO_LOOKAHEAD_MIN_MS: f64 = 50.0;
pub const AUDIO_LOOKAHEAD_DEFAULT_MS: f64 = 100.0;
pub const AUDIO_LOOKAHEAD_MAX_MS: f64 = 150.0;
/// Maximum catch-up frames emitted after a slow/stalled pump interval.
pub const AUDIO_MAX_CATCHUP_MS: f64 = 150.0;

/// Settings-file options bitmask. Default bit 0 (skip only already-read lines).
pub const OPTION_SKIP_ONLY_ALREADY_READ: u32 = 1;
pub const OPTION_STOP_VOICE_FAST_FORWARD: u32 = 2;
pub const OPTION_STOP_VOICE_ON_ADVANCE: u32 = 4;
pub const OPTION_CONTINUE_SKIP_AFTER_CHOICE: u32 = 8;
pub const OPTION_HIDE_WINDOW_DURING_VOICE: u32 = 16;
pub const OPTION_STOP_EFFECTS_FAST_FORWARD: u32 = 32;
pub const DEFAULT_OPTIONS_BITMASK: u32 = OPTION_SKIP_ONLY_ALREADY_READ;

/// Explicit mute sentinel (-100 dB in 1/100 dB).
pub const SOUND_VOLUME_MUTE: i32 = -10_000;
/// Default linear attenuation floor of the volume formulas.
pub const SOUND_VOLUME_FLOOR: i32 = -4_000;
pub const SOUND_VOLUME_FLOOR_MIN: i32 = -10_000;
pub const SOUND_VOLUME_FLOOR_MAX: i32 = 0;

/// Clamp the attenuation floor to `[-10000, 0]`.
pub fn clamp_lowest_volume(db: i32) -> i32 {
    db.clamp(SOUND_VOLUME_FLOOR_MIN, SOUND_VOLUME_FLOOR_MAX)
}

/// User value to attenuation with an explicit floor (`floor/maxValue` uses
/// truncating signed division).
pub fn value_to_decibels_with_floor(max_value: i32, value: i32, floor: i32) -> i32 {
    if value <= 0 {
        return SOUND_VOLUME_MUTE;
    }
    if max_value <= 0 {
        return SOUND_VOLUME_MUTE;
    }
    if value >= max_value {
        return 0;
    }
    (floor / max_value) * (max_value - value)
}

/// User value to attenuation with the default `-4000` floor.
pub fn value_to_decibels(max_value: i32, value: i32) -> i32 {
    value_to_decibels_with_floor(max_value, value, SOUND_VOLUME_FLOOR)
}

/// Attenuation to user value with an explicit attenuation floor.
pub fn decibels_to_value_with_floor(max_value: i32, volume: i32, floor: i32) -> i32 {
    if volume <= SOUND_VOLUME_MUTE {
        return 0;
    }
    if volume == 0 {
        return max_value.max(0);
    }
    if max_value <= 0 {
        return 0;
    }
    let denominator = floor / max_value;
    if denominator == 0 {
        return 0;
    }
    volume / denominator
}

/// Attenuation to user value with the default `-4000` floor.
pub fn decibels_to_value(max_value: i32, volume: i32) -> i32 {
    decibels_to_value_with_floor(max_value, volume, SOUND_VOLUME_FLOOR)
}

/// Convert a hundredths-of-a-decibel volume into a linear mixer
/// amplitude (`10^(dB/20)`); the mute sentinel maps to zero gain.
pub fn volume_hundredths_db_to_gain(volume: i32) -> f32 {
    if volume <= SOUND_VOLUME_MUTE {
        0.0
    } else {
        10.0_f32.powf(volume as f32 / 2000.0)
    }
}

/// User-volume value (0..maxValue) -> decibels -> linear mixer gain with
/// an explicit attenuation floor.
pub fn user_volume_to_gain_with_floor(max_value: i32, value: i32, floor: i32) -> f32 {
    volume_hundredths_db_to_gain(value_to_decibels_with_floor(max_value, value, floor))
}

/// User-volume value (0..maxValue) -> decibels -> linear mixer gain.
pub fn user_volume_to_gain(max_value: i32, value: i32) -> f32 {
    user_volume_to_gain_with_floor(max_value, value, SOUND_VOLUME_FLOOR)
}

/// Global sound configuration state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SoundConfig {
    pub lowest_volume: i32,
    pub background_playback: bool,
    pub balance_adjustable: bool,
    pub rate_adjustable: bool,
    pub accurate_position: bool,
    device_volume: i32,
}

impl Default for SoundConfig {
    fn default() -> Self {
        Self {
            lowest_volume: SOUND_VOLUME_FLOOR,
            background_playback: false,
            balance_adjustable: false,
            rate_adjustable: false,
            accurate_position: false,
            device_volume: 0,
        }
    }
}

impl SoundConfig {
    pub fn set_lowest_volume(&mut self, db: i32) -> i32 {
        self.lowest_volume = clamp_lowest_volume(db);
        self.lowest_volume
    }
    pub fn value_to_decibels(&self, max_value: i32, value: i32) -> i32 {
        value_to_decibels_with_floor(max_value, value, self.lowest_volume)
    }
    pub fn decibels_to_value(&self, max_value: i32, volume: i32) -> i32 {
        decibels_to_value_with_floor(max_value, volume, self.lowest_volume)
    }
    pub fn value_to_gain(&self, max_value: i32, value: i32) -> f32 {
        volume_hundredths_db_to_gain(self.value_to_decibels(max_value, value))
    }
    pub fn set_device_volume(&mut self, max_value: i32, value: i32) -> i32 {
        self.device_volume = self.value_to_decibels(max_value, value);
        self.device_volume
    }
    pub fn get_device_volume(&self, max_value: i32) -> i32 {
        self.decibels_to_value(max_value, self.device_volume)
    }
    pub fn device_volume_centibels(&self) -> i32 {
        self.device_volume
    }
    pub fn primary_gain(&self) -> f32 {
        volume_hundredths_db_to_gain(self.device_volume)
    }
    pub fn set_background_playback(&mut self, enabled: bool) {
        self.background_playback = enabled;
    }
    pub fn set_balance_adjustable(&mut self, enabled: bool) {
        self.balance_adjustable = enabled;
    }
    pub fn set_rate_adjustable(&mut self, enabled: bool) {
        self.rate_adjustable = enabled;
    }
    pub fn set_accurate_position(&mut self, enabled: bool) {
        self.accurate_position = enabled;
    }
    pub fn is_background_playback(&self) -> bool {
        self.background_playback
    }
    pub fn is_rate_adjustable(&self) -> bool {
        self.rate_adjustable
    }
    pub fn is_accurate_position(&self) -> bool {
        self.accurate_position
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AudioDecodeError(pub String);

impl AudioDecodeError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for AudioDecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for AudioDecodeError {}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PcmClip {
    pub samples: Vec<i16>,
    pub channels: u16,
    pub sample_rate: u32,
    pub name: Option<String>,
}

impl PcmClip {
    pub fn new(
        samples: Vec<i16>,
        channels: u16,
        sample_rate: u32,
        name: Option<String>,
    ) -> Result<Self, AudioDecodeError> {
        if channels != 1 && channels != 2 {
            return Err(AudioDecodeError::new(format!(
                "unsupported PCM channel count: {channels}"
            )));
        }
        if sample_rate == 0 {
            return Err(AudioDecodeError::new("PCM sample_rate must be positive"));
        }
        Ok(Self {
            samples,
            channels,
            sample_rate,
            name,
        })
    }

    pub fn frames(&self) -> usize {
        self.samples.len() / self.channels.max(1) as usize
    }

    pub fn duration(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frames() as f64 / self.sample_rate as f64
        }
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(self.samples.len() * 2);
        for sample in &self.samples {
            out.extend_from_slice(&sample.to_le_bytes());
        }
        out
    }
}

fn read_u16(data: &[u8], offset: usize) -> Option<u16> {
    data.get(offset..offset + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
}

fn read_u32(data: &[u8], offset: usize) -> Option<u32> {
    data.get(offset..offset + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// Decode an uncompressed PCM RIFF/WAVE payload into signed 16-bit PCM.
pub fn decode_wav(data: &[u8], name: Option<&str>) -> Result<PcmClip, AudioDecodeError> {
    if data.len() < 12 || &data[0..4] != b"RIFF" || &data[8..12] != b"WAVE" {
        return Err(AudioDecodeError::new(
            "invalid WAV payload: missing RIFF/WAVE header",
        ));
    }
    let mut offset = 12usize;
    let mut format_tag: Option<u16> = None;
    let mut channels: Option<u16> = None;
    let mut sample_rate: Option<u32> = None;
    let mut bits_per_sample: Option<u16> = None;
    let mut pcm_data: Option<&[u8]> = None;
    while offset + 8 <= data.len() {
        let chunk_id = &data[offset..offset + 4];
        let entry_size = read_u32(data, offset + 4)
            .ok_or_else(|| AudioDecodeError::new("invalid WAV payload: truncated chunk header"))?
            as usize;
        let body_start = offset + 8;
        let body_end = body_start
            .checked_add(entry_size)
            .ok_or_else(|| AudioDecodeError::new("invalid WAV payload: chunk size overflow"))?;
        if body_end > data.len() {
            return Err(AudioDecodeError::new(format!(
                "invalid WAV payload: truncated chunk at offset {offset}"
            )));
        }
        let body = &data[body_start..body_end];
        if chunk_id == b"fmt " {
            if body.len() < 16 {
                return Err(AudioDecodeError::new(
                    "invalid WAV payload: short fmt chunk",
                ));
            }
            format_tag = read_u16(body, 0);
            channels = read_u16(body, 2);
            sample_rate = read_u32(body, 4);
            bits_per_sample = read_u16(body, 14);
        } else if chunk_id == b"data" {
            pcm_data = Some(body);
        }
        offset = body_end + (entry_size & 1);
    }
    let format_tag = format_tag
        .ok_or_else(|| AudioDecodeError::new("invalid WAV payload: missing fmt chunk"))?;
    if format_tag != 1 {
        return Err(AudioDecodeError::new(format!(
            "unsupported WAV compression format tag {format_tag}"
        )));
    }
    let channels = channels
        .ok_or_else(|| AudioDecodeError::new("invalid WAV payload: missing channel count"))?;
    if channels != 1 && channels != 2 {
        return Err(AudioDecodeError::new(format!(
            "unsupported WAV channel count: {channels}"
        )));
    }
    let sample_rate = sample_rate
        .ok_or_else(|| AudioDecodeError::new("invalid WAV payload: missing sample rate"))?;
    if sample_rate == 0 {
        return Err(AudioDecodeError::new("invalid WAV sample rate"));
    }
    let sample_width = bits_per_sample
        .ok_or_else(|| AudioDecodeError::new("invalid WAV payload: missing bit depth"))?
        as usize
        / 8;
    if sample_width == 0 {
        return Err(AudioDecodeError::new("invalid WAV sample width: 0"));
    }
    let raw =
        pcm_data.ok_or_else(|| AudioDecodeError::new("invalid WAV payload: missing data chunk"))?;
    let frame_bytes = channels as usize * sample_width;
    let usable = raw.len() - (raw.len() % frame_bytes);
    let frame_count = usable / frame_bytes;
    let raw = &raw[..usable];
    let mut samples: Vec<i16> = Vec::with_capacity(frame_count * channels as usize);
    match sample_width {
        1 => {
            for byte in raw {
                samples.push(((i32::from(*byte) - 128) << 8) as i16);
            }
        }
        2 => {
            for chunk in raw.chunks_exact(2) {
                samples.push(i16::from_le_bytes([chunk[0], chunk[1]]));
            }
        }
        3 => {
            for chunk in raw.chunks_exact(3) {
                let raw_i =
                    i32::from(chunk[0]) | (i32::from(chunk[1]) << 8) | (i32::from(chunk[2]) << 16);
                let signed = if raw_i & 0x80_0000 != 0 {
                    raw_i - 0x100_0000
                } else {
                    raw_i
                };
                samples.push((signed >> 8).clamp(-32768, 32767) as i16);
            }
        }
        4 => {
            for chunk in raw.chunks_exact(4) {
                let raw_i = i32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]);
                samples.push((raw_i >> 16).clamp(-32768, 32767) as i16);
            }
        }
        other => {
            return Err(AudioDecodeError::new(format!(
                "unsupported WAV sample width: {other}"
            )));
        }
    }
    PcmClip::new(samples, channels, sample_rate, name.map(|s| s.to_string()))
}

/// Decode an Ogg Vorbis stream with the pure-Rust `lewton` decoder.
///
/// A stream whose headers are intact and that yields at least one sample but
/// later ends or is damaged (for example, a cut-off last Ogg page) succeeds
/// with everything decoded up to that point; the loader reports the non-fatal
/// diagnostic once per file. Incomplete headers and streams with no samples
/// remain hard failures.
pub fn decode_ogg_vorbis(data: &[u8], name: Option<&str>) -> Result<PcmClip, AudioDecodeError> {
    decode_ogg_vorbis_report(data, name).map(|(clip, _)| clip)
}

fn decode_ogg_vorbis_report(
    data: &[u8],
    name: Option<&str>,
) -> Result<(PcmClip, Option<String>), AudioDecodeError> {
    if !data.starts_with(b"OggS") {
        return Err(AudioDecodeError::new(
            "invalid Ogg Vorbis payload: missing OggS capture pattern",
        ));
    }
    let cursor = Cursor::new(data.to_vec());
    // Header errors (including incomplete Vorbis header packets) are failures.
    let mut reader = lewton::inside_ogg::OggStreamReader::new(cursor)
        .map_err(|exc| AudioDecodeError::new(format!("invalid Ogg Vorbis stream: {exc}")))?;
    let channels = reader.ident_hdr.audio_channels;
    let sample_rate = reader.ident_hdr.audio_sample_rate;
    if channels != 1 && channels != 2 {
        return Err(AudioDecodeError::new(format!(
            "unsupported Vorbis channel count: {channels}"
        )));
    }
    if sample_rate == 0 {
        return Err(AudioDecodeError::new("invalid Vorbis sample rate"));
    }
    let mut samples = Vec::new();
    let mut end_problem = None;
    loop {
        match reader.read_dec_packet_itl() {
            Ok(Some(packet)) => samples.extend(packet),
            Ok(None) => break,
            Err(exc) => {
                if samples.is_empty() {
                    return Err(AudioDecodeError::new(format!(
                        "Ogg Vorbis decode failed: {exc}"
                    )));
                }
                // Damage after some sound was decoded (typically a cut-off
                // final Ogg page): end the sound at the last complete page.
                end_problem = Some(format!(
                    "Ogg Vorbis data ended or became damaged after {} samples ({exc}); using the complete pages before that point",
                    samples.len()
                ));
                break;
            }
        }
    }
    if samples.is_empty() {
        return Err(AudioDecodeError::new(
            "Ogg Vorbis stream contains no decodable samples",
        ));
    }
    let clip = PcmClip::new(
        samples,
        u16::from(channels),
        u32::from(sample_rate),
        name.map(|s| s.to_string()),
    )?;
    Ok((clip, end_problem))
}

fn decode_audio_report(
    data: &[u8],
    name: Option<&str>,
) -> Result<(PcmClip, Option<String>), AudioDecodeError> {
    if data.starts_with(b"OggS") {
        return decode_ogg_vorbis_report(data, name);
    }
    if data.len() >= 12 && &data[0..4] == b"RIFF" && &data[8..12] == b"WAVE" {
        return decode_wav(data, name).map(|clip| (clip, None));
    }
    Err(AudioDecodeError::new(
        "unrecognized audio payload (expected OggS or RIFF/WAVE header)",
    ))
}

/// Auto-detect Ogg Vorbis or WAV payloads and decode to signed 16-bit PCM.
pub fn decode_audio(data: &[u8], name: Option<&str>) -> Result<PcmClip, AudioDecodeError> {
    decode_audio_report(data, name).map(|(clip, _)| clip)
}

// ---------------------------------------------------------------------------
// sound tree extraction

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CharacterSound {
    pub name: String,
    /// Name value of the character's 登録 node when present.
    pub registration_name: Option<String>,
    pub enabled: bool,
    pub using: bool,
    /// Env.ini mute flag / disabled group (non-zero mutes the character).
    pub muted: bool,
    pub volume: Option<i32>,
    pub master: Option<String>,
    pub mappings: Vec<BTreeMap<String, String>>,
}

impl CharacterSound {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "registration_name": self.registration_name,
            "enabled": self.enabled,
            "using": self.using,
            "muted": self.muted,
            "volume": self.volume,
            "master": self.master,
            "mappings": self.mappings,
        })
    }
    pub fn matches_filename(&self, filename: &str) -> bool {
        mapping_list_matches_filename(&self.mappings, filename)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EffectTypeSound {
    pub name: String,
    pub volume: Option<i32>,
    pub master: Option<String>,
    /// Env.ini effect-type mute flag.
    pub muted: bool,
    pub mappings: Vec<BTreeMap<String, String>>,
}

impl EffectTypeSound {
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "volume": self.volume,
            "master": self.master,
            "muted": self.muted,
            "mappings": self.mappings,
        })
    }
    pub fn matches_filename(&self, filename: &str) -> bool {
        mapping_list_matches_filename(&self.mappings, filename)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstBankAudioEval {
    pub volume: i32,
    pub normal_volume: i32,
    pub duck_volume: i32,
    pub mapped_character: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FirstBankDuckEntry {
    pub global_slot: i32,
    pub mapped_character: String,
    /// Alternate/ducking volume (starts at 0).
    pub duck_volume: i32,
    /// Normal computed volume.
    pub normal_volume: i32,
    /// Currently applied playback volume (0..100).
    pub current_volume: i32,
    /// Whether the entry counts as playing for ducking; a looping sound never
    /// does.
    pub playing: bool,
}

/// Sound stem used for name/prefix matching: remove any archive prefix,
/// directory path and final extension.
pub fn sound_stem(filename: &str) -> String {
    let without_archive = filename
        .rsplit_once(':')
        .map(|(_, rest)| rest)
        .unwrap_or(filename)
        .trim();
    let base = without_archive
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(without_archive)
        .to_string();
    match base.rsplit_once('.') {
        Some((stem, _ext)) if !stem.is_empty() => stem.to_string(),
        _ => base,
    }
}

/// A キー mapping matches a sound whose stem starts with the mapping Value.
/// Matching is case-sensitive and Ext/File fields do not restrict a match;
/// the first matching entry in file order wins.
pub fn mapping_list_matches_filename(
    mappings: &[BTreeMap<String, String>],
    filename: &str,
) -> bool {
    let stem = sound_stem(filename);
    if stem.is_empty() {
        return false;
    }
    for mapping in mappings {
        let Some(value) = mapping.get("Value").map(|v| v.trim()).filter(|v| !v.is_empty()) else {
            continue;
        };
        if stem.starts_with(value) {
            return true;
        }
    }
    false
}

fn normalized_voice_components(filename: &str) -> (String, String) {
    let base = filename
        .replace('\\', "/")
        .rsplit('/')
        .next()
        .unwrap_or(filename)
        .trim()
        .to_lowercase();
    let stem = base
        .rsplit_once('.')
        .map(|(before, _)| before.to_string())
        .unwrap_or_else(|| base.clone());
    (base, stem)
}

/// Extract candidate voice-mapping keys/prefixes from a sound tree
/// character's mapping entries. Loop-SE keys (`bgf_...`) are ignored when a
/// non-loop voice key is present.
pub fn character_voice_mapping_keys(character: &CharacterSound) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for mapping in &character.mappings {
        if let Some(value) = mapping.get("Value") {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                let already = keys
                    .iter()
                    .any(|existing| existing.eq_ignore_ascii_case(trimmed));
                if !already {
                    keys.push(trimmed.to_string());
                }
            }
        }
    }
    let voice_keys: Vec<String> = keys
        .iter()
        .filter(|key| !key.trim().to_lowercase().starts_with("bgf_"))
        .cloned()
        .collect();
    let mut selected = if voice_keys.is_empty() {
        keys
    } else {
        voice_keys
    };
    selected.sort_by(|a, b| b.len().cmp(&a.len()).then_with(|| a.cmp(b)));
    selected
}

/// Generic filename/key correlation: basename or stem equals/starts with the
/// mapping key, or the key appears as a separated token within the voice stem.
pub fn voice_filename_matches_key(filename: &str, key: &str) -> bool {
    let key_trimmed = key.trim();
    if key_trimmed.is_empty() {
        return false;
    }
    let (filename_base, filename_stem) = normalized_voice_components(filename);
    let (key_base, key_stem) = normalized_voice_components(key_trimmed);
    if key_base.is_empty() || filename_base.is_empty() {
        return false;
    }
    if filename_base == key_base
        || filename_stem == key_stem
        || filename_base.starts_with(&key_base)
        || filename_stem.starts_with(&key_base)
        || filename_stem.starts_with(&key_stem)
        || filename_base.starts_with(&key_stem)
    {
        return true;
    }
    // Accept a key appearing as a token prefix after a separator, e.g.
    // "voice_alice01" / "ch_alice01"; require at least two characters to avoid
    // single-letter accidental matches.
    if key_base.chars().count() >= 2 {
        if let Some(index) = filename_stem.find(&key_base) {
            if index > 0 {
                let previous = filename_stem[..index].chars().last().unwrap_or(' ');
                if !previous.is_alphanumeric() {
                    return true;
                }
            }
        }
        if let Some(index) = filename_stem.find(&key_stem) {
            if index > 0 {
                let previous = filename_stem[..index].chars().last().unwrap_or(' ');
                if !previous.is_alphanumeric() {
                    return true;
                }
            }
        }
    }
    false
}

fn best_character_for_voice(
    filename: &str,
    character_keys: &[Vec<String>],
) -> Option<usize> {
    let mut best: Option<(usize, usize)> = None; // (key_len, char_index)
    for (char_index, keys) in character_keys.iter().enumerate() {
        for key in keys {
            if voice_filename_matches_key(filename, key) {
                let key_len = key.chars().count();
                if best
                    .map(|(best_len, _)| key_len > best_len)
                    .unwrap_or(true)
                {
                    best = Some((key_len, char_index));
                }
            }
        }
    }
    best.map(|(_, char_index)| char_index)
}

/// Correlate sound tree characters with localized names from message.dat.
/// Commands with a valid `name_index` and referenced message blocks carrying
/// voice filenames establish character -> localized-name votes; the most
/// common name (first on ties) wins, falling back to the sound tree
/// character `name` when no localized association exists.
pub fn localize_character_names(
    settings: &AudioSettings,
    messages: &MessageFile,
) -> Vec<String> {
    localize_character_names_with_table(settings, messages, &messages.names)
}

/// Like `localize_character_names` but uses a caller-supplied displayed-name
/// table (for example names already expanded with runtime profile tokens).
pub fn localize_character_names_with_table(
    settings: &AudioSettings,
    messages: &MessageFile,
    names: &[String],
) -> Vec<String> {
    let character_keys: Vec<Vec<String>> = settings
        .characters
        .iter()
        .map(character_voice_mapping_keys)
        .collect();
    let mut votes: Vec<BTreeMap<String, (usize, usize)>> =
        vec![BTreeMap::new(); settings.characters.len()];
    let mut next_order = 0usize;
    for command in &messages.commands {
        let name_index = command.name_index;
        if name_index < 0 || name_index as usize >= names.len() {
            continue;
        }
        let localized = names[name_index as usize].trim();
        if localized.is_empty() {
            continue;
        }
        for param in &command.params {
            let message_index = *param;
            if message_index < 0 || message_index as usize >= messages.messages.len() {
                continue;
            }
            let message = &messages.messages[message_index as usize];
            for voice in &message.voices {
                let (voice_base, _) = normalized_voice_components(voice);
                if voice_base.starts_with("bgf_") {
                    // Loop-SE helper names (bgf_...) are not character voice clips.
                    continue;
                }
                if let Some(char_index) = best_character_for_voice(voice, &character_keys) {
                    let entry = votes[char_index]
                        .entry(localized.to_string())
                        .or_insert_with(|| {
                            let order = next_order;
                            next_order += 1;
                            (0, order)
                        });
                    entry.0 += 1;
                }
            }
        }
    }
    settings
        .characters
        .iter()
        .enumerate()
        .map(|(index, character)| {
            let localized = votes[index]
                .iter()
                .max_by(|(name_a, (count_a, order_a)), (name_b, (count_b, order_b))| {
                    count_a
                        .cmp(count_b)
                        .then_with(|| order_b.cmp(order_a))
                        .then_with(|| name_b.cmp(name_a))
                })
                .map(|(name, _)| name.clone());
            localized.unwrap_or_else(|| character.name.clone())
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VoiceStartOutcome {
    Play(i32),
    Skip,
    Fail,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AudioSettings {
    pub bgm_volume: Option<i32>,
    pub se_volume: Option<i32>,
    pub voice_volume: Option<i32>,
    /// Loop-SE master category. Absent in
    pub loop_se_present: bool,
    pub loop_se_volume: Option<i32>,
    pub loop_se_muted: bool,
    pub bgm_enabled: Option<bool>,
    pub bgm_muted: Option<bool>,
    pub se_enabled: Option<bool>,
    pub se_muted: Option<bool>,
    pub voice_enabled: Option<bool>,
    pub voice_muted: Option<bool>,
    pub character_group_enabled: Option<bool>,
    pub character_group_using: Option<bool>,
    pub effect_master: Option<String>,
    pub source_node: Option<String>,
    pub from_settings: bool,
    pub characters: Vec<CharacterSound>,
    pub effect_types: Vec<EffectTypeSound>,
}

impl AudioSettings {
    fn gain_for_volume(raw: Option<i32>) -> f32 {
        match raw {
            None => 1.0,
            Some(value) => user_volume_to_gain(100, value.clamp(0, 100)),
        }
    }
    pub fn bgm_gain(&self) -> f32 {
        Self::gain_for_volume(self.bgm_volume)
    }
    pub fn se_gain(&self) -> f32 {
        Self::gain_for_volume(self.se_volume)
    }
    pub fn voice_gain(&self) -> f32 {
        Self::gain_for_volume(self.voice_volume)
    }
    pub fn gain_for(&self, category: &str) -> f32 {
        match category.trim().to_lowercase().as_str() {
            "bgm" => self.bgm_gain(),
            "se" | "first" | "second" | "third" | "sound" | "effect" => self.se_gain(),
            "loop_se" | "loopse" | "loop-se" => Self::gain_for_volume(self.loop_se_volume),
            "voice" | "voices" => self.voice_gain(),
            _ => 1.0,
        }
    }

    pub fn character_group_present(&self) -> bool {
        self.character_group_enabled.is_some()
            || self.character_group_using.is_some()
            || !self.characters.is_empty()
    }

    pub fn effect_group_present(&self) -> bool {
        !self.effect_types.is_empty() || self.effect_master.is_some()
    }

    pub fn character_for_filename(&self, filename: &str) -> Option<&CharacterSound> {
        self.characters
            .iter()
            .find(|character| character.matches_filename(filename))
    }

    pub fn effect_type_for_filename(&self, filename: &str) -> Option<&EffectTypeSound> {
        self.effect_types
            .iter()
            .find(|effect| effect.matches_filename(filename))
    }

    /// Character-loop evaluation: requires an enabled/in-use character table,
    /// a matching character, and that character's master category not muted.
    /// Volume = floor(character volume * category master / 100), falling back
    /// to the effect master when the product cannot be computed.
    pub fn first_bank_evaluation(&self, filename: &str) -> Option<FirstBankAudioEval> {
        if !self.character_group_present() {
            let volume = self.se_volume.unwrap_or(100).clamp(0, 100);
            return Some(FirstBankAudioEval {
                volume,
                normal_volume: volume,
                duck_volume: 0,
                mapped_character: String::new(),
            });
        }
        if self.character_group_enabled == Some(false)
            || self.character_group_using == Some(false)
        {
            return None;
        }
        let character = self.character_for_filename(filename)?;
        if !character.enabled || !character.using || character.muted {
            return None;
        }
        let master_name = character.master.as_deref().unwrap_or("音声");
        if self.master_category_muted(master_name) {
            return None;
        }
        let character_volume = character.volume.unwrap_or(100).clamp(0, 100);
        let normal = match self.master_value_by_name(master_name) {
            Some(master_value) => {
                Some((character_volume * master_value.clamp(0, 100)) / 100)
            }
            None => None,
        };
        let normal = normal.or_else(|| {
            if self.se_muted == Some(true) || self.se_enabled == Some(false) {
                None
            } else {
                self.se_volume.map(|v| v.clamp(0, 100))
            }
        })?;
        Some(FirstBankAudioEval {
            volume: normal,
            normal_volume: normal,
            duck_volume: 0,
            mapped_character: character.name.clone(),
        })
    }

    /// Effect-loop evaluation with optional loop-effect master handling.
    pub fn second_bank_evaluation(&self, filename: &str) -> Option<i32> {
        if self.loop_se_present {
            if self.loop_se_muted {
                return None;
            }
            return Some(
                self.loop_se_volume
                    .unwrap_or_else(|| self.se_volume.unwrap_or(70))
                    .clamp(0, 100),
            );
        }
        if self.effect_group_present() {
            let effect = self.effect_type_for_filename(filename)?;
            if effect.muted {
                return None;
            }
            let master_name = self
                .effect_master
                .as_deref()
                .or(effect.master.as_deref())
                .unwrap_or("効果音");
            if self.master_category_muted(master_name) {
                return None;
            }
            let master_value = self
                .master_value_by_name(master_name)
                .or_else(|| self.se_volume.map(|v| v.clamp(0, 100)));
            let normal = effect.volume.unwrap_or(100);
            if normal < 0 {
                return master_value;
            }
            match master_value {
                Some(master_value) => Some(
                    ((normal.clamp(0, 100)) * master_value) / 100,
                ),
                None => {
                    if self.se_muted == Some(true) || self.se_enabled == Some(false) {
                        None
                    } else {
                        self.se_volume.map(|v| v.clamp(0, 100))
                    }
                }
            }
        } else {
            if self.se_muted == Some(true) || self.se_enabled == Some(false) {
                None
            } else {
                Some(self.se_volume.unwrap_or(100).clamp(0, 100))
            }
        }
    }

    /// One-shot effect evaluation; fallback volume is 70.
    pub fn third_bank_evaluation(&self, filename: &str, fallback: i32) -> Option<i32> {
        if self.effect_group_present() {
            let effect = self.effect_type_for_filename(filename)?;
            if effect.muted {
                return None;
            }
            let master_name = self
                .effect_master
                .as_deref()
                .or(effect.master.as_deref())
                .unwrap_or("効果音");
            if self.master_category_muted(master_name) {
                return None;
            }
            let master_value = self
                .master_value_by_name(master_name)
                .or_else(|| self.se_volume.map(|v| v.clamp(0, 100)));
            let normal = effect.volume.unwrap_or(-1);
            if normal < 0 {
                return Some(fallback.clamp(0, 100));
            }
            match master_value {
                Some(master_value) => Some(
                    ((normal.clamp(0, 100)) * master_value) / 100,
                ),
                None => Some(fallback.clamp(0, 100)),
            }
        } else {
            if self.se_muted == Some(true) || self.se_enabled == Some(false) {
                None
            } else {
                Some(self.se_volume.unwrap_or(fallback).clamp(0, 100))
            }
        }
    }

    /// Legacy helper retained for callers that only need a candidate volume;
    /// voice start rules should use `voice_start_outcome`.
    pub fn voice_volume_for_filename(&self, filename: &str) -> Option<i32> {
        if let Some(character) = self.character_for_filename(filename) {
            if character.muted {
                return Some(0);
            }
            let master_name = character.master.as_deref().unwrap_or("音声");
            if self.master_category_muted(master_name) {
                return Some(0);
            }
            let master_value = self
                .master_value_by_name(master_name)
                .unwrap_or_else(|| self.voice_volume.unwrap_or(80));
            let normal = character.volume.unwrap_or(100);
            let volume = (normal * master_value) / 100;
            if volume >= 0 {
                return Some(volume);
            }
        }
        if self.voice_muted == Some(true) || self.voice_enabled == Some(false) {
            return Some(0);
        }
        Some(self.voice_volume.unwrap_or(100).clamp(0, 100))
    }

    pub fn bgm_volume_for_playback(&self) -> Option<i32> {
        if self.bgm_muted == Some(true) || self.bgm_enabled == Some(false) {
            None
        } else {
            Some(self.bgm_volume.unwrap_or(100))
        }
    }

    /// Ducking match: 3 if any playing voice maps to the entry's
    /// mapped character string, 1 if any voice plays, 0 otherwise.
    pub fn ducking_match_result(
        &self,
        mapped_character: &str,
        playing_voice_filenames: &[String],
    ) -> i32 {
        if playing_voice_filenames.is_empty() {
            return 0;
        }
        let matched = !mapped_character.is_empty()
            && playing_voice_filenames.iter().any(|voice| {
                self.character_for_filename(voice)
                    .map(|character| character.name == mapped_character)
                    .unwrap_or(false)
            });
        if matched { 3 } else { 1 }
    }

    /// Whether the params character table exists and is enabled/in use.
    /// Absent configuration keeps legacy synthetic-fixture fallback active;
    /// an explicit false Enabled/Using disables the table.
    pub fn character_table_active(&self) -> bool {
        if !self.character_group_present() {
            return true;
        }
        self.character_group_enabled != Some(false) && self.character_group_using != Some(false)
    }

    pub fn music_category_available(&self) -> bool {
        let has_category = self.bgm_volume.is_some() || !self.from_settings;
        has_category
            && self.bgm_muted != Some(true)
            && self.bgm_enabled != Some(false)
    }

    pub fn voice_master_available(&self) -> bool {
        self.voice_muted != Some(true) && self.voice_enabled != Some(false)
    }

    /// Resolve the master category value named by a character/effect Master
    /// key. The value is a literal child name under マスター音量.
    fn master_value_by_name(&self, master_name: &str) -> Option<i32> {
        match master_name.trim() {
            "BGM" => self.bgm_volume,
            "効果音" => self.se_volume,
            "音声" => self.voice_volume,
            _ => None,
        }
    }

    fn master_category_muted(&self, master_name: &str) -> bool {
        match master_name.trim() {
            "BGM" => self.bgm_muted == Some(true) || self.bgm_enabled == Some(false),
            "効果音" => self.se_muted == Some(true) || self.se_enabled == Some(false),
            "音声" => self.voice_muted == Some(true) || self.voice_enabled == Some(false),
            _ => false,
        }
    }

    /// Voice entry outcome for a sound name: skip when character settings
    /// disable it or no voice master is available, otherwise play at its
    /// resolved volume.
    pub fn voice_start_outcome(&self, filename: &str) -> VoiceStartOutcome {
        if !self.character_group_present() {
            // Legacy/synthetic fallback when no character tree exists at all.
            if !self.voice_master_available() {
                return VoiceStartOutcome::Skip;
            }
            return VoiceStartOutcome::Play(self.voice_volume.unwrap_or(100).clamp(0, 100));
        }
        if self.character_group_enabled == Some(false)
            || self.character_group_using == Some(false)
        {
            return VoiceStartOutcome::Skip;
        }
        let Some(character) = self.character_for_filename(filename) else {
            return VoiceStartOutcome::Skip;
        };
        if !character.enabled || !character.using || character.muted {
            return VoiceStartOutcome::Skip;
        }
        let master_name = character.master.as_deref().unwrap_or("音声");
        if self.master_category_muted(master_name) {
            return VoiceStartOutcome::Skip;
        }
        let character_volume = character.volume.unwrap_or(100).clamp(0, 100);
        if let Some(master_value) = self.master_value_by_name(master_name) {
            return VoiceStartOutcome::Play(
                (character_volume * master_value.clamp(0, 100)) / 100,
            );
        }
        // Formula could not be computed: fall back to the voice master.
        if !self.voice_master_available() {
            return VoiceStartOutcome::Fail;
        }
        match self.voice_volume {
            Some(volume) => VoiceStartOutcome::Play(volume.clamp(0, 100)),
            None => VoiceStartOutcome::Fail,
        }
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "bgm_volume": self.bgm_volume,
            "se_volume": self.se_volume,
            "voice_volume": self.voice_volume,
            "loop_se_present": self.loop_se_present,
            "loop_se_volume": self.loop_se_volume,
            "loop_se_muted": self.loop_se_muted,
            "bgm_enabled": self.bgm_enabled,
            "bgm_muted": self.bgm_muted,
            "se_enabled": self.se_enabled,
            "se_muted": self.se_muted,
            "voice_enabled": self.voice_enabled,
            "voice_muted": self.voice_muted,
            "character_group_enabled": self.character_group_enabled,
            "character_group_using": self.character_group_using,
            "effect_master": self.effect_master,
            "bgm_gain": self.bgm_gain(),
            "se_gain": self.se_gain(),
            "voice_gain": self.voice_gain(),
            "source_node": self.source_node,
            "from_settings": self.from_settings,
            "characters": self.characters.iter().map(|c| c.to_json()).collect::<Vec<_>>(),
            "effect_types": self.effect_types.iter().map(|e| e.to_json()).collect::<Vec<_>>(),
            "env_tail_mapping_unknown": true,
        })
    }
}

/// Apply env.ini sound defaults by name to extracted params sound settings.
/// Entries missing from env.ini keep the params default; matched volumes are
/// clamped to 0..100 and non-zero mute flags silence the category/entry.
pub fn apply_env_audio_settings(
    settings: &mut AudioSettings,
    env: &crate::persistence::LegacyEnvIni,
) -> bool {
    let mut changed = false;
    for category in ["bgm", "se", "voice"] {
        let Some(entry) = env.master_entry_for(category) else {
            continue;
        };
        let volume = Some(entry.volume.clamp(0, 100));
        let muted = Some(entry.flag != 0);
        match category {
            "bgm" => {
                if settings.bgm_volume != volume || settings.bgm_muted != muted {
                    changed = true;
                }
                settings.bgm_volume = volume;
                settings.bgm_muted = muted;
            }
            "se" => {
                if settings.se_volume != volume || settings.se_muted != muted {
                    changed = true;
                }
                settings.se_volume = volume;
                settings.se_muted = muted;
            }
            "voice" => {
                if settings.voice_volume != volume || settings.voice_muted != muted {
                    changed = true;
                }
                settings.voice_volume = volume;
                settings.voice_muted = muted;
            }
            _ => {}
        }
    }

    if env.character_section_flag == 0 {
        if settings.character_group_enabled != Some(false) {
            changed = true;
        }
        settings.character_group_enabled = Some(false);
    } else if settings.character_group_enabled.is_none() {
        settings.character_group_enabled = Some(true);
        changed = true;
    }

    for group in &env.character_groups {
        for character in settings.characters.iter_mut() {
            if character.name != group.name {
                continue;
            }
            let mut matched_entry = false;
            let mut entry_muted = false;
            for subentry in &group.subentries {
                let registration_matches = character
                    .registration_name
                    .as_deref()
                    .is_some_and(|name| name == subentry.label);
                let name_matches = character.name == subentry.label;
                if !(registration_matches || (character.registration_name.is_none() && name_matches))
                {
                    continue;
                }
                matched_entry = true;
                entry_muted = subentry.flag != 0;
                let volume = Some(subentry.value.clamp(0, 100));
                if character.volume != volume {
                    character.volume = volume;
                    changed = true;
                }
            }
            if matched_entry || group.flag == 0 {
                let muted = group.flag == 0 || entry_muted;
                if character.muted != muted {
                    character.muted = muted;
                    changed = true;
                }
            }
        }
    }

    for env_effect in &env.effects {
        for effect in settings.effect_types.iter_mut() {
            if effect.name != env_effect.name {
                continue;
            }
            let volume = Some(env_effect.value.clamp(0, 100));
            let muted = env_effect.flag != 0;
            if effect.volume != volume || effect.muted != muted {
                changed = true;
            }
            effect.volume = volume;
            effect.muted = muted;
        }
    }

    if !settings.from_settings {
        settings.from_settings = true;
        changed = true;
    }
    changed
}

/// Apply first-bank ducking after a voice start. `mode` is the speech ducking
/// mode of the params file; only entries that count as playing take part
/// (looping sounds never do).
pub fn apply_ducking_after_voice_start(
    entries: &mut [FirstBankDuckEntry],
    mode: u8,
    voice_playing: bool,
    playing_voice_characters: &[String],
) -> Vec<i32> {
    let mut changed = Vec::new();
    for entry in entries.iter_mut().filter(|entry| entry.playing) {
        let matched = !entry.mapped_character.is_empty()
            && playing_voice_characters
                .iter()
                .any(|character| character == &entry.mapped_character);
        match mode {
            0 | 2 => {
                let result = if !voice_playing {
                    0
                } else if matched {
                    3
                } else {
                    1
                };
                if result & 1 == 0 {
                    continue;
                }
                if result & 2 != 0 {
                    entry.current_volume = entry.duck_volume;
                    changed.push(entry.global_slot);
                } else if mode == 2 {
                    entry.current_volume = entry.normal_volume >> 1;
                    changed.push(entry.global_slot);
                }
            }
            1 => {
                if voice_playing {
                    entry.current_volume = entry.duck_volume;
                    changed.push(entry.global_slot);
                }
            }
            _ => {}
        }
    }
    changed
}

/// Apply the restore/half-volume pass after voice paths.
pub fn restore_ducking_after_voice(
    entries: &mut [FirstBankDuckEntry],
    mode: u8,
    voice_playing: bool,
    playing_voice_characters: &[String],
) -> Vec<i32> {
    let mut changed = Vec::new();
    for entry in entries.iter_mut().filter(|entry| entry.playing) {
        if !voice_playing {
            entry.current_volume = entry.normal_volume;
            changed.push(entry.global_slot);
            continue;
        }
        if mode == 2 {
            let matched = !entry.mapped_character.is_empty()
                && playing_voice_characters
                    .iter()
                    .any(|character| character == &entry.mapped_character);
            if !matched {
                entry.current_volume = entry.normal_volume >> 1;
                changed.push(entry.global_slot);
            }
        }
    }
    changed
}

fn norm_setting_text(text: &str) -> String {
    text.trim().to_lowercase()
}

fn setting_values_dict(tag: &SettingsNode) -> BTreeMap<String, String> {
    tag.values
        .iter()
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

fn child_named<'a>(node: &'a SettingsNode, name: &str) -> Option<&'a SettingsNode> {
    node.children.iter().find(|child| child.name == name)
}

fn setting_value<'a>(node: &'a SettingsNode, key: &str) -> Option<&'a str> {
    node.values
        .iter()
        .find(|(current, _)| current == key)
        .map(|(_, value)| value.as_str())
}

fn setting_bool(values: &BTreeMap<String, String>, key: &str) -> Option<bool> {
    values.get(key).map(|raw| {
        matches!(
            norm_setting_text(raw).as_str(),
            "true" | "1" | "yes" | "on"
        )
    })
}

fn setting_volume(node: &SettingsNode, key: &str) -> Option<i32> {
    let text = setting_value(node, key)?.trim();
    if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let value = text.parse::<u32>().ok()?;
    (value <= 100).then_some(value as i32)
}

fn collect_key_mappings(parent: &SettingsNode) -> Vec<BTreeMap<String, String>> {
    let Some(file) = child_named(parent, "ファイル") else {
        return Vec::new();
    };
    file.children
        .iter()
        .filter(|child| child.name == "キー")
        .map(|key_node| {
            let mut entry = setting_values_dict(key_node);
            entry.insert("node".into(), key_node.name.clone());
            entry
        })
        .collect()
}

fn extract_characters(
    root: &SettingsNode,
) -> (Vec<CharacterSound>, Option<bool>, Option<bool>) {
    let Some(group) = child_named(root, "キャラクタ別") else {
        return (Vec::new(), None, None);
    };
    let group_values = setting_values_dict(group);
    let group_enabled = setting_bool(&group_values, "Enabled");
    let group_using = setting_bool(&group_values, "Using");
    let mut characters = Vec::new();
    for child in group.children.iter().filter(|child| child.name == "キャラクタ") {
        let child_values = setting_values_dict(child);
        let name = child_values
            .get("Name")
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| child.name.clone());
        let child_enabled = setting_bool(&child_values, "Enabled");
        let child_using = setting_bool(&child_values, "Using");
        let registration = child_named(child, "登録");
        let registration_values = registration.map(setting_values_dict);
        let registration_name = registration_values
            .as_ref()
            .and_then(|values| values.get("Name"))
            .cloned()
            .filter(|s| !s.is_empty());
        let volume = registration.and_then(|node| setting_volume(node, "Volume"));
        let master = registration_values
            .as_ref()
            .and_then(|values| values.get("Master"))
            .cloned();
        let registration_using = registration_values
            .as_ref()
            .and_then(|values| setting_bool(values, "Using"));
        let mappings = registration
            .map(collect_key_mappings)
            .unwrap_or_default();
        characters.push(CharacterSound {
            name,
            registration_name,
            enabled: child_enabled.or(group_enabled).unwrap_or(true),
            using: registration_using
                .or(child_using)
                .or(group_using)
                .unwrap_or(group_enabled != Some(false) && group_using != Some(false)),
            muted: false,
            volume,
            master,
            mappings,
        });
    }
    (characters, group_enabled, group_using)
}

fn extract_effect_types(root: &SettingsNode) -> (Vec<EffectTypeSound>, Option<String>) {
    let Some(group) = child_named(root, "タイプ別効果音") else {
        return (Vec::new(), None);
    };
    let group_values = setting_values_dict(group);
    let container_master = group_values.get("Master").cloned();
    let mut effects = Vec::new();
    for child in group.children.iter().filter(|child| child.name == "タイプ") {
        let child_values = setting_values_dict(child);
        let name = child_values
            .get("Name")
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| child.name.clone());
        effects.push(EffectTypeSound {
            name,
            volume: setting_volume(child, "Volume"),
            master: container_master.clone(),
            muted: false,
            mappings: collect_key_mappings(child),
        });
    }
    (effects, container_master)
}

fn is_loop_effect_master_name(name: &str) -> bool {
    let normalized = norm_setting_text(name);
    normalized.contains("ループ")
        || (normalized.contains("loop")
            && (normalized.contains("se")
                || normalized.contains("sound")
                || normalized.contains("effect")
                || normalized.contains("効果")))
}

pub fn extract_audio_settings(params: &ParamsFile) -> AudioSettings {
    let Some(tree) = params.sound_tree.as_ref().filter(|node| node.name == "サウンド設定") else {
        return AudioSettings::default();
    };
    let mut master: BTreeMap<&'static str, i32> = BTreeMap::new();
    let mut source_node: Option<String> = None;
    let mut loop_se_present = false;
    let mut loop_se_volume = None;
    let mut loop_se_muted = false;
    if let Some(master_node) = child_named(tree, "マスター音量") {
        for (node_name, category) in [("BGM", "bgm"), ("効果音", "se"), ("音声", "voice")] {
            if let Some(node) = child_named(master_node, node_name) {
                if let Some(volume) = setting_volume(node, "Value") {
                    master.insert(category, volume);
                }
            }
        }
        for child in &master_node.children {
            if matches!(child.name.as_str(), "BGM" | "効果音" | "音声") {
                continue;
            }
            if !is_loop_effect_master_name(&child.name) {
                continue;
            }
            loop_se_present = true;
            loop_se_volume = setting_volume(child, "Value")
                .or_else(|| setting_volume(child, "Volume"));
            let values = setting_values_dict(child);
            loop_se_muted = setting_bool(&values, "Mute").unwrap_or(false);
            break;
        }
    }
    let (characters, character_group_enabled, character_group_using) =
        extract_characters(tree);
    let (effect_types, effect_master) = extract_effect_types(tree);
    if !master.is_empty() {
        source_node = Some("マスター音量".to_string());
    }
    AudioSettings {
        bgm_volume: master.get("bgm").copied(),
        se_volume: master.get("se").copied(),
        voice_volume: master.get("voice").copied(),
        loop_se_present,
        loop_se_volume,
        loop_se_muted,
        bgm_enabled: None,
        bgm_muted: None,
        se_enabled: None,
        se_muted: None,
        voice_enabled: None,
        voice_muted: None,
        character_group_enabled,
        character_group_using,
        effect_master,
        source_node,
        from_settings: !master.is_empty(),
        characters,
        effect_types,
    }
}

// ---------------------------------------------------------------------------
// Asset loading

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
enum AudioCacheKey {
    Index(i32),
    Voice(String),
    Named(String),
}

const AUDIO_CACHE_BYTES: usize = 128 * 1024 * 1024;

pub struct GameAudioLoader {
    cache: ByteCache<AudioCacheKey, Option<PcmClip>>,
    pub diagnostics: Vec<Diagnostic>,
}

impl Default for GameAudioLoader {
    fn default() -> Self {
        Self::new()
    }
}

impl GameAudioLoader {
    pub fn new() -> Self {
        Self {
            cache: ByteCache::new(AUDIO_CACHE_BYTES),
            diagnostics: Vec::new(),
        }
    }

    pub fn clear(&mut self) {
        self.cache.clear();
        self.diagnostics.clear();
    }

    fn report(&mut self, level: &str, code: &str, message: impl Into<String>) {
        let message = message.into();
        let diag = if level == "info" {
            info(code, message.clone(), None)
        } else {
            warn(code, message.clone(), None)
        };
        self.diagnostics.push(diag);
    }

    fn entry_flagged(game: &Game, resolved: &crate::game::ResolvedFile) -> bool {
        resolved
            .entry(game)
            .map(|entry| entry.compressed() || entry.encrypted())
            .unwrap_or(false)
    }

    fn decode_cached(&mut self, key: AudioCacheKey, data: &[u8], name: &str) -> Option<PcmClip> {
        match decode_audio_report(data, Some(name)) {
            Ok((clip, end_problem)) => {
                if let Some(problem) = end_problem {
                    self.report(
                        "warning",
                        "audio.decode_truncated",
                        format!("audio asset {name:?} ended early: {problem}"),
                    );
                }
                let bytes = std::mem::size_of_val(clip.samples.as_slice());
                self.cache.insert(key, Some(clip.clone()), bytes);
                Some(clip)
            }
            Err(exc) => {
                self.report(
                    "warning",
                    "audio.decode_failed",
                    format!("could not decode audio asset {name:?}: {exc}"),
                );
                self.cache.insert(key, None, 0);
                None
            }
        }
    }

    pub fn load_index(&mut self, game: &Game, file_index: i64) -> Option<PcmClip> {
        if file_index < i32::MIN as i64 || file_index > i32::MAX as i64 {
            return None;
        }
        let index = file_index as i32;
        let key = AudioCacheKey::Index(index);
        if let Some(cached) = self.cache.get(&key) {
            return cached;
        }
        let mut diags = Vec::new();
        let resolved = game.resolve_file(index, Some(&mut diags));
        if resolved.kind != "archive" && resolved.kind != "loose" {
            self.report(
                "warning",
                "audio.asset_unresolved",
                format!(
                    "audio Files index {index} ({:?}) could not be resolved",
                    resolved.name
                ),
            );
            self.cache.insert(key, None, 0);
            return None;
        }
        if Self::entry_flagged(game, &resolved) {
            self.report(
                "warning",
                "audio.asset_flagged",
                format!(
                    "audio Files index {index} ({:?}) is flagged compressed/encrypted; refused without opening",
                    resolved.name
                ),
            );
            self.cache.insert(key, None, 0);
            return None;
        }
        let mut read_diags = Vec::new();
        let data = match game.read_asset(&resolved, &mut read_diags) {
            Ok(data) => data,
            Err(exc) => {
                self.report(
                    "warning",
                    "audio.asset_read_failed",
                    format!(
                        "could not read audio Files index {index} ({:?}): {exc}",
                        resolved.name
                    ),
                );
                self.cache.insert(key, None, 0);
                return None;
            }
        };
        let name = resolved
            .resolved_name
            .clone()
            .or_else(|| Some(resolved.name.clone()))
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| format!("Files[{index}]"));
        self.decode_cached(key, &data, &name)
    }

    pub fn load_voice(
        &mut self,
        game: &Game,
        name: &str,
        file_index: Option<i64>,
    ) -> Option<PcmClip> {
        if let Some(index) = file_index {
            if let Some(clip) = self.load_index(game, index) {
                return Some(clip);
            }
        }
        let key = AudioCacheKey::Voice(name.to_string());
        if let Some(cached) = self.cache.get(&key) {
            return cached;
        }
        let mut diags = Vec::new();
        let mut resolved = game.resolve_name(name, Some(&mut diags));
        let normalized_target = name
            .replace('\\', "/")
            .rsplit('/')
            .next()
            .unwrap_or(name)
            .to_lowercase();
        let ogg_target = if !normalized_target.is_empty() && !normalized_target.ends_with(".ogg") {
            format!("{normalized_target}.ogg")
        } else {
            normalized_target.clone()
        };
        let target_stem = normalized_target
            .split_once('.')
            .map(|(stem, _)| stem.to_string())
            .unwrap_or_else(|| normalized_target.clone());
        if resolved.kind != "archive" && resolved.kind != "loose" {
            for (index, entry) in game.params.file_table.iter().enumerate() {
                let entry_name = entry.name.as_str();
                if entry_name.is_empty() {
                    continue;
                }
                let base = entry_name
                    .replace('\\', "/")
                    .rsplit('/')
                    .next()
                    .unwrap_or(entry_name)
                    .to_lowercase();
                let base_stem = base
                    .split_once('.')
                    .map(|(stem, _)| stem.to_string())
                    .unwrap_or_else(|| base.clone());
                if entry_name.to_lowercase() == name.to_lowercase()
                    || base == normalized_target
                    || base == ogg_target
                    || base_stem == target_stem
                {
                    let attempt = game.resolve_file(index as i32, Some(&mut diags));
                    if attempt.kind == "archive" || attempt.kind == "loose" {
                        resolved = attempt;
                        break;
                    }
                }
            }
        }
        if resolved.kind != "archive" && resolved.kind != "loose" {
            'outer: for (archive_index, source) in game.archive_sources.iter().enumerate() {
                for (entry_index, entry) in source.archive.entries.iter().enumerate() {
                    let entry_base = entry
                        .name
                        .replace('\\', "/")
                        .rsplit('/')
                        .next()
                        .unwrap_or(&entry.name)
                        .to_lowercase();
                    let entry_stem = entry_base
                        .split_once('.')
                        .map(|(stem, _)| stem)
                        .unwrap_or(entry_base.as_str())
                        .to_string();
                    if entry_base == normalized_target
                        || entry_base == ogg_target
                        || (entry_stem == target_stem && entry_base.ends_with(".ogg"))
                    {
                        resolved = crate::game::ResolvedFile {
                            files_index: -1,
                            file_entry: None,
                            name: entry.name.clone(),
                            kind: "archive".into(),
                            syntax: "voice_archive_scan".into(),
                            archive_label: Some(source.name.clone()),
                            archive_path: Some(source.path.clone()),
                            archive_index: Some(archive_index),
                            entry_index: Some(entry_index),
                            path: None,
                            resolved_name: Some(entry.name.clone()),
                            diagnostics: Vec::new(),
                        };
                        break 'outer;
                    }
                }
            }
        }
        if resolved.kind != "archive" && resolved.kind != "loose" {
            self.report(
                "warning",
                "audio.voice_unresolved",
                format!("voice audio {name:?} could not be resolved"),
            );
            self.cache.insert(key, None, 0);
            return None;
        }
        if Self::entry_flagged(game, &resolved) {
            self.report(
                "warning",
                "audio.voice_flagged",
                format!("voice audio {name:?} is flagged compressed/encrypted; refused without opening"),
            );
            self.cache.insert(key, None, 0);
            return None;
        }
        let mut read_diags = Vec::new();
        let data = match game.read_asset(&resolved, &mut read_diags) {
            Ok(data) => data,
            Err(exc) => {
                self.report(
                    "warning",
                    "audio.voice_read_failed",
                    format!("could not read voice audio {name:?}: {exc}"),
                );
                self.cache.insert(key, None, 0);
                return None;
            }
        };
        let resolved_name = resolved
            .resolved_name
            .clone()
            .unwrap_or_else(|| name.to_string());
        self.decode_cached(key, &data, &resolved_name)
    }

    /// Load an already-resolved archive/loose audio reference (used by the
    /// music gallery's `bgm.arc` tracks).
    pub fn load_resolved(
        &mut self,
        game: &Game,
        resolved: &crate::game::ResolvedFile,
        label: &str,
    ) -> Option<PcmClip> {
        let cache_key = format!(
            "{}:{}:{}:{}",
            resolved.archive_index.map(|v| v as i64).unwrap_or(-1),
            resolved.entry_index.map(|v| v as i64).unwrap_or(-1),
            resolved
                .path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_default(),
            label
        );
        let key = AudioCacheKey::Named(cache_key);
        if let Some(cached) = self.cache.get(&key) {
            return cached;
        }
        if Self::entry_flagged(game, resolved) {
            self.report(
                "warning",
                "audio.asset_flagged",
                format!("audio asset {label:?} is flagged compressed/encrypted; refused without opening"),
            );
            self.cache.insert(key, None, 0);
            return None;
        }
        let mut read_diags = Vec::new();
        let data = match game.read_asset(resolved, &mut read_diags) {
            Ok(data) => data,
            Err(exc) => {
                self.report(
                    "warning",
                    "audio.asset_read_failed",
                    format!("could not read audio asset {label:?}: {exc}"),
                );
                self.cache.insert(key, None, 0);
                return None;
            }
        };
        let resolved_name = resolved
            .resolved_name
            .clone()
            .unwrap_or_else(|| label.to_string());
        self.decode_cached(key, &data, &resolved_name)
    }
}

// ---------------------------------------------------------------------------
// Output backends

pub trait AudioBackend {
    fn name(&self) -> &str;
    fn open(&mut self, sample_rate: u32, channels: u16) -> bool;
    fn write(&mut self, pcm: &[u8]) -> bool;
    fn pause(&mut self) {}
    fn resume(&mut self) {}
    fn clear(&mut self) {}
    fn set_volume(&mut self, volume: f32);
    fn close(&mut self);
    /// Current queued output bytes when the backend can query it (e.g.
    /// `SDL_GetAudioStreamQueued`); `None` falls back to elapsed-time pacing.
    fn queued_bytes(&self) -> Option<usize> {
        None
    }
    fn error(&self) -> Option<String> {
        None
    }
}

#[derive(Debug, Default)]
pub struct FakeAudioState {
    pub store: bool,
    pub fail_open: bool,
    pub name: String,
    pub available: bool,
    pub error: Option<String>,
    pub gain: f32,
    pub stream: Option<i32>,
    pub sample_rate: u32,
    pub channels: u16,
    pub chunks: Vec<Vec<u8>>,
    pub total_bytes: usize,
    /// Simulated software queue depth for queue-aware pacing tests. Real
    /// backends report their live queue through `queued_bytes()`.
    pub queued_bytes: usize,
    pub paused: bool,
    pub cleared: usize,
    pub closed: bool,
    pub open_calls: usize,
}

impl FakeAudioState {
    /// Simulate the device consuming `bytes` from the queued output.
    pub fn consume_queued(&mut self, bytes: usize) {
        self.queued_bytes = self.queued_bytes.saturating_sub(bytes);
    }
}

pub struct FakeAudioBackend {
    pub handle: Rc<RefCell<FakeAudioState>>,
    fail_write: bool,
}

impl FakeAudioBackend {
    pub fn new(store: bool, fail_open: bool) -> Self {
        let state = FakeAudioState {
            store,
            fail_open,
            name: "fake".into(),
            gain: 1.0,
            ..FakeAudioState::default()
        };
        Self {
            handle: Rc::new(RefCell::new(state)),
            fail_write: false,
        }
    }

    pub fn failing_write() -> Self {
        let backend = Self::new(true, false);
        backend.handle.borrow_mut().name = "failing".into();
        Self {
            handle: backend.handle,
            fail_write: true,
        }
    }

    pub fn pcm(&self) -> Vec<u8> {
        self.handle
            .borrow()
            .chunks
            .iter()
            .flat_map(|chunk| chunk.iter().copied())
            .collect()
    }
}

impl AudioBackend for FakeAudioBackend {
    fn name(&self) -> &str {
        // The name is static per backend instance kind enough for diagnostics.
        if self.fail_write { "failing" } else { "fake" }
    }

    fn open(&mut self, sample_rate: u32, channels: u16) -> bool {
        let mut state = self.handle.borrow_mut();
        state.open_calls += 1;
        state.sample_rate = sample_rate;
        state.channels = channels;
        state.name = self.name().to_string();
        if state.fail_open {
            state.error = Some("fake audio open failure".into());
            state.available = false;
            return false;
        }
        state.available = true;
        state.stream = Some(1);
        state.queued_bytes = 0;
        true
    }

    fn write(&mut self, pcm: &[u8]) -> bool {
        let mut state = self.handle.borrow_mut();
        if !state.available {
            return false;
        }
        if self.fail_write {
            state.error = Some("device gone".into());
            return false;
        }
        state.total_bytes += pcm.len();
        state.queued_bytes = state.queued_bytes.saturating_add(pcm.len());
        if state.store {
            state.chunks.push(pcm.to_vec());
        }
        true
    }

    fn pause(&mut self) {
        self.handle.borrow_mut().paused = true;
    }

    fn resume(&mut self) {
        self.handle.borrow_mut().paused = false;
    }

    fn clear(&mut self) {
        let mut state = self.handle.borrow_mut();
        state.chunks.clear();
        state.total_bytes = 0;
        state.queued_bytes = 0;
        state.cleared += 1;
    }

    fn set_volume(&mut self, volume: f32) {
        self.handle.borrow_mut().gain = volume.clamp(0.0, 1.0);
    }

    fn close(&mut self) {
        let mut state = self.handle.borrow_mut();
        state.closed = true;
        state.available = false;
        state.stream = None;
        state.queued_bytes = 0;
    }

    fn queued_bytes(&self) -> Option<usize> {
        Some(self.handle.borrow().queued_bytes)
    }

    fn error(&self) -> Option<String> {
        self.handle.borrow().error.clone()
    }
}

pub struct SilentAudioBackend {
    inner: FakeAudioBackend,
}

impl Default for SilentAudioBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl SilentAudioBackend {
    pub fn new() -> Self {
        Self {
            inner: FakeAudioBackend::new(false, false),
        }
    }
}

impl AudioBackend for SilentAudioBackend {
    fn name(&self) -> &str {
        "silent"
    }
    fn open(&mut self, sample_rate: u32, channels: u16) -> bool {
        self.inner.open(sample_rate, channels)
    }
    fn write(&mut self, pcm: &[u8]) -> bool {
        self.inner.write(pcm)
    }
    fn pause(&mut self) {
        self.inner.pause();
    }
    fn resume(&mut self) {
        self.inner.resume();
    }
    fn clear(&mut self) {
        self.inner.clear();
    }
    fn set_volume(&mut self, volume: f32) {
        self.inner.set_volume(volume);
    }
    fn close(&mut self) {
        self.inner.close();
    }
    fn queued_bytes(&self) -> Option<usize> {
        self.inner.queued_bytes()
    }
    fn error(&self) -> Option<String> {
        self.inner.error()
    }
}

/// SDL3 audio-stream output using our dynamically loaded/synthetic SDL handle.
pub struct SDL3AudioBackend {
    pub sdl: crate::sdl3::Sdl,
    pub name: String,
    pub available: bool,
    pub error: Option<String>,
    pub gain: f32,
    pub stream: Option<i32>,
    pub sample_rate: u32,
    pub channels: u16,
    write_failed: bool,
}

impl SDL3AudioBackend {
    pub fn new(sdl: crate::sdl3::Sdl) -> Self {
        Self {
            sdl,
            name: "sdl3".into(),
            available: false,
            error: None,
            gain: 1.0,
            stream: None,
            sample_rate: 0,
            channels: 0,
            write_failed: false,
        }
    }
}

impl AudioBackend for SDL3AudioBackend {
    fn name(&self) -> &str {
        &self.name
    }

    fn open(&mut self, sample_rate: u32, channels: u16) -> bool {
        self.sample_rate = sample_rate;
        self.channels = channels;
        let attempt = (|| -> Result<(), String> {
            self.sdl.init_audio().map_err(|e| e.to_string())?;
            self.sdl
                .open_audio_stream(sample_rate as i32, channels as i32)
                .map_err(|e| e.to_string())?;
            self.sdl.resume_audio_stream().map_err(|e| e.to_string())?;
            Ok(())
        })();
        match attempt {
            Ok(()) => {
                self.stream = Some(1);
                self.available = true;
                self.write_failed = false;
                self.error = None;
                self.set_volume(self.gain);
                true
            }
            Err(exc) => {
                self.error = Some(exc);
                self.available = false;
                self.stream = None;
                false
            }
        }
    }

    fn write(&mut self, pcm: &[u8]) -> bool {
        if !self.available || self.stream.is_none() || self.write_failed {
            return false;
        }
        match self.sdl.put_audio_stream_data(pcm) {
            Ok(()) => true,
            Err(exc) => {
                self.error = Some(exc.to_string());
                self.write_failed = true;
                false
            }
        }
    }

    fn pause(&mut self) {
        if self.stream.is_some() {
            if let Err(exc) = self.sdl.pause_audio_stream() {
                self.error = Some(exc.to_string());
            }
        }
    }

    fn resume(&mut self) {
        if self.stream.is_some() {
            if let Err(exc) = self.sdl.resume_audio_stream() {
                self.error = Some(exc.to_string());
            }
        }
    }

    fn clear(&mut self) {
        if self.stream.is_some() {
            if let Err(exc) = self.sdl.clear_audio_stream() {
                self.error = Some(exc.to_string());
            }
        }
    }

    fn set_volume(&mut self, volume: f32) {
        self.gain = volume.clamp(0.0, 1.0);
        if self.stream.is_some() {
            if let Err(exc) = self.sdl.set_audio_stream_gain(self.gain) {
                self.error = Some(exc.to_string());
            }
        }
    }

    fn close(&mut self) {
        if self.stream.is_some() {
            let _ = self.sdl.destroy_audio_stream();
        }
        self.stream = None;
        self.available = false;
    }

    fn queued_bytes(&self) -> Option<usize> {
        if !self.available || self.stream.is_none() {
            return None;
        }
        self.sdl
            .get_audio_stream_queued()
            .ok()
            .and_then(|queued| usize::try_from(queued).ok())
    }

    fn error(&self) -> Option<String> {
        self.error.clone()
    }
}

// ---------------------------------------------------------------------------
// Mixer / player

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum ChannelKey {
    Bgm,
    Voice,
    VoiceSlot(i32),
    /// Dedicated modal backlog replay channel (never steals script voice/BGM).
    BacklogVoice,
    Se(String, i32),
}

impl ChannelKey {
    pub fn label(&self) -> String {
        match self {
            ChannelKey::Bgm => "bgm".into(),
            ChannelKey::Voice => "voice".into(),
            ChannelKey::VoiceSlot(slot) => {
                if *slot == 0 {
                    "voice".into()
                } else {
                    format!("voice:{slot}")
                }
            }
            ChannelKey::BacklogVoice => "backlog_voice".into(),
            ChannelKey::Se(bank, slot) => format!("se:{bank}:{slot}"),
        }
    }
    fn voice(slot: i32) -> Self {
        if slot == 0 {
            ChannelKey::Voice
        } else {
            ChannelKey::VoiceSlot(slot)
        }
    }
}

struct PlaybackChannel {
    clip: PcmClip,
    loop_: bool,
    position: f64,
    bank: Option<String>,
    slot: i32,
    file_index: Option<i64>,
    source: Option<String>,
    stored_filename: Option<String>,
    mapped_character: Option<String>,
    normal_volume: i32,
    duck_volume: i32,
    volume: i32,
    paused: bool,
}

#[derive(Debug, Clone)]
pub struct LastVoiceReplay {
    pub name: String,
    /// Every non-empty name carried by the voice event in precedence order
    /// (`resolved_name`, `file`, `name`). Message voices may be addressed by a
    /// colon-form or `name.tag` logical reference while `name` holds the
    /// resolved archive entry basename; retaining the aliases lets per-line
    /// voice repeat recognise its own line again.
    pub aliases: Vec<String>,
    pub file_index: Option<i64>,
    pub volume: i32,
    pub mapped_character: Option<String>,
    pub source: Option<String>,
    pub clip: PcmClip,
}

pub struct AudioPlayer {
    pub backend: Option<Box<dyn AudioBackend>>,
    pub sample_rate: u32,
    pub channels: u16,
    pub master_volume: f32,
    pub audio_settings: AudioSettings,
    pub sound_config: SoundConfig,
    pub duck_mode: u8,
    pub diagnostics: Vec<Diagnostic>,
    channels_by_key: BTreeMap<ChannelKey, PlaybackChannel>,
    first_bank_map: BTreeMap<i32, FirstBankDuckEntry>,
    test_clips: HashMap<String, PcmClip>,
    loader: GameAudioLoader,
    pub opened: bool,
    write_failed: bool,
    pump_last_time: Option<f64>,
    wall_clock_origin: Instant,
    pub target_lookahead_ms: f64,
    pub max_catchup_ms: f64,
    pub last_pump_frames: usize,
    pub last_pump_clock_reset: bool,
    pub total_pumped_frames: u64,
    pub last_voice_replay: Option<LastVoiceReplay>,
}

impl AudioPlayer {
    pub fn new(
        backend: Option<Box<dyn AudioBackend>>,
        sample_rate: u32,
        channels: u16,
        master_volume: f32,
    ) -> Result<Self, String> {
        if sample_rate == 0 {
            return Err("sample_rate must be positive".into());
        }
        if channels != 1 && channels != 2 {
            return Err("channels must be 1 or 2".into());
        }
        Ok(Self {
            backend,
            sample_rate,
            channels,
            master_volume: master_volume.clamp(0.0, 1.0),
            audio_settings: AudioSettings::default(),
            sound_config: SoundConfig::default(),
            duck_mode: 2,
            diagnostics: Vec::new(),
            channels_by_key: BTreeMap::new(),
            first_bank_map: BTreeMap::new(),
            test_clips: HashMap::new(),
            loader: GameAudioLoader::new(),
            opened: false,
            write_failed: false,
            pump_last_time: None,
            wall_clock_origin: Instant::now(),
            target_lookahead_ms: AUDIO_LOOKAHEAD_DEFAULT_MS,
            max_catchup_ms: AUDIO_MAX_CATCHUP_MS,
            last_pump_frames: 0,
            last_pump_clock_reset: false,
            total_pumped_frames: 0,
            last_voice_replay: None,
        })
    }

    pub fn with_default_pcm(backend: Box<dyn AudioBackend>) -> Self {
        Self::new(Some(backend), DEFAULT_SAMPLE_RATE, DEFAULT_CHANNELS, 1.0).unwrap()
    }

    fn report(&mut self, level: &str, code: &str, message: impl Into<String>) {
        let message = message.into();
        let diag = if level == "info" {
            info(code, message.clone(), None)
        } else {
            warn(code, message.clone(), None)
        };
        self.diagnostics.push(diag);
    }

    pub fn open(&mut self) -> bool {
        if self.opened {
            return true;
        }
        let Some(backend) = self.backend.as_mut() else {
            self.report(
                "warning",
                "app.audio_backend_unavailable",
                "no audio backend configured; continuing silently",
            );
            return false;
        };
        let ok = backend.open(self.sample_rate, self.channels);
        if !ok {
            let reason = backend
                .error()
                .unwrap_or_else(|| "unknown error".to_string());
            self.report(
                "warning",
                "app.audio_backend_unavailable",
                format!("audio output unavailable ({reason}); continuing with silent playback"),
            );
            return false;
        }
        self.opened = true;
        self.pump_last_time = None;
        self.last_pump_frames = 0;
        self.last_pump_clock_reset = false;
        backend.set_volume(self.master_volume);
        true
    }

    pub fn close(&mut self) {
        if let Some(backend) = self.backend.as_mut() {
            backend.close();
        }
        self.opened = false;
        self.channels_by_key.clear();
        self.first_bank_map.clear();
        self.pump_last_time = None;
        self.last_pump_frames = 0;
    }

    pub fn set_volume(&mut self, volume: f32) -> f32 {
        self.master_volume = volume.clamp(0.0, 1.0);
        if let Some(backend) = self.backend.as_mut() {
            backend.set_volume(self.master_volume);
        }
        self.master_volume
    }

    pub fn set_audio_settings(&mut self, settings: AudioSettings) {
        self.audio_settings = settings;
        self.refresh_playing_channel_volumes();
    }

    /// Apply changed category/character/effect volumes to already-playing
    /// channels immediately, while keeping current ducking active and updating
    /// the normal volume used when ducking is later restored. Future starts
    /// read `self.audio_settings`.
    fn refresh_playing_channel_volumes(&mut self) {
        let character_group_present = self.audio_settings.character_group_present();
        let keys: Vec<ChannelKey> = self.channels_by_key.keys().cloned().collect();
        for key in &keys {
            let Some(channel) = self.channels_by_key.get(key) else {
                continue;
            };
            let stored_name = channel.stored_filename.clone().unwrap_or_default();
            let is_first_bank = matches!(key, ChannelKey::Se(bank, _) if bank == "first");
            let normal = match key {
                ChannelKey::Bgm => self
                    .audio_settings
                    .bgm_volume_for_playback()
                    .map(|v| v.clamp(0, 100))
                    .unwrap_or(0),
                ChannelKey::Voice | ChannelKey::VoiceSlot(_) | ChannelKey::BacklogVoice => {
                    if stored_name.is_empty() {
                        if self.audio_settings.voice_master_available() {
                            self.audio_settings
                                .voice_volume
                                .unwrap_or(100)
                                .clamp(0, 100)
                        } else {
                            0
                        }
                    } else {
                        self.audio_settings
                            .voice_volume_for_filename(&stored_name)
                            .map(|v| v.clamp(0, 100))
                            .unwrap_or(0)
                    }
                }
                ChannelKey::Se(bank, _) => match bank.as_str() {
                    "first" => {
                        if character_group_present {
                            self.audio_settings
                                .first_bank_evaluation(&stored_name)
                                .map(|eval| eval.normal_volume.clamp(0, 100))
                                .unwrap_or(0)
                        } else if stored_name.is_empty() {
                            self.audio_settings.se_volume.unwrap_or(100).clamp(0, 100)
                        } else {
                            self.audio_settings
                                .first_bank_evaluation(&stored_name)
                                .map(|eval| eval.normal_volume.clamp(0, 100))
                                .unwrap_or_else(|| {
                                    self.audio_settings
                                        .se_volume
                                        .unwrap_or(100)
                                        .clamp(0, 100)
                                })
                        }
                    }
                    "second" => self
                        .audio_settings
                        .second_bank_evaluation(&stored_name)
                        .map(|v| v.clamp(0, 100))
                        .unwrap_or(0),
                    "third" => self
                        .audio_settings
                        .third_bank_evaluation(&stored_name, 70)
                        .map(|v| v.clamp(0, 100))
                        .unwrap_or(0),
                    _ => {
                        if self.audio_settings.se_muted == Some(true)
                            || self.audio_settings.se_enabled == Some(false)
                        {
                            0
                        } else {
                            self.audio_settings.se_volume.unwrap_or(100).clamp(0, 100)
                        }
                    }
                },
            };
            if let Some(channel) = self.channels_by_key.get_mut(key) {
                channel.normal_volume = normal;
                if !is_first_bank {
                    channel.volume = normal;
                }
            }
            if let ChannelKey::Se(bank, slot) = key {
                if bank == "first" {
                    if let Some(entry) = self.first_bank_map.get_mut(slot) {
                        entry.normal_volume = normal;
                    }
                }
            }
        }

        // Recompute effective first-bank volumes with the current ducking
        // state. Character loops keep their new normal volume so restoration
        // after the voice ends uses the updated settings.
        let mode = self.duck_mode;
        let voice_playing = self.voice_bank_playing();
        let voice_characters = if character_group_present {
            self.playing_voice_characters()
        } else {
            let filenames = self.playing_voice_filenames();
            filenames
                .iter()
                .filter_map(|name| {
                    self.audio_settings
                        .character_for_filename(name)
                        .map(|character| character.name.clone())
                })
                .collect()
        };
        let first_keys: Vec<(ChannelKey, i32)> = self
            .channels_by_key
            .iter()
            .filter_map(|(key, channel)| match key {
                ChannelKey::Se(bank, _) if bank == "first" => Some((key.clone(), channel.slot)),
                _ => None,
            })
            .collect();
        for (key, slot) in first_keys {
            let Some(channel) = self.channels_by_key.get(&key) else {
                continue;
            };
            let normal = channel.normal_volume.clamp(0, 100);
            let mapped_character = channel.mapped_character.clone().unwrap_or_default();
            let old_duck = channel.duck_volume;
            let matched = !mapped_character.is_empty()
                && voice_characters.iter().any(|c| c == &mapped_character);
            let effective = if !voice_playing {
                normal
            } else if character_group_present {
                Self::duck_target_for(mode, matched, normal)
            } else {
                // Legacy synthetic path without a character tree retains the
                // simpler rule of one alternate volume for matched/ducked loops.
                match mode {
                    0 => {
                        if matched {
                            old_duck
                        } else {
                            normal
                        }
                    }
                    1 => old_duck,
                    2 => {
                        if matched {
                            old_duck
                        } else {
                            normal / 2
                        }
                    }
                    _ => normal,
                }
            };
            let duck_volume = if character_group_present { 0 } else { old_duck };
            if let Some(channel) = self.channels_by_key.get_mut(&key) {
                channel.volume = effective;
                channel.duck_volume = duck_volume;
                channel.normal_volume = normal;
            }
            if let Some(entry) = self.first_bank_map.get_mut(&slot) {
                entry.normal_volume = normal;
                entry.current_volume = effective;
                entry.duck_volume = duck_volume;
                entry.mapped_character = mapped_character;
            }
        }
    }

    pub fn set_duck_mode(&mut self, mode: u8) {
        self.duck_mode = mode;
    }

    pub fn set_lowest_volume(&mut self, db: i32) -> i32 {
        self.sound_config.set_lowest_volume(db)
    }

    pub fn set_device_volume(&mut self, max_value: i32, value: i32) -> i32 {
        self.sound_config.set_device_volume(max_value, value)
    }

    pub fn device_volume(&self, max_value: i32) -> i32 {
        self.sound_config.get_device_volume(max_value)
    }

    pub fn category_volume(&self, category: &str) -> f32 {
        self.audio_settings.gain_for(category)
    }

    /// Whether a slot is currently playing. Looping sounds stay playing
    /// throughout their wrap point until stopped; non-looping sounds stop at
    /// their end; sounds lost by the audio device are not playing.
    pub fn is_playing(&self, key: &ChannelKey) -> bool {
        if self.write_failed {
            return false;
        }
        self.channels_by_key
            .get(key)
            .map(|channel| {
                channel.clip.frames() > 0
                    && !channel.paused
                    && (channel.loop_
                        || channel.position < channel.clip.frames() as f64)
            })
            .unwrap_or(false)
    }

    /// Any one-shot script voice slot is currently playing. Looping sounds and
    /// music never hold back auto mode.
    pub fn voice_bank_playing(&self) -> bool {
        if self.write_failed {
            return false;
        }
        self.channels_by_key
            .iter()
            .filter(|(key, _)| matches!(key, ChannelKey::Voice | ChannelKey::VoiceSlot(_)))
            .any(|(_, channel)| {
                channel.clip.frames() > 0
                    && !channel.paused
                    && !channel.loop_
                    && channel.position < channel.clip.frames() as f64
            })
    }

    /// Whether the voice bank is playing.
    pub fn any_sound_playing(&self) -> bool {
        self.voice_bank_playing()
    }

    /// Third-bank playing predicate.
    pub fn third_bank_playing(&self, slot: i32) -> bool {
        self.is_playing(&ChannelKey::Se("third".into(), slot))
    }

    pub fn active_keys(&self) -> Vec<ChannelKey> {
        self.channels_by_key.keys().cloned().collect()
    }

    pub fn active_key_labels(&self) -> Vec<String> {
        self.channels_by_key.keys().map(ChannelKey::label).collect()
    }

    /// Stop every tracked playback channel (explicit full stop path, e.g.
    /// load/reset). Returns labels of the channels that were stopped.
    pub fn stop_all_tracked_sounds(&mut self) -> Vec<String> {
        let labels = self.active_key_labels();
        self.channels_by_key.clear();
        self.first_bank_map.clear();
        self.clear_backend_queue_now();
        labels
    }

    /// Stop and clear ONLY the voice bank.
    pub fn stop_voice_bank(&mut self) -> Vec<String> {
        let before = self.active_key_labels();
        self.channels_by_key.retain(|key, _| {
            !matches!(key, ChannelKey::Voice | ChannelKey::VoiceSlot(_))
        });
        self.clear_queue_if_silent();
        let stopped: Vec<String> = before
            .into_iter()
            .filter(|label| label == "voice" || label.starts_with("voice:"))
            .collect();
        if !stopped.is_empty() {
            self.apply_voice_ducking();
        }
        stopped
    }

    /// Stop and clear the first, second and third SE banks only (BGM and
    /// voice handles are unaffected).
    pub fn stop_se_banks(&mut self) -> Vec<String> {
        let before = self.active_key_labels();
        self.channels_by_key
            .retain(|key, _| !matches!(key, ChannelKey::Se(_, _)));
        self.first_bank_map.clear();
        self.clear_queue_if_silent();
        before
            .into_iter()
            .filter(|label| label.starts_with("se:"))
            .collect()
    }

    /// Stop and clear one third-bank handle.
    pub fn stop_third_bank(&mut self, slot: i32) -> bool {
        let key = ChannelKey::Se("third".into(), slot);
        let existed = self.channels_by_key.remove(&key).is_some();
        if existed {
            self.clear_queue_if_silent();
        }
        existed
    }

    pub fn channel_paused(&self, key: &ChannelKey) -> bool {
        self.channels_by_key
            .get(key)
            .map(|channel| channel.paused)
            .unwrap_or(false)
    }

    /// Pause a playing channel; resuming continues at the same position.
    pub fn pause_channel(&mut self, key: &ChannelKey) -> bool {
        if !self.is_playing(key) {
            return false;
        }
        if let Some(channel) = self.channels_by_key.get_mut(key) {
            channel.paused = true;
            true
        } else {
            false
        }
    }

    pub fn resume_channel(&mut self, key: &ChannelKey) -> bool {
        if let Some(channel) = self.channels_by_key.get_mut(key) {
            if channel.paused {
                channel.paused = false;
                return true;
            }
        }
        false
    }

    pub fn channel_volume(&self, key: &ChannelKey) -> Option<i32> {
        self.channels_by_key.get(key).map(|channel| channel.volume)
    }

    pub fn channel_slot(&self, key: &ChannelKey) -> Option<i32> {
        self.channels_by_key.get(key).map(|channel| channel.slot)
    }

    pub fn channel_normal_volume(&self, key: &ChannelKey) -> Option<i32> {
        self.channels_by_key
            .get(key)
            .map(|channel| channel.normal_volume)
    }

    pub fn channel_mapped_character(&self, key: &ChannelKey) -> Option<String> {
        self.channels_by_key
            .get(key)
            .and_then(|channel| channel.mapped_character.clone())
    }

    pub fn channel_looped(&self, key: &ChannelKey) -> Option<bool> {
        self.channels_by_key.get(key).map(|channel| channel.loop_)
    }

    pub fn set_channel_volume(&mut self, key: &ChannelKey, volume: i32) -> bool {
        if let Some(channel) = self.channels_by_key.get_mut(key) {
            channel.volume = volume;
            true
        } else {
            false
        }
    }

    pub fn set_pump_limits(&mut self, target_lookahead_ms: f64, max_catchup_ms: f64) {
        if target_lookahead_ms.is_finite() {
            self.target_lookahead_ms =
                target_lookahead_ms.clamp(AUDIO_LOOKAHEAD_MIN_MS, AUDIO_LOOKAHEAD_MAX_MS);
        }
        if max_catchup_ms.is_finite() {
            self.max_catchup_ms =
                max_catchup_ms.clamp(self.target_lookahead_ms, AUDIO_LOOKAHEAD_MAX_MS.max(200.0));
        }
    }

    pub fn reset_pump_clock(&mut self) {
        self.pump_last_time = None;
    }

    pub fn bytes_per_frame(&self) -> usize {
        self.channels as usize * 2
    }

    pub fn target_lookahead_frames(&self) -> usize {
        ((self.sample_rate as f64 * self.target_lookahead_ms / 1000.0).round() as usize).max(1)
    }

    pub fn max_catchup_frames(&self) -> usize {
        ((self.sample_rate as f64 * self.max_catchup_ms / 1000.0).round() as usize).max(1)
    }

    pub fn queued_bytes(&self) -> Option<usize> {
        self.backend
            .as_ref()
            .and_then(|backend| backend.queued_bytes())
    }

    pub fn queued_frames(&self) -> Option<usize> {
        self.queued_bytes()
            .map(|bytes| bytes / self.bytes_per_frame())
    }

    fn clear_backend_queue_now(&mut self) {
        if let Some(backend) = self.backend.as_mut() {
            backend.clear();
        }
        self.pump_last_time = None;
        self.last_pump_frames = 0;
    }

    fn clear_queue_if_silent(&mut self) {
        if self.channels_by_key.is_empty() {
            self.clear_backend_queue_now();
        }
    }

    fn clear_prestart_queue_if_empty(&mut self, replaced: bool) {
        if self.channels_by_key.is_empty() && (replaced || self.queued_bytes().unwrap_or(0) > 0) {
            // Drop any pre-start silence/old tail so a newly started sound is
            // not delayed behind a full lookahead buffer of silence.
            self.clear_backend_queue_now();
        }
    }

    pub fn loader_mut(&mut self) -> &mut GameAudioLoader {
        &mut self.loader
    }

    /// Start a looped BGM in the shared BGM slot 0 from an already-resolved
    /// archive/loose audio reference. Returns false only when the audio cannot
    /// be read/decoded; muted/suppressed BGM still updates the active state
    /// and returns true.
    pub fn play_bgm_resolved(
        &mut self,
        game: &Game,
        resolved: &crate::game::ResolvedFile,
        source: &str,
    ) -> bool {
        let resolved_name = resolved
            .resolved_name
            .clone()
            .or_else(|| resolved.path.as_ref().and_then(|p| p.file_name()).and_then(|s| s.to_str()).map(str::to_string))
            .unwrap_or_else(|| resolved.name.clone());
        let Some(volume) = self.audio_settings.bgm_volume_for_playback() else {
            let had = self.channels_by_key.remove(&ChannelKey::Bgm).is_some();
            if had {
                self.clear_queue_if_silent();
            }
            return true;
        };
        let clip = self.loader.load_resolved(game, resolved, &resolved_name);
        self.drain_loader_diagnostics();
        let Some(clip) = clip else {
            self.report(
                "warning",
                "audio.bgm_playback_failed",
                format!("music gallery BGM playback failed: could not load {resolved_name:?}"),
            );
            return false;
        };
        if clip.frames() == 0 {
            self.report(
                "warning",
                "audio.bgm_playback_failed",
                format!("music gallery BGM playback failed: {resolved_name:?} has no samples"),
            );
            return false;
        }
        let had_bgm = self.channels_by_key.remove(&ChannelKey::Bgm).is_some();
        self.clear_prestart_queue_if_empty(had_bgm);
        self.channels_by_key.insert(
            ChannelKey::Bgm,
            PlaybackChannel {
                clip,
                loop_: true,
                position: 0.0,
                bank: Some("bgm".into()),
                slot: 0,
                file_index: None,
                source: Some(source.to_string()),
                stored_filename: Some(resolved_name),
                mapped_character: None,
                normal_volume: volume,
                duck_volume: 0,
                volume,
                paused: false,
            },
        );
        true
    }

    /// Stop/clear the shared BGM slot (music gallery exit/toggle-off).
    pub fn stop_bgm_channel(&mut self) -> bool {
        let existed = self.channels_by_key.remove(&ChannelKey::Bgm).is_some();
        if existed {
            self.clear_queue_if_silent();
        }
        existed
    }

    pub fn bgm_channel_active(&self) -> bool {
        self.channels_by_key.contains_key(&ChannelKey::Bgm)
    }

    pub fn bgm_source(&self) -> Option<String> {
        self.channels_by_key
            .get(&ChannelKey::Bgm)
            .and_then(|channel| channel.source.clone())
    }

    pub fn bgm_stored_filename(&self) -> Option<String> {
        self.channels_by_key
            .get(&ChannelKey::Bgm)
            .and_then(|channel| channel.stored_filename.clone())
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.diagnostics
    }

    pub fn put_index_clip(&mut self, index: i64, clip: PcmClip) {
        self.test_clips.insert(format!("index:{index}"), clip);
    }

    pub fn put_voice_clip(&mut self, name: &str, clip: PcmClip) {
        self.test_clips.insert(format!("voice:{name}"), clip);
    }

    fn slot_for_event(data: &serde_json::Map<String, serde_json::Value>) -> i32 {
        let to_i = |v: Option<&serde_json::Value>| v.and_then(|v| v.as_i64());
        to_i(data.get("slot"))
            .or_else(|| to_i(data.get("local_slot")))
            .or_else(|| to_i(data.get("channel")))
            .unwrap_or(-1) as i32
    }

    fn event_filename(data: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
        ["resolved_name", "name", "file"]
            .iter()
            .find_map(|key| data.get(*key).and_then(|v| v.as_str()))
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
    }

    fn bgm_request_matches_active(
        &self,
        file_index: Option<i64>,
        source: Option<&str>,
        filename: Option<&str>,
    ) -> bool {
        let Some(channel) = self.channels_by_key.get(&ChannelKey::Bgm) else {
            return false;
        };
        if let (Some(stored), Some(requested)) =
            (channel.stored_filename.as_deref(), filename)
        {
            if stored == requested {
                return true;
            }
        }
        if file_index.is_none() && channel.file_index.is_none() && filename.is_some() {
            // Screen tracks have no index: a different name is a different track.
            return false;
        }
        if channel.file_index.is_some() || file_index.is_some() {
            // Same Files index while active is a no-op; the same resolved
            // filename under another index is also treated as the same track.
            channel.file_index == file_index
        } else {
            channel.source.as_deref() == source
        }
    }

    fn playing_voice_filenames(&self) -> Vec<String> {
        self.channels_by_key
            .iter()
            .filter(|(key, _)| {
                matches!(
                    key,
                    ChannelKey::Voice | ChannelKey::VoiceSlot(_) | ChannelKey::BacklogVoice
                )
            })
            .filter(|(_, channel)| {
                !channel.paused
                    && !channel.loop_
                    && channel.clip.frames() > 0
                    && channel.position < channel.clip.frames() as f64
            })
            .filter_map(|(_, channel)| channel.stored_filename.clone())
            .collect()
    }

    fn playing_voice_characters(&self) -> Vec<String> {
        self.channels_by_key
            .iter()
            .filter(|(key, _)| matches!(key, ChannelKey::Voice | ChannelKey::VoiceSlot(_)))
            .filter(|(_, channel)| {
                !channel.paused
                    && !channel.loop_
                    && channel.clip.frames() > 0
                    && channel.position < channel.clip.frames() as f64
            })
            .filter_map(|(_, channel)| {
                channel.mapped_character.clone().or_else(|| {
                    channel.stored_filename.as_deref().and_then(|name| {
                        self.audio_settings
                            .character_for_filename(name)
                            .map(|character| character.name.clone())
                    })
                })
            })
            .collect()
    }

    fn duck_target_for(mode: u8, matched: bool, normal_volume: i32) -> i32 {
        let normal = normal_volume.clamp(0, 100);
        match mode {
            0 => {
                if matched {
                    0
                } else {
                    normal
                }
            }
            1 => 0,
            2 => {
                if matched {
                    0
                } else {
                    normal / 2
                }
            }
            _ => normal,
        }
    }

    /// Apply the character-loop ducking table: lower character loops while a
    /// matching voice plays, then restore them. When no params character
    /// configuration exists at all, retain the legacy compatibility behavior.
    pub fn apply_voice_ducking(&mut self) -> Vec<i32> {
        if !self.audio_settings.character_group_present() {
            return self.apply_voice_ducking_legacy();
        }
        let voice_playing = self.voice_bank_playing();
        let voice_characters = self.playing_voice_characters();
        let mode = self.duck_mode;
        let keys: Vec<ChannelKey> = self
            .channels_by_key
            .keys()
            .filter(|key| matches!(key, ChannelKey::Se(bank, _) if bank == "first"))
            .cloned()
            .collect();
        let mut changed_slots = Vec::new();
        for key in keys {
            let Some(channel) = self.channels_by_key.get(&key) else {
                continue;
            };
            let slot = channel.slot;
            let normal = channel.normal_volume.clamp(0, 100);
            let mapped_character = channel.mapped_character.clone().unwrap_or_default();
            let matched = !mapped_character.is_empty()
                && voice_characters.iter().any(|v| v == &mapped_character);
            let target = if voice_playing {
                Self::duck_target_for(mode, matched, normal)
            } else {
                normal
            };
            if channel.volume != target {
                if let Some(channel) = self.channels_by_key.get_mut(&key) {
                    channel.volume = target;
                    channel.duck_volume = 0;
                    channel.normal_volume = normal;
                }
                if let Some(entry) = self.first_bank_map.get_mut(&slot) {
                    entry.current_volume = target;
                    entry.normal_volume = normal;
                    entry.duck_volume = 0;
                    entry.mapped_character = mapped_character;
                    entry.playing = true;
                }
                changed_slots.push(slot);
            }
        }
        changed_slots
    }

    fn apply_voice_ducking_legacy(&mut self) -> Vec<i32> {
        let voice_playing = self.voice_bank_playing();
        let filenames = self.playing_voice_filenames();
        let voice_characters: Vec<String> = filenames
            .iter()
            .filter_map(|name| {
                self.audio_settings
                    .character_for_filename(name)
                    .map(|character| character.name.clone())
            })
            .collect();
        let mode = self.duck_mode;
        let slots: Vec<i32> = self.first_bank_map.keys().copied().collect();
        let mut changed_slots = Vec::new();
        for slot in slots {
            let key = ChannelKey::Se("first".into(), slot);
            let playing = self
                .channels_by_key
                .get(&key)
                .map(|channel| {
                    !channel.paused
                        && !channel.loop_
                        && channel.clip.frames() > 0
                        && channel.position < channel.clip.frames() as f64
                })
                .unwrap_or(false);
            let Some(current) = self.first_bank_map.get(&slot).cloned() else {
                continue;
            };
            let mut entries = vec![FirstBankDuckEntry {
                global_slot: current.global_slot,
                mapped_character: current.mapped_character.clone(),
                duck_volume: current.duck_volume,
                normal_volume: current.normal_volume,
                current_volume: current.current_volume,
                playing,
            }];
            let changed = if voice_playing {
                let mut changed =
                    apply_ducking_after_voice_start(&mut entries, mode, true, &voice_characters);
                changed.extend(restore_ducking_after_voice(
                    &mut entries,
                    mode,
                    true,
                    &voice_characters,
                ));
                changed
            } else {
                restore_ducking_after_voice(&mut entries, mode, false, &voice_characters)
            };
            if !changed.is_empty() {
                let updated = entries.remove(0);
                if let Some(channel) = self.channels_by_key.get_mut(&key) {
                    channel.volume = updated.current_volume;
                }
                if let Some(map_entry) = self.first_bank_map.get_mut(&slot) {
                    *map_entry = updated;
                }
                changed_slots.extend(changed);
            }
        }
        changed_slots
    }

    fn drain_loader_diagnostics(&mut self) {
        let loader_diags = std::mem::take(&mut self.loader.diagnostics);
        self.diagnostics.extend(loader_diags);
    }

    fn load_index(&mut self, game: Option<&Game>, file_index: Option<i64>) -> Option<PcmClip> {
        let index = file_index?;
        let cache_key = format!("index:{index}");
        if let Some(clip) = self.test_clips.get(&cache_key) {
            return Some(clip.clone());
        }
        let game = game?;
        let clip = self.loader.load_index(game, index);
        self.drain_loader_diagnostics();
        clip
    }

    fn load_voice(
        &mut self,
        game: Option<&Game>,
        name: &str,
        file_index: Option<i64>,
    ) -> Option<PcmClip> {
        if let Some(index) = file_index {
            if let Some(clip) = self.load_index(game, Some(index)) {
                return Some(clip);
            }
        }
        let cache_key = format!("voice:{name}");
        if let Some(clip) = self.test_clips.get(&cache_key) {
            return Some(clip.clone());
        }
        let game = game?;
        let clip = self.loader.load_voice(game, name, file_index);
        self.drain_loader_diagnostics();
        clip
    }

    fn load_named_sound(&mut self, game: Option<&Game>, name: &str) -> Option<PcmClip> {
        let cache_key = format!("sound:{name}");
        if let Some(clip) = self.test_clips.get(&cache_key) {
            return Some(clip.clone());
        }
        let game = game?;
        let resolved = game.resolve_sound_name(name, None);
        if !matches!(resolved.kind.as_str(), "archive" | "loose") {
            return None;
        }
        let clip = self.loader.load_resolved(game, &resolved, name);
        self.drain_loader_diagnostics();
        clip
    }

    pub fn handle_event(&mut self, event: &Event, game: Option<&Game>) {
        if event.kind == "audio" {
            self.handle_audio_event(&event.data, game);
        } else if event.kind == "voice" {
            self.handle_voice_event(&event.data, game);
        }
    }

    pub fn handle_audio_event(
        &mut self,
        data: &serde_json::Map<String, serde_json::Value>,
        game: Option<&Game>,
    ) {
        let command = data.get("command").and_then(|v| v.as_str()).unwrap_or("");
        let action = data.get("action").and_then(|v| v.as_str()).unwrap_or("");
        if command == "bgm" {
            if action == "stop" {
                self.channels_by_key.remove(&ChannelKey::Bgm);
                self.clear_queue_if_silent();
                return;
            }
            if action == "play" {
                let file_index = data.get("file_index").and_then(|v| v.as_i64());
                let source = data
                    .get("source")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string());
                let filename = Self::event_filename(data);
                let evaluated = data
                    .get("volume")
                    .and_then(|v| v.as_i64())
                    .map(|v| v as i32)
                    .or_else(|| self.audio_settings.bgm_volume_for_playback());
                let Some(volume) = evaluated else {
                    return;
                };
                if self.bgm_request_matches_active(
                    file_index,
                    source.as_deref(),
                    filename.as_deref(),
                ) {
                    // Same sound name in the music slot: continue without
                    // restarting or touching the queue/position.
                    return;
                }
                let clip = match (file_index, game, filename.as_deref()) {
                    // A screen's track is known by its name only.
                    (None, Some(game), Some(name)) => {
                        let (_, asset) = crate::music::resolve_track_reference(
                            game,
                            name,
                            &mut Vec::new(),
                            "bgm",
                        );
                        asset.and_then(|asset| {
                            let resolved = asset.to_resolved_file("gallery");
                            self.loader.load_resolved(game, &resolved, name)
                        })
                    }
                    _ => self.load_index(game, file_index),
                };
                self.drain_loader_diagnostics();
                let Some(clip) = clip.filter(|clip| clip.frames() > 0) else {
                    self.report(
                        "warning",
                        "audio.bgm_playback_failed",
                        format!(
                            "music playback failed: could not open {:?}",
                            filename.as_deref().unwrap_or("<unknown>")
                        ),
                    );
                    return;
                };
                let had_bgm = self.channels_by_key.remove(&ChannelKey::Bgm).is_some();
                self.clear_prestart_queue_if_empty(had_bgm);
                self.channels_by_key.insert(
                    ChannelKey::Bgm,
                    PlaybackChannel {
                        clip,
                        loop_: true,
                        position: 0.0,
                        bank: Some("bgm".into()),
                        slot: 0,
                        file_index,
                        source,
                        stored_filename: filename,
                        mapped_character: None,
                        normal_volume: volume,
                        duck_volume: 0,
                        volume,
                        paused: false,
                    },
                );
                return;
            }
            return;
        }
        if command == "voice" {
            if action == "stop" || action == "stop_all" || action == "clear" {
                self.stop_voice_bank();
                return;
            }
            if action == "play" {
                self.handle_voice_event(data, game);
            }
            return;
        }
        if command == "se" {
            let bank = data
                .get("bank")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            if action == "stop_all" || bank == "all" {
                self.stop_se_banks();
                return;
            }
            if action == "suppressed"
                || action == "skipped"
                || action == "noop"
                || action == "error"
                || action == "failed"
            {
                return;
            }
            if action != "play" && action != "stop" {
                return;
            }
            let slot = Self::slot_for_event(data);
            let key = ChannelKey::Se(bank.clone(), slot);
            if action == "stop" {
                self.channels_by_key.remove(&key);
                if bank == "first" {
                    self.first_bank_map.remove(&slot);
                }
                self.clear_queue_if_silent();
                return;
            }
            let name = Self::event_filename(data).unwrap_or_default();
            if matches!(bank.as_str(), "first" | "second") && !name.is_empty() {
                if let Some(existing) = self.channels_by_key.get(&key) {
                    if existing.stored_filename.as_deref() == Some(name.as_str()) {
                        // Identical stored slot filename: no restart, preserve
                        // position and remembered name.
                        return;
                    }
                }
            }
            let file_index = data.get("file_index").and_then(|v| v.as_i64());
            let source = data
                .get("source")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let event_volume = data
                .get("volume")
                .and_then(|v| v.as_i64())
                .map(|v| v as i32);
            let event_character = data
                .get("mapped_character")
                .and_then(|v| v.as_str())
                .filter(|s| !s.is_empty())
                .map(|s| s.to_string());
            let mut normal_volume = event_volume.unwrap_or(100);
            let mut mapped_character = event_character;
            let mut initial_duck = 0i32;
            if event_volume.is_none() {
                match bank.as_str() {
                    "first" => {
                        let Some(eval) = self.audio_settings.first_bank_evaluation(&name) else {
                            return;
                        };
                        normal_volume = eval.volume;
                        initial_duck = eval.duck_volume;
                        if mapped_character.is_none() && !eval.mapped_character.is_empty() {
                            mapped_character = Some(eval.mapped_character);
                        }
                    }
                    "second" => {
                        let Some(volume) = self.audio_settings.second_bank_evaluation(&name) else {
                            return;
                        };
                        normal_volume = volume;
                    }
                    "third" => {
                        let Some(volume) =
                            self.audio_settings.third_bank_evaluation(&name, 70)
                        else {
                            return;
                        };
                        normal_volume = volume;
                    }
                    _ => {
                        normal_volume = self.audio_settings.se_volume.unwrap_or(100);
                    }
                }
            }
            normal_volume = normal_volume.clamp(0, 100);
            let mut play_volume = normal_volume;
            if bank == "first" {
                if self.audio_settings.character_group_present() {
                    // Apply the ducking table at once to a character loop
                    // started while a voice is playing.
                    let active_voice = self.voice_bank_playing();
                    let speakers = self.playing_voice_characters();
                    let matched = mapped_character
                        .as_deref()
                        .filter(|c| !c.is_empty())
                        .is_some_and(|c| speakers.iter().any(|v| v == c));
                    if active_voice {
                        play_volume =
                            Self::duck_target_for(self.duck_mode, matched, normal_volume);
                    }
                    initial_duck = 0;
                } else {
                    // Legacy synthetic path: reuse an existing slot's
                    // alternate volume while a voice is active.
                    let active_voice = self.voice_bank_playing();
                    let existing_duck = self
                        .first_bank_map
                        .get(&slot)
                        .map(|entry| entry.duck_volume);
                    if active_voice {
                        if let Some(duck) = existing_duck {
                            play_volume = duck;
                            initial_duck = duck;
                        }
                    } else if let Some(duck) = existing_duck {
                        initial_duck = duck;
                    }
                }
            }
            let loop_ = matches!(bank.as_str(), "first" | "second");
            // A screen may name the archive entry itself.
            let entry = data
                .get("archive_index")
                .and_then(|v| v.as_u64())
                .zip(data.get("entry_index").and_then(|v| v.as_u64()));
            let clip = match (file_index, name.is_empty()) {
                (None, false) if entry.is_some() => entry.zip(game).and_then(|((a, e), game)| {
                    let asset = crate::screen_assets::AssetRef::Archive {
                        archive_index: a as usize,
                        entry_index: e as usize,
                        entry_name: name.clone(),
                    };
                    self.loader
                        .load_resolved(game, &asset.to_resolved_file("page_screen"), &name)
                }),
                (None, false) => self.load_named_sound(game, &name),
                _ => self.load_index(game, file_index),
            };
            let Some(clip) = clip.filter(|clip| clip.frames() > 0) else {
                // Failed open: leave the slot, its volume/loop/name untouched.
                self.report(
                    "warning",
                    "audio.se_playback_failed",
                    format!(
                        "SE playback failed: could not open {name:?} (bank {bank}, slot {slot})"
                    ),
                );
                return;
            };
            let had_key = self.channels_by_key.remove(&key).is_some();
            self.clear_prestart_queue_if_empty(had_key);
            self.channels_by_key.insert(
                key,
                PlaybackChannel {
                    clip,
                    loop_,
                    position: 0.0,
                    bank: Some(bank.clone()),
                    slot,
                    file_index,
                    source,
                    stored_filename: if name.is_empty() {
                        None
                    } else {
                        Some(name)
                    },
                    mapped_character: mapped_character.clone(),
                    normal_volume,
                    duck_volume: initial_duck,
                    volume: play_volume,
                    paused: false,
                },
            );
            if bank == "first" {
                self.first_bank_map.insert(
                    slot,
                    FirstBankDuckEntry {
                        global_slot: slot,
                        mapped_character: mapped_character.unwrap_or_default(),
                        duck_volume: initial_duck,
                        normal_volume,
                        current_volume: play_volume,
                        playing: true,
                    },
                );
            }
            return;
        }
    }

    pub fn handle_voice_event(
        &mut self,
        data: &serde_json::Map<String, serde_json::Value>,
        game: Option<&Game>,
    ) {
        let action = data.get("action").and_then(|v| v.as_str()).unwrap_or("play");
        if action == "stop" || action == "stop_all" || action == "clear" {
            self.stop_voice_bank();
            return;
        }
        if action == "suppressed" || action == "error" || action == "error_path" {
            return;
        }
        let name = data
            .get("resolved_name")
            .or_else(|| data.get("file"))
            .or_else(|| data.get("name"))
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string();
        let mut aliases: Vec<String> = Vec::new();
        for key in ["resolved_name", "file", "name"] {
            if let Some(alias) = data
                .get(key)
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|alias| !alias.is_empty())
            {
                if !aliases.iter().any(|existing| existing == alias) {
                    aliases.push(alias.to_string());
                }
            }
        }
        if !name.is_empty() && !aliases.iter().any(|existing| existing == &name) {
            aliases.push(name.clone());
        }
        let file_index = data.get("file_index").and_then(|v| v.as_i64());
        let clip = self.load_voice(game, &name, file_index);
        let Some(clip) = clip.filter(|clip| clip.frames() > 0) else {
            self.report(
                "warning",
                "audio.voice_playback_failed",
                format!("voice playback failed: could not load voice audio {name:?}"),
            );
            return;
        };
        let slot = data
            .get("slot")
            .and_then(|v| v.as_i64())
            .unwrap_or(0) as i32;
        let key = ChannelKey::voice(slot);
        if slot == 0 {
            let had_voice = self.stop_voice_bank();
            if had_voice.is_empty() && self.channels_by_key.is_empty() {
                self.clear_prestart_queue_if_empty(true);
            }
        } else if let Some(existing) = self.channels_by_key.remove(&key) {
            if existing.bank.as_deref() == Some("voice") && self.channels_by_key.is_empty() {
                self.clear_prestart_queue_if_empty(true);
            }
        }
        let volume = data
            .get("volume")
            .and_then(|v| v.as_i64())
            .map(|v| v as i32)
            .or_else(|| self.audio_settings.voice_volume_for_filename(&name))
            .unwrap_or(100)
            .clamp(0, 100);
        let mapped_character = data
            .get("mapped_character")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .or_else(|| {
                self.audio_settings
                    .character_for_filename(&name)
                    .map(|character| character.name.clone())
            });
        let source = data
            .get("source")
            .and_then(|v| v.as_str())
            .map(|s| s.to_string());
        self.last_voice_replay = Some(LastVoiceReplay {
            name: name.clone(),
            aliases,
            file_index,
            volume,
            mapped_character: mapped_character.clone(),
            source: source.clone(),
            clip: clip.clone(),
        });
        self.channels_by_key.insert(
            key,
            PlaybackChannel {
                clip,
                loop_: false,
                position: 0.0,
                bank: Some("voice".into()),
                slot,
                file_index,
                source,
                stored_filename: if name.is_empty() { None } else { Some(name) },
                mapped_character,
                normal_volume: volume,
                duck_volume: 0,
                volume,
                paused: false,
            },
        );
        self.apply_voice_ducking();
    }

    pub fn clear_last_voice_replay(&mut self) {
        self.last_voice_replay = None;
    }

    pub fn last_voice_replay_name(&self) -> Option<&str> {
        self.last_voice_replay
            .as_ref()
            .map(|voice| voice.name.as_str())
    }

    /// Whether the last loaded voice clip corresponds to any of the current
    /// line's logical voice references. Matches both the resolved entry name
    /// and the original event aliases (including colon-form `tag:\name.ext`
    /// and `name.tag` message voice references).
    pub fn last_voice_replay_matches_names(&self, names: &[String]) -> bool {
        let Some(last) = self.last_voice_replay.as_ref() else {
            return false;
        };
        names.iter().any(|name| {
            let normalized = name.replace('\\', "/");
            let matches_one = |candidate: &str| {
                candidate == name || candidate.replace('\\', "/") == normalized
            };
            matches_one(&last.name) || last.aliases.iter().any(|alias| matches_one(alias))
        })
    }

    /// Restart the last/current voice clip from timestamp 0 on the voice
    /// channel. Returns the replayed voice filename or a clear error when no
    /// voice clip has been loaded or is empty.
    pub fn replay_last_voice(
        &mut self,
        game: Option<&Game>,
    ) -> std::result::Result<String, String> {
        let Some(last) = self.last_voice_replay.clone() else {
            return Err("no voice clip is available to replay".into());
        };
        let clip = if last.clip.frames() > 0 {
            last.clip
        } else if let Some(loaded) = self.load_voice(game, &last.name, last.file_index) {
            loaded
        } else {
            return Err(format!("last voice audio {:?} is unavailable", last.name));
        };
        if clip.frames() == 0 {
            return Err(format!("last voice audio {:?} has no samples", last.name));
        }
        let current_volume = self
            .audio_settings
            .voice_volume_for_filename(&last.name)
            .map(|v| v.clamp(0, 100))
            .unwrap_or(last.volume.clamp(0, 100));
        let had_voice = self.stop_voice_bank();
        if had_voice.is_empty() && self.channels_by_key.is_empty() {
            self.clear_prestart_queue_if_empty(true);
        }
        self.channels_by_key.insert(
            ChannelKey::Voice,
            PlaybackChannel {
                clip,
                loop_: false,
                position: 0.0,
                bank: Some("voice".into()),
                slot: 0,
                file_index: last.file_index,
                source: last.source,
                stored_filename: if last.name.is_empty() {
                    None
                } else {
                    Some(last.name.clone())
                },
                mapped_character: last.mapped_character,
                normal_volume: current_volume,
                duck_volume: 0,
                volume: current_volume,
                paused: false,
            },
        );
        self.apply_voice_ducking();
        Ok(last.name)
    }

    /// Play a backlog row voice on the dedicated `BacklogVoice` channel.
    /// Starting a new backlog replay stops only the previous backlog replay;
    /// BGM and the script voice bank are left untouched.
    pub fn play_backlog_voice(
        &mut self,
        game: Option<&Game>,
        name: &str,
    ) -> std::result::Result<String, String> {
        let name = name.trim();
        if name.is_empty() {
            return Err("backlog voice entry is empty".into());
        }
        self.stop_backlog_voice();
        let clip = self
            .load_voice(game, name, None)
            .ok_or_else(|| format!("backlog voice audio {name:?} is unavailable"))?;
        if clip.frames() == 0 {
            return Err(format!("backlog voice audio {name:?} has no samples"));
        }
        let volume = self
            .audio_settings
            .voice_volume_for_filename(name)
            .unwrap_or(100);
        let mapped_character = self
            .audio_settings
            .character_for_filename(name)
            .map(|character| character.name.clone());
        self.channels_by_key.insert(
            ChannelKey::BacklogVoice,
            PlaybackChannel {
                clip,
                loop_: false,
                position: 0.0,
                bank: Some("backlog_voice".into()),
                slot: 0,
                file_index: None,
                source: None,
                stored_filename: Some(name.to_string()),
                mapped_character,
                normal_volume: volume,
                duck_volume: 0,
                volume,
                paused: false,
            },
        );
        Ok(name.to_string())
    }

    /// Stop only the active backlog replay voice, if any.
    pub fn stop_backlog_voice(&mut self) -> bool {
        let existed = self.channels_by_key.remove(&ChannelKey::BacklogVoice).is_some();
        if existed && self.channels_by_key.is_empty() {
            self.clear_prestart_queue_if_empty(true);
        }
        existed
    }

    pub fn backlog_voice_playing(&self) -> bool {
        self.channels_by_key
            .get(&ChannelKey::BacklogVoice)
            .map(|channel| !channel.paused && channel.clip.frames() > 0)
            .unwrap_or(false)
    }

    pub fn voice_channel_position(&self) -> Option<f64> {
        self.channels_by_key
            .iter()
            .find(|(key, _)| {
                matches!(
                    key,
                    ChannelKey::Voice | ChannelKey::VoiceSlot(_) | ChannelKey::BacklogVoice
                )
            })
            .map(|(_, channel)| channel.position)
    }

    /// Mix `frames` output frames into interleaved S16 little-endian PCM.
    pub fn mix(&mut self, frames: usize, volume: f32) -> Vec<u8> {
        if frames == 0 {
            return Vec::new();
        }
        let out_channels = self.channels as usize;
        let mut acc = vec![0.0f64; frames * out_channels];
        let mut finished: Vec<ChannelKey> = Vec::new();
        let keys: Vec<ChannelKey> = self.channels_by_key.keys().cloned().collect();
        let config = self.sound_config.clone();
        for key in keys {
            let Some(channel) = self.channels_by_key.get_mut(&key) else {
                continue;
            };
            if channel.paused {
                continue;
            }
            let category_gain = config.value_to_gain(100, channel.volume) as f64;
            let clip_frames = channel.clip.frames() as i64;
            if clip_frames <= 0 {
                finished.push(key);
                continue;
            }
            let clip_channels = channel.clip.channels as usize;
            let clip_rate = channel.clip.sample_rate as f64;
            let step = clip_rate / self.sample_rate as f64;
            let samples = &channel.clip.samples;
            let mut pos = channel.position;
            let loop_ = channel.loop_;
            let mut done = false;
            for out_frame in 0..frames {
                if pos >= clip_frames as f64 {
                    if loop_ {
                        pos %= clip_frames as f64;
                    } else {
                        done = true;
                        break;
                    }
                }
                let idx = pos.floor() as i64;
                let frac = pos - idx as f64;
                let (idx_norm, next_idx) = if loop_ {
                    let wrapped = idx.rem_euclid(clip_frames);
                    (wrapped, (wrapped + 1) % clip_frames)
                } else {
                    let idx = idx.clamp(0, clip_frames - 1);
                    (idx, (idx + 1).min(clip_frames - 1))
                };
                let (left, right) = if clip_channels == 1 {
                    let s0 = samples[idx_norm as usize] as f64;
                    let s1 = samples[next_idx as usize] as f64;
                    let value = (s0 + (s1 - s0) * frac) * category_gain;
                    (value, value)
                } else {
                    let base = (idx_norm as usize) * 2;
                    let next_base = (next_idx as usize) * 2;
                    let l0 = samples[base] as f64;
                    let l1 = samples[next_base] as f64;
                    let r0 = samples[base + 1] as f64;
                    let r1 = samples[next_base + 1] as f64;
                    (
                        (l0 + (l1 - l0) * frac) * category_gain,
                        (r0 + (r1 - r0) * frac) * category_gain,
                    )
                };
                let offset = out_frame * out_channels;
                if out_channels == 1 {
                    acc[offset] += (left + right) * 0.5;
                } else {
                    acc[offset] += left;
                    acc[offset + 1] += right;
                }
                pos += step;
                if !loop_ && pos >= clip_frames as f64 {
                    done = true;
                    break;
                }
            }
            channel.position = pos;
            if loop_ && channel.position >= clip_frames as f64 {
                channel.position %= clip_frames as f64;
            }
            if done {
                finished.push(key);
            }
        }
        let finished_voice = finished.iter().any(|key| {
            matches!(key, ChannelKey::Voice | ChannelKey::VoiceSlot(_))
        });
        for key in finished {
            self.channels_by_key.remove(&key);
        }
        if finished_voice {
            self.apply_voice_ducking();
        }
        let gain = (volume.max(0.0) as f64) * (self.sound_config.primary_gain() as f64);
        let mut output = Vec::with_capacity(acc.len() * 2);
        for value in acc {
            let sample = (value * gain).round_ties_even();
            let sample = sample.clamp(-32768.0, 32767.0) as i16;
            output.extend_from_slice(&sample.to_le_bytes());
        }
        output
    }

    fn write_frames(&mut self, frames: usize) -> Vec<u8> {
        if frames == 0 {
            return Vec::new();
        }
        let pcm = self.mix(frames, 1.0);
        if self.write_failed {
            return pcm;
        }
        let ok = match self.backend.as_mut() {
            Some(backend) => backend.write(&pcm),
            None => false,
        };
        if !ok {
            self.write_failed = true;
            let reason = self
                .backend
                .as_ref()
                .and_then(|b| b.error())
                .unwrap_or_else(|| "unknown error".to_string());
            self.report(
                "warning",
                "app.audio_output_failed",
                format!("audio output write failed ({reason}); continuing silently"),
            );
        }
        pcm
    }

    /// Queue-aware/time-paced audio pump. With a backend queue query (SDL3 /
    /// fake) it tops the stream up to the target lookahead; without one it
    /// primes the lookahead once and then produces frames for real elapsed
    /// monotonic time. Stalled intervals are clamped and reset the pump clock
    /// to avoid giant bursts/pitch distortion.
    pub fn pump_audio(&mut self, now_seconds: f64) -> Vec<u8> {
        if !self.opened {
            return Vec::new();
        }
        let now = if now_seconds.is_finite() {
            now_seconds
        } else {
            0.0
        };
        let previous = self.pump_last_time.replace(now);
        let first_pump = previous.is_none();
        let mut clock_reset = false;
        let elapsed = match previous {
            Some(previous) if now >= previous => now - previous,
            Some(_) => {
                clock_reset = true;
                0.0
            }
            None => 0.0,
        };
        let max_catchup_seconds = self.max_catchup_ms / 1000.0;
        if elapsed > max_catchup_seconds {
            clock_reset = true;
        }
        let clamped_elapsed = elapsed.min(max_catchup_seconds);
        let target_frames = self.target_lookahead_frames();
        let max_catchup_frames = self.max_catchup_frames();
        let bytes_per_frame = self.bytes_per_frame();
        let mut frames = match self.backend.as_ref().and_then(|b| b.queued_bytes()) {
            Some(queued_bytes) => {
                let queued_frames = queued_bytes / bytes_per_frame;
                target_frames.saturating_sub(queued_frames)
            }
            None => {
                if first_pump {
                    target_frames
                } else {
                    (clamped_elapsed * self.sample_rate as f64).round() as usize
                }
            }
        };
        if frames > max_catchup_frames {
            frames = max_catchup_frames;
            clock_reset = true;
        }
        self.last_pump_frames = frames;
        self.last_pump_clock_reset = clock_reset;
        if frames == 0 {
            return Vec::new();
        }
        self.total_pumped_frames = self.total_pumped_frames.saturating_add(frames as u64);
        self.write_frames(frames)
    }

    pub fn pump_audio_wallclock(&mut self) -> Vec<u8> {
        let now = self.wall_clock_origin.elapsed().as_secs_f64();
        self.pump_audio(now)
    }

    /// Direct fixed-frame mixing/push for deterministic callers/tests; `None`
    /// uses real monotonic wall-clock pacing with backend lookahead top-up.
    pub fn update(&mut self, frames: Option<usize>) -> Vec<u8> {
        if !self.opened {
            return Vec::new();
        }
        match frames {
            Some(frames) => self.write_frames(frames),
            None => self.pump_audio_wallclock(),
        }
    }
}
