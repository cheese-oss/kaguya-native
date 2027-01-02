//! Headless script VM implementing the Kaguya runtime semantics.

use std::collections::{BTreeMap, BTreeSet};

use crate::anim::LayerAnimations;
use crate::effects::{CyclicMotion, DEFAULT_EFFECT_SPEED, EffectSettings, step_for_speed};
use serde_json::{Map, Value, json};

use crate::binary::{Diagnostic, KaguyaError, Result};
use crate::game::Game;
use crate::picture_choice;
use crate::scr::{Instruction, LayerRecord, Script};
use crate::variables::{ScriptVariable, VariableStore, to_i32};

#[derive(Debug, Clone)]
pub struct Event {
    pub kind: String,
    pub tick: i64,
    pub time: f64,
    pub script_index: Option<i32>,
    pub pc: Option<usize>,
    pub data: Map<String, Value>,
}

impl Event {
    pub fn to_json(&self) -> Value {
        json!({
            "kind": self.kind,
            "tick": self.tick,
            "time": self.time,
            "script_index": self.script_index,
            "pc": self.pc,
            "data": Value::Object(self.data.clone()),
        })
    }
}

#[derive(Debug, Clone, Default)]
pub struct StepResult {
    pub status: i32,
    pub wait_frames: i32,
    pub wait_state: i32,
    pub menu: Option<Value>,
    pub text: Option<Value>,
    pub program_id: Option<i32>,
    pub error: Option<String>,
    pub error_code: Option<String>,
    /// Set when the step ended the scene at a known instruction.
    pub scene_end: Option<SceneEnd>,
}

/// Which instruction ended a scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SceneEnd {
    /// 0x16 during a replay.
    Replay,
    /// The script end, 0x04.
    Script,
}

#[derive(Debug, Clone)]
pub struct CallFrame {
    pub script: Script,
    pub script_index: Option<i32>,
    pub script_name: Option<String>,
    pub return_pc: usize,
    pub script_path: Option<String>,
}

/// The scene words of a text or choice instruction.
struct SceneFields {
    layer_index: i64,
    bgm_file: i64,
    first_bank: Vec<i64>,
    second_bank: Vec<i64>,
    /// Word position of the first loop word, for events.
    first_word_base: i64,
}

#[derive(Debug, Clone)]
pub struct AudioState {
    pub bgm: Option<Value>,
    /// The current music when it did not start because music is muted.
    pub muted_bgm: Option<Value>,
    pub se_first_bank: BTreeMap<i32, Value>,
    pub se_second_bank: BTreeMap<i32, Value>,
    pub se_third_bank: BTreeMap<i32, Value>,
    pub voice_bank: BTreeMap<i32, Value>,
    pub first_bank_map: BTreeMap<i32, Value>,
    pub text_slots: BTreeMap<String, Value>,
    pub script_voices: Vec<Value>,
    pub voice: Option<Value>,
}

impl Default for AudioState {
    fn default() -> Self {
        Self {
            bgm: None,
            muted_bgm: None,
            se_first_bank: BTreeMap::new(),
            se_second_bank: BTreeMap::new(),
            se_third_bank: BTreeMap::new(),
            voice_bank: BTreeMap::new(),
            first_bank_map: BTreeMap::new(),
            text_slots: BTreeMap::new(),
            script_voices: Vec::new(),
            voice: None,
        }
    }
}

impl AudioState {
    pub fn to_json(&self) -> Value {
        let first: Map<String, Value> = self
            .se_first_bank
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let second: Map<String, Value> = self
            .se_second_bank
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let third: Map<String, Value> = self
            .se_third_bank
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let voice_bank: Map<String, Value> = self
            .voice_bank
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let first_bank_map: Map<String, Value> = self
            .first_bank_map
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect();
        let slots: Map<String, Value> = self
            .text_slots
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut state = json!({
            "bgm": self.bgm,
            "se_first_bank": Value::Object(first.clone()),
            "se_second_bank": Value::Object(second),
            "se_third_bank": Value::Object(third),
            "se_channels": Value::Object(first),
            "voice_bank": Value::Object(voice_bank),
            "first_bank_map": Value::Object(first_bank_map),
            "text_slots": Value::Object(slots),
            "script_voices": self.script_voices,
            "voice": self.voice,
        });
        if let Some(muted) = &self.muted_bgm {
            state["muted_bgm"] = muted.clone();
        }
        state
    }
}

/// Progress step per frame by stored effect speed (4, 8, 16 or 32).
pub const EFFECT_STEP_TABLE: [i32; 4] = [4, 8, 16, 32];
/// Stored speed used when the settings hold none.
pub const DEFAULT_EFFECT_STEP_INDEX: u8 = DEFAULT_EFFECT_SPEED as u8;

pub fn effect_step_for_config(index: u8) -> i32 {
    step_for_speed(i32::from(index))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectClass {
    Blend,
    Universal,
    Mosaic,
    Transit(u16),
    Move,
    Shake,
    Flash,
}

impl EffectClass {
    /// The class of effect an effect word selects.
    pub fn from_word(word: i32) -> Option<Self> {
        let word_u = (word & 0xFFFF) as u16;
        match word_u {
            0x8000 => Some(EffectClass::Blend),
            0x8001 => Some(EffectClass::Universal),
            0x8002 => Some(EffectClass::Mosaic),
            0x000C => Some(EffectClass::Move),
            w if (0x8000 | 0x0003) <= w && w < (0x8000 | 0x003D) => {
                Some(EffectClass::Transit(w & 0x00FF))
            }
            0..=2 => Some(EffectClass::Shake),
            3..=11 => Some(EffectClass::Flash),
            13..=24 => Some(EffectClass::Shake),
            _ => None,
        }
    }

    pub fn word(self) -> i32 {
        match self {
            EffectClass::Blend => 0x8000,
            EffectClass::Universal => 0x8001,
            EffectClass::Mosaic => 0x8002,
            EffectClass::Transit(style) => 0x8000 | i32::from(style),
            EffectClass::Move => 0x000C,
            EffectClass::Shake => 0x0000,
            EffectClass::Flash => 0x0003,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            EffectClass::Blend => "blend",
            EffectClass::Universal => "universal",
            EffectClass::Mosaic => "mosaic",
            EffectClass::Transit(_) => "transit",
            EffectClass::Move => "move",
            EffectClass::Shake => "shake",
            EffectClass::Flash => "flash",
        }
    }

    pub fn is_progress_table(&self) -> bool {
        matches!(
            self,
            EffectClass::Blend | EffectClass::Transit(_) | EffectClass::Universal | EffectClass::Mosaic
        )
    }

    pub fn initial_progress(&self) -> i32 {
        match self {
            EffectClass::Blend | EffectClass::Transit(_) | EffectClass::Mosaic => 0,
            EffectClass::Universal | EffectClass::Flash => 255,
            EffectClass::Move | EffectClass::Shake => 0,
        }
    }

    pub fn terminal_progress(&self) -> i32 {
        match self {
            EffectClass::Blend | EffectClass::Transit(_) => 255,
            EffectClass::Universal => -128,
            EffectClass::Mosaic => 512,
            // A shake's end depends on the step; see `LayerUpdateState`.
            EffectClass::Move | EffectClass::Shake | EffectClass::Flash => 0,
        }
    }

    /// Update condition / drawable progress window per effect class.
    pub fn progress_is_active(&self, progress: i32) -> bool {
        match self {
            EffectClass::Blend | EffectClass::Transit(_) => (0..255).contains(&progress),
            EffectClass::Universal => progress >= -128,
            EffectClass::Mosaic => progress < 512,
            EffectClass::Flash => progress > 0,
            EffectClass::Shake => progress >= 0,
            EffectClass::Move => false,
        }
    }

    pub fn terminal_progress_for_class(&self) -> i32 {
        self.terminal_progress()
    }

    /// Draw-frame count for progress-table classes (`None` for
    /// custom classes or step == 0 infinite).
    pub fn draw_frames(&self, step: i32) -> Option<i32> {
        if step <= 0 {
            return None;
        }
        match self {
            EffectClass::Blend | EffectClass::Transit(_) => Some((255 + step - 1) / step),
            EffectClass::Universal => Some(383 / step + 1),
            EffectClass::Mosaic => Some((512 + step - 1) / step),
            EffectClass::Shake => Some(SHAKE_PROGRESS_SPAN / step),
            EffectClass::Flash => Some((255 + step - 1) / step),
            EffectClass::Move => None,
        }
    }
}

/// A shake runs for `floor(480 / step)` frames.
const SHAKE_PROGRESS_SPAN: i32 = 480;
const SHAKE_AMPLITUDE: i32 = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LayerUpdateState {
    pub word: i32,
    pub flags: i32,
    pub byte3: i32,
    pub resource: Option<String>,
    pub v1: Option<i16>,
    pub v2: Option<i16>,
    /// Frame-driven effect progress; `-1` = unset/inactive.
    pub effect_progress: i32,
    /// Effect terminal bound (255 / -128 / 512).
    pub effect_end: i32,
    /// Per-frame progress step from `EFFECT_STEP_TABLE`.
    pub effect_step: i32,
    pub effect_class: Option<EffectClass>,
    pub effect_mode: u8,
    /// A forced endpoint frame still needs one render before cleanup.
    pub effect_terminal_pending: bool,
}

impl Default for LayerUpdateState {
    fn default() -> Self {
        Self {
            word: 0,
            flags: 0,
            byte3: 0,
            resource: None,
            v1: None,
            v2: None,
            effect_progress: -1,
            effect_end: 0,
            effect_step: 0,
            effect_class: None,
            effect_mode: 0,
            effect_terminal_pending: false,
        }
    }
}

impl LayerUpdateState {
    pub fn resolved_effect_class(&self) -> Option<EffectClass> {
        self.effect_class.or_else(|| EffectClass::from_word(self.word))
    }

    pub fn is_effect_active(&self) -> bool {
        if let Some(class) = self.effect_class {
            // A mask transition needs its mask.
            if class == EffectClass::Universal && self.resource.is_none() {
                return false;
            }
            if self.effect_terminal_pending {
                return true;
            }
            return match class {
                EffectClass::Universal if self.effect_progress == -1 && self.effect_end == 0 => {
                    false
                }
                EffectClass::Shake => (0..self.effect_end).contains(&self.effect_progress),
                EffectClass::Blend | EffectClass::Transit(_) | EffectClass::Mosaic => {
                    self.effect_progress >= 0 && class.progress_is_active(self.effect_progress)
                }
                _ => class.progress_is_active(self.effect_progress),
            };
        }
        if self.resource.is_none() {
            return false;
        }
        if self.effect_terminal_pending {
            return true;
        }
        if self.effect_progress < 0 {
            return false;
        }
        if let Some(class) = EffectClass::from_word(self.word) {
            if class.is_progress_table() {
                return class.progress_is_active(self.effect_progress);
            }
        }
        // Legacy/manual state without a classified word keeps the bounded
        // 0..end range so stale resources never draw forever.
        self.effect_progress >= 0
            && self.effect_end > 0
            && self.effect_progress < self.effect_end
    }

    /// Screen offset of a running shake; (0, 0) on the last frame. Presets 1
    /// and 2 move vertically and in both directions, the others sideways.
    pub fn shake_offset(&self) -> (i32, i32) {
        if self.effect_terminal_pending || self.effect_progress >= self.effect_end {
            return (0, 0);
        }
        let offset = if (self.effect_progress / 2) % 2 == 0 {
            SHAKE_AMPLITUDE
        } else {
            -SHAKE_AMPLITUDE
        };
        match self.word {
            1 => (0, offset),
            2 => (offset, offset),
            _ => (offset, 0),
        }
    }

    /// Start an effect of a known class. The step is fixed from here on.
    pub fn start_class(&mut self, class: EffectClass, resource: Option<String>, step: i32) {
        let step = step.max(1);
        self.resource = resource;
        self.effect_class = Some(class);
        self.effect_progress = class.initial_progress();
        self.effect_end = match class {
            EffectClass::Shake => SHAKE_PROGRESS_SPAN / step,
            _ => class.terminal_progress(),
        };
        self.effect_step = step;
        self.effect_terminal_pending = false;
    }

    pub fn start_effect(&mut self, resource: Option<String>) {
        self.start_effect_with_step_index(resource, DEFAULT_EFFECT_STEP_INDEX);
    }

    pub fn start_effect_with_step_index(&mut self, resource: Option<String>, config_index: u8) {
        self.start_effect_with_step(resource, effect_step_for_config(config_index));
    }

    pub fn start_effect_with_step(&mut self, resource: Option<String>, step: i32) {
        match resource {
            Some(resource) => {
                let class = self
                    .resolved_effect_class()
                    .filter(|class| !matches!(class, EffectClass::Shake) || self.word != 0)
                    .unwrap_or(EffectClass::Universal);
                self.start_class(class, Some(resource), step);
                self.word = class.word();
            }
            None => self.clear_effect(),
        }
    }

    pub fn clear_effect(&mut self) {
        self.resource = None;
        self.effect_progress = -1;
        self.effect_end = 0;
        self.effect_step = 0;
        self.effect_class = None;
        self.effect_mode = 0;
        self.effect_terminal_pending = false;
    }

    /// Jump to the final frame, which is still drawn once before release.
    pub fn force_effect_terminal(&mut self) {
        if let Some(class) = self.resolved_effect_class() {
            self.effect_progress = match class {
                EffectClass::Shake => self.effect_end,
                _ => class.terminal_progress(),
            };
            self.effect_terminal_pending = true;
        }
    }

    /// Advance effect progress by `frames` frames. Returns true when the
    /// effect was released. An effect that reaches its end is first held on
    /// the final frame and released on the following advance.
    pub fn advance_effect(&mut self, frames: i32) -> bool {
        if (self.resource.is_none() && self.effect_class.is_none()) || frames <= 0 {
            return false;
        }
        if self.effect_terminal_pending {
            self.clear_effect();
            return true;
        }
        if let Some(class) = self.effect_class {
            let delta = i64::from(self.effect_step.max(1)).saturating_mul(i64::from(frames));
            let progress = i64::from(self.effect_progress);
            let (next, end) = match class {
                EffectClass::Blend | EffectClass::Transit(_) => (progress + delta, 255),
                EffectClass::Mosaic => (progress + delta, 512),
                EffectClass::Universal => (progress - delta, -128),
                EffectClass::Flash => (progress - delta, 0),
                EffectClass::Shake => (progress + i64::from(frames), i64::from(self.effect_end)),
                EffectClass::Move => {
                    self.clear_effect();
                    return true;
                }
            };
            // Mask transitions still draw a frame at exactly -128.
            let done = match class {
                EffectClass::Universal => next < end,
                EffectClass::Flash => next <= end,
                _ => next >= end,
            };
            if done {
                self.effect_progress = end as i32;
                self.effect_end = end as i32;
                self.effect_terminal_pending = true;
            } else {
                self.effect_progress = next as i32;
            }
            false
        } else {
            // Legacy/manual bounded range.
            if self.effect_progress < 0 {
                return false;
            }
            if self.effect_end <= 0 || self.effect_progress >= self.effect_end {
                self.clear_effect();
                return true;
            }
            let step = self.effect_step.max(1);
            let delta = i64::from(step).saturating_mul(i64::from(frames));
            let next = (i64::from(self.effect_progress) + delta)
                .min(i64::from(self.effect_end)) as i32;
            self.effect_progress = next;
            if self.effect_progress >= self.effect_end {
                self.clear_effect();
                return true;
            }
            false
        }
    }

    pub fn to_json(&self) -> Value {
        let mut map = Map::new();
        map.insert("word".into(), json!(self.word & 0xFFFF));
        map.insert("flags".into(), json!(self.flags & 0xFF));
        map.insert("byte3".into(), json!(self.byte3 & 0xFF));
        map.insert(
            "resource".into(),
            self.resource
                .clone()
                .map(Value::String)
                .unwrap_or(Value::Null),
        );
        if let Some(v1) = self.v1 {
            map.insert("v1".into(), json!(v1));
        }
        if let Some(v2) = self.v2 {
            map.insert("v2".into(), json!(v2));
        }
        map.insert("effect_progress".into(), json!(self.effect_progress));
        map.insert("effect_end".into(), json!(self.effect_end));
        map.insert("effect_step".into(), json!(self.effect_step));
        map.insert(
            "effect_class".into(),
            self.resolved_effect_class()
                .map(|class| json!(class.as_str()))
                .unwrap_or(Value::Null),
        );
        map.insert("effect_mode".into(), json!(self.effect_mode));
        map.insert(
            "effect_terminal_pending".into(),
            json!(self.effect_terminal_pending),
        );
        map.insert("effect_active".into(), json!(self.is_effect_active()));
        Value::Object(map)
    }

    pub fn from_json(value: &Value) -> Self {
        let has_progress = value.get("effect_progress").is_some();
        let word = val_i64(value, "word").unwrap_or(0) as i32 & 0xFFFF;
        let effect_class = value
            .get("effect_class")
            .and_then(Value::as_str)
            .and_then(|name| match name {
                "blend" => Some(EffectClass::Blend),
                "universal" => Some(EffectClass::Universal),
                "mosaic" => Some(EffectClass::Mosaic),
                "move" => Some(EffectClass::Move),
                "shake" => Some(EffectClass::Shake),
                "flash" => Some(EffectClass::Flash),
                _ => None,
            })
            .or_else(|| EffectClass::from_word(word));
        Self {
            word,
            flags: val_i64(value, "flags").unwrap_or(0) as i32 & 0xFF,
            byte3: val_i64(value, "byte3").unwrap_or(0) as i32 & 0xFF,
            resource: value
                .get("resource")
                .and_then(Value::as_str)
                .map(|s| s.to_string()),
            v1: val_i64(value, "v1").map(|v| v as i16),
            v2: val_i64(value, "v2").map(|v| v as i16),
            // Legacy state without progress fields has stale resource data:
            // keep it non-drawing (`-1`) instead of overlaying forever.
            effect_progress: if has_progress {
                val_i64(value, "effect_progress").unwrap_or(-1) as i32
            } else {
                -1
            },
            effect_end: val_i64(value, "effect_end").unwrap_or(0) as i32,
            effect_step: val_i64(value, "effect_step").unwrap_or(0) as i32,
            effect_class: if has_progress { effect_class } else { None },
            effect_mode: val_i64(value, "effect_mode").unwrap_or(0) as u8,
            effect_terminal_pending: value
                .get("effect_terminal_pending")
                .and_then(Value::as_bool)
                .unwrap_or(false),
        }
    }
}

#[derive(Default)]
pub struct SceneState {
    pub effect_settings: EffectSettings,
    pub motion: CyclicMotion,
    pub animations: LayerAnimations,
    /// Counts started effects, so that each gets its own old picture.
    pub effect_serial: u64,
    /// Scene before the latest effect, for when no drawn frame exists.
    pub transition_old: Option<(BTreeMap<i32, LayerRecord>, Option<Value>)>,
    /// Message-file indices of choices that have been chosen.
    pub read_choices: BTreeSet<i64>,
    /// Set after a load until a script is loaded again; suppresses menu
    /// preselection.
    pub resumed_from_load: bool,
    /// The next script load is the target of a resume in progress.
    pub load_resume_pending: bool,
    /// A save is being restored: text and choice instructions apply their
    /// layer group, music and looping sounds until the first stop.
    pub restoring: bool,
    /// Recollection playback: the next text instruction applies them once.
    pub replay_first_text: bool,
    reported_styles: BTreeSet<u16>,
    reported_animation_codes: BTreeSet<String>,
}

#[derive(Debug, Clone, Default)]
pub struct VMOptions {
    pub variable_count: Option<usize>,
    pub variable_layout: Option<String>,
    pub rng_seed: u64,
}

fn map_of(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in pairs {
        map.insert(key.to_string(), value);
    }
    map
}

fn merge_map(target: &mut Map<String, Value>, source: &Map<String, Value>) {
    for (key, value) in source {
        target.insert(key.clone(), value.clone());
    }
}

fn val_i64(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(Value::as_i64)
}

fn val_str<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

fn decoded_i64(inst: &Instruction, key: &str) -> Option<i64> {
    inst.decoded.get(key).and_then(Value::as_i64)
}

fn decoded_i64_vec(inst: &Instruction, key: &str) -> Vec<i64> {
    inst.decoded
        .get(key)
        .and_then(Value::as_array)
        .map(|items| items.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default()
}

fn record_summary(record: &LayerRecord) -> Value {
    let mut summary = map_of(vec![
        ("offset", json!(record.offset)),
        ("tag", json!(record.tag)),
        ("layer_group", json!(record.layer_group)),
        ("flags", json!(record.flags)),
        ("layer", json!(record.layer)),
        ("x", json!(record.x)),
        ("y", json!(record.y)),
        ("reserved", json!(record.reserved)),
    ]);
    if let Some(trailer) = &record.trailer {
        let mut hex = String::new();
        for b in trailer {
            hex.push_str(&format!("{b:02x}"));
        }
        summary.insert("trailer".into(), Value::String(hex));
    }
    if let Some(mode) = record.mode {
        summary.insert("mode".into(), json!(mode));
        summary.insert("constant".into(), json!(record.constant));
        summary.insert(
            "values".into(),
            record
                .values
                .map(|(a, b, c)| json!([a, b, c]))
                .unwrap_or(json!([])),
        );
    }
    Value::Object(summary)
}

fn frame_to_json(frame: &CallFrame) -> Value {
    json!({
        "script_index": frame.script_index,
        "script_name": frame.script_name,
        "script_path": frame.script_path,
        "return_pc": frame.return_pc,
    })
}

fn trunc_div(a: i64, b: i64) -> Result<i64> {
    if b == 0 {
        return Err(KaguyaError::Vm("division by zero".into()));
    }
    let quotient = a.abs() / b.abs();
    Ok(if (a < 0) != (b < 0) {
        -quotient
    } else {
        quotient
    })
}

fn decode_hex_bytes(hex: &str) -> Option<Vec<u8>> {
    if hex.len() % 2 != 0 {
        return None;
    }
    let bytes = hex.as_bytes();
    let mut out = Vec::with_capacity(bytes.len() / 2);
    for pair in bytes.chunks_exact(2) {
        let s = std::str::from_utf8(pair).ok()?;
        let value = u8::from_str_radix(s, 16).ok()?;
        out.push(value);
    }
    Some(out)
}

fn trunc_mod(a: i64, b: i64) -> Result<i64> {
    if b == 0 {
        return Err(KaguyaError::Vm("modulo by zero".into()));
    }
    Ok(a - trunc_div(a, b)? * b)
}

pub const LAYER_STATE_COUNT: i32 = 7;

pub struct VM {
    pub game: Game,
    pub vars: VariableStore,
    pub events: Vec<Event>,
    pub diagnostics: Vec<Diagnostic>,
    rng_state: u64,
    pub tick: i64,
    pub script: Option<Script>,
    pub script_index: Option<i32>,
    pub script_name: Option<String>,
    pub script_path: Option<String>,
    pub pc: usize,
    pub current_position: usize,
    pub next_pc: usize,
    instructions_by_offset: BTreeMap<usize, usize>,
    pub last_status: i32,
    pub call_stack: Vec<CallFrame>,
    pub position_stack: Vec<CallFrame>,
    pub layer_state: BTreeMap<i32, LayerRecord>,
    pub layer_runtime_state: BTreeMap<i32, LayerUpdateState>,
    pub flag_array: BTreeMap<i32, bool>,
    pub audio_state: AudioState,
    pub current_text: Option<Value>,
    pub current_menu: Option<Value>,
    pub last_menu: Option<Value>,
    pub current_command: Option<i32>,
    /// Set by a load that restores no scene: the prompt of program 19 must
    /// rebuild it unless a text line or choice menu runs first.
    pub scene_from_last_text: bool,
    pub save_metadata: Value,
    /// Last message body displayed since the game was started or loaded; a
    /// normal save without a current message takes it as its comment.
    pub last_message_body: Option<String>,
    pub registered_scenes: Vec<i32>,
    pub vm_flags: i32,
    pub program_table: Vec<i32>,
    pub program_state_flags: BTreeMap<String, Value>,
    pub background_field: i32,
    /// Effect, motion, animation and choice state, boxed to keep the VM small
    /// enough to be moved by value.
    pub scene: Box<SceneState>,
    resume_position_unit_noted: bool,
    /// File-relative offset of the most recently executed save-point
    /// instruction (text 0x07, choice 0x08 or explicit save point 0x19).
    /// Used by original-format export when saving from the selection modal,
    /// whose call instruction itself is not in the script's [SAVE] table.
    pub last_save_point_position: Option<usize>,
    option_bits_noted: bool,
    pub audio_settings: crate::audio::AudioSettings,
    pub options_bitmask: u32,
    pub current_line_read: bool,
    pub current_music: Option<String>,
    pub gate_ctrl_held: bool,
    pub audio_gate_active: bool,
    pub runtime_skip_flags: i32,
    pub skip_gate_lock: i32,
    pub text_voice_presented: bool,
    pub pending_presentation_voices: Vec<String>,
    pub last_line_counter: Option<i64>,
    pub first_program_word: i32,
    pub shared_option_bits: i32,
    pub shared_setting_value: i32,
    pub shared_skip_movies: i32,
    pub shared_skip_flags: i32,
    pub map_context: i32,
    pub load_replay_state: bool,
    /// Global profile name overrides used for raw `F0 40`/`F0 41` display
    /// token expansion; `None` falls back to immutable params.dat defaults.
    pub given_name: Option<String>,
    pub family_name: Option<String>,
}

impl VM {
    pub fn new(game: Game, options: VMOptions) -> Result<Self> {
        let layout_name = options
            .variable_layout
            .clone()
            .unwrap_or_else(|| game.variable_layout_name.clone());
        let vars = VariableStore::new(&layout_name, options.variable_count)?;
        let diagnostics = game.diagnostics.clone();
        let audio_settings = crate::audio::extract_audio_settings(&game.params);
        Ok(Self {
            game,
            vars,
            events: Vec::new(),
            diagnostics,
            rng_state: options.rng_seed.wrapping_add(0x9E37_79B9_7F4A_7C15) | 1,
            tick: 0,
            script: None,
            script_index: None,
            script_name: None,
            script_path: None,
            pc: 0,
            current_position: 0,
            next_pc: 0,
            instructions_by_offset: BTreeMap::new(),
            last_status: 0,
            call_stack: Vec::new(),
            position_stack: Vec::new(),
            layer_state: BTreeMap::new(),
            layer_runtime_state: BTreeMap::new(),
            flag_array: BTreeMap::new(),
            audio_state: AudioState::default(),
            current_text: None,
            current_menu: None,
            last_menu: None,
            current_command: None,
            scene_from_last_text: false,
            save_metadata: json!({"title": null, "point_value": null}),
            last_message_body: None,
            registered_scenes: Vec::new(),
            vm_flags: 0,
            program_table: vec![0; 32],
            program_state_flags: BTreeMap::new(),
            background_field: -1,
            scene: Box::default(),
            resume_position_unit_noted: false,
            last_save_point_position: None,
            option_bits_noted: false,
            audio_settings,
            options_bitmask: crate::audio::DEFAULT_OPTIONS_BITMASK,
            current_line_read: false,
            current_music: None,
            gate_ctrl_held: false,
            audio_gate_active: false,
            runtime_skip_flags: 0,
            skip_gate_lock: 0,
            text_voice_presented: true,
            pending_presentation_voices: Vec::new(),
            last_line_counter: None,
            first_program_word: 0,
            shared_option_bits: 0,
            shared_setting_value: 0,
            shared_skip_movies: 0,
            shared_skip_flags: 0,
            map_context: 0,
            load_replay_state: false,
            given_name: None,
            family_name: None,
        })
    }

    pub fn new_default(game: Game) -> Result<Self> {
        Self::new(game, VMOptions::default())
    }

    fn next_rand_mod(&mut self, modulus: i64) -> i64 {
        let mut x = self.rng_state;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng_state = x;
        if modulus == 0 {
            0
        } else {
            (x % modulus.unsigned_abs()) as i64
        }
    }

    pub fn variable(&mut self, variable: ScriptVariable) -> Result<i32> {
        self.vars.get_variable(variable)
    }

    pub fn set_variable(&mut self, variable: ScriptVariable, value: i64) -> Result<i32> {
        self.vars.set_variable(variable, value)
    }

    pub fn emit(&mut self, event_kind: &str, data: Map<String, Value>) -> Event {
        let event = Event {
            kind: event_kind.to_string(),
            tick: self.tick,
            time: self.tick as f64 / 60.0,
            script_index: self.script_index,
            pc: Some(self.pc),
            data,
        };
        self.events.push(event.clone());
        event
    }

    pub fn add_diagnostic(
        &mut self,
        code: &str,
        message: impl Into<String>,
        level: &str,
        extra: Map<String, Value>,
    ) -> Diagnostic {
        let message = message.into();
        let diagnostic = Diagnostic::new(level, code, message.clone(), Some(self.pc));
        self.diagnostics.push(diagnostic.clone());
        let mut data = map_of(vec![
            ("level", json!(level)),
            ("code", json!(code)),
            ("message", json!(message)),
        ]);
        merge_map(&mut data, &extra);
        self.emit("diagnostic", data);
        diagnostic
    }

    pub fn add_diagnostic_simple(&mut self, code: &str, message: impl Into<String>, level: &str) {
        self.add_diagnostic(code, message, level, Map::new());
    }

    fn absorb_diagnostics(&mut self, diagnostics: &[Diagnostic]) {
        for diagnostic in diagnostics {
            self.diagnostics.push(diagnostic.clone());
            let data = map_of(vec![
                ("level", json!(diagnostic.level)),
                ("code", json!(diagnostic.code)),
                ("message", json!(diagnostic.message)),
                (
                    "offset",
                    diagnostic.offset.map(|o| json!(o)).unwrap_or(Value::Null),
                ),
            ]);
            self.emit("diagnostic", data);
        }
    }

    fn fail(&mut self, code: &str, message: impl Into<String>) -> StepResult {
        let message = message.into();
        if self.script.is_some() {
            self.add_diagnostic_simple(code, message.clone(), "error");
        } else {
            self.diagnostics
                .push(Diagnostic::new("error", code, message.clone(), None));
        }
        self.emit(
            "error",
            map_of(vec![("code", json!(code)), ("message", json!(message))]),
        );
        StepResult {
            status: 2,
            error: Some(message),
            error_code: Some(code.to_string()),
            ..StepResult::default()
        }
    }

    /// Opcode of the instruction run last.
    pub fn current_opcode(&self) -> Option<u16> {
        let index = self.instructions_by_offset.get(&self.current_position)?;
        Some(self.script.as_ref()?.instructions.get(*index)?.opcode)
    }

    fn instruction_variable_indices(inst: &Instruction) -> Vec<i64> {
        let mut out = Vec::new();
        let Some(opcode) = Some(inst.opcode) else {
            return out;
        };
        match opcode {
            0x01 | 0x0D => {
                if let Some(dest) = decoded_i64(inst, "dest_var") {
                    out.push(dest);
                }
                if let Some(flags) = decoded_i64(inst, "flags") {
                    if flags & 0x02 != 0 {
                        if let Some(a) = decoded_i64(inst, "a") {
                            out.push(a);
                        }
                    }
                    if flags & 0x20 != 0 {
                        if let Some(b) = decoded_i64(inst, "b") {
                            out.push(b);
                        }
                    }
                }
            }
            0x05 => {
                if let Some(mode) = decoded_i64(inst, "mode") {
                    if mode & 0x02 != 0 {
                        if let Some(frames) = decoded_i64(inst, "frames") {
                            out.push(frames);
                        }
                    }
                }
            }
            0x0C => {
                if let Some(flags) = decoded_i64(inst, "flags") {
                    if flags & 0x02 != 0 {
                        if let Some(target) = decoded_i64(inst, "script_files_index") {
                            out.push(target);
                        }
                    }
                    if flags & 0x10 != 0 && flags & 0x40 != 0 {
                        if let Some(extra) = decoded_i64(inst, "extra") {
                            out.push(extra);
                        }
                    }
                }
            }
            0x0E | 0x0F => {
                if let Some(var_index) = decoded_i64(inst, "var_index") {
                    out.push(var_index);
                }
            }
            0x10 | 0x1A => {
                if let Some(flags) = decoded_i64(inst, "flags") {
                    if flags & 0x02 != 0 {
                        if let Some(target) = decoded_i64(inst, "target") {
                            out.push(target);
                        }
                    }
                }
            }
            0x14 => {
                if let Some(flags) = decoded_i64(inst, "flags") {
                    if flags & 0x02 != 0 {
                        if let Some(operand) = decoded_i64(inst, "program_id") {
                            out.push(operand);
                        }
                    }
                }
            }
            _ => {}
        }
        out
    }

    fn reserve_script_variables(&mut self, script: &Script) -> Result<()> {
        let mut max_index: Option<usize> = None;
        for inst in &script.instructions {
            for index in Self::instruction_variable_indices(inst) {
                if index >= 0 && (index as usize) < self.vars.max_count {
                    max_index = Some(max_index.map_or(index as usize, |m| m.max(index as usize)));
                }
            }
        }
        if let Some(max_index) = max_index {
            self.vars.ensure_capacity(max_index + 1)?;
        }
        Ok(())
    }

    fn install_script(
        &mut self,
        script: Script,
        script_index: Option<i32>,
        script_name: Option<String>,
        start_pc: Option<usize>,
        script_path: Option<String>,
    ) -> Result<()> {
        self.scene.resumed_from_load = std::mem::take(&mut self.scene.load_resume_pending);
        self.reserve_script_variables(&script)?;
        let mut by_offset = BTreeMap::new();
        for (idx, inst) in script.instructions.iter().enumerate() {
            by_offset.insert(inst.file_offset, idx);
        }
        let start = start_pc.unwrap_or_else(|| {
            script
                .instructions
                .first()
                .map(|i| i.file_offset)
                .unwrap_or(0x10)
        });
        if !by_offset.contains_key(&start) {
            return Err(KaguyaError::Vm(format!(
                "script start position 0x{start:X} is not an instruction start"
            )));
        }
        let mut script_diags = script.diagnostics.clone();
        for inst in &script.instructions {
            script_diags.extend(inst.diagnostics.clone());
        }
        self.script = Some(script);
        self.script_index = script_index;
        self.script_name = script_name;
        self.script_path = script_path;
        self.instructions_by_offset = by_offset;
        self.pc = start;
        self.current_position = start;
        self.absorb_diagnostics(&script_diags);
        Ok(())
    }

    pub fn load_script(
        &mut self,
        script: Script,
        script_index: Option<i32>,
        script_name: Option<String>,
        start_pc: Option<usize>,
        script_path: Option<String>,
        emit_event: bool,
    ) -> Result<()> {
        self.install_script(
            script,
            script_index,
            script_name.clone(),
            start_pc,
            script_path.clone(),
        )?;
        if emit_event {
            self.emit(
                "load_script",
                map_of(vec![
                    (
                        "script_index",
                        script_index.map(|v| json!(v)).unwrap_or(Value::Null),
                    ),
                    (
                        "script_name",
                        script_name.map(Value::String).unwrap_or(Value::Null),
                    ),
                    ("pc", json!(self.pc)),
                    (
                        "path",
                        script_path.map(Value::String).unwrap_or(Value::Null),
                    ),
                ]),
            );
        }
        Ok(())
    }

    fn load_script_index(&mut self, script_index: i64, start_pc: Option<usize>) -> Result<()> {
        let mut local_diags = Vec::new();
        let script = self
            .game
            .load_script_by_files_index(script_index as i32, Some(&mut local_diags))
            .map_err(|exc| {
                KaguyaError::Vm(format!(
                    "failed to load script Files index {script_index}: {exc}"
                ))
            })?;
        self.absorb_diagnostics(&local_diags);
        let name = self.game.script_name_for_files_index(script_index as i32);
        self.install_script(
            script,
            Some(script_index as i32),
            Some(name),
            start_pc,
            None,
        )
    }

    fn load_ref(&mut self, script_ref: &Value, start_pc: usize) -> Result<()> {
        let mut local_diags = Vec::new();
        let script_index = val_i64(script_ref, "script_index");
        let script_name = val_str(script_ref, "script_name").map(|s| s.to_string());
        let script_path = val_str(script_ref, "script_path")
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let script = if let Some(path) = &script_path {
            let s = self
                .game
                .load_script_file(path, Some(&mut local_diags))
                .map_err(|exc| {
                    KaguyaError::Vm(format!(
                        "failed to restore script reference {script_ref}: {exc}"
                    ))
                })?;
            self.absorb_diagnostics(&local_diags);
            self.install_script(
                s,
                script_index.map(|v| v as i32),
                script_name.clone(),
                Some(start_pc),
                Some(path.clone()),
            )?;
            return Ok(());
        } else if let Some(index) = script_index {
            let s = self
                .game
                .load_script_by_files_index(index as i32, Some(&mut local_diags))
                .map_err(|exc| {
                    KaguyaError::Vm(format!(
                        "failed to restore script reference {script_ref}: {exc}"
                    ))
                })?;
            self.absorb_diagnostics(&local_diags);
            let name = script_name
                .clone()
                .unwrap_or_else(|| self.game.script_name_for_files_index(index as i32));
            self.install_script(s, Some(index as i32), Some(name), Some(start_pc), None)?;
            return Ok(());
        } else if let Some(name) = &script_name {
            let mut loaded_entry_name = String::new();
            let (s, _, entry) = self
                .game
                .load_script_by_entry_name(name, Some(&mut local_diags))
                .map_err(|exc| {
                    KaguyaError::Vm(format!(
                        "failed to restore script reference {script_ref}: {exc}"
                    ))
                })?;
            loaded_entry_name.push_str(&entry.name);
            self.absorb_diagnostics(&local_diags);
            self.install_script(s, None, Some(loaded_entry_name), Some(start_pc), None)?;
            return Ok(());
        } else {
            return Err(KaguyaError::Vm(format!(
                "incomplete script reference {script_ref}"
            )));
        };
        #[allow(unreachable_code)]
        {
            let _ = script;
            Ok(())
        }
    }

    fn resolve_target_script_index(&mut self, flags: i64, target: i64) -> Result<i64> {
        let script_index = if flags & 0x02 != 0 {
            i64::from(self.vars.get(target)?)
        } else if flags & 0x04 != 0 {
            i64::from(to_i32(target))
        } else {
            return Err(KaguyaError::Vm(format!(
                "unsupported script target flags 0x{flags:02X}"
            )));
        };
        let file_count = self
            .game
            .params
            .file_table.len() as i64;
        if script_index < 0 || script_index >= file_count {
            return Err(KaguyaError::Vm(format!(
                "script Files index out of range: {script_index}"
            )));
        }
        Ok(script_index)
    }

    fn valid_instruction_target(&self, target: i64) -> bool {
        target >= 0 && self.instructions_by_offset.contains_key(&(target as usize))
    }

    pub fn apply_layer_group(&mut self, group_index: i64, source: &str) -> bool {
        let group = match self.script.as_ref().and_then(|script| {
            if group_index >= 0 && (group_index as usize) < script.layer_groups.len() {
                Some(script.layer_groups[group_index as usize].clone())
            } else {
                None
            }
        }) {
            Some(group) => group,
            None => {
                let count = self
                    .script
                    .as_ref()
                    .map(|s| s.layer_groups.len())
                    .unwrap_or(0);
                if group_index < 0 || group_index as usize >= count {
                    self.add_diagnostic_simple(
                        "vm.layer_index_out_of_range",
                        format!(
                            "layer group index {group_index} outside 0..{}",
                            count.saturating_sub(1)
                        ),
                        "warning",
                    );
                } else {
                    self.add_diagnostic_simple(
                        "vm.layer_index_invalid",
                        format!("invalid layer group index {group_index}"),
                        "warning",
                    );
                }
                return false;
            }
        };
        // Layer-group application is a complete active-layer
        // snapshot: slots absent from the new group are cleared rather than
        // retained (stale characters would otherwise accumulate/duplicate).
        let new_slots: std::collections::BTreeSet<i32> = group
            .records
            .iter()
            .map(|record| record.layer as i32)
            .collect();
        let cleared_slots: Vec<i32> = self
            .layer_state
            .keys()
            .copied()
            .filter(|slot| !new_slots.contains(slot))
            .collect();
        for slot in &cleared_slots {
            self.layer_state.remove(slot);
            // Drop per-slot runtime state associated with a removed active
            // layer; effect slots that were never layer records are governed
            // by the bounded effect lifetime instead.
            self.layer_runtime_state.remove(slot);
        }
        let mut updated_slots: Vec<i32> = Vec::new();
        let mut records_json: Vec<Value> = Vec::new();
        for record in &group.records {
            self.layer_state.insert(record.layer as i32, record.clone());
            let slot = record.layer as i32;
            if !updated_slots.contains(&slot) {
                updated_slots.push(slot);
            }
            records_json.push(record_summary(record));
        }
        let data = map_of(vec![
            ("group_index", json!(group_index)),
            ("source", json!(source)),
            ("updated_slots", json!(updated_slots)),
            ("cleared_slots", json!(cleared_slots)),
            ("active_slots", json!(new_slots.into_iter().collect::<Vec<_>>())),
            ("record_count", json!(group.record_count)),
            ("records", Value::Array(records_json)),
        ]);
        self.emit("layer", data);
        self.sync_animations();
        true
    }

    fn absorb_animation_diagnostics(&mut self, diagnostics: Vec<Diagnostic>) {
        for diagnostic in diagnostics {
            // Playback problems recur every frame; report each once.
            if !diagnostic.code.starts_with("anim.")
                || self
                    .scene
                    .reported_animation_codes
                    .insert(format!("{}:{}", diagnostic.code, diagnostic.message))
            {
                self.diagnostics.push(diagnostic);
            }
        }
    }

    /// Load the animations of newly listed layer images.
    pub fn sync_animations(&mut self) {
        let mut diagnostics = Vec::new();
        self.scene
            .animations
            .sync(&self.game, &self.layer_state, &mut diagnostics);
        self.absorb_animation_diagnostics(diagnostics);
    }

    /// One frame of layer motion and animation playback.
    pub fn advance_scene_frame(&mut self) {
        self.scene.motion.advance();
        if self.scene.effect_settings.animations {
            let mut diagnostics = Vec::new();
            self.scene.animations.advance(&mut diagnostics);
            self.absorb_animation_diagnostics(diagnostics);
        }
        self.sync_animations();
    }

    /// Whether a transition, shake or flash still holds the script.
    pub fn effect_running(&self) -> bool {
        self.layer_runtime_state
            .values()
            .any(LayerUpdateState::is_effect_active)
    }

    /// Jump every running effect to its final frame. Returns whether any
    /// effect was not there yet.
    pub fn finish_effects(&mut self) -> bool {
        let mut changed = false;
        for state in self.layer_runtime_state.values_mut() {
            if state.is_effect_active() && !state.effect_terminal_pending {
                state.force_effect_terminal();
                changed = true;
            }
        }
        changed
    }

    fn mask_is_usable(&mut self, file_index: i64) -> bool {
        let Ok(index) = i32::try_from(file_index) else {
            return false;
        };
        let resolved = self.game.resolve_file(index, None);
        if resolved.kind != "archive" && resolved.kind != "loose" {
            return false;
        }
        let mut diagnostics = Vec::new();
        self.game
            .get_image(&resolved, &mut diagnostics)
            .is_ok_and(|mask| {
                Some(mask.width as i64) == Some(i64::from(self.game.params.screen_width))
                    && Some(mask.height as i64) == Some(i64::from(self.game.params.screen_height))
            })
    }

    /// Class of the effect an effect word asks for; `None` when nothing is to
    /// be animated.
    fn effect_for_word(&mut self, word: u16) -> Option<EffectClass> {
        if word == 0xFFFF {
            return None;
        }
        let Some(class) = EffectClass::from_word(i32::from(word)) else {
            self.add_diagnostic_simple(
                "vm.effect_script_error",
                format!("script error: unknown effect word 0x{word:04X}; effect skipped"),
                "error",
            );
            return None;
        };
        if let EffectClass::Transit(style) = class {
            if self.scene.reported_styles.insert(style) {
                self.add_diagnostic_simple(
                    "vm.transition_style_as_blend",
                    format!("pattern transition style {style} is unknown; drawn as a blend"),
                    "info",
                );
            }
        }
        Some(class)
    }

    /// Fallback for the Move effect: apply the destination coordinates given
    /// with mode 0x08 at once, as absolute layer positions.
    fn apply_move_destinations(&mut self) {
        let targets: Vec<(i32, i16, i16)> = self
            .layer_runtime_state
            .iter()
            .filter_map(|(&slot, state)| match (state.v1, state.v2) {
                (Some(x), Some(y)) => Some((slot, x, y)),
                _ => None,
            })
            .collect();
        for (slot, x, y) in targets {
            if let Some(record) = self.layer_state.get_mut(&slot) {
                record.x = x;
                record.y = y;
            }
        }
    }

    fn apply_move_target(&mut self, target: i32, x: i16, y: i16) {
        if let Some(record) = self.layer_state.get_mut(&target) {
            record.x = x;
            record.y = y;
        }
    }

    /// Start an effect for `slot` with the speed set now.
    fn start_slot_effect(&mut self, slot: i32, class: EffectClass, resource: Option<String>) {
        let step = step_for_speed(self.scene.effect_settings.speed);
        for (other_slot, other) in self.layer_runtime_state.iter_mut() {
            if *other_slot != slot && other.is_effect_active() {
                other.clear_effect();
            }
        }
        self.layer_runtime_state
            .entry(slot)
            .or_default()
            .start_class(class, resource, step);
        self.scene.effect_serial += 1;
    }

    fn audio_asset_data(&mut self, file_index: i64) -> Map<String, Value> {
        let mut diags = Vec::new();
        let info = self.game.audio_info(file_index as i32, Some(&mut diags));
        self.absorb_diagnostics(&diags);
        map_of(vec![
            ("file_index", json!(file_index)),
            ("name", json!(info.name)),
            (
                "resolved_name",
                info.resolved_name.map(Value::String).unwrap_or(Value::Null),
            ),
            ("kind", json!(info.kind)),
            (
                "format",
                info.format.map(Value::String).unwrap_or(Value::Null),
            ),
        ])
    }

    fn note_option_bits(&mut self) {
        if self.option_bits_noted {
            return;
        }
        if self.shared_option_bits & 0x10 != 0 {
            self.option_bits_noted = true;
            self.add_diagnostic_simple(
                "audio.option_bit_0x10_note",
                "sound option bit 0x10 is set; its meaning is unknown and it is ignored",
                "info",
            );
        }
        if self.shared_option_bits & 0x08 != 0 {
            self.option_bits_noted = true;
            self.add_diagnostic_simple(
                "audio.option_bit_0x08_note",
                "sound option bit 0x08 may affect whether flags are kept across menus; the exact rule is unknown and it is ignored",
                "info",
            );
        }
    }

    pub fn audio_layout(&self) -> crate::params::AudioBankLayout {
        self.game.params.audio_bank_layout()
    }

    pub fn set_options_bitmask(&mut self, options: u32) {
        self.options_bitmask = options;
    }

    pub fn skip_mode_active(&self) -> bool {
        ((self.shared_skip_flags | self.runtime_skip_flags) & 0x02) != 0
    }

    /// Fast-forwarding for voice/effect option bits: Ctrl forces it, and skip
    /// mode obeys option bit 0 for already-read lines.
    pub fn is_fast_forwarding(&self) -> bool {
        if self.gate_ctrl_held {
            return true;
        }
        self.skip_mode_active()
            && ((self.options_bitmask & crate::audio::OPTION_SKIP_ONLY_ALREADY_READ) == 0
                || self.current_line_read)
    }

    pub fn voice_fast_forward_suppressed(&self) -> bool {
        self.is_fast_forwarding()
            && (self.options_bitmask & crate::audio::OPTION_STOP_VOICE_FAST_FORWARD) != 0
    }

    pub fn effects_fast_forward_suppressed(&self) -> bool {
        self.is_fast_forwarding()
            && (self.options_bitmask & crate::audio::OPTION_STOP_EFFECTS_FAST_FORWARD) != 0
    }

    pub fn stop_voice_on_advance_enabled(&self) -> bool {
        (self.options_bitmask & crate::audio::OPTION_STOP_VOICE_ON_ADVANCE) != 0
    }

    pub fn continue_skip_after_choice_enabled(&self) -> bool {
        (self.options_bitmask & crate::audio::OPTION_CONTINUE_SKIP_AFTER_CHOICE) != 0
    }

    fn sound_asset_openable(asset: &Map<String, Value>) -> bool {
        let resolved = matches!(
            asset.get("kind").and_then(Value::as_str),
            Some("archive") | Some("loose")
        );
        let format = matches!(
            asset.get("format").and_then(Value::as_str),
            Some("ogg") | Some("wav")
        );
        resolved && format
    }

    fn audio_asset_data_by_name(&mut self, name: &str) -> Map<String, Value> {
        let info = self.game.audio_info_for_name(name);
        self.absorb_diagnostics(&info.diagnostics);
        map_of(vec![
            ("file_index", json!(-1)),
            ("name", json!(info.name)),
            (
                "resolved_name",
                info.resolved_name.map(Value::String).unwrap_or(Value::Null),
            ),
            ("kind", json!(info.kind)),
            (
                "format",
                info.format.map(Value::String).unwrap_or(Value::Null),
            ),
        ])
    }

    fn openable_index_asset(&mut self, file_index: i64) -> Option<Map<String, Value>> {
        if file_index < 0 {
            return None;
        }
        let asset = self.audio_asset_data(file_index);
        Self::sound_asset_openable(&asset).then_some(asset)
    }

    fn openable_name_asset(&mut self, name: &str) -> Option<Map<String, Value>> {
        let asset = self.audio_asset_data_by_name(name);
        Self::sound_asset_openable(&asset).then_some(asset)
    }

    /// Audio gate.
    pub fn audio_gate_open(&self) -> bool {
        if self.gate_ctrl_held {
            return true;
        }
        let skip_flags = self.shared_skip_flags | self.runtime_skip_flags;
        (skip_flags & 3) == 3
            && ((self.shared_option_bits & 0x01) == 0 || self.skip_gate_lock == 0)
    }

    pub fn se_suppressed(&self) -> bool {
        self.audio_gate_open() && (self.shared_option_bits & 0x20) != 0
    }

    /// Update input/flags for the audio gate and apply its transition
    /// transition stops (bit 0x02 voices, bit 0x20 SE banks).
    pub fn update_audio_gate(&mut self, ctrl_held: bool) {
        self.gate_ctrl_held = ctrl_held;
        self.note_option_bits();
        let new_gate = self.audio_gate_open();
        if new_gate != self.audio_gate_active {
            let previous = self.audio_gate_active;
            let mut stopped_voice = false;
            let mut stopped_se = false;
            if self.shared_option_bits & 0x02 != 0 {
                self.stop_voice_bank("gate_transition");
                stopped_voice = true;
            }
            if self.shared_option_bits & 0x20 != 0 {
                self.stop_se_banks("gate_transition");
                stopped_se = true;
            }
            self.emit(
                "audio_gate",
                map_of(vec![
                    ("previous", json!(previous)),
                    ("current", json!(new_gate)),
                    ("ctrl_held", json!(self.gate_ctrl_held)),
                    ("skip_flags", json!(self.shared_skip_flags | self.runtime_skip_flags)),
                    ("option_bits", json!(self.shared_option_bits)),
                    ("stopped_voice", json!(stopped_voice)),
                    ("stopped_se", json!(stopped_se)),
                ]),
            );
        }
        self.audio_gate_active = new_gate;
    }

    fn audio_asset_filename(asset: &Map<String, Value>) -> String {
        asset
            .get("resolved_name")
            .and_then(Value::as_str)
            .or_else(|| asset.get("name").and_then(Value::as_str))
            .unwrap_or("")
            .to_string()
    }

    fn audio_asset_resolved(asset: &Map<String, Value>) -> bool {
        matches!(
            asset.get("kind").and_then(Value::as_str),
            Some("archive") | Some("loose")
        )
    }

    fn stored_filename_matches(entry: Option<&Value>, filename: &str) -> bool {
        let Some(entry) = entry else {
            return false;
        };
        let stored = entry
            .get("resolved_name")
            .and_then(Value::as_str)
            .or_else(|| entry.get("name").and_then(Value::as_str))
            .unwrap_or("");
        !stored.is_empty() && stored == filename
    }

    fn stop_voice_bank(&mut self, source: &str) -> bool {
        let had = !self.audio_state.voice_bank.is_empty() || self.audio_state.voice.is_some();
        self.audio_state.voice_bank.clear();
        self.audio_state.voice = None;
        if had {
            self.refresh_vm_ducking(Some(false), None);
        }
        self.emit(
            "audio",
            map_of(vec![
                ("command", json!("voice")),
                ("action", json!("stop_all")),
                ("bank", json!("voice")),
                ("source", json!(source)),
                ("had_voice", json!(had)),
            ]),
        );
        had
    }

    fn stop_se_banks_state(&mut self) -> bool {
        let had = !self.audio_state.se_first_bank.is_empty()
            || !self.audio_state.se_second_bank.is_empty()
            || !self.audio_state.se_third_bank.is_empty();
        self.audio_state.se_first_bank.clear();
        self.audio_state.se_second_bank.clear();
        self.audio_state.se_third_bank.clear();
        self.audio_state.first_bank_map.clear();
        self.audio_state.text_slots.clear();
        had
    }

    fn stop_se_banks(&mut self, source: &str) -> bool {
        let had = self.stop_se_banks_state();
        self.emit(
            "audio",
            map_of(vec![
                ("command", json!("se")),
                ("action", json!("stop_all")),
                ("bank", json!("all")),
                ("source", json!(source)),
                ("had_sounds", json!(had)),
            ]),
        );
        had
    }

    pub fn stop_voice_bank_command(&mut self, source: &str) -> bool {
        self.stop_voice_bank(source)
    }

    pub fn stop_se_banks_command(&mut self, source: &str) -> bool {
        self.stop_se_banks(source)
    }

    pub fn apply_bgm(&mut self, file_index: i64, source: &str) {
        if file_index < 0 {
            self.audio_state.bgm = None;
            self.audio_state.muted_bgm = None;
            self.current_music = None;
            self.emit(
                "audio",
                map_of(vec![
                    ("command", json!("bgm")),
                    ("action", json!("stop")),
                    ("bank", json!("bgm")),
                    ("file_index", json!(file_index)),
                    ("source", json!(source)),
                ]),
            );
            return;
        }
        let asset = self.audio_asset_data(file_index);
        let filename = Self::audio_asset_filename(&asset);
        if !Self::audio_asset_resolved(&asset) || !Self::sound_asset_openable(&asset) {
            let mut data = map_of(vec![
                ("command", json!("bgm")),
                ("action", json!("skipped")),
                ("reason", json!("failed_open")),
                ("bank", json!("bgm")),
                ("source", json!(source)),
                ("file_index", json!(file_index)),
            ]);
            merge_map(&mut data, &asset);
            self.emit("audio", data);
            return;
        }
        let logical_name = asset
            .get("name")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string())
            .unwrap_or_else(|| filename.clone());
        if Self::stored_filename_matches(self.audio_state.bgm.as_ref(), &filename) {
            self.current_music = Some(logical_name);
            self.audio_state.muted_bgm = None;
            self.emit(
                "audio",
                map_of(vec![
                    ("command", json!("bgm")),
                    ("action", json!("noop")),
                    ("reason", json!("same_filename")),
                    ("bank", json!("bgm")),
                    ("source", json!(source)),
                    ("file_index", json!(file_index)),
                    ("name", json!(filename)),
                ]),
            );
            return;
        }
        self.current_music = Some(logical_name);
        let volume = if self.audio_settings.music_category_available() {
            Some(self.audio_settings.bgm_volume.unwrap_or(100).clamp(0, 100))
        } else {
            None
        };
        if let Some(volume) = volume {
            let mut stored = asset.clone();
            stored.insert("bank".into(), json!("bgm"));
            stored.insert("routing".into(), json!("bgm_loop"));
            stored.insert("looped".into(), json!(true));
            stored.insert("loop".into(), json!(true));
            stored.insert("volume".into(), json!(volume));
            self.audio_state.bgm = Some(Value::Object(stored));
            self.audio_state.muted_bgm = None;
            let mut data = map_of(vec![
                ("command", json!("bgm")),
                ("action", json!("play")),
                ("source", json!(source)),
                ("bank", json!("bgm")),
                ("routing", json!("bgm_loop")),
                ("looped", json!(true)),
                ("loop", json!(true)),
                ("volume", json!(volume)),
            ]);
            merge_map(&mut data, &asset);
            self.emit("audio", data);
        } else {
            // Ignored while muted or when no music category exists. The slot
            // is left unchanged; script current music still changed above.
            self.audio_state.muted_bgm = Some(Value::Object(asset.clone()));
            let mut data = map_of(vec![
                ("command", json!("bgm")),
                ("action", json!("suppressed")),
                ("reason", json!("bgm_category_disabled_or_muted")),
                ("source", json!(source)),
                ("bank", json!("bgm")),
                ("suppressed", json!(true)),
            ]);
            merge_map(&mut data, &asset);
            self.emit("audio", data);
        }
    }

    fn vm_duck_target(mode: u8, matched: bool, normal_volume: i32) -> i32 {
        let normal = normal_volume.clamp(0, 100);
        match mode {
            0 => if matched { 0 } else { normal },
            1 => 0,
            2 => if matched { 0 } else { normal / 2 },
            _ => normal,
        }
    }

    fn playing_voice_characters(&self) -> Vec<String> {
        self.audio_state
            .voice_bank
            .values()
            .filter(|entry| {
                entry
                    .get("action")
                    .and_then(Value::as_str)
                    .map(|a| a != "suppressed" && a != "error")
                    .unwrap_or(true)
            })
            .filter_map(|entry| {
                entry
                    .get("mapped_character")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .or_else(|| {
                        entry
                            .get("file")
                            .or_else(|| entry.get("resolved_name"))
                            .and_then(Value::as_str)
                            .and_then(|filename| {
                                self.audio_settings
                                    .character_for_filename(filename)
                                    .map(|character| character.name.clone())
                            })
                    })
            })
            .collect()
    }

    fn apply_first_bank_slot(
        &mut self,
        slot: i32,
        file_index: i64,
        source: &str,
        channel: Option<i32>,
        word_index: Option<i64>,
    ) {
        let layout = self.audio_layout();
        let global_slot = layout.first_se_start() as i32 + slot;
        if file_index < 0 {
            self.audio_state.se_first_bank.remove(&slot);
            self.audio_state.first_bank_map.remove(&slot);
            self.emit(
                "audio",
                map_of(vec![
                    ("command", json!("se")),
                    ("action", json!("stop")),
                    ("bank", json!("first")),
                    ("slot", json!(slot)),
                    ("global_slot", json!(global_slot)),
                    ("channel", channel.map(|v| json!(v)).unwrap_or(Value::Null)),
                    ("file_index", json!(file_index)),
                    ("source", json!(source)),
                    ("word_index", word_index.map(|v| json!(v)).unwrap_or(Value::Null)),
                ]),
            );
            return;
        }
        let asset = self.audio_asset_data(file_index);
        let filename = Self::audio_asset_filename(&asset);
        let mut data = map_of(vec![
            ("command", json!("se")),
            ("bank", json!("first")),
            ("slot", json!(slot)),
            ("global_slot", json!(global_slot)),
            ("channel", channel.map(|v| json!(v)).unwrap_or(Value::Null)),
            ("source", json!(source)),
            ("word_index", word_index.map(|v| json!(v)).unwrap_or(Value::Null)),
            ("loop_flag", json!(true)),
            ("looped", json!(true)),
        ]);
        merge_map(&mut data, &asset);
        if !Self::audio_asset_resolved(&asset) {
            data.insert("action".into(), json!("skipped"));
            data.insert("reason".into(), json!("unresolved"));
            data.insert("skipped".into(), json!(true));
            self.emit("audio", data);
            return;
        }
        if self.se_suppressed() {
            data.insert("action".into(), json!("suppressed"));
            data.insert("suppressed".into(), json!(true));
            data.insert("suppression_flag".into(), json!("option_bit_0x20"));
            self.emit("audio", data);
            return;
        }
        if self.effects_fast_forward_suppressed() {
            data.insert("action".into(), json!("suppressed"));
            data.insert("suppressed".into(), json!(true));
            data.insert("reason".into(), json!("fast_forward_stop_effects"));
            self.emit("audio", data);
            return;
        }
        if Self::stored_filename_matches(self.audio_state.se_first_bank.get(&slot), &filename) {
            data.insert("action".into(), json!("noop"));
            data.insert("reason".into(), json!("same_filename"));
            self.emit("audio", data);
            return;
        }
        if !Self::sound_asset_openable(&asset) {
            data.insert("action".into(), json!("skipped"));
            data.insert("reason".into(), json!("failed_open"));
            data.insert("skipped".into(), json!(true));
            self.emit("audio", data);
            return;
        }
        let Some(eval) = self.audio_settings.first_bank_evaluation(&filename) else {
            data.insert("action".into(), json!("skipped"));
            data.insert("skipped".into(), json!(true));
            data.insert(
                "reason".into(),
                json!("character_group_disabled_or_unmapped"),
            );
            self.emit("audio", data);
            return;
        };
        let active_voice = !self.audio_state.voice_bank.is_empty();
        let previous_duck = self
            .audio_state
            .first_bank_map
            .get(&slot)
            .and_then(|entry| entry.get("duck_volume"))
            .and_then(Value::as_i64);
        let (play_volume, duck_volume) = if self.audio_settings.character_group_present() {
            let speakers = self.playing_voice_characters();
            let matched = !eval.mapped_character.is_empty()
                && speakers.iter().any(|c| c == &eval.mapped_character);
            let target = if active_voice {
                Self::vm_duck_target(layout.ducking_mode, matched, eval.normal_volume)
            } else {
                eval.normal_volume
            };
            (target, 0)
        } else {
            let play_volume = if active_voice {
                previous_duck.unwrap_or(i64::from(eval.volume)) as i32
            } else {
                eval.volume
            };
            (play_volume, previous_duck.unwrap_or(0) as i32)
        };
        let map_entry = json!({
            "global_slot": global_slot,
            "mapped_character": eval.mapped_character,
            "duck_volume": duck_volume,
            "normal_volume": eval.normal_volume,
            "current_volume": play_volume,
            "playing": true,
        });
        self.audio_state.first_bank_map.insert(slot, map_entry);
        let mut stored = asset.clone();
        stored.insert("bank".into(), json!("first"));
        stored.insert("slot".into(), json!(slot));
        stored.insert("global_slot".into(), json!(global_slot));
        stored.insert("loop".into(), json!(true));
        stored.insert("looped".into(), json!(true));
        stored.insert("volume".into(), json!(play_volume));
        stored.insert("normal_volume".into(), json!(eval.normal_volume));
        stored.insert("duck_volume".into(), json!(duck_volume));
        stored.insert("current_volume".into(), json!(play_volume));
        stored.insert("mapped_character".into(), json!(eval.mapped_character));
        let stored_value = Value::Object(stored);
        self.audio_state
            .se_first_bank
            .insert(slot, stored_value.clone());
        let key = word_index
            .map(|v| v.to_string())
            .unwrap_or_else(|| slot.to_string());
        self.audio_state.text_slots.insert(key, stored_value);
        data.insert("action".into(), json!("play"));
        data.insert("volume".into(), json!(play_volume));
        data.insert("normal_volume".into(), json!(eval.normal_volume));
        data.insert("duck_volume".into(), json!(duck_volume));
        data.insert("mapped_character".into(), json!(eval.mapped_character));
        data.insert("active_any".into(), json!(active_voice));
        self.emit("audio", data);
    }

    fn apply_second_bank_slot(
        &mut self,
        slot: i32,
        file_index: i64,
        source: &str,
        word_index: Option<i64>,
    ) {
        let layout = self.audio_layout();
        let global_slot = layout.second_se_start() as i32 + slot;
        if file_index < 0 {
            self.audio_state.se_second_bank.remove(&slot);
            self.emit(
                "audio",
                map_of(vec![
                    ("command", json!("se")),
                    ("action", json!("stop")),
                    ("bank", json!("second")),
                    ("slot", json!(slot)),
                    ("global_slot", json!(global_slot)),
                    ("file_index", json!(file_index)),
                    ("source", json!(source)),
                    ("word_index", word_index.map(|v| json!(v)).unwrap_or(Value::Null)),
                ]),
            );
            return;
        }
        let asset = self.audio_asset_data(file_index);
        let filename = Self::audio_asset_filename(&asset);
        let mut data = map_of(vec![
            ("command", json!("se")),
            ("bank", json!("second")),
            ("slot", json!(slot)),
            ("global_slot", json!(global_slot)),
            ("source", json!(source)),
            ("word_index", word_index.map(|v| json!(v)).unwrap_or(Value::Null)),
            ("loop_flag", json!(true)),
            ("looped", json!(true)),
        ]);
        merge_map(&mut data, &asset);
        if !Self::audio_asset_resolved(&asset) {
            data.insert("action".into(), json!("skipped"));
            data.insert("reason".into(), json!("unresolved"));
            data.insert("skipped".into(), json!(true));
            self.emit("audio", data);
            return;
        }
        if self.se_suppressed() {
            data.insert("action".into(), json!("suppressed"));
            data.insert("suppressed".into(), json!(true));
            data.insert("suppression_flag".into(), json!("option_bit_0x20"));
            self.emit("audio", data);
            return;
        }
        if self.effects_fast_forward_suppressed() {
            data.insert("action".into(), json!("suppressed"));
            data.insert("suppressed".into(), json!(true));
            data.insert("reason".into(), json!("fast_forward_stop_effects"));
            self.emit("audio", data);
            return;
        }
        if Self::stored_filename_matches(self.audio_state.se_second_bank.get(&slot), &filename) {
            data.insert("action".into(), json!("noop"));
            data.insert("reason".into(), json!("same_filename"));
            self.emit("audio", data);
            return;
        }
        let Some(volume) = self.audio_settings.second_bank_evaluation(&filename) else {
            data.insert("action".into(), json!("skipped"));
            data.insert("skipped".into(), json!(true));
            data.insert(
                "reason".into(),
                json!("loop_se_muted_or_effect_type_unmapped"),
            );
            self.emit("audio", data);
            return;
        };
        if !Self::sound_asset_openable(&asset) {
            data.insert("action".into(), json!("skipped"));
            data.insert("reason".into(), json!("failed_open"));
            data.insert("skipped".into(), json!(true));
            self.emit("audio", data);
            return;
        }
        let mut stored = asset.clone();
        stored.insert("bank".into(), json!("second"));
        stored.insert("slot".into(), json!(slot));
        stored.insert("global_slot".into(), json!(global_slot));
        stored.insert("loop".into(), json!(true));
        stored.insert("looped".into(), json!(true));
        stored.insert("volume".into(), json!(volume));
        let stored_value = Value::Object(stored);
        self.audio_state
            .se_second_bank
            .insert(slot, stored_value.clone());
        let key = word_index
            .map(|v| v.to_string())
            .unwrap_or_else(|| format!("second:{slot}"));
        self.audio_state.text_slots.insert(key, stored_value);
        data.insert("action".into(), json!("play"));
        data.insert("volume".into(), json!(volume));
        data.insert("normal_volume".into(), json!(volume));
        self.emit("audio", data);
    }

    fn apply_third_bank_slot(
        &mut self,
        slot: i32,
        file_index: i64,
        source: &str,
        channel: Option<i32>,
    ) -> std::result::Result<(), String> {
        let layout = self.audio_layout();
        let global_slot = layout.third_se_start() as i32 + slot;
        if slot < 0 || slot as u32 >= layout.one_shot_channels {
            return Err(format!(
                "sound effect instruction third-bank channel slot {slot} outside one-shot channels={}",
                layout.one_shot_channels
            ));
        }
        if file_index < 0 {
            self.audio_state.se_third_bank.remove(&slot);
            self.emit(
                "audio",
                map_of(vec![
                    ("command", json!("se")),
                    ("action", json!("stop")),
                    ("bank", json!("third")),
                    ("slot", json!(slot)),
                    ("global_slot", json!(global_slot)),
                    ("channel", channel.map(|v| json!(v)).unwrap_or(Value::Null)),
                    ("file_index", json!(file_index)),
                    ("source", json!(source)),
                ]),
            );
            return Ok(());
        }
        let asset = self.audio_asset_data(file_index);
        let filename = Self::audio_asset_filename(&asset);
        let mut data = map_of(vec![
            ("command", json!("se")),
            ("bank", json!("third")),
            ("slot", json!(slot)),
            ("global_slot", json!(global_slot)),
            ("channel", channel.map(|v| json!(v)).unwrap_or(Value::Null)),
            ("source", json!(source)),
            ("loop_flag", json!(false)),
            ("looped", json!(false)),
            ("one_shot", json!(true)),
            ("check_flag", json!(true)),
            ("fallback_volume", json!(70)),
        ]);
        merge_map(&mut data, &asset);
        // A sound that cannot be started is silence, not a script error.
        if !Self::audio_asset_resolved(&asset) {
            data.insert("action".into(), json!("failed"));
            data.insert("reason".into(), json!("unresolved"));
            self.emit("audio", data);
            return Ok(());
        }
        if self.se_suppressed() {
            data.insert("action".into(), json!("suppressed"));
            data.insert("suppressed".into(), json!(true));
            data.insert("suppression_flag".into(), json!("option_bit_0x20"));
            self.emit("audio", data);
            return Ok(());
        }
        if self.effects_fast_forward_suppressed() {
            data.insert("action".into(), json!("suppressed"));
            data.insert("suppressed".into(), json!(true));
            data.insert("reason".into(), json!("fast_forward_stop_effects"));
            self.emit("audio", data);
            return Ok(());
        }
        let Some(volume) = self.audio_settings.third_bank_evaluation(&filename, 70) else {
            data.insert("action".into(), json!("skipped"));
            data.insert("skipped".into(), json!(true));
            data.insert("reason".into(), json!("effect_type_unmapped"));
            self.emit("audio", data);
            return Ok(());
        };
        if !Self::sound_asset_openable(&asset) {
            data.insert("action".into(), json!("failed"));
            data.insert("reason".into(), json!("failed_open"));
            self.emit("audio", data);
            return Ok(());
        }
        let mut stored = asset.clone();
        stored.insert("bank".into(), json!("third"));
        stored.insert("slot".into(), json!(slot));
        stored.insert("global_slot".into(), json!(global_slot));
        stored.insert("loop".into(), json!(false));
        stored.insert("looped".into(), json!(false));
        stored.insert("one_shot".into(), json!(true));
        stored.insert("volume".into(), json!(volume));
        self.audio_state
            .se_third_bank
            .insert(slot, Value::Object(stored));
        data.insert("action".into(), json!("play"));
        data.insert("volume".into(), json!(volume));
        self.emit("audio", data);
        Ok(())
    }

    fn apply_se_command(&mut self, channel_raw: i64, file_index: i64, source: &str) -> StepResult {
        let raw_u8 = (channel_raw & 0xFF) as u8;
        let channel = raw_u8 as i8 as i32;
        let layout = self.audio_layout();
        let character_loops = layout.character_loop_channels as i32;
        let effect_loops = layout.effect_loop_channels as i32;
        let one_shots = layout.one_shot_channels as i32;
        let total_channels = character_loops.saturating_add(effect_loops).saturating_add(one_shots);
        if channel >= total_channels {
            // A channel past the last one-shot slot is ignored and logged
            // rather than ending the scene.
            self.add_diagnostic(
                "vm.sound_effect_ignored",
                format!(
                    "sound effect instruction channel {channel} is past the last one-shot slot (character-loop channels={character_loops}, effect-loop channels={effect_loops}, one-shot channels={one_shots}); command ignored"
                ),
                "warning",
                map_of(vec![
                    ("channel", json!(channel)),
                    ("file_index", json!(file_index)),
                    ("source", json!(source)),
                ]),
            );
            self.emit(
                "audio",
                map_of(vec![
                    ("command", json!("se")),
                    ("action", json!("ignored")),
                    ("ignored", json!(true)),
                    ("reason", json!("channel_out_of_range")),
                    ("channel", json!(channel)),
                    ("file_index", json!(file_index)),
                    ("source", json!(source)),
                ]),
            );
            return StepResult::default();
        }
        if file_index >= 0 {
            if channel < 0 {
                return self.fail(
                    "vm.sound_effect_error",
                    format!(
                        "sound effect instruction error: channel {channel} is negative and cannot start file index {file_index}"
                    ),
                );
            }
            if channel < character_loops {
                self.apply_first_bank_slot(
                    channel,
                    file_index,
                    source,
                    Some(i64::from(raw_u8) as i32),
                    None,
                );
                StepResult::default()
            } else if channel < character_loops + effect_loops {
                let slot = channel - character_loops;
                self.apply_second_bank_slot(slot, file_index, source, None);
                StepResult::default()
            } else {
                let slot = channel - character_loops - effect_loops;
                if slot >= one_shots {
                    return self.fail(
                        "vm.sound_effect_error",
                        format!(
                            "sound effect instruction error: channel {channel} outside SE bank topology (character-loop channels={character_loops}, effect-loop channels={effect_loops}, one-shot channels={one_shots})"
                        ),
                    );
                }
                match self.apply_third_bank_slot(
                    slot,
                    file_index,
                    source,
                    Some(i64::from(raw_u8) as i32),
                ) {
                    Ok(()) => StepResult::default(),
                    Err(message) => self.fail("vm.sound_effect_error", message),
                }
            }
        } else if channel < 0 {
            let had = self.stop_se_banks_state();
            self.emit(
                "audio",
                map_of(vec![
                    ("command", json!("se")),
                    ("action", json!("stop_all")),
                    ("bank", json!("all")),
                    ("channel", json!(i64::from(raw_u8))),
                    ("file_index", json!(file_index)),
                    ("source", json!(source)),
                    ("word_index", Value::Null),
                    ("cleared_banks", json!(["first", "second", "third"])),
                    ("had_sounds", json!(had)),
                ]),
            );
            StepResult::default()
        } else if channel < character_loops {
            self.apply_first_bank_slot(
                channel,
                file_index,
                source,
                Some(i64::from(raw_u8) as i32),
                None,
            );
            StepResult::default()
        } else if channel < character_loops + effect_loops {
            let slot = channel - character_loops;
            self.apply_second_bank_slot(slot, file_index, source, None);
            StepResult::default()
        } else {
            let slot = channel - character_loops - effect_loops;
            let _ = self.apply_third_bank_slot(
                slot,
                file_index,
                source,
                Some(i64::from(raw_u8) as i32),
            );
            StepResult::default()
        }
    }

    pub fn apply_se(&mut self, channel: i64, file_index: i64, source: &str) {
        let _ = self.apply_se_command(channel, file_index, source);
    }

    fn apply_audio_banks(
        &mut self,
        first_bank: &[i64],
        second_bank: &[i64],
        first_word_base: i64,
        second_word_base: i64,
        source: &str,
    ) {
        for (offset, file_index) in first_bank.iter().enumerate() {
            self.apply_first_bank_slot(
                offset as i32,
                *file_index,
                source,
                None,
                Some(first_word_base + offset as i64),
            );
        }
        for (offset, file_index) in second_bank.iter().enumerate() {
            self.apply_second_bank_slot(
                offset as i32,
                *file_index,
                source,
                Some(second_word_base + offset as i64),
            );
        }
    }

    fn emit_voice_error_path(
        &mut self,
        message: &str,
        source: &str,
        message_index: Option<i64>,
        command_index: Option<i64>,
    ) {
        self.add_diagnostic_simple("vm.voice_error", message.to_string(), "warning");
        self.emit(
            "error",
            map_of(vec![
                ("code", json!("vm.voice_error")),
                ("message", json!(message)),
                ("source", json!(source)),
            ]),
        );
        self.emit(
            "voice",
            map_of(vec![
                ("action", json!("error_path")),
                ("error", json!(message)),
                ("source", json!(source)),
                (
                    "message_index",
                    message_index.map(|v| json!(v)).unwrap_or(Value::Null),
                ),
                (
                    "command_index",
                    command_index.map(|v| json!(v)).unwrap_or(Value::Null),
                ),
            ]),
        );
    }

    fn note_voice_file_problem(&mut self, name: &str, index: i64) {
        let file = if name.is_empty() {
            format!("Files index {index}")
        } else {
            name.to_string()
        };
        self.add_diagnostic_simple(
            "audio.voice_unresolved",
            format!("voice file {file:?} could not be opened"),
            "warning",
        );
    }

    fn start_voice_list(
        &mut self,
        entries: &[(String, Option<i64>)],
        source: &str,
        message_index: Option<i64>,
        command_index: Option<i64>,
    ) -> std::result::Result<(), String> {
        let layout = self.audio_layout();
        if !self.audio_settings.character_table_active() {
            // Disabled or not-in-use character table: nothing changes, no error.
            return Ok(());
        }
        if entries.len() as u32 > layout.voice_channels {
            let message = format!(
                "voice list count {} exceeds params.dat voice channels={}",
                entries.len(),
                layout.voice_channels
            );
            self.emit_voice_error_path(
                &message,
                source,
                message_index,
                command_index,
            );
            return Err(message);
        }
        // Stop and clear all voice slots before preparing the new list.
        self.stop_voice_bank(source);
        let mut prep_failed = false;
        let mut failure_reason: Option<String> = None;
        for (slot, (requested_name, file_index)) in entries.iter().enumerate() {
            let slot_i = slot as i32;
            let character_name = self
                .audio_settings
                .character_for_filename(requested_name)
                .map(|character| character.name.clone())
                .unwrap_or_default();
            if requested_name.is_empty() && file_index.is_some() {
                // voice instruction entries are Files indices: resolve the name first
                // so character matching can skip an unmatched entry without
                // requiring it to open.
                let index = file_index.unwrap();
                if index < 0 {
                    prep_failed = true;
                    failure_reason.get_or_insert_with(|| {
                        format!("voice preparation failed: Files index {index} is negative")
                    });
                    continue;
                }
                let asset = self.audio_asset_data(index);
                let resolved_name = Self::audio_asset_filename(&asset);
                // A voice file that is not there leaves its slot silent and
                // the script goes on.
                if !Self::audio_asset_resolved(&asset) {
                    self.note_voice_file_problem(&resolved_name, index);
                    continue;
                }
                let outcome = self.audio_settings.voice_start_outcome(&resolved_name);
                match outcome {
                    crate::audio::VoiceStartOutcome::Skip => continue,
                    crate::audio::VoiceStartOutcome::Fail => {
                        prep_failed = true;
                        failure_reason.get_or_insert_with(|| {
                            format!(
                                "voice volume could not be computed for {resolved_name:?}"
                            )
                        });
                        continue;
                    }
                    crate::audio::VoiceStartOutcome::Play(volume) => {
                        if !Self::sound_asset_openable(&asset) {
                            self.note_voice_file_problem(&resolved_name, index);
                            continue;
                        }
                        let mapped_character = self
                            .audio_settings
                            .character_for_filename(&resolved_name)
                            .map(|character| character.name.clone())
                            .unwrap_or_default();
                        let mut data = map_of(vec![
                            ("action", json!("play")),
                            ("file", json!(resolved_name)),
                            ("source", json!(source)),
                            ("channel", json!("voice")),
                            ("bank", json!("voice")),
                            ("slot", json!(slot_i)),
                            ("global_slot", json!(layout.voice_start() + slot as u32)),
                            ("one_shot", json!(true)),
                            ("looped", json!(false)),
                            ("loop", json!(false)),
                            ("volume", json!(volume)),
                            ("mapped_character", json!(mapped_character)),
                            (
                                "message_index",
                                message_index.map(|v| json!(v)).unwrap_or(Value::Null),
                            ),
                            (
                                "command_index",
                                command_index.map(|v| json!(v)).unwrap_or(Value::Null),
                            ),
                        ]);
                        merge_map(&mut data, &asset);
                        data.insert("file".into(), json!(resolved_name));
                        data.insert("file_index".into(), json!(index));
                        let value = Value::Object(data.clone());
                        self.audio_state.voice_bank.insert(slot_i, value.clone());
                        self.audio_state.voice = Some(value);
                        if source == "script_voice" {
                            self.audio_state
                                .script_voices
                                .push(Value::Object(data.clone()));
                        }
                        self.emit("voice", data);
                        continue;
                    }
                }
            }
            let outcome = self.audio_settings.voice_start_outcome(requested_name);
            match outcome {
                crate::audio::VoiceStartOutcome::Skip => continue,
                crate::audio::VoiceStartOutcome::Fail => {
                    prep_failed = true;
                    failure_reason.get_or_insert_with(|| {
                        format!(
                            "voice volume could not be computed for {requested_name:?}"
                        )
                    });
                    continue;
                }
                crate::audio::VoiceStartOutcome::Play(volume) => {
                    let mut asset = if !self.audio_settings.character_group_present()
                        && file_index.is_none()
                    {
                        // Legacy synthetic fixtures without a params character
                        // table accept logical voice names without an asset;
                        // the audio player reports load failures/logs.
                        Map::new()
                    } else if let Some(index) = file_index {
                        match self.openable_index_asset(*index) {
                            Some(asset) => asset,
                            None => {
                                prep_failed = true;
                                failure_reason.get_or_insert_with(|| {
                                    format!(
                                        "voice preparation failed: Files index {index} could not be opened"
                                    )
                                });
                                continue;
                            }
                        }
                    } else {
                        match self.openable_name_asset(requested_name) {
                            Some(asset) => asset,
                            None => {
                                prep_failed = true;
                                failure_reason.get_or_insert_with(|| {
                                    format!(
                                        "voice preparation failed: voice {requested_name:?} could not be opened"
                                    )
                                });
                                continue;
                            }
                        }
                    };
                    let event_file = if requested_name.is_empty() {
                        Self::audio_asset_filename(&asset)
                    } else {
                        requested_name.clone()
                    };
                    let mapped_character = character_name;
                    let mut data = map_of(vec![
                        ("action", json!("play")),
                        ("file", json!(event_file)),
                        ("source", json!(source)),
                        ("channel", json!("voice")),
                        ("bank", json!("voice")),
                        ("slot", json!(slot_i)),
                        ("global_slot", json!(layout.voice_start() + slot as u32)),
                        ("one_shot", json!(true)),
                        ("looped", json!(false)),
                        ("loop", json!(false)),
                        ("volume", json!(volume)),
                        ("mapped_character", json!(mapped_character)),
                        (
                            "message_index",
                            message_index.map(|v| json!(v)).unwrap_or(Value::Null),
                        ),
                        (
                            "command_index",
                            command_index.map(|v| json!(v)).unwrap_or(Value::Null),
                        ),
                    ]);
                    asset.remove("file_index");
                    merge_map(&mut data, &asset);
                    data.insert("file".into(), json!(event_file));
                    if let Some(index) = file_index {
                        data.insert("file_index".into(), json!(index));
                    }
                    let value = Value::Object(data.clone());
                    self.audio_state.voice_bank.insert(slot_i, value.clone());
                    self.audio_state.voice = Some(value);
                    if source == "script_voice" {
                        self.audio_state.script_voices.push(Value::Object(data.clone()));
                    }
                    self.emit("voice", data);
                }
            }
        }
        self.refresh_vm_ducking(None, Some("after_voice_start"));
        if prep_failed {
            let message = failure_reason.unwrap_or_else(|| {
                "voice list preparation failed".to_string()
            });
            self.emit_voice_error_path(&message, source, message_index, command_index);
            return Err(message);
        }
        Ok(())
    }

    fn refresh_vm_ducking(
        &mut self,
        voice_playing_override: Option<bool>,
        emit_phase: Option<&str>,
    ) -> (Vec<i32>, Vec<i32>, Vec<String>, bool) {
        let layout = self.audio_layout();
        let mode = layout.ducking_mode;
        let voice_characters = self.playing_voice_characters();
        let voice_playing =
            voice_playing_override.unwrap_or_else(|| !self.audio_state.voice_bank.is_empty());
        let spec_character_ducking = self.audio_settings.character_group_present();
        let mut keyed: Vec<(i32, crate::audio::FirstBankDuckEntry)> = self
            .audio_state
            .first_bank_map
            .iter()
            .map(|(slot, value)| {
                let playing = if spec_character_ducking {
                    self.audio_state.se_first_bank.contains_key(slot)
                } else {
                    false
                };
                (
                    *slot,
                    crate::audio::FirstBankDuckEntry {
                        global_slot: value
                            .get("global_slot")
                            .and_then(Value::as_i64)
                            .unwrap_or(i64::from(*slot)) as i32,
                        mapped_character: value
                            .get("mapped_character")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string(),
                        duck_volume: value
                            .get("duck_volume")
                            .and_then(Value::as_i64)
                            .unwrap_or(0) as i32,
                        normal_volume: value
                            .get("normal_volume")
                            .and_then(Value::as_i64)
                            .unwrap_or(0) as i32,
                        current_volume: value
                            .get("current_volume")
                            .and_then(Value::as_i64)
                            .unwrap_or(0) as i32,
                        playing,
                    },
                )
            })
            .collect();
        let mut entries: Vec<crate::audio::FirstBankDuckEntry> =
            keyed.iter().map(|(_, entry)| entry.clone()).collect();
        let changed_apply = crate::audio::apply_ducking_after_voice_start(
            &mut entries,
            mode,
            voice_playing,
            &voice_characters,
        );
        let changed_restore = crate::audio::restore_ducking_after_voice(
            &mut entries,
            mode,
            voice_playing,
            &voice_characters,
        );
        for ((slot, _), entry) in keyed.iter_mut().zip(entries.into_iter()) {
            if let Some(value) = self.audio_state.first_bank_map.get_mut(slot) {
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("duck_volume".into(), json!(entry.duck_volume));
                    obj.insert("normal_volume".into(), json!(entry.normal_volume));
                    obj.insert("current_volume".into(), json!(entry.current_volume));
                }
            }
            if let Some(value) = self.audio_state.se_first_bank.get_mut(slot) {
                if let Some(obj) = value.as_object_mut() {
                    obj.insert("volume".into(), json!(entry.current_volume));
                    obj.insert("current_volume".into(), json!(entry.current_volume));
                }
            }
        }
        if let Some(phase) = emit_phase {
            self.emit(
                "audio_ducking",
                map_of(vec![
                    ("phase", json!(phase)),
                    ("mode", json!(mode)),
                    ("voice_playing", json!(voice_playing)),
                    ("voice_characters", json!(voice_characters.clone())),
                    ("changed_slots", json!(changed_apply)),
                    ("restored_slots", json!(changed_restore)),
                ]),
            );
        }
        (changed_apply, changed_restore, voice_characters, voice_playing)
    }

    pub fn refresh_ducking_for_voice_playing(&mut self, voice_playing: bool) {
        self.refresh_vm_ducking(Some(voice_playing), None);
    }

    /// First text-presentation frame voice hook. The
    /// pending message-block voice list starts once per presentation; later
    /// frames do not retrigger. Returns true if a voice start path ran.
    pub fn present_text_voice_frame(&mut self) -> bool {
        if self.text_voice_presented {
            return false;
        }
        if self.current_text.is_none() && self.current_menu.is_none() {
            return false;
        }
        self.text_voice_presented = true;
        let voices = std::mem::take(&mut self.pending_presentation_voices);
        if voices.is_empty() {
            return false;
        }
        if self.audio_gate_open() && (self.shared_option_bits & 0x02) != 0 {
            self.emit(
                "voice",
                map_of(vec![
                    ("action", json!("suppressed")),
                    ("suppressed", json!(true)),
                    ("suppression_flag", json!("option_bit_0x02")),
                    ("source", json!("text_presentation")),
                    ("voices", json!(voices)),
                ]),
            );
            return false;
        }
        if self.voice_fast_forward_suppressed() {
            self.emit(
                "voice",
                map_of(vec![
                    ("action", json!("suppressed")),
                    ("suppressed", json!(true)),
                    ("reason", json!("fast_forward_stop_voice")),
                    ("source", json!("text_presentation")),
                    ("voices", json!(voices)),
                ]),
            );
            return false;
        }
        let entries: Vec<(String, Option<i64>)> =
            voices.into_iter().map(|name| (name, None)).collect();
        let command_index = self.current_command.map(i64::from);
        match self.start_voice_list(&entries, "text_presentation", None, command_index) {
            Ok(()) => !self.audio_state.voice_bank.is_empty(),
            Err(_) => false,
        }
    }

    pub fn effective_given_name(&self) -> String {
        self.given_name
            .clone()
            .unwrap_or_else(|| self.game.params.given_name.clone())
    }

    pub fn effective_family_name(&self) -> String {
        self.family_name
            .clone()
            .unwrap_or_else(|| self.game.params.family_name.clone())
    }

    /// Both names equal the params defaults, ignoring letter case.
    fn player_has_default_names(&self) -> bool {
        let (first, last) = (&self.game.params.given_name, &self.game.params.family_name);
        self.effective_given_name().to_lowercase() == first.to_lowercase()
            && self.effective_family_name().to_lowercase() == last.to_lowercase()
    }

    pub fn set_player_names(&mut self, first: Option<String>, last: Option<String>) {
        self.given_name = first;
        self.family_name = last;
    }

    /// Already-decoded display text is never re-scanned for literal ASCII
    /// brace sequences; raw `F0 40`/`F0 41` expansion is performed from raw
    /// bytes in `expand_raw_display_text`.
    pub fn substitute_placeholders(&self, text: &str) -> String {
        text.to_string()
    }

    pub fn expand_raw_display_text(&self, raw: &[u8], fallback: &str) -> String {
        let first = self.effective_given_name();
        let last = self.effective_family_name();
        crate::message::decode_message_text_with_name_expansion(
            raw,
            &self.game.text_config,
            &first,
            &last,
        )
        .unwrap_or_else(|_| fallback.to_string())
    }

    fn resolve_command_row(&mut self, command_index: i64) -> Result<Map<String, Value>> {
        let commands = &self.game.messages.commands;
        if command_index < 0 || command_index as usize >= commands.len() {
            return Err(KaguyaError::Vm(format!(
                "message command index out of range: {command_index}"
            )));
        }
        let command = commands[command_index as usize].clone();
        let names_len = self.game.messages.names.len();
        let messages_len = self.game.messages.messages.len();
        let mut speaker: Value = Value::Null;
        if command.name_index >= 0 {
            if command.name_index as usize >= names_len {
                self.add_diagnostic_simple(
                    "vm.speaker_index_out_of_range",
                    format!(
                        "command {command_index} name index {} is outside name table",
                        command.name_index
                    ),
                    "warning",
                );
            } else {
                let idx = command.name_index as usize;
                let fallback = self.game.messages.names[idx].clone();
                let raw = self.game.messages.name_raw.get(idx).cloned();
                let expanded = match raw {
                    Some(raw) => self.expand_raw_display_text(&raw, &fallback),
                    None => fallback,
                };
                speaker = json!(expanded);
            }
        }
        if let Some(param) = command
            .params
            .iter()
            .find(|param| **param < 0 || **param as usize >= messages_len)
        {
            return Err(KaguyaError::Vm(format!(
                "command {command_index} message index out of range: {param}"
            )));
        }
        // Two indices are alternative versions of one line: the first
        // addresses the player by the default name.
        let version = usize::from(command.params.len() > 1 && !self.player_has_default_names());
        let mut messages: Vec<Value> = Vec::new();
        if let Some(param) = command.params.get(version) {
            let message = &self.game.messages.messages[*param as usize];
            let fallback = message.text.clone();
            let raw = message.text_raw.clone();
            let expanded = self.expand_raw_display_text(&raw, &fallback);
            messages.push(json!({
                "index": message.index,
                "text": expanded,
                "raw_text": fallback,
                "voices": message.voices,
            }));
        }
        Ok(map_of(vec![
            ("command_index", json!(command_index)),
            ("name_index", json!(command.name_index)),
            ("speaker", speaker),
            ("messages", Value::Array(messages)),
        ]))
    }

    fn set_value(&mut self, inst: &Instruction) -> StepResult {
        let (Some(flags), Some(op), Some(dest), Some(a), Some(b)) = (
            decoded_i64(inst, "flags"),
            decoded_i64(inst, "op"),
            decoded_i64(inst, "dest_var"),
            decoded_i64(inst, "a"),
            decoded_i64(inst, "b"),
        ) else {
            return self.fail("vm.malformed_instruction", "malformed 0x01 instruction");
        };
        let result = (|| -> Result<i64> {
            let first = if flags & 0x02 != 0 {
                i64::from(self.vars.get(a)?)
            } else if flags & 0x08 != 0 {
                0
            } else {
                a
            };
            let second = if flags & 0x20 != 0 {
                i64::from(self.vars.get(b)?)
            } else {
                b
            };
            let value = match op {
                0 => second,
                1 => first.wrapping_add(second),
                2 => first.wrapping_sub(second),
                3 => first.wrapping_mul(second),
                4 => trunc_div(first, second)?,
                5 => trunc_mod(first, second)?,
                6 => first & second,
                7 => first | second,
                8 => first ^ second,
                9 => !second,
                10 => first.wrapping_shl((second & 31) as u32),
                11 => first.wrapping_shr((second & 31) as u32),
                _ => {
                    return Err(KaguyaError::Vm(format!(
                        "unsupported value operation {op} at 0x{:X}",
                        inst.file_offset
                    )));
                }
            };
            self.vars.set(dest, value)?;
            Ok(0)
        })();
        match result {
            Ok(_) => StepResult::default(),
            Err(exc) => self.fail("vm.operation_error", exc.to_string()),
        }
    }

    fn compare(&mut self, inst: &Instruction) -> StepResult {
        let (Some(flags), Some(op), Some(dest), Some(a), Some(b)) = (
            decoded_i64(inst, "flags"),
            decoded_i64(inst, "op"),
            decoded_i64(inst, "dest_var"),
            decoded_i64(inst, "a"),
            decoded_i64(inst, "b"),
        ) else {
            return self.fail("vm.malformed_instruction", "malformed 0x0D instruction");
        };
        let result = (|| -> Result<i64> {
            let first = if flags & 0x02 != 0 {
                i64::from(self.vars.get(a)?)
            } else {
                a
            };
            let second = if flags & 0x20 != 0 {
                i64::from(self.vars.get(b)?)
            } else {
                b
            };
            let value = match op {
                0 => (first == second) as i64,
                1 => (first != second) as i64,
                2 => (first < second) as i64,
                3 => (first <= second) as i64,
                4 => (first > second) as i64,
                5 => (first >= second) as i64,
                6 => ((first != 0) && (second != 0)) as i64,
                7 => ((first != 0) || (second != 0)) as i64,
                _ => {
                    return Err(KaguyaError::Vm(format!(
                        "unsupported comparison operation {op} at 0x{:X}",
                        inst.file_offset
                    )));
                }
            };
            self.vars.set(dest, value)?;
            Ok(0)
        })();
        match result {
            Ok(_) => StepResult::default(),
            Err(exc) => self.fail("vm.operation_error", exc.to_string()),
        }
    }

    fn handle_wait(&mut self, inst: &Instruction) -> StepResult {
        let (Some(mode), Some(raw_value)) =
            (decoded_i64(inst, "mode"), decoded_i64(inst, "frames"))
        else {
            return self.fail("vm.malformed_instruction", "malformed 0x05 instruction");
        };
        let mut frames = if mode & 0x02 != 0 {
            match self.vars.get(raw_value) {
                Ok(v) => i64::from(v),
                Err(exc) => return self.fail("vm.wait_error", exc.to_string()),
            }
        } else {
            raw_value
        };
        if frames < 0 {
            self.add_diagnostic_simple(
                "vm.negative_wait",
                format!("negative wait frame count {frames} clamped to 0"),
                "warning",
            );
            frames = 0;
        }
        let wait_state = if mode & 0x40 != 0 {
            1
        } else if mode & 0x80 != 0 {
            3
        } else if mode & 0x20 != 0 {
            4
        } else if mode & 0x10 != 0 {
            5
        } else {
            2
        };
        self.emit(
            "wait",
            map_of(vec![
                ("mode", json!(mode)),
                ("frames", json!(frames)),
                ("wait_state", json!(wait_state)),
                ("raw_value", json!(raw_value)),
            ]),
        );
        StepResult {
            status: 7,
            wait_frames: frames as i32,
            wait_state,
            ..StepResult::default()
        }
    }

    fn asset_lookup_info(&mut self, file_index: i64) -> (Option<String>, Option<String>, String) {
        if file_index < 0 || file_index > i32::MAX as i64 {
            return (None, None, "unresolved".into());
        }
        let mut diags = Vec::new();
        let resolved = self.game.resolve_file(file_index as i32, Some(&mut diags));
        for diag in diags {
            self.diagnostics.push(diag);
        }
        let name = if resolved.name.is_empty() {
            None
        } else {
            Some(resolved.name.clone())
        };
        let resolved_name = resolved.resolved_name.clone().filter(|s| !s.is_empty());
        (name, resolved_name, resolved.kind.clone())
    }

    fn handle_update(&mut self, inst: &Instruction) -> StepResult {
        let payload = &inst.payload;
        if payload.len() < 9 {
            return self.fail(
                "vm.malformed_instruction",
                format!(
                    "0x06 payload length {} is shorter than the 9-byte header",
                    payload.len()
                ),
            );
        }
        let layer_index =
            u32::from_le_bytes([payload[0], payload[1], payload[2], payload[3]]) as i64;
        let field_value =
            i32::from_le_bytes([payload[4], payload[5], payload[6], payload[7]]) as i64;
        let mode = payload[8] as i64;
        let mode_u = payload[8];
        let rest = &payload[9..];
        let mut parsed_extra_word: Option<u32> = None;
        let mut parsed_resource_index: Option<i64> = None;
        let mut parsed_resource_var_index: Option<i32> = None;
        let mut parsed_entries: Vec<(i32, i16, i16)> = Vec::new();
        let action: &str;
        if mode_u & 0x01 != 0 {
            if rest.len() != 4 {
                return self.fail(
                    "vm.malformed_instruction",
                    format!(
                        "0x06 mode 0x{mode_u:02X} expects a 4-byte extra word, got {} bytes",
                        rest.len()
                    ),
                );
            }
            let extra_word = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
            parsed_extra_word = Some(extra_word);
            action = "write_layer_word";
        } else if mode_u & 0x06 != 0 {
            if rest.len() != 4 {
                return self.fail(
                    "vm.malformed_instruction",
                    format!(
                        "0x06 mode 0x{mode_u:02X} expects a 4-byte resource index, got {} bytes",
                        rest.len()
                    ),
                );
            }
            let extra_word = u32::from_le_bytes([rest[0], rest[1], rest[2], rest[3]]);
            parsed_extra_word = Some(extra_word);
            let resource_index = if mode_u & 0x02 != 0 {
                let var_index = to_i32(i64::from(extra_word));
                match self.vars.get(i64::from(var_index)) {
                    Ok(value) => {
                        parsed_resource_var_index = Some(var_index);
                        i64::from(value)
                    }
                    Err(exc) => {
                        return self.fail("vm.program_decode_failed", exc.to_string());
                    }
                }
            } else {
                i64::from(extra_word)
            };
            parsed_resource_index = Some(resource_index);
            action = "set_effect_resource";
        } else if mode_u & 0x08 != 0 {
            if rest.is_empty() {
                return self.fail(
                    "vm.malformed_instruction",
                    "0x06 mode 8 is missing its entry count byte",
                );
            }
            let count = rest[0] as usize;
            let expected = 1 + 5 * count;
            if rest.len() != expected {
                return self.fail(
                    "vm.malformed_instruction",
                    format!(
                        "0x06 mode 8 count {count} expects {expected} extension bytes, got {}",
                        rest.len()
                    ),
                );
            }
            for index in 0..count {
                let offset = 1 + index * 5;
                let target = rest[offset] as i32;
                let v1 = i16::from_le_bytes([rest[offset + 1], rest[offset + 2]]);
                let v2 = i16::from_le_bytes([rest[offset + 3], rest[offset + 4]]);
                if target < 0 || target >= LAYER_STATE_COUNT {
                    self.add_diagnostic_simple(
                        "vm.update_target_out_of_range",
                        format!(
                            "0x06 mode 8 target {target} outside layer-state count {LAYER_STATE_COUNT}"
                        ),
                        "warning",
                    );
                    return StepResult {
                        status: 2,
                        error: Some(format!("invalid update mode 8 target {target}")),
                        ..StepResult::default()
                    };
                }
                parsed_entries.push((target, v1, v2));
            }
            action = "write_layer_targets";
        } else if mode_u == 0 {
            if !rest.is_empty() {
                return self.fail(
                    "vm.malformed_instruction",
                    format!("0x06 mode 0 has {} trailing payload bytes", rest.len()),
                );
            }
            action = "apply_layer";
        } else {
            return self.fail(
                "vm.malformed_instruction",
                format!("0x06 mode 0x{mode_u:02X} has no known extension layout"),
            );
        }
        self.background_field = field_value as i32;
        let old_scene = (self.layer_state.clone(), self.current_text.clone());
        if !self.apply_layer_group(layer_index, "update") {
            let mut data = Map::new();
            data.insert("code".into(), json!("vm.layer_index_out_of_range"));
            data.insert(
                "message".into(),
                json!(format!("invalid layer group index {layer_index}")),
            );
            self.emit("error", data);
            return StepResult {
                status: 2,
                error: Some("invalid layer group index".into()),
                ..StepResult::default()
            };
        }
        self.scene.motion.set(field_value as i32);
        let slot = layer_index as i32;
        let serial_before = self.scene.effect_serial;
        // Set when the instruction asks for an effect, shown or not.
        let mut effect_requested = false;
        let mut update_data = map_of(vec![
            ("layer_index", json!(layer_index)),
            ("field", json!(field_value)),
            ("mode", json!(mode)),
            ("mode_bits_unknown", json!(false)),
            ("mode_handled", json!(true)),
            ("renderer_approximated", json!(false)),
            ("action", json!(action)),
        ]);
        if mode_u & 0x01 != 0 {
            let extra_word = parsed_extra_word.unwrap_or(0);
            let entry = self.layer_runtime_state.entry(slot).or_default();
            entry.word = (extra_word & 0xFFFF) as i32;
            entry.byte3 = if mode_u & 0x10 != 0 {
                (extra_word & 0xFF) as i32
            } else {
                0
            };
            update_data.insert("param".into(), json!(extra_word));
            update_data.insert("extra_word".into(), json!(extra_word));
            update_data.insert("word".into(), json!(entry.word));
            update_data.insert("byte3".into(), json!(entry.byte3));
            if mode_u & 0x10 != 0 {
                update_data.insert("modifier_0x10".into(), json!(true));
            }
            let word = (extra_word & 0xFFFF) as u16;
            if let Some(mut class) = self.effect_for_word(word) {
                effect_requested = true;
                if class == EffectClass::Universal {
                    self.add_diagnostic_simple(
                        "vm.transition_mask_unavailable",
                        "mask transition word without a mask image; blending instead",
                        "warning",
                    );
                    class = EffectClass::Blend;
                }
                if class == EffectClass::Move {
                    // Fallback Move: apply the mode-0x08 destinations at once.
                    self.apply_move_destinations();
                } else if self.scene.effect_settings.screen_effects {
                    self.start_slot_effect(slot, class, None);
                }
            }
        } else if mode_u & 0x06 != 0 {
            let extra_word = parsed_extra_word.unwrap_or(0);
            let resource_index = parsed_resource_index.unwrap_or(0);
            let (effect_name, effect_resolved_name, effect_kind) =
                self.asset_lookup_info(resource_index);
            let resource = if effect_kind == "archive" || effect_kind == "loose" {
                effect_resolved_name.clone().or_else(|| effect_name.clone())
            } else {
                None
            };
            effect_requested = true;
            let entry = self.layer_runtime_state.entry(slot).or_default();
            entry.flags |= 1 | (mode as i32 & 6);
            entry.flags &= 0xFF;
            entry.word = 0x8001;
            let mut superseded_slots: Vec<i32> = self
                .layer_runtime_state
                .iter()
                .filter(|(other, state)| **other != slot && state.is_effect_active())
                .map(|(other, _)| *other)
                .collect();
            superseded_slots.sort_unstable();
            let usable = self.mask_is_usable(resource_index);
            if !usable {
                self.add_diagnostic_simple(
                    "vm.transition_mask_unavailable",
                    format!(
                        "mask Files index {resource_index} cannot be loaded or does not match the screen; blending instead"
                    ),
                    "warning",
                );
            }
            if self.scene.effect_settings.screen_effects {
                let class = if usable {
                    EffectClass::Universal
                } else {
                    EffectClass::Blend
                };
                let mask = usable.then(|| resource.clone()).flatten();
                self.start_slot_effect(slot, class, mask);
            }
            let entry = self.layer_runtime_state.entry(slot).or_default().clone();
            update_data.insert("param".into(), json!(extra_word));
            update_data.insert("extra_word".into(), json!(extra_word));
            update_data.insert("resource_index".into(), json!(resource_index));
            update_data.insert("effect_resource_index".into(), json!(resource_index));
            update_data.insert(
                "effect_name".into(),
                effect_name
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
            update_data.insert(
                "effect_resolved_name".into(),
                effect_resolved_name
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
            update_data.insert("effect_kind".into(), json!(effect_kind));
            update_data.insert("word".into(), json!(0x8001));
            update_data.insert("flags".into(), json!(entry.flags));
            update_data.insert(
                "resource".into(),
                resource.clone().map(Value::String).unwrap_or(Value::Null),
            );
            update_data.insert(
                "effect_progress".into(),
                json!(entry.effect_progress),
            );
            update_data.insert("effect_end".into(), json!(entry.effect_end));
            let effect_step = entry.effect_step;
            let effect_class = entry.resolved_effect_class();
            update_data.insert("effect_step".into(), json!(effect_step));
            update_data.insert(
                "effect_class".into(),
                effect_class
                    .map(|class| json!(class.as_str()))
                    .unwrap_or(Value::Null),
            );
            update_data.insert(
                "effect_duration_frames".into(),
                effect_class
                    .and_then(|class| class.draw_frames(effect_step))
                    .map(|frames| json!(frames))
                    .unwrap_or(Value::Null),
            );
            update_data.insert(
                "superseded_slots".into(),
                json!(superseded_slots),
            );
            if !superseded_slots.is_empty() {
                self.add_diagnostic_simple(
                    "vm.transition_effect_superseded",
                    format!(
                        "new 0x06 mode-4 transition on slot {slot} cleared active effect progress/resource on superseded slot(s) {superseded_slots:?}"
                    ),
                    "info",
                );
            }
            if let Some(var_index) = parsed_resource_var_index {
                update_data.insert("resource_variable_index".into(), json!(var_index));
            }
            if resource.is_none() {
                self.add_diagnostic_simple(
                    "vm.update_effect_unresolved",
                    format!(
                        "0x06 mode 0x{mode_u:02X} effect Files index {resource_index} did not resolve; destination resource cleared"
                    ),
                    "info",
                );
            }
        } else if mode_u & 0x08 != 0 {
            let dest_flags = {
                let entry = self.layer_runtime_state.entry(slot).or_default();
                entry.flags = (entry.flags | 0x80) & 0xFF;
                entry.flags
            };
            for (target, v1, v2) in &parsed_entries {
                let target_entry = self.layer_runtime_state.entry(*target).or_default();
                target_entry.v1 = Some(*v1);
                target_entry.v2 = Some(*v2);
            }
            // Mode 0x08 selects the move by itself; the fallback applies the
            // destination coordinates at once.
            for (target, v1, v2) in &parsed_entries {
                self.apply_move_target(*target, *v1, *v2);
            }
            update_data.insert("count".into(), json!(parsed_entries.len()));
            update_data.insert(
                "entries".into(),
                Value::Array(
                    parsed_entries
                        .iter()
                        .map(|(target, v1, v2)| json!({"target": target, "v1": v1, "v2": v2}))
                        .collect(),
                ),
            );
            update_data.insert("flags".into(), json!(dest_flags));
        } else {
            let entry = self.layer_runtime_state.entry(slot).or_default();
            entry.byte3 = 0;
            update_data.insert("byte3".into(), json!(0));
        }
        if effect_requested {
            // The new picture has no message window.
            self.current_text = None;
        }
        if self.scene.effect_serial != serial_before {
            self.scene.transition_old = Some(old_scene);
        }
        self.emit("update", update_data);
        if mode != 0 {
            self.add_diagnostic_simple(
                "vm.update_mode_unknown",
                format!(
                    "0x06 mode 0x{mode_u:02X} layer-state destination fields/transition timing are unknown"
                ),
                "info",
            );
        }
        StepResult {
            status: 3,
            ..StepResult::default()
        }
    }

    fn handle_text(&mut self, inst: &Instruction) -> StepResult {
        self.last_save_point_position = Some(self.current_position);
        self.scene_from_last_text = false;
        let words = decoded_i64_vec(inst, "words");
        let layout = self.game.params.audio_bank_layout();
        let character_loops = layout.character_loop_channels as usize;
        let effect_loops = layout.effect_loop_channels as usize;
        let expected_words = 3 + character_loops + effect_loops + 2;
        if words.len() != expected_words {
            return self.fail(
                "vm.malformed_instruction",
                format!(
                    "malformed 0x07 instruction: got {} words, expected {expected_words} (character-loop channels={character_loops}, effect-loop channels={effect_loops})",
                    words.len()
                ),
            );
        }
        let first_bank = words[3..3 + character_loops].to_vec();
        let second_bank = words[3 + character_loops..3 + character_loops + effect_loops].to_vec();
        let first_word_base = 3i64;
        let trailing_word = words[3 + character_loops + effect_loops];
        let line_number = words[expected_words - 1];
        let command_index = words[0];
        let layer_index = words[1];
        let bgm_file = words[2];
        let mut audio_words = first_bank.clone();
        audio_words.extend_from_slice(&second_bank);
        let current_position = self.current_position as i64;
        if let Err(exc) = self.set_variable(ScriptVariable::ResumePosition, current_position) {
            return self.fail("vm.text_error", exc.to_string());
        }
        let resume_position = self.variable(ScriptVariable::ResumePosition).unwrap_or(0);
        if !self.resume_position_unit_noted {
            self.add_diagnostic_simple(
                "vm.resume_position_unit_note",
                "resume_position stores the file-relative instruction offset",
                "info",
            );
            self.resume_position_unit_noted = true;
        }
        self.current_command = Some(command_index as i32);
        // The layer group, music and loop words restore a scene; an ordinary
        // line ignores them.
        let replay_first = std::mem::take(&mut self.scene.replay_first_text);
        if self.scene.restoring || replay_first {
            let scene = SceneFields {
                layer_index,
                bgm_file,
                first_bank: first_bank.clone(),
                second_bank: second_bank.clone(),
                first_word_base,
            };
            if !self.apply_scene_fields(&scene, "text") {
                return self.invalid_scene_layer(layer_index);
            }
        }
        self.scene.motion.set(trailing_word as i32);
        self.last_line_counter = Some(line_number);
        let command_data = match self.resolve_command_row(command_index) {
            Ok(data) => data,
            Err(exc) => return self.fail("vm.text_error", exc.to_string()),
        };
        let messages = command_data
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let first_text = messages
            .first()
            .and_then(|m| m.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut all_voices: Vec<String> = Vec::new();
        for message in &messages {
            let voices: Vec<String> = message
                .get("voices")
                .and_then(Value::as_array)
                .map(|v| {
                    v.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.to_string())
                        .collect()
                })
                .unwrap_or_default();
            all_voices.extend(voices);
        }
        let speaker = command_data.get("speaker").cloned().unwrap_or(Value::Null);
        let name_index = command_data
            .get("name_index")
            .cloned()
            .unwrap_or(Value::Null);
        let text_data = map_of(vec![
            ("command_index", json!(command_index)),
            ("name_index", name_index),
            ("speaker", speaker),
            ("messages", Value::Array(messages)),
            ("text", json!(first_text)),
            ("voices", json!(all_voices)),
            ("layer_index", json!(layer_index)),
            ("bgm_file", json!(bgm_file)),
            ("first_bank", json!(first_bank)),
            ("second_bank", json!(second_bank)),
            ("audio_slots", json!(audio_words)),
            ("trailing_word", json!(trailing_word)),
            ("line_number", json!(line_number)),
            ("resume_position", json!(resume_position)),
            ("words", json!(words)),
        ]);
        let text_value = Value::Object(text_data.clone());
        self.current_text = Some(text_value.clone());
        self.current_menu = None;
        self.remember_message_body(&first_text);
        self.pending_presentation_voices = all_voices;
        self.text_voice_presented = false;
        self.emit("text", text_data);
        StepResult {
            status: 5,
            text: Some(text_value),
            ..StepResult::default()
        }
    }

    fn handle_menu(&mut self, inst: &Instruction) -> StepResult {
        self.last_save_point_position = Some(self.current_position);
        let flat_words = decoded_i64_vec(inst, "flat_words");
        let Some(option_count) = decoded_i64(inst, "option_count") else {
            return self.fail("vm.malformed_instruction", "malformed 0x08 instruction");
        };
        let Some(flags_byte) = decoded_i64(inst, "flags_byte").or_else(|| decoded_i64(inst, "flags")) else {
            return self.fail("vm.malformed_instruction", "malformed 0x08 instruction");
        };
        let flags = i64::from(flags_byte as u8 as i8);
        // Flags 0 and 3 do not show a choice menu: the instruction returns
        // early. Variable 0 is not written, no choice is marked read, and no
        // automatic save is made.
        if matches!(flags, 0 | 3) {
            return StepResult::default();
        }
        self.scene_from_last_text = false;
        if option_count <= 0 {
            return self.fail("vm.malformed_instruction", "malformed 0x08 instruction");
        }
        let n = option_count as usize;
        let layout = self.game.params.audio_bank_layout();
        let character_loops = layout.character_loop_channels as usize;
        let effect_loops = layout.effect_loop_channels as usize;
        let expected_words = n + 5 + character_loops + effect_loops;
        if flat_words.len() != expected_words {
            return self.fail(
                "vm.malformed_instruction",
                format!(
                    "unexpected 0x08 word count {}, expected {expected_words} (N={n}, character-loop channels={character_loops}, effect-loop channels={effect_loops})",
                    flat_words.len()
                ),
            );
        }
        let choice_indices = flat_words[..n].to_vec();
        let command_index = flat_words[n];
        let layer_index = flat_words[n + 1];
        let bgm_file = flat_words[n + 2];
        let first_bank = flat_words[n + 3..n + 3 + character_loops].to_vec();
        let second_bank = flat_words[n + 3 + character_loops..n + 3 + character_loops + effect_loops].to_vec();
        let first_word_base = (n + 3) as i64;
        let trailing_word = flat_words[n + 3 + character_loops + effect_loops];
        let line_number = flat_words[expected_words - 1];
        let mut aux_slots = first_bank.clone();
        aux_slots.extend_from_slice(&second_bank);
        let choices_len = self.game.messages.choices.len();
        let mut choices: Vec<String> = Vec::new();
        for choice_index in &choice_indices {
            if *choice_index < 0 || *choice_index as usize >= choices_len {
                return self.fail(
                    "vm.menu_error",
                    format!("choice index out of range: {choice_index}"),
                );
            }
            let idx = *choice_index as usize;
            let fallback = self.game.messages.choices[idx].clone();
            let expanded = match self.game.messages.choice_raw.get(idx) {
                Some(raw) => self.expand_raw_display_text(raw, &fallback),
                None => fallback,
            };
            choices.push(expanded);
        }
        self.current_command = Some(command_index as i32);
        if self.scene.restoring {
            let scene = SceneFields {
                layer_index,
                bgm_file,
                first_bank: first_bank.clone(),
                second_bank: second_bank.clone(),
                first_word_base,
            };
            if !self.apply_scene_fields(&scene, "menu") {
                return self.invalid_scene_layer(layer_index);
            }
        }
        self.scene.motion.set(trailing_word as i32);
        self.last_line_counter = Some(line_number);
        let command_data = match self.resolve_command_row(command_index) {
            Ok(data) => data,
            Err(exc) => return self.fail("vm.menu_error", exc.to_string()),
        };
        let messages = command_data
            .get("messages")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let prompt_text = messages
            .first()
            .and_then(|m| m.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let mut all_voices: Vec<String> = Vec::new();
        for message in &messages {
            let voices: Vec<String> = message
                .get("voices")
                .and_then(Value::as_array)
                .map(|v| {
                    v.iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.to_string())
                        .collect()
                })
                .unwrap_or_default();
            all_voices.extend(voices);
        }
        let replay = self.variable(ScriptVariable::Replay).map(i64::from).unwrap_or(0);
        let call_result = self
            .variable(ScriptVariable::CallResult)
            .map(i64::from)
            .unwrap_or(0);
        let speaker = command_data.get("speaker").cloned().unwrap_or(Value::Null);
        let name_index = command_data
            .get("name_index")
            .cloned()
            .unwrap_or(Value::Null);
        let flags_path = match flags_byte as u8 as i8 {
            0 | 3 => "path_0_3",
            1 => "path_1",
            2 => "path_2",
            4 => "path_4",
            _ => "default",
        };
        let preselected = if self.scene.resumed_from_load {
            None
        } else {
            match flags {
                1 => self.program_table.get(2).map(|v| i64::from(*v)),
                2 => self.program_table.get(3).map(|v| i64::from(*v)),
                4 => self.variable(ScriptVariable::CallResult).ok().map(i64::from),
                _ => None,
            }
        }
        .filter(|row| (0..option_count).contains(row));
        let menu_data = map_of(vec![
            ("preselected", json!(preselected)),
            ("auto_save", json!(!matches!(flags, 0 | 3))),
            ("flags", json!(flags)),
            ("flags_byte", json!(flags_byte)),
            ("flags_path", json!(flags_path)),
            ("option_count", json!(option_count)),
            ("choice_indices", json!(choice_indices)),
            ("options", json!(choices)),
            ("command_index", json!(command_index)),
            ("name_index", name_index),
            ("speaker", speaker),
            ("messages", Value::Array(messages)),
            ("prompt", json!(prompt_text)),
            ("voices", json!(all_voices)),
            ("layer_index", json!(layer_index)),
            ("bgm_file", json!(bgm_file)),
            ("first_bank", json!(first_bank)),
            ("second_bank", json!(second_bank)),
            ("aux_slots", json!(aux_slots)),
            ("trailing_word", json!(trailing_word)),
            ("line_number", json!(line_number)),
            ("flat_words", json!(flat_words)),
            ("replay", json!(replay)),
            ("call_result", json!(call_result)),
        ]);
        let menu_value = Value::Object(menu_data.clone());
        self.current_menu = Some(menu_value.clone());
        self.last_menu = Some(menu_value.clone());
        self.current_text = None;
        self.remember_message_body(&prompt_text);
        self.pending_presentation_voices = all_voices;
        self.text_voice_presented = false;
        self.emit("menu", menu_data);
        StepResult {
            status: 4,
            menu: Some(menu_value),
            ..StepResult::default()
        }
    }

    pub fn complete_menu(&mut self, choice_index: i64) -> Result<()> {
        let Some(menu) = self.current_menu.clone() else {
            return Err(KaguyaError::Vm("no menu is awaiting selection".into()));
        };
        if let Some(buttons) = picture_choice::buttons_of(&menu) {
            if !buttons.iter().any(|&n| i64::from(n) == choice_index) {
                return Err(KaguyaError::Vm(format!(
                    "picture button {choice_index} is not offered"
                )));
            }
            self.set_variable(ScriptVariable::MenuChoice, choice_index)?;
            self.emit(
                "picture_choice",
                map_of(vec![("selected_index", json!(choice_index))]),
            );
            self.current_menu = None;
            return Ok(());
        }
        let options = menu
            .get("options")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        if choice_index < 0 || choice_index as usize >= options.len() {
            return Err(KaguyaError::Vm(format!(
                "menu choice {choice_index} outside 0..{}",
                options.len().saturating_sub(1)
            )));
        }
        self.set_variable(ScriptVariable::MenuChoice, choice_index)?;
        let flags = menu.get("flags").and_then(Value::as_i64).unwrap_or(-1);
        if !matches!(flags, 0 | 3) {
            if let Some(index) = menu
                .get("choice_indices")
                .and_then(|list| list.get(choice_index as usize))
                .and_then(Value::as_i64)
            {
                self.scene.read_choices.insert(index);
            }
        }
        let command_index = menu.get("command_index").cloned().unwrap_or(Value::Null);
        let line_number = menu.get("line_number").cloned().unwrap_or(Value::Null);
        let selected_option = options[choice_index as usize].clone();
        let data = map_of(vec![
            ("selected_index", json!(choice_index)),
            ("selected_option", selected_option),
            ("options", Value::Array(options)),
            ("command_index", command_index),
            ("line_number", line_number),
        ]);
        self.emit("choice", data);
        self.current_menu = None;
        Ok(())
    }

    /// Which rows of a choice menu are drawn in the already-read colour
    /// according to the flags operand.
    pub fn menu_highlights(&mut self, menu: &Value) -> Vec<bool> {
        let flags = menu.get("flags").and_then(Value::as_i64).unwrap_or(-1);
        let indices: Vec<i64> = menu
            .get("choice_indices")
            .and_then(Value::as_array)
            .map(|list| list.iter().filter_map(Value::as_i64).collect())
            .unwrap_or_default();
        match flags {
            0 | 3 => vec![false; indices.len()],
            5 => {
                // Newer titles (params v05.8) use other variables than older.
                let numbers: [i64; 4] = if self.game.params.version.1 >= 8 {
                    [13, 14, 15, 16]
                } else {
                    [13, 14, 23, 24]
                };
                (0..indices.len())
                    .map(|row| {
                        numbers
                            .get(row)
                            .is_some_and(|&n| self.vars.get(n).is_ok_and(|v| v != 0))
                    })
                    .collect()
            }
            _ => indices
                .iter()
                .map(|index| self.scene.read_choices.contains(index))
                .collect(),
        }
    }

    fn handle_end(&mut self, inst: &Instruction) -> StepResult {
        let mut result = self.end_script(inst);
        if result.status == 2 {
            result.scene_end = Some(SceneEnd::Script);
        }
        result
    }

    fn end_script(&mut self, _inst: &Instruction) -> StepResult {
        let end_action = match self.variable(ScriptVariable::EndAction) {
            Ok(v) => v,
            Err(exc) => return self.fail("vm.end_error", exc.to_string()),
        };
        if end_action == 3 {
            let caller_script = self.variable(ScriptVariable::ReturnScript);
            let return_position = self.variable(ScriptVariable::ReturnPosition);
            let (caller_script, return_position) = match (caller_script, return_position) {
                (Ok(a), Ok(b)) => (a, b),
                (Err(exc), _) | (_, Err(exc)) => {
                    return self.fail(
                        "vm.return_script_failed",
                        format!("end instruction follow return failed: {exc}"),
                    );
                }
            };
            let ref_value = json!({
                "script_index": caller_script,
                "script_name": Value::Null,
            });
            if let Err(exc) = self.load_ref(&ref_value, return_position as usize) {
                return self.fail(
                    "vm.return_script_failed",
                    format!("end instruction follow return failed: {exc}"),
                );
            }
            if let Err(exc) = self.set_variable(ScriptVariable::EndAction, 0) {
                return self.fail(
                    "vm.return_script_failed",
                    format!("end instruction follow return failed: {exc}"),
                );
            }
            self.emit(
                "end",
                map_of(vec![
                    ("action", json!("return_script")),
                    ("end_action", json!(3)),
                    (
                        "script_index",
                        self.script_index.map(|v| json!(v)).unwrap_or(Value::Null),
                    ),
                    ("pc", json!(self.pc)),
                ]),
            );
            return StepResult::default();
        }
        if end_action == 0 {
            return self.fail(
                "vm.end_action_zero",
                "end instruction reached with end_action == 0; error path ends scene",
            );
        }
        self.emit(
            "end",
            map_of(vec![
                ("action", json!("scene_end")),
                ("end_action", json!(end_action)),
            ]),
        );
        StepResult {
            status: 2,
            ..StepResult::default()
        }
    }

    fn handle_exec(&mut self, inst: &Instruction) -> StepResult {
        let (Some(flags), Some(target)) = (
            decoded_i64(inst, "flags"),
            decoded_i64(inst, "script_files_index"),
        ) else {
            return self.fail("vm.malformed_instruction", "malformed 0x0C instruction");
        };
        let result = (|| -> Result<i64> {
            let script_index = self.resolve_target_script_index(flags, target)?;
            let mut start_pc: Option<usize> = None;
            if flags & 0x10 != 0 {
                let extra = decoded_i64(inst, "extra").ok_or_else(|| {
                    KaguyaError::Vm("exec flags 0x10 require extra position word".into())
                })?;
                let position_value = if flags & 0x40 != 0 {
                    i64::from(self.vars.get(extra)?)
                } else if flags & 0x20 != 0 {
                    i64::from(to_i32(extra))
                } else {
                    return Err(KaguyaError::Vm(
                        "exec position source flags unknown/missing".into(),
                    ));
                };
                start_pc = if position_value < 0 {
                    None
                } else {
                    Some(position_value as usize)
                };
            }
            if flags & 0x80 != 0 {
                self.add_diagnostic_simple(
                    "vm.exec_stack_flag_ignored",
                    "0x0C flag 0x80 stack-bookkeeping action is unknown; ignored",
                    "info",
                );
            }
            self.load_script_index(script_index, start_pc)?;
            Ok(script_index)
        })();
        let script_index = match result {
            Ok(v) => v,
            Err(exc) => return self.fail("vm.exec_failed", format!("exec instruction failed: {exc}")),
        };
        self.emit(
            "exec",
            map_of(vec![
                ("flags", json!(flags)),
                ("target_script_index", json!(script_index)),
                ("start_pc", json!(self.pc)),
            ]),
        );
        StepResult::default()
    }

    fn handle_follow(&mut self, inst: &Instruction) -> StepResult {
        let (Some(flags), Some(target)) = (decoded_i64(inst, "flags"), decoded_i64(inst, "target"))
        else {
            return self.fail("vm.malformed_instruction", "malformed 0x1A instruction");
        };
        let result = (|| -> Result<i64> {
            let script_index = self.resolve_target_script_index(flags, target)?;
            let return_script = self.script_index.map(i64::from).unwrap_or(-1);
            self.set_variable(ScriptVariable::ReturnScript, return_script)?;
            self.set_variable(ScriptVariable::ReturnPosition, self.next_pc as i64)?;
            self.set_variable(ScriptVariable::EndAction, 3)?;
            if self.script_index.is_none() {
                self.add_diagnostic_simple(
                    "vm.follow_loose_caller",
                    "follow instruction caller script has no Files index; return_script set to -1",
                    "warning",
                );
            }
            self.load_script_index(script_index, None)?;
            Ok(script_index)
        })();
        let script_index = match result {
            Ok(v) => v,
            Err(exc) => return self.fail("vm.follow_failed", format!("follow instruction failed: {exc}")),
        };
        let return_script = self.variable(ScriptVariable::ReturnScript).unwrap_or(0);
        let return_position = self.variable(ScriptVariable::ReturnPosition).unwrap_or(0);
        self.emit(
            "follow",
            map_of(vec![
                ("flags", json!(flags)),
                ("target_script_index", json!(script_index)),
                ("return_script", json!(return_script)),
                ("return_position", json!(return_position)),
            ]),
        );
        StepResult::default()
    }

    fn handle_call(&mut self, inst: &Instruction) -> StepResult {
        let (Some(flags), Some(target)) = (decoded_i64(inst, "flags"), decoded_i64(inst, "target"))
        else {
            return self.fail("vm.malformed_instruction", "malformed 0x10 instruction");
        };
        let Some(script) = self.script.clone() else {
            return self.fail("vm.call_failed", "call instruction without active script");
        };
        let frame = CallFrame {
            script,
            script_index: self.script_index,
            script_name: self.script_name.clone(),
            return_pc: self.next_pc,
            script_path: self.script_path.clone(),
        };
        let result = (|| -> Result<i64> {
            let script_index = self.resolve_target_script_index(flags, target)?;
            self.load_script_index(script_index, None)?;
            Ok(script_index)
        })();
        let script_index = match result {
            Ok(v) => v,
            Err(exc) => return self.fail("vm.call_failed", format!("call instruction failed: {exc}")),
        };
        self.call_stack.push(frame.clone());
        self.emit(
            "call",
            map_of(vec![
                ("flags", json!(flags)),
                ("target_script_index", json!(script_index)),
                (
                    "return_script_index",
                    frame.script_index.map(|v| json!(v)).unwrap_or(Value::Null),
                ),
                ("return_pc", json!(frame.return_pc)),
            ]),
        );
        StepResult::default()
    }

    fn handle_return(&mut self, _inst: &Instruction) -> StepResult {
        let Some(frame) = self.call_stack.pop() else {
            return self.fail("vm.return_stack_empty", "return instruction with empty call stack");
        };
        if let Err(exc) = self.install_script(
            frame.script,
            frame.script_index,
            frame.script_name,
            Some(frame.return_pc),
            frame.script_path,
        ) {
            return self.fail("vm.return_failed", format!("return instruction failed: {exc}"));
        }
        self.emit(
            "return",
            map_of(vec![
                (
                    "script_index",
                    self.script_index.map(|v| json!(v)).unwrap_or(Value::Null),
                ),
                ("pc", json!(self.pc)),
            ]),
        );
        StepResult::default()
    }

    fn handle_save_position(&mut self, inst: &Instruction) -> StepResult {
        if inst.payload.len() < 4 {
            return self.fail(
                "vm.malformed_instruction",
                "0x12 operand layout is unknown and payload is shorter than 4 bytes",
            );
        }
        let target = u32::from_le_bytes([
            inst.payload[0],
            inst.payload[1],
            inst.payload[2],
            inst.payload[3],
        ]) as i64;
        if self.script.is_none() || !self.valid_instruction_target(target) {
            return self.fail(
                "vm.invalid_position_target",
                format!("0x12 target 0x{target:X} is not an instruction start"),
            );
        }
        if !self.valid_instruction_target(self.next_pc as i64) {
            return self.fail(
                "vm.invalid_position_return",
                format!(
                    "0x12 return position 0x{:X} is not an instruction start",
                    self.next_pc
                ),
            );
        }
        let Some(script) = self.script.clone() else {
            return self.fail("vm.no_script", "no script is loaded");
        };
        let frame = CallFrame {
            script,
            script_index: self.script_index,
            script_name: self.script_name.clone(),
            return_pc: self.next_pc,
            script_path: self.script_path.clone(),
        };
        self.position_stack.push(frame);
        self.add_diagnostic_simple(
            "vm.save_position_assumed",
            "opcode 0x12 layout is unknown; assuming u32 file-relative target offset",
            "info",
        );
        self.pc = target as usize;
        self.emit("save_position", map_of(vec![("target", json!(target))]));
        StepResult::default()
    }

    fn handle_restore_position(&mut self, _inst: &Instruction) -> StepResult {
        let Some(frame) = self.position_stack.pop() else {
            return self.fail(
                "vm.restore_position_stack_empty",
                "0x13 with empty saved-position stack",
            );
        };
        if let Err(exc) = self.install_script(
            frame.script,
            frame.script_index,
            frame.script_name,
            Some(frame.return_pc),
            frame.script_path,
        ) {
            return self.fail("vm.restore_position_failed", exc.to_string());
        }
        self.emit(
            "restore_position",
            map_of(vec![
                (
                    "script_index",
                    self.script_index.map(|v| json!(v)).unwrap_or(Value::Null),
                ),
                ("pc", json!(self.pc)),
            ]),
        );
        StepResult::default()
    }

    fn handle_program(&mut self, inst: &Instruction) -> StepResult {
        let (Some(flags), Some(operand)) =
            (decoded_i64(inst, "flags"), decoded_i64(inst, "program_id"))
        else {
            return self.fail("vm.malformed_instruction", "malformed 0x14 instruction");
        };
        let program_id = if flags & 0x02 != 0 {
            match self.vars.get(operand) {
                Ok(v) => i64::from(v),
                Err(exc) => return self.fail("vm.program_decode_failed", exc.to_string()),
            }
        } else if flags & 0x01 != 0 {
            operand
        } else {
            return self.fail(
                "vm.program_decode_failed",
                format!("0x14 flags 0x{flags:02X} do not select immediate or variable id"),
            );
        };
        let (status, action) = self.execute_program(program_id);
        let call_result = self.variable(ScriptVariable::CallResult).unwrap_or(0);
        self.emit(
            "program",
            map_of(vec![
                ("program_id", json!(program_id)),
                ("flags", json!(flags)),
                ("status", json!(status)),
                ("action", json!(action)),
                ("call_result", json!(call_result)),
            ]),
        );
        if status == 2 {
            if action == "program_word_index_error" {
                return self.fail(
                    "vm.program_table_index",
                    format!("program {program_id} index is outside the 32-entry program word table"),
                );
            }
            return self.fail(
                "vm.program_invalid_id",
                format!("invalid or unsupported program id {program_id}"),
            );
        }
        StepResult {
            status,
            program_id: Some(program_id as i32),
            ..StepResult::default()
        }
    }

    fn set_call_result(&mut self, value: i64) {
        let _ = self.set_variable(ScriptVariable::CallResult, value);
    }

    pub fn program_word(&self, index: i64) -> std::result::Result<i32, String> {
        if index < 0 || index >= 32 {
            return Err(format!("program word index {index} outside 0..31"));
        }
        Ok(self.program_table.get(index as usize).copied().unwrap_or(0) & 0xFFFF)
    }

    pub fn set_program_word(&mut self, index: i64, value: i64) -> std::result::Result<(), String> {
        if index < 0 || index >= 32 {
            return Err(format!("program word index {index} outside 0..31"));
        }
        let idx = index as usize;
        if self.program_table.len() < 32 {
            self.program_table.resize(32, 0);
        }
        self.program_table[idx] = (value & 0xFFFF) as i32;
        if idx == 0 {
            self.first_program_word = self.program_table[0];
        }
        Ok(())
    }

    fn execute_program(&mut self, program_id: i64) -> (i32, String) {
        match program_id {
            0 => {
                let replay = self.variable(ScriptVariable::Replay).unwrap_or(0);
                if replay != 0 {
                    return (0, "ending_skipped_replay".into());
                }
                let param = self.variable(ScriptVariable::CallArgument).unwrap_or(0);
                self.emit(
                    "program_param",
                    map_of(vec![
                        ("program_id", json!(0)),
                        ("call_argument", json!(param)),
                    ]),
                );
                (8, "ending_scene".into())
            }
            1 => {
                let _ = self.set_program_word(0, 1);
                (0, "set_global_prologue_seen_word".into())
            }
            2 => {
                let replay = self.variable(ScriptVariable::Replay).unwrap_or(0);
                let context = if replay != 0 || (self.vm_flags & 0x01) != 0 {
                    1
                } else {
                    0
                };
                self.map_context = context;
                (9, "map_screen".into())
            }
            3 => (10, "date_change_screen".into()),
            4 | 5 => {
                let argument = if program_id == 4 { 1 } else { 0 };
                self.program_state_flags
                    .insert("object_toggle_argument".into(), json!(argument));
                (0, format!("toggle_objects_arg_{argument}"))
            }
            6 | 22 => (0, "noop".into()),
            7 => {
                let result = i64::from(self.variable(ScriptVariable::CallResult).unwrap_or(0));
                let modulus = if result != 0 { result } else { 1 };
                let value = self.next_rand_mod(modulus);
                self.set_call_result(value);
                (0, "random_mod_call_result".into())
            }
            8 => {
                if self.shared_skip_movies != 0 {
                    (0, "movie_playback_skipped".into())
                } else {
                    (11, "movie_screen".into())
                }
            }
            9 => {
                self.shared_skip_flags = 1;
                (0, "set_shared_skip_flags".into())
            }
            10 => {
                let value = i64::from(self.scene.effect_settings.screen_effects);
                self.set_call_result(value);
                (0, "call_result_from_screen_effects".into())
            }
            11 => (12, "text_screen".into()),
            12 => {
                let index = i64::from(self.variable(ScriptVariable::CallArgument).unwrap_or(0));
                match self.program_word(index) {
                    Ok(value) => {
                        self.set_call_result(i64::from(value));
                        (0, "read_program_word".into())
                    }
                    Err(message) => {
                        self.add_diagnostic_simple("vm.program_table_index", message, "warning");
                        (2, "program_word_index_error".into())
                    }
                }
            }
            13 => {
                let index = i64::from(self.variable(ScriptVariable::CallArgument).unwrap_or(0));
                let result = i64::from(self.variable(ScriptVariable::CallResult).unwrap_or(0));
                match self.set_program_word(index, result) {
                    Ok(()) => (0, "write_program_word".into()),
                    Err(message) => {
                        self.add_diagnostic_simple("vm.program_table_index", message, "warning");
                        (2, "program_word_index_error".into())
                    }
                }
            }
            14 => (13, "selection_screen".into()),
            15 => {
                self.program_state_flags
                    .insert("program_helper_called".into(), json!(true));
                (0, "call_program_helper".into())
            }
            16 => {
                let index = self.variable(ScriptVariable::CallArgument).unwrap_or(0);
                let value = self.variable(ScriptVariable::SecondCallArgument).unwrap_or(0);
                self.flag_array.insert(index, value != 0);
                (0, "write_flag_array".into())
            }
            17 => {
                let index = self.variable(ScriptVariable::CallArgument).unwrap_or(0);
                let value = if *self.flag_array.get(&index).unwrap_or(&false) {
                    1
                } else {
                    0
                };
                self.set_call_result(value);
                (0, "read_flag_array".into())
            }
            18 => {
                let gauge_shown = self.variable(ScriptVariable::GaugeShown).unwrap_or(0);
                self.emit(
                    "program_read",
                    map_of(vec![
                        ("program_id", json!(18)),
                        ("gauge_shown", json!(gauge_shown)),
                    ]),
                );
                (0, "read_gauge_shown".into())
            }
            19 => self.open_picture_choice(),
            20 => (15, "item_acquisition_screen".into()),
            21 => {
                let value = self.variable(ScriptVariable::GaugeShown).unwrap_or(0);
                self.emit(
                    "program_read",
                    map_of(vec![
                        ("program_id", json!(21)),
                        ("title_gauge_display_flag", json!(value)),
                    ]),
                );
                self.program_state_flags
                    .insert("title_gauge_flag_read".into(), json!(true));
                (0, "read_title_gauge_flag".into())
            }
            23 => {
                let profile = self.game.build_profile.to_uppercase();
                if !matches!(profile.as_str(), "C" | "D" | "C/D") {
                    return (2, "invalid_program_id".into());
                }
                self.program_state_flags
                    .insert("cleanup_epilogue".into(), json!(true));
                (16, "cleanup_epilogue".into())
            }
            _ => (2, "invalid_program_id".into()),
        }
    }

    /// Program 19: wait for one of the buttons named by variable 13.
    fn open_picture_choice(&mut self) -> (i32, String) {
        // Older titles have no such screen unless they ship its pictures.
        if self.game.params.version < (5, 8) && !picture_choice::has_any_picture(&self.game) {
            self.add_diagnostic_simple(
                "vm.picture_choice_unavailable",
                "program 19: this title has no picture buttons; continuing",
                "warning",
            );
            return (0, "picture_choice_unavailable".into());
        }
        if std::mem::take(&mut self.scene_from_last_text) {
            self.rebuild_scene_from_last_text();
        }
        let buttons = picture_choice::offered_by(self.vars.get(13).unwrap_or(0));
        if buttons.is_empty() {
            self.add_diagnostic_simple(
                "vm.picture_choice_empty",
                "program 19: variable 13 offers no button",
                "warning",
            );
        }
        self.current_menu = Some(Value::Object(map_of(vec![(
            picture_choice::BUTTONS_KEY,
            json!(buttons),
        )])));
        self.report_missing_pictures();
        (4, "picture_choice".into())
    }

    fn report_missing_pictures(&mut self) {
        let Some(buttons) = self.current_menu.as_ref().and_then(picture_choice::buttons_of) else {
            return;
        };
        let missing = picture_choice::missing_pictures(&self.game, &buttons);
        if missing.is_empty() {
            return;
        }
        let message = format!("missing picture button files: {}", missing.join(", "));
        if !self.diagnostics.iter().any(|d| d.message == message) {
            self.add_diagnostic_simple("vm.picture_choice_missing", message, "warning");
        }
    }

    /// Apply the layers, music and sounds of the last text line, which
    /// variable 54 names.
    fn rebuild_scene_from_last_text(&mut self) {
        let offset = self.variable(ScriptVariable::ResumePosition).unwrap_or(0);
        let scene = usize::try_from(offset)
            .ok()
            .and_then(|offset| self.scene_fields_at(offset))
            .filter(|(opcode, _)| *opcode == 0x07);
        let Some((_, scene)) = scene else {
            self.add_diagnostic_simple(
                "vm.picture_choice_no_text_line",
                "program 19: no earlier text line in this script to rebuild the scene from",
                "warning",
            );
            return;
        };
        self.apply_scene_fields(&scene, "picture_choice");
    }

    /// Offset of the choice instruction whose menu is being shown.
    pub(crate) fn shown_choice_offset(&self) -> Option<usize> {
        self.current_menu
            .as_ref()
            .filter(|menu| picture_choice::buttons_of(menu).is_none())?;
        self.scene_fields_at(self.current_position)
            .filter(|(opcode, _)| *opcode == 0x08)
            .map(|_| self.current_position)
    }

    /// The scene fields of the text or choice instruction at `offset`, with
    /// its opcode. A choice instruction that shows no menu has none.
    fn scene_fields_at(&self, offset: usize) -> Option<(u16, SceneFields)> {
        let &index = self.instructions_by_offset.get(&offset)?;
        let inst = self.script.as_ref()?.instructions.get(index)?;
        let layout = self.game.params.audio_bank_layout();
        let (character_loops, effect_loops) = (layout.character_loop_channels as usize, layout.effect_loop_channels as usize);
        // Position of the layer group word, which the music and loops follow.
        let (words, start) = match inst.opcode {
            0x07 => (decoded_i64_vec(inst, "words"), 1),
            0x08 => {
                let flags = decoded_i64(inst, "flags_byte").or_else(|| decoded_i64(inst, "flags"))?;
                if matches!(flags as u8, 0 | 3) {
                    return None;
                }
                let options = usize::try_from(decoded_i64(inst, "option_count")?).ok()?;
                (decoded_i64_vec(inst, "flat_words"), options.checked_add(1)?)
            }
            _ => return None,
        };
        if words.len() != start.checked_add(character_loops + effect_loops + 4)? {
            return None;
        }
        let first = start + 2;
        Some((
            inst.opcode,
            SceneFields {
                layer_index: words[start],
                bgm_file: words[start + 1],
                first_bank: words[first..first + character_loops].to_vec(),
                second_bank: words[first + character_loops..first + character_loops + effect_loops].to_vec(),
                first_word_base: first as i64,
            },
        ))
    }

    /// Set layers, music and looping sounds as stated. Returns false for an
    /// invalid layer group, leaving the sounds alone.
    fn apply_scene_fields(&mut self, scene: &SceneFields, source: &str) -> bool {
        if !self.apply_layer_group(scene.layer_index, source) {
            return false;
        }
        self.apply_bgm(scene.bgm_file, source);
        self.apply_audio_banks(
            &scene.first_bank,
            &scene.second_bank,
            scene.first_word_base,
            scene.first_word_base + scene.first_bank.len() as i64,
            source,
        );
        true
    }

    fn invalid_scene_layer(&mut self, layer_index: i64) -> StepResult {
        self.emit(
            "error",
            map_of(vec![
                ("code", json!("vm.layer_index_out_of_range")),
                (
                    "message",
                    json!(format!("invalid layer group index {layer_index}")),
                ),
            ]),
        );
        StepResult {
            status: 2,
            error: Some("invalid layer group index".into()),
            ..StepResult::default()
        }
    }

    /// Forget the music and every effect slot.
    pub(crate) fn stop_scene_sounds(&mut self) {
        self.audio_state.bgm = None;
        self.audio_state.muted_bgm = None;
        self.current_music = None;
        self.stop_se_banks_state();
    }

    /// A loaded snapshot that stands at a text or choice line shows that
    /// line's scene, whatever was audible when it was saved.
    fn restore_saved_line_scene(&mut self) {
        if let Some((_, scene)) = self.scene_fields_at(self.current_position) {
            self.stop_scene_sounds();
            self.apply_scene_fields(&scene, "load");
        }
    }

    /// 0x16: registers the scene in a story and ends a replay.
    fn handle_scene(&mut self, inst: &Instruction) -> StepResult {
        let replay = match self.variable(ScriptVariable::Replay) {
            Ok(v) => v,
            Err(exc) => return self.fail("vm.scene_error", exc.to_string()),
        };
        if replay != 0 {
            self.emit(
                "scene",
                map_of(vec![
                    ("action", json!("replay_end")),
                    ("replay", json!(replay)),
                ]),
            );
            return StepResult {
                status: 2,
                scene_end: Some(SceneEnd::Replay),
                ..StepResult::default()
            };
        }
        let Some(scene_id) = decoded_i64(inst, "id") else {
            return self.fail("vm.malformed_instruction", "malformed 0x16 instruction");
        };
        let scene_id_i = scene_id as i32;
        if !self.registered_scenes.contains(&scene_id_i) {
            self.registered_scenes.push(scene_id_i);
        }
        self.emit(
            "scene",
            map_of(vec![
                ("action", json!("register")),
                ("scene_id", json!(scene_id)),
            ]),
        );
        StepResult::default()
    }

    fn handle_command(&mut self, inst: &Instruction) -> StepResult {
        match inst.opcode {
            0x01 => self.set_value(inst),
            0x04 => {
                if !inst.payload.is_empty() {
                    return self.fail("vm.malformed_instruction", "0x04 takes no payload");
                }
                self.handle_end(inst)
            }
            0x05 => self.handle_wait(inst),
            0x06 => self.handle_update(inst),
            0x07 => self.handle_text(inst),
            0x08 => self.handle_menu(inst),
            0x09 => {
                let (Some(channel), Some(file_index)) = (
                    decoded_i64(inst, "channel"),
                    decoded_i64(inst, "file_index"),
                ) else {
                    return self.fail("vm.malformed_instruction", "malformed 0x09 instruction");
                };
                self.apply_se_command(channel, file_index, "se")
            }
            0x0A => {
                let Some(file_index) = decoded_i64(inst, "file_index") else {
                    return self.fail("vm.malformed_instruction", "malformed 0x0A instruction");
                };
                self.apply_bgm(file_index, "bgm");
                StepResult::default()
            }
            0x0B => {
                let Some(target) = decoded_i64(inst, "target") else {
                    return self.fail("vm.malformed_instruction", "malformed 0x0B instruction");
                };
                if !self.valid_instruction_target(target) {
                    return self.fail(
                        "vm.invalid_jump_target",
                        format!("jump target 0x{target:X} is not an instruction start"),
                    );
                }
                self.pc = target as usize;
                self.emit("jump", map_of(vec![("target", json!(target))]));
                StepResult::default()
            }
            0x0C => self.handle_exec(inst),
            0x0D => self.compare(inst),
            0x0E | 0x0F => {
                let (Some(var_index), Some(target)) =
                    (decoded_i64(inst, "var_index"), decoded_i64(inst, "target"))
                else {
                    return self.fail(
                        "vm.malformed_instruction",
                        format!("malformed 0x{:02X} instruction", inst.opcode),
                    );
                };
                let value = match self.vars.get(var_index) {
                    Ok(v) => v,
                    Err(exc) => return self.fail("vm.branch_error", exc.to_string()),
                };
                let condition = if inst.opcode == 0x0E {
                    value != 0
                } else {
                    value == 0
                };
                if condition {
                    if !self.valid_instruction_target(target) {
                        return self.fail(
                            "vm.invalid_branch_target",
                            format!("branch target 0x{target:X} is not an instruction start"),
                        );
                    }
                    self.pc = target as usize;
                }
                self.emit(
                    "branch",
                    map_of(vec![
                        ("opcode", json!(inst.opcode)),
                        ("taken", json!(condition)),
                        ("variable", json!(var_index)),
                        ("value", json!(value)),
                        ("target", json!(target)),
                    ]),
                );
                StepResult::default()
            }
            0x10 => self.handle_call(inst),
            0x11 => {
                if !inst.payload.is_empty() {
                    return self.fail("vm.malformed_instruction", "0x11 takes no payload");
                }
                self.handle_return(inst)
            }
            0x12 => self.handle_save_position(inst),
            0x13 => {
                if !inst.payload.is_empty() {
                    return self.fail("vm.malformed_instruction", "0x13 takes no payload");
                }
                self.handle_restore_position(inst)
            }
            0x14 => self.handle_program(inst),
            0x15 => {
                let Some(title) = inst.decoded.get("title").and_then(Value::as_str) else {
                    return self.fail("vm.malformed_instruction", "malformed 0x15 instruction");
                };
                let expanded = match inst.decoded.get("title_raw").and_then(Value::as_str) {
                    Some(hex) => match decode_hex_bytes(hex) {
                        Some(raw) => self.expand_raw_display_text(&raw, title),
                        None => title.to_string(),
                    },
                    None => title.to_string(),
                };
                if let Some(obj) = self.save_metadata.as_object_mut() {
                    obj.insert("title".into(), json!(expanded));
                }
                self.emit(
                    "save_title",
                    map_of(vec![("title", json!(expanded))]),
                );
                StepResult::default()
            }
            0x16 => self.handle_scene(inst),
            0x17 => {
                if !inst.payload.is_empty() {
                    return self.fail("vm.malformed_instruction", "0x17 takes no payload");
                }
                let replay = match self.variable(ScriptVariable::Replay) {
                    Ok(v) => v,
                    Err(exc) => return self.fail("vm.replay_state_error", exc.to_string()),
                };
                if let Err(exc) = self.set_variable(ScriptVariable::DateDisplay, if replay != 0 { -1 } else { 0 }) {
                    return self.fail("vm.replay_state_error", exc.to_string());
                }
                let date_display = self.variable(ScriptVariable::DateDisplay).unwrap_or(0);
                self.emit(
                    "save_metadata",
                    map_of(vec![
                        ("action", json!("test_replay_state")),
                        ("date_display", json!(date_display)),
                    ]),
                );
                StepResult::default()
            }
            0x18 => {
                if !inst.payload.is_empty() {
                    return self.fail("vm.malformed_instruction", "0x18 takes no payload");
                }
                if let Err(exc) = self.set_variable(ScriptVariable::DateDisplay, -1) {
                    return self.fail("vm.save_metadata_error", exc.to_string());
                }
                if let Err(exc) = self.set_variable(ScriptVariable::Place, -1) {
                    return self.fail("vm.save_metadata_error", exc.to_string());
                }
                let date_display = self.variable(ScriptVariable::DateDisplay).unwrap_or(0);
                let place = self.variable(ScriptVariable::Place).unwrap_or(0);
                self.emit(
                    "save_metadata",
                    map_of(vec![
                        ("action", json!("refresh")),
                        ("date_display", json!(date_display)),
                        ("place", json!(place)),
                    ]),
                );
                StepResult::default()
            }
            0x19 => {
                self.last_save_point_position = Some(self.current_position);
                let Some(value) = decoded_i64(inst, "value") else {
                    return self.fail("vm.malformed_instruction", "malformed 0x19 instruction");
                };
                if let Some(obj) = self.save_metadata.as_object_mut() {
                    obj.insert("point_value".into(), json!(value));
                }
                self.emit(
                    "save_point",
                    map_of(vec![
                        ("value", json!(value)),
                        (
                            "script_index",
                            self.script_index.map(|v| json!(v)).unwrap_or(Value::Null),
                        ),
                        ("position", json!(self.current_position)),
                        ("pc", json!(self.pc)),
                    ]),
                );
                StepResult::default()
            }
            0x1A => self.handle_follow(inst),
            0x1B => {
                let Some(count) = decoded_i64(inst, "count") else {
                    return self.fail("vm.malformed_instruction", "malformed 0x1B instruction");
                };
                if !inst.decoded.contains_key("file_indices") {
                    return self.fail("vm.malformed_instruction", "malformed 0x1B instruction");
                }
                let indices = decoded_i64_vec(inst, "file_indices");
                if count < 0 || count as usize != indices.len() {
                    return self.fail("vm.malformed_instruction", "malformed 0x1B instruction");
                }
                if count == 0 {
                    self.stop_voice_bank_command("script_voice_0");
                    return StepResult::default();
                }
                if self.voice_fast_forward_suppressed() {
                    self.emit(
                        "voice",
                        map_of(vec![
                            ("action", json!("suppressed")),
                            ("suppressed", json!(true)),
                            ("reason", json!("fast_forward_stop_voice")),
                            ("source", json!("script_voice")),
                            ("voices", json!(indices)),
                        ]),
                    );
                    return StepResult::default();
                }
                let entries: Vec<(String, Option<i64>)> = indices
                    .into_iter()
                    .map(|index| (String::new(), Some(index)))
                    .collect();
                match self.start_voice_list(&entries, "script_voice", None, None) {
                    Ok(()) => StepResult::default(),
                    Err(message) => self.fail("vm.script_voice_error", message),
                }
            }
            0x1C => {
                if !inst.payload.is_empty() {
                    return self.fail("vm.malformed_instruction", "0x1C takes no payload");
                }
                StepResult::default()
            }
            0x02 | 0x03 => self.fail(
                "vm.unknown_opcode",
                format!(
                    "opcode 0x{:02X} is recognised but its behaviour is unknown",
                    inst.opcode
                ),
            ),
            _ => self.fail(
                "vm.invalid_opcode",
                format!("opcode 0x{:02X} is not supported by the VM", inst.opcode),
            ),
        }
    }

    pub fn step(&mut self) -> StepResult {
        if self.script.is_none() {
            return self.fail("vm.no_script", "no script is loaded");
        }
        let inst_index = self.instructions_by_offset.get(&self.pc).copied();
        let Some(inst_index) = inst_index else {
            return self.fail(
                "vm.invalid_pc",
                format!("PC 0x{:X} is not an instruction start", self.pc),
            );
        };
        let Some(inst) = self
            .script
            .as_ref()
            .and_then(|script| script.instructions.get(inst_index))
            .cloned()
        else {
            return self.fail(
                "vm.invalid_pc",
                format!("PC 0x{:X} has no loaded instruction", self.pc),
            );
        };
        if inst.opcode < 1 || inst.opcode > 28 {
            return self.fail(
                "vm.invalid_opcode",
                format!("opcode 0x{:02X} is outside valid range 1..28", inst.opcode),
            );
        }
        self.current_position = self.pc;
        self.next_pc = self.pc + inst.length as usize;
        self.pc = self.next_pc;
        let result = self.handle_command(&inst);
        // Restoring ends at the first stop; a layer update is one.
        if result.status != 0 || inst.opcode == 0x06 {
            self.scene.restoring = false;
        }
        self.last_status = result.status;
        result
    }

    fn script_ref(&self) -> Option<Value> {
        self.script.as_ref().map(|_| {
            json!({
                "script_index": self.script_index,
                "script_name": self.script_name,
                "script_path": self.script_path,
            })
        })
    }

    pub fn export_state(&self) -> Value {
        let layer_state: Map<String, Value> = self
            .layer_state
            .iter()
            .map(|(slot, record)| (slot.to_string(), record_to_json(record)))
            .collect();
        let program_flags: Map<String, Value> = self
            .program_state_flags
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        let mut program_table_export = self.program_table.clone();
        if program_table_export.len() < 32 {
            program_table_export.resize(32, 0);
        }
        program_table_export[0] = self.first_program_word & 0xFFFF;
        let mut state = json!({
            "format": "kaguya-headless-state-v1",
            "variable_layout": self.vars.layout.name,
            "tick": self.tick,
            "script": self.script_ref(),
            "pc": self.pc,
            "position": self.current_position,
            "variables": self.vars.snapshot(),
            "layer_state": Value::Object(layer_state),
            "layer_runtime_state": Value::Object(
                self.layer_runtime_state
                    .iter()
                    .map(|(slot, state)| (slot.to_string(), state.to_json()))
                    .collect()
            ),
            "layer_update_state": Value::Object(
                self.layer_runtime_state
                    .iter()
                    .map(|(slot, state)| (slot.to_string(), state.to_json()))
                    .collect()
            ),
            "flag_array": Value::Object(
                self.flag_array
                    .iter()
                    .map(|(slot, value)| (slot.to_string(), json!(value)))
                    .collect()
            ),
            "audio_state": self.audio_state.to_json(),
            "options_bitmask": self.options_bitmask,
            "current_line_read": self.current_line_read,
            "current_music": self.current_music,
            "current_text": self.current_text,
            "current_menu": self.current_menu,
            "last_menu": self.last_menu,
            "current_command": self.current_command,
            "last_save_point_position": self.last_save_point_position,
            "save_metadata": self.save_metadata,
            "registered_scenes": self.registered_scenes,
            "vm_flags": self.vm_flags,
            "shared_option_bits": self.shared_option_bits,
            "shared_setting_value": self.shared_setting_value,
            "shared_skip_movies": self.shared_skip_movies,
            "shared_skip_flags": self.shared_skip_flags,
            "map_context": self.map_context,
            "skip_gate_lock": self.skip_gate_lock,
            "text_voice_presented": self.text_voice_presented,
            "last_line_counter": self.last_line_counter,
            "load_replay_state": self.load_replay_state,
            "program_table": program_table_export,
            "program_state_flags": Value::Object(program_flags),
            "background_field": self.background_field,
            "motion_value": self.scene.motion.value(),
            "read_choices": self.scene.read_choices.iter().copied().collect::<Vec<_>>(),
            "call_stack": self.call_stack.iter().map(frame_to_json).collect::<Vec<_>>(),
            "position_stack": self.position_stack.iter().map(frame_to_json).collect::<Vec<_>>(),
        });
        // Saved before a restored position has run, as by a save import.
        if self.scene.restoring {
            state["restore_pending"] = json!(true);
        }
        state
    }

    fn restore_int_key_map(
        data: &Value,
        value_as_int: bool,
        keep_string_keys: bool,
    ) -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        if let Some(obj) = data.as_object() {
            for (key, value) in obj {
                let normalized = key.clone();
                if keep_string_keys || normalized.parse::<i64>().is_err() {
                    out.insert(normalized, value.clone());
                } else {
                    let num = normalized.parse::<i64>().unwrap_or(0);
                    let stored = if value_as_int {
                        value
                            .as_i64()
                            .map(|v| json!(v))
                            .unwrap_or_else(|| value.clone())
                    } else {
                        value.clone()
                    };
                    out.insert(num.to_string(), stored);
                }
            }
        }
        out
    }

    fn frame_from_json(&self, data: &Value) -> Result<CallFrame> {
        let mut local_diags = Vec::new();
        let script_index = val_i64(data, "script_index").map(|v| v as i32);
        let script_name = val_str(data, "script_name").map(|s| s.to_string());
        let script_path = val_str(data, "script_path")
            .filter(|s| !s.is_empty())
            .map(|s| s.to_string());
        let script = if let Some(path) = &script_path {
            self.game
                .load_script_file(path, Some(&mut local_diags))
                .map_err(|exc| {
                    KaguyaError::Vm(format!("could not restore call frame script: {exc}"))
                })?
        } else if let Some(index) = script_index {
            self.game
                .load_script_by_files_index(index, Some(&mut local_diags))
                .map_err(|exc| {
                    KaguyaError::Vm(format!("could not restore call frame script: {exc}"))
                })?
        } else if let Some(name) = &script_name {
            let (script, _, _) = self
                .game
                .load_script_by_entry_name(name, Some(&mut local_diags))
                .map_err(|exc| {
                    KaguyaError::Vm(format!("could not restore call frame script: {exc}"))
                })?;
            script
        } else {
            return Err(KaguyaError::Vm(
                "incomplete call frame script reference".into(),
            ));
        };
        let return_pc_raw = val_i64(data, "return_pc")
            .ok_or_else(|| KaguyaError::Vm("call frame missing return_pc".into()))?;
        if return_pc_raw < 0 || return_pc_raw > i64::from(i32::MAX) {
            return Err(KaguyaError::Vm(format!(
                "call frame return_pc {return_pc_raw} is outside supported range"
            )));
        }
        let return_pc = return_pc_raw as usize;
        Ok(CallFrame {
            script,
            script_index,
            script_name,
            return_pc,
            script_path,
        })
    }

    pub fn import_runtime_state(&mut self, state: &Value, check_layout: bool) -> Result<()> {
        let state = &crate::legacy_keys::upgrade_state(state);
        if state.get("format").and_then(Value::as_str) != Some("kaguya-headless-state-v1") {
            return Err(KaguyaError::Vm("unsupported saved-state format".into()));
        }
        if check_layout {
            if let Some(saved_layout) = state.get("variable_layout").and_then(Value::as_str) {
                if saved_layout != self.vars.layout.name {
                    return Err(KaguyaError::Vm(format!(
                        "saved state variable layout {saved_layout:?} does not match runtime layout {:?}",
                        self.vars.layout.name
                    )));
                }
            }
        }
        self.scene.restoring = false;
        self.scene.replay_first_text = false;
        self.tick = val_i64(state, "tick").unwrap_or(0);
        let raw_vars = state
            .get("variables")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let mut parsed_vars = Vec::with_capacity(raw_vars.len());
        for item in raw_vars {
            let value = item.as_i64().ok_or_else(|| {
                KaguyaError::Vm("saved state contains non-integer variables".into())
            })?;
            parsed_vars.push(to_i32(value));
        }
        self.vars.restore(&parsed_vars)?;
        let mut layer_state = BTreeMap::new();
        if let Some(obj) = state.get("layer_state").and_then(Value::as_object) {
            for (slot, record) in obj {
                let slot_idx: i32 = slot.parse().unwrap_or(0);
                layer_state.insert(slot_idx, record_from_json(record)?);
            }
        }
        self.layer_state = layer_state;
        let mut layer_runtime_state = BTreeMap::new();
        if let Some(obj) = state
            .get("layer_update_state")
            .or_else(|| state.get("layer_runtime_state"))
            .and_then(Value::as_object)
        {
            for (slot, item) in obj {
                if let Ok(slot_idx) = slot.parse::<i32>() {
                    layer_runtime_state.insert(slot_idx, LayerUpdateState::from_json(item));
                }
            }
        }
        self.layer_runtime_state = layer_runtime_state;
        self.flag_array.clear();
        if let Some(obj) = state.get("flag_array").and_then(Value::as_object) {
            for (key, value) in obj {
                if let Ok(index) = key.parse::<i32>() {
                    self.flag_array
                        .insert(index, value.as_bool().unwrap_or(false));
                }
            }
        }
        let audio = state.get("audio_state").cloned().unwrap_or(json!({}));
        let first_data = audio
            .get("se_first_bank")
            .or_else(|| audio.get("se_channels"))
            .cloned()
            .unwrap_or(json!({}));
        let second_data = audio.get("se_second_bank").cloned().unwrap_or(json!({}));
        let third_data = audio.get("se_third_bank").cloned().unwrap_or(json!({}));
        let voice_bank_data = audio.get("voice_bank").cloned().unwrap_or(json!({}));
        let first_map_data = audio.get("first_bank_map").cloned().unwrap_or(json!({}));
        let slots_data = audio.get("text_slots").cloned().unwrap_or(json!({}));
        let mut audio_state = AudioState::default();
        audio_state.bgm = audio.get("bgm").cloned().filter(|v| !v.is_null());
        audio_state.muted_bgm = audio.get("muted_bgm").cloned();
        for (k, v) in Self::restore_int_key_map(&first_data, false, false) {
            if let Ok(idx) = k.parse::<i32>() {
                audio_state.se_first_bank.insert(idx, v);
            }
        }
        for (k, v) in Self::restore_int_key_map(&second_data, false, false) {
            if let Ok(idx) = k.parse::<i32>() {
                audio_state.se_second_bank.insert(idx, v);
            }
        }
        for (k, v) in Self::restore_int_key_map(&third_data, false, false) {
            if let Ok(idx) = k.parse::<i32>() {
                audio_state.se_third_bank.insert(idx, v);
            }
        }
        for (k, v) in Self::restore_int_key_map(&voice_bank_data, false, false) {
            if let Ok(idx) = k.parse::<i32>() {
                audio_state.voice_bank.insert(idx, v);
            }
        }
        for (k, v) in Self::restore_int_key_map(&first_map_data, false, false) {
            if let Ok(idx) = k.parse::<i32>() {
                audio_state.first_bank_map.insert(idx, v);
            }
        }
        for (k, v) in Self::restore_int_key_map(&slots_data, false, true) {
            audio_state.text_slots.insert(k, v);
        }
        audio_state.script_voices = audio
            .get("script_voices")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        audio_state.voice = audio.get("voice").cloned().filter(|v| !v.is_null());
        self.audio_state = audio_state;
        if let Some(options) = state.get("options_bitmask").and_then(Value::as_u64) {
            self.options_bitmask = options as u32;
        }
        if let Some(read) = state.get("current_line_read").and_then(Value::as_bool) {
            self.current_line_read = read;
        }
        self.current_music = state
            .get("current_music")
            .and_then(Value::as_str)
            .map(|s| s.to_string());
        self.current_text = state.get("current_text").cloned().filter(|v| !v.is_null());
        self.current_menu = state.get("current_menu").cloned().filter(|v| !v.is_null());
        // Only what the loaded state shows counts as displayed since loading.
        let shown = |value: &Option<Value>, key: &str| {
            let body = value.as_ref()?.get(key)?.as_str()?;
            Some(body.to_string()).filter(|body| !body.is_empty())
        };
        self.last_message_body = shown(&self.current_text, "text")
            .or_else(|| shown(&self.current_menu, "prompt"));
        self.last_menu = state.get("last_menu").cloned().filter(|v| !v.is_null());
        self.current_command = val_i64(state, "current_command").map(|v| v as i32);
        self.last_save_point_position = state
            .get("last_save_point_position")
            .and_then(Value::as_u64)
            .map(|v| v as usize);
        self.save_metadata = state
            .get("save_metadata")
            .cloned()
            .unwrap_or(json!({"title": null, "point_value": null}));
        self.registered_scenes = state
            .get("registered_scenes")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_i64)
                    .map(|v| v as i32)
                    .collect()
            })
            .unwrap_or_default();
        self.vm_flags = val_i64(state, "vm_flags").unwrap_or(0) as i32;
        self.shared_option_bits =
            (val_i64(state, "shared_option_bits").unwrap_or(0) & 0xFF) as i32;
        self.shared_setting_value =
            (val_i64(state, "shared_setting_value").unwrap_or(0) & 0xFF) as i32;
        self.shared_skip_movies =
            (val_i64(state, "shared_skip_movies").unwrap_or(0) & 0xFF) as i32;
        self.shared_skip_flags = val_i64(state, "shared_skip_flags").unwrap_or(0) as i32;
        self.map_context = val_i64(state, "map_context").unwrap_or(0) as i32;
        self.skip_gate_lock = val_i64(state, "skip_gate_lock").unwrap_or(0) as i32;
        self.text_voice_presented = state
            .get("text_voice_presented")
            .and_then(Value::as_bool)
            .unwrap_or(true);
        self.pending_presentation_voices = self
            .current_text
            .as_ref()
            .or_else(|| self.current_menu.as_ref())
            .and_then(|v| v.get("voices"))
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default();
        self.last_line_counter = val_i64(state, "last_line_counter");
        self.load_replay_state = state
            .get("load_replay_state")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut program_table: Vec<i32> = state
            .get("program_table")
            .and_then(Value::as_array)
            .map(|a| {
                a.iter()
                    .take(32)
                    .filter_map(Value::as_i64)
                    .map(|v| (v & 0xFFFF) as i32)
                    .collect()
            })
            .unwrap_or_default();
        program_table.resize(32, 0);
        self.first_program_word = program_table[0];
        self.program_table = program_table;
        if let Some(obj) = state.get("program_state_flags").and_then(Value::as_object) {
            self.program_state_flags = obj.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
        } else {
            self.program_state_flags.clear();
        }
        self.background_field = val_i64(state, "background_field").unwrap_or(-1) as i32;
        self.scene.motion = CyclicMotion::default();
        self.scene
            .motion
            .set(val_i64(state, "motion_value").unwrap_or(-1) as i32);
        // Read state is global: a load adds to it.
        if let Some(list) = state.get("read_choices").and_then(Value::as_array) {
            self.scene
                .read_choices
                .extend(list.iter().filter_map(Value::as_i64));
        }
        self.scene.animations.clear();
        self.scene.transition_old = None;
        const MAX_SAVED_FRAMES: usize = 10_000;
        let mut call_stack = Vec::new();
        if let Some(frames) = state.get("call_stack").and_then(Value::as_array) {
            if frames.len() > MAX_SAVED_FRAMES {
                return Err(KaguyaError::Vm(format!(
                    "saved call_stack has {} frames; maximum is {MAX_SAVED_FRAMES}",
                    frames.len()
                )));
            }
            for frame in frames {
                call_stack.push(self.frame_from_json(frame)?);
            }
        }
        let mut position_stack = Vec::new();
        if let Some(frames) = state.get("position_stack").and_then(Value::as_array) {
            if frames.len() > MAX_SAVED_FRAMES {
                return Err(KaguyaError::Vm(format!(
                    "saved position_stack has {} frames; maximum is {MAX_SAVED_FRAMES}",
                    frames.len()
                )));
            }
            for frame in frames {
                position_stack.push(self.frame_from_json(frame)?);
            }
        }
        self.call_stack = call_stack;
        self.position_stack = position_stack;
        Ok(())
    }

    pub fn import_state(&mut self, state: &Value) -> Result<()> {
        self.import_runtime_state(state, true)?;
        let script_ref = state
            .get("script")
            .cloned()
            .filter(|v| !v.is_null())
            .ok_or_else(|| KaguyaError::Vm("saved state has no script reference".into()))?;
        let pc = val_i64(state, "pc")
            .ok_or_else(|| KaguyaError::Vm("saved state is missing the pc field".into()))?;
        self.load_ref(&script_ref, pc as usize)?;
        self.mark_resumed_from_load();
        self.current_position = val_i64(state, "position").unwrap_or(self.pc as i64) as usize;
        // Earlier versions wrote imported original saves before running them
        // and without the marker.
        let runtime = state.get("runtime");
        let not_run = self.current_position == self.pc
            && runtime.and_then(|r| r.get("startup_mode")).and_then(Value::as_str) == Some("load")
            && runtime.and_then(|r| r.get("steps")).and_then(Value::as_u64) == Some(0);
        if not_run || state.get("restore_pending").and_then(Value::as_bool) == Some(true) {
            self.stop_scene_sounds();
            self.scene.restoring = true;
        } else {
            self.restore_saved_line_scene();
        }
        Ok(())
    }

    /// A game was resumed: menus start without a preselection.
    pub fn mark_resumed_from_load(&mut self) {
        self.scene.resumed_from_load = true;
        if let Some(Value::Object(menu)) = self.current_menu.as_mut() {
            menu.insert("preselected".into(), Value::Null);
        }
        self.report_missing_pictures();
    }

    fn remember_message_body(&mut self, body: &str) {
        if !body.is_empty() {
            self.last_message_body = Some(body.to_string());
        }
    }

    pub fn reset_for_new_game(&mut self) -> Result<()> {
        self.vars = self.vars.clone_fresh()?;
        self.layer_state.clear();
        self.layer_runtime_state.clear();
        self.flag_array.clear();
        self.map_context = 0;
        self.shared_skip_flags = 0;
        self.audio_state = AudioState::default();
        self.current_text = None;
        self.current_menu = None;
        self.last_menu = None;
        self.current_command = None;
        self.pending_presentation_voices.clear();
        self.text_voice_presented = true;
        self.last_line_counter = None;
        self.scene_from_last_text = false;
        self.save_metadata = json!({"title": null, "point_value": null});
        self.last_message_body = None;
        self.registered_scenes.clear();
        self.vm_flags = 0;
        // Program words and option bits persist; new-game reset only
        // clears scene flags and runtime state.
        self.program_state_flags.clear();
        self.background_field = -1;
        self.scene.motion = CyclicMotion::default();
        self.scene.animations.clear();
        self.scene.transition_old = None;
        self.scene.resumed_from_load = false;
        self.scene.load_resume_pending = false;
        self.scene.restoring = false;
        self.scene.replay_first_text = false;
        self.call_stack.clear();
        self.position_stack.clear();
        self.load_replay_state = false;
        self.resume_position_unit_noted = false;
        self.last_save_point_position = None;
        self.option_bits_noted = false;
        self.audio_gate_active = false;
        self.skip_gate_lock = 0;
        Ok(())
    }

    /// After a replay every script variable is 0 and no script position or
    /// call return is remembered. Registered scenes stay.
    pub fn clear_after_scene_replay(&mut self) {
        self.vars.values.fill(0);
        self.call_stack.clear();
        self.position_stack.clear();
        self.last_save_point_position = None;
    }

    pub fn copy_global_prologue_word_to_variable(&mut self) -> i32 {
        let value = to_i32(i64::from(self.first_program_word & 0xFFFF));
        let _ = self.set_variable(ScriptVariable::PrologueSeen, i64::from(value));
        value
    }

    pub(crate) fn restore_ref(&mut self, script_ref: &Value, start_pc: usize) -> Result<()> {
        self.load_ref(script_ref, start_pc)
    }

    pub fn variable_snapshot(&self) -> Value {
        let terms: Map<String, Value> = ScriptVariable::ALL
            .iter()
            .map(|variable| {
                let index = variable.index(&self.vars.layout);
                (index.to_string(), json!(variable.term()))
            })
            .collect();
        json!({
            "layout": self.vars.layout.name,
            "count": self.vars.values.len(),
            "capacity": self.vars.values.len(),
            "max_count": self.vars.max_count,
            "generic_end": self.vars.layout.generic_end,
            "documented_table_count": self.vars.layout.count,
            "values": self.vars.snapshot(),
            "terms": Value::Object(terms),
        })
    }
}

fn record_to_json(record: &LayerRecord) -> Value {
    let hex = |data: &[u8]| {
        let mut out = String::with_capacity(data.len() * 2);
        for b in data {
            out.push_str(&format!("{b:02x}"));
        }
        out
    };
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
        "raw": hex(&record.raw),
        "filter_kind": record.filter_kind,
        "filter_params": record.filter_params,
        "trailer": record.trailer.as_ref().map(|d| hex(d)),
        "mode": record.mode,
        "constant": record.constant,
        "values": record.values.map(|(a, b, c)| json!([a, b, c])),
    })
}

fn parse_hex_bytes(value: &str) -> Vec<u8> {
    if value.len() % 2 != 0 {
        return Vec::new();
    }
    (0..value.len())
        .step_by(2)
        .filter_map(|i| u8::from_str_radix(&value[i..i + 2], 16).ok())
        .collect()
}

fn record_from_json(data: &Value) -> Result<LayerRecord> {
    let tag = val_i64(data, "tag")
        .ok_or_else(|| KaguyaError::Vm("layer record missing tag".into()))? as u16;
    let layer_group = val_i64(data, "layer_group").unwrap_or(0) as u16;
    let flags = val_i64(data, "flags").unwrap_or(0) as u16;
    let layer = val_i64(data, "layer").unwrap_or(0) as u8;
    let values = data.get("values").and_then(Value::as_array).and_then(|a| {
        if a.len() >= 3 {
            Some((
                a[0].as_i64().unwrap_or(0) as i32,
                a[1].as_i64().unwrap_or(0) as i32,
                a[2].as_i64().unwrap_or(0) as i32,
            ))
        } else {
            None
        }
    });
    let filter_kind = val_i64(data, "filter_kind")
        .map(|v| v as i8)
        .or_else(|| val_i64(data, "mode").map(|v| v as u8 as i8))
        .unwrap_or(0);
    let filter_params: Vec<u32> = data
        .get("filter_params")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(Value::as_i64)
                .map(|v| v as u32)
                .collect()
        })
        .unwrap_or_else(|| {
            values
                .map(|(a, b, c)| vec![a as u32, b as u32, c as u32])
                .unwrap_or_default()
        });
    Ok(LayerRecord {
        offset: val_i64(data, "offset").unwrap_or(0) as usize,
        tag,
        layer_group,
        flags,
        layer,
        x: val_i64(data, "x").unwrap_or(0) as i16,
        y: val_i64(data, "y").unwrap_or(0) as i16,
        reserved: val_i64(data, "reserved").unwrap_or(0) as u8,
        record_size: val_i64(data, "record_size").unwrap_or(if tag == 0x1A { 26 } else { 14 })
            as usize,
        raw: parse_hex_bytes(val_str(data, "raw").unwrap_or("")),
        filter_kind,
        filter_params,
        trailer: val_str(data, "trailer").map(parse_hex_bytes),
        mode: val_i64(data, "mode").map(|v| v as u8),
        constant: val_i64(data, "constant").map(|v| v as u8),
        values,
    })
}
