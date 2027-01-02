//! Headless scene controller and deterministic 60 Hz run loop.

use std::rc::Rc;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::Path;

use serde_json::{Map, Value, json};

use crate::variables::ScriptVariable;
use crate::alp::Image;
use crate::audio::{AudioSettings, extract_audio_settings};
use crate::binary::{Diagnostic, KaguyaError, Result, diagnostics_to_json};
use crate::controller::resolve_controller_status;
use crate::fonts::TextRenderer;
use crate::game::Game;
use crate::input::{InputState, ClickAssignments};
use crate::system::{
    BacklogModalLifecycle, GalleryPageController, ScribblePageState, PostLoadState, MapCompletion,
    MapScreenState, SelectionMenuState, TitleScreenState, TitleStateAction, HostCommand,
    title_action_scene_key,
};
use crate::message::{EncodingErrorPolicy, TextDecodeConfig};
use crate::original_save::{
    OriginalSaveDat, OriginalSaveLoadInfo, ORIGINAL_SAVE_VARIABLE_COUNT,
    resolve_original_import_save_point_with_script,
};
use crate::params::SequenceCommand;
use crate::picture_choice;
use crate::persistence::SlotFamily;
use crate::render::{FrameBuffer, MenuHitRegion, RenderHooks, compose_scene_with_hooks};
use crate::scr::Script;
use crate::ui::{UITheme, extract_ui_theme};
use crate::vm::{EffectClass, Event, VM, VMOptions, SceneEnd};

#[derive(Debug, Clone)]
pub struct RuntimeOptions {
    pub menu_inputs: Vec<i32>,
    pub auto_menu_choice: Option<i32>,
    pub text_delay_frames: i32,
    pub stub_status_frames: i32,
    pub rng_seed: u64,
    pub variable_count: Option<usize>,
    pub variable_layout: Option<String>,
    pub menu_selected_index: i32,
    pub animation_fps: f64,
    pub message_encoding: String,
    pub encoding_error_policy: EncodingErrorPolicy,
    pub options_bitmask: u32,
    pub voice_repeat: bool,
}

impl Default for RuntimeOptions {
    fn default() -> Self {
        Self {
            menu_inputs: Vec::new(),
            auto_menu_choice: None,
            text_delay_frames: 0,
            stub_status_frames: 0,
            rng_seed: 0,
            variable_count: None,
            variable_layout: None,
            menu_selected_index: 0,
            animation_fps: 12.0,
            message_encoding: crate::message::DEFAULT_MESSAGE_ENCODING.into(),
            encoding_error_policy: EncodingErrorPolicy::Replace,
            options_bitmask: crate::audio::DEFAULT_OPTIONS_BITMASK,
            voice_repeat: false,
        }
    }
}

impl RuntimeOptions {
    pub fn default_with_auto() -> Self {
        Self {
            auto_menu_choice: Some(0),
            stub_status_frames: 1,
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct StartupOptions {
    pub script_spec: Option<String>,
    pub startup_mode: String,
    pub replay_script: Option<i32>,
    pub replay_offset: Option<i32>,
    pub build_profile: Option<String>,
    pub variable_layout: Option<String>,
}

#[derive(Debug, Clone)]
pub struct RunResult {
    pub reason: String,
    pub steps: u64,
    pub ticks: i64,
    pub time: f64,
    pub ended: bool,
    pub error: Option<String>,
}

impl RunResult {
    pub fn as_json(&self) -> Value {
        json!({
            "reason": self.reason,
            "steps": self.steps,
            "ticks": self.ticks,
            "time": self.time,
            "ended": self.ended,
            "error": self.error,
        })
    }
}

#[derive(Debug, Clone)]
pub struct EndingSequenceState {
    pub name: String,
    pub commands: Vec<SequenceCommand>,
    pub command_index: usize,
    pub wait_frames: i32,
    pub transition_remaining: i32,
    pub transition_total: i32,
    pub transition_style: Option<String>,
    pub transition_asset: Option<String>,
    pub loaded_image_name: Option<String>,
    pub loaded_image: Option<Image>,
    pub presented_image_name: Option<String>,
    pub presented_image: Option<Image>,
    pub frames_elapsed: i64,
    pub fallback: bool,
}

impl EndingSequenceState {
    pub fn to_json(&self) -> Value {
        json!({
            "active": true,
            "name": self.name,
            "command_index": self.command_index,
            "command_count": self.commands.len(),
            "wait_frames": self.wait_frames,
            "transition_remaining": self.transition_remaining,
            "transition_total": self.transition_total,
            "transition_style": self.transition_style,
            "transition_asset": self.transition_asset,
            "loaded_image": self.loaded_image_name,
            "presented_image": self.presented_image_name,
            "frames_elapsed": self.frames_elapsed,
            "fallback": self.fallback,
        })
    }
}

pub struct HeadlessRuntime {
    pub vm: VM,
    pub tick: i64,
    pub steps: u64,
    pub wait_frames: i32,
    pub ended: bool,
    pub last_reason: Option<String>,
    pub last_error: Option<String>,
    pub last_wait_state: Option<i32>,
    pub startup_mode: Option<String>,
    pub ui_assets: BTreeMap<String, Image>,
    pub ending_sequence: Option<EndingSequenceState>,
    pub last_ending_sequence: Option<Value>,
    pub ui_theme: UITheme,
    pub audio_settings: AudioSettings,
    pub options_bitmask: u32,
    pub voice_repeat: bool,
    pub voice_playing: bool,
    pub audio_driven: bool,
    pub fast_forwarding: bool,
    pub menu_selected_index: i32,
    pub controller_state: i32,
    pub last_controller_status: Option<i32>,
    pub click_assignments: ClickAssignments,
    pub skip_flags: i32,
    /// Old picture of the running effect, tagged with the effect's number.
    pub transition_old_frame: Option<Box<(u64, FrameBuffer)>>,
    pub auto_flags: i32,
    /// Values read by the auto-advance predicate. The defaults let an `--auto`
    /// run advance unless the caller or script overrides them.
    pub auto_hold: i32,
    pub line_ready: i32,
    /// Display-state read flag for the already-read text color.
    pub text_already_read: bool,
    /// Body glyphs of the current line to draw; `None` draws all of them.
    pub reveal_glyphs: Option<usize>,
    /// Last composed frame retained for transition old-screen snapshots.
    pub last_rendered_frame: Option<FrameBuffer>,
    /// System-screen and input state.
    pub selection_options: i32,
    pub option_bits: i32,
    pub confirm_leave_setting: i32,
    pub post_load_value: i32,
    pub spare_value: i32,
    pub mouse_preset: u8,
    pub overlay_visible: i32,
    pub title_value_a: i32,
    pub title_value_b: i32,
    pub selection_input_flag: i32,
    pub title_value_c: i32,
    pub title_flag_a: i32,
    pub title_flag_b: i32,
    pub title_flag_c: i32,
    pub title_flag_d: i32,
    pub title_flag_e: i32,
    pub title_flag_f: i32,
    pub overlay_flag_a: i32,
    pub overlay_flag_b: i32,
    pub modal_flag_a: i32,
    pub modal_flag_b: i32,
    pub session_flag: i32,
    pub save_chosen: i32,
    /// Configurable auto-delay callback; when None a nonzero `line_ready`
    /// satisfies it.
    pub auto_callback: Option<fn(i32) -> bool>,
    /// Optional per-title status 10/15 screen hooks.
    pub title_screen_hooks: BTreeSet<String>,
    pub queued_scenes: Vec<String>,
    pub selection_menu: SelectionMenuState,
    /// True while an interactive location map screen (program id 2) is open;
    /// original-format saves while it is open use the explicit save point
    /// before the calling program call.
    pub map_call_active: bool,
    /// Last status-13 selection advisory (script variable candidates only;
    /// never bound to locks/visibility).
    pub selection_advisory: Option<Value>,
    pub map_screen_state: MapScreenState,
    pub scribble_page: Option<ScribblePageState>,
    pub post_load: Option<PostLoadState>,
    pub last_post_load: Option<PostLoadState>,
    pub host_commands: Vec<HostCommand>,
    pub title_screen: TitleScreenState,
    pub gallery_page: GalleryPageController,
    pub backlog_modal: BacklogModalLifecycle,
    /// `ウィンドウ消去` hides the message/overlay UI until the next text advance.
    pub message_window_erased: bool,
    /// Picture button under the pointer, and whether it is held down.
    pub picture_pointer: Option<(u8, bool)>,
    /// Last voice play event observed from the VM (file/resolved_name metadata).
    pub last_voice_event: Option<Value>,
    /// Command-ID snapshot imported from an original build-D save (block 2).
    /// It is not merged into the global read state.
    pub original_read_command_ids: Vec<u32>,
    voice_event_cursor: usize,
    pub menu_inputs: Vec<i32>,
    pub auto_menu_choice: Option<i32>,
    pub text_delay_frames: i32,
    pub stub_status_frames: i32,
    pub animation_fps: f64,
}

fn load_runtime_ui_image(
    game: &Game,
    logical_name: &str,
    diagnostics: &mut Vec<Diagnostic>,
) -> Option<Image> {
    // Legacy no-colon resolution: `<stem>.vrm` maps to the same-stem entry in
    // the installed `vrm.arc` archive regardless of actual entry extension.
    let resolved = game.resolve_name(logical_name, None);
    if resolved.kind != "archive" && resolved.kind != "loose" {
        return None;
    }
    let mut local = Vec::new();
    match game.get_image(&resolved, &mut local) {
        Ok(image) => {
            diagnostics.extend(local);
            Some(Rc::unwrap_or_clone(image))
        }
        Err(exc) => {
            diagnostics.push(Diagnostic::new(
                "warning",
                "runtime.ui_asset_decode_failed",
                format!("could not decode UI asset {logical_name:?}: {exc}"),
                None,
            ));
            None
        }
    }
}

/// Load the UI `.vrm` logical assets into renderer slots.
/// Message frames are required for readable subtitles; optional bar/choice
/// assets are loaded only when present in `vrm.arc`.
fn load_runtime_ui_assets(
    game: &Game,
    out: &mut BTreeMap<String, Image>,
    diagnostics: &mut Vec<Diagnostic>,
) {
    let mut loaded = Vec::new();
    if let Some(image) = load_runtime_ui_image(game, "メッセ枠.vrm", diagnostics) {
        out.insert("message_frame".into(), image);
        loaded.push("message_frame <- メッセ枠.vrm".to_string());
    }
    if let Some(image) = load_runtime_ui_image(game, "メッセ枠2.vrm", diagnostics) {
        out.insert("message_frame_alt".into(), image);
        loaded.push("message_frame_alt <- メッセ枠2.vrm".to_string());
    } else if let Some(image) = load_runtime_ui_image(game, "メッセ枠3.vrm", diagnostics) {
        out.insert("message_frame_alt".into(), image);
        loaded.push("message_frame_alt <- メッセ枠3.vrm".to_string());
    }
    if let Some(image) = load_runtime_ui_image(game, "選択肢.vrm", diagnostics) {
        out.insert("choice_strip".into(), image);
        loaded.push("choice_strip <- 選択肢.vrm".to_string());
    }
    if let Some(image) = load_runtime_ui_image(game, "メニュー枠.vrm", diagnostics) {
        out.insert("menu_bar".into(), image);
        loaded.push("menu_bar <- メニュー枠.vrm".to_string());
    }
    if loaded.is_empty() {
        diagnostics.push(Diagnostic::new(
            "info",
            "runtime.ui_assets_unavailable",
            "no engine UI .vrm assets resolved from installed archives; overlay rendering falls back to colour tree window fill (white text may be low-contrast)",
            None,
        ));
    } else {
        diagnostics.push(Diagnostic::new(
            "info",
            "runtime.ui_assets_loaded",
            format!(
                "loaded engine UI .vrm assets via no-colon vrm stem lookup: {}",
                loaded.join(", ")
            ),
            None,
        ));
    }
}

impl HeadlessRuntime {
    pub fn new(game: Game, options: RuntimeOptions) -> Result<Self> {
        let layout_override = options
            .variable_layout
            .clone()
            .or_else(|| Some(game.variable_layout_name.clone()));
        let mut vm = VM::new(
            game,
            VMOptions {
                variable_count: options.variable_count,
                variable_layout: layout_override,
                rng_seed: options.rng_seed,
            },
        )?;
        let ui_theme = extract_ui_theme(&vm.game.params);
        let audio_settings = extract_audio_settings(&vm.game.params);
        vm.audio_settings = audio_settings.clone();
        vm.options_bitmask = options.options_bitmask;
        let mut ui_assets = BTreeMap::new();
        let mut ui_diags = Vec::new();
        load_runtime_ui_assets(&vm.game, &mut ui_assets, &mut ui_diags);
        vm.diagnostics.extend(ui_diags);
        Ok(Self {
            vm,
            tick: 0,
            steps: 0,
            wait_frames: 0,
            ended: false,
            last_reason: None,
            last_error: None,
            last_wait_state: None,
            startup_mode: None,
            ui_assets,
            ending_sequence: None,
            last_ending_sequence: None,
            ui_theme,
            audio_settings,
            options_bitmask: options.options_bitmask,
            voice_repeat: options.voice_repeat,
            voice_playing: false,
            audio_driven: false,
            fast_forwarding: false,
            menu_selected_index: options.menu_selected_index,
            controller_state: 0,
            last_controller_status: None,
            click_assignments: ClickAssignments::default(),
            skip_flags: 0,
            transition_old_frame: None,
            auto_flags: 0,
            auto_hold: 0,
            line_ready: 1,
            text_already_read: false,
            reveal_glyphs: None,
            last_rendered_frame: None,
            selection_options: 0,
            option_bits: 0,
            confirm_leave_setting: 1,
            post_load_value: 2,
            spare_value: 0x32,
            mouse_preset: 1,
            overlay_visible: 0,
            title_value_a: 0,
            title_value_b: 1,
            selection_input_flag: 0,
            title_value_c: 1,
            title_flag_a: 1,
            title_flag_b: 1,
            title_flag_c: 1,
            title_flag_d: 0,
            title_flag_e: 0,
            title_flag_f: 0,
            overlay_flag_a: 0,
            overlay_flag_b: 1,
            modal_flag_a: 0,
            modal_flag_b: 1,
            session_flag: 0,
            save_chosen: 0,
            auto_callback: None,
            title_screen_hooks: BTreeSet::new(),
            queued_scenes: Vec::new(),
            selection_menu: SelectionMenuState::new(),
            map_call_active: false,
            selection_advisory: None,
            map_screen_state: MapScreenState::new(),
            scribble_page: None,
            post_load: None,
            last_post_load: None,
            host_commands: Vec::new(),
            title_screen: TitleScreenState::new(),
            gallery_page: GalleryPageController::new(0, 1),
            backlog_modal: BacklogModalLifecycle::new(),
            message_window_erased: false,
            picture_pointer: None,
            last_voice_event: None,
            original_read_command_ids: Vec::new(),
            voice_event_cursor: 0,
            menu_inputs: options.menu_inputs,
            auto_menu_choice: options.auto_menu_choice,
            text_delay_frames: options.text_delay_frames.max(0),
            stub_status_frames: options.stub_status_frames.max(0),
            animation_fps: if options.animation_fps > 0.0 {
                options.animation_fps
            } else {
                12.0
            },
        })
    }

    pub fn from_game_dir(
        game_dir: impl AsRef<Path>,
        startup: StartupOptions,
        options: RuntimeOptions,
    ) -> Result<Self> {
        let text_config = TextDecodeConfig::new(
            options.message_encoding.clone(),
            options.encoding_error_policy,
        )?;
        let game = Game::load_with_text_options(
            game_dir,
            options
                .variable_layout
                .as_deref()
                .or(startup.variable_layout.as_deref()),
            startup.build_profile.as_deref(),
            &text_config,
        )?;
        let mut runtime = Self::new(game, options)?;
        if let Some(spec) = startup.script_spec.as_deref().filter(|s| !s.is_empty()) {
            runtime.load_script_spec(Some(spec))?;
        } else if startup.startup_mode == "load" || startup.replay_script.is_some() {
            let Some(script_index) = startup.replay_script else {
                return Err(KaguyaError::Value(
                    "load startup requires a replay script index".into(),
                ));
            };
            runtime.start_load_replay(script_index, startup.replay_offset.unwrap_or(0))?;
        } else {
            runtime.start_new_game(None)?;
        }
        Ok(runtime)
    }

    pub fn game(&self) -> &Game {
        &self.vm.game
    }

    pub fn diagnostics(&self) -> &[Diagnostic] {
        &self.vm.diagnostics
    }

    pub fn events(&self) -> &[Event] {
        &self.vm.events
    }

    /// Replace effective audio settings (native config/env overrides) and
    /// keep VM event volume evaluation in sync.
    pub fn set_audio_settings(&mut self, settings: AudioSettings) {
        self.vm.audio_settings = settings.clone();
        self.audio_settings = settings;
    }

    pub fn set_options_bitmask(&mut self, options: u32) {
        self.options_bitmask = options;
        self.vm.options_bitmask = options;
    }

    pub fn set_voice_repeat(&mut self, enabled: bool) {
        self.voice_repeat = enabled;
    }

    /// Fast-forwarding predicate: Ctrl forces it; skip mode fast-forwards only
    /// already-read lines when option bit 0 is set, otherwise every line.
    pub fn is_fast_forwarding(&self, ctrl_held: bool) -> bool {
        if ctrl_held {
            return true;
        }
        self.skip_mode_flag()
            && ((self.options_bitmask & crate::audio::OPTION_SKIP_ONLY_ALREADY_READ) == 0
                || self.text_already_read)
    }

    /// Synchronize options/read-state into the VM and stop voice/effects when
    /// fast-forwarding begins (bits 2 and 32).
    pub fn update_fast_forwarding(&mut self, fast_forwarding: bool) -> bool {
        self.vm.options_bitmask = self.options_bitmask;
        self.vm.current_line_read = self.text_already_read;
        let began = fast_forwarding && !self.fast_forwarding;
        self.fast_forwarding = fast_forwarding;
        if began {
            if (self.options_bitmask & crate::audio::OPTION_STOP_VOICE_FAST_FORWARD) != 0 {
                let had = self.vm.stop_voice_bank_command("fast_forward");
                self.vm.emit(
                    "fast_forward",
                    map_of(vec![
                        ("action", json!("stop_voice")),
                        ("had_voice", json!(had)),
                    ]),
                );
            }
            if (self.options_bitmask & crate::audio::OPTION_STOP_EFFECTS_FAST_FORWARD) != 0 {
                let had = self.vm.stop_se_banks_command("fast_forward");
                self.vm.emit(
                    "fast_forward",
                    map_of(vec![
                        ("action", json!("stop_effects")),
                        ("had_sounds", json!(had)),
                    ]),
                );
            }
        }
        began
    }

    /// Clear skip mode after a choice/map selection unless option bit 8 keeps it.
    pub fn after_choice_or_map_selection(&mut self) -> bool {
        if self.skip_mode_flag()
            && (self.options_bitmask & crate::audio::OPTION_CONTINUE_SKIP_AFTER_CHOICE) == 0
        {
            self.set_skip_mode_flag(false);
            self.vm.emit(
                "skip_mode_cleared",
                map_of(vec![("reason", json!("choice_or_map_selection"))]),
            );
            return true;
        }
        false
    }

    /// Whether the message window should be hidden because of options bit 16.
    pub fn voice_window_hidden(&self) -> bool {
        if (self.options_bitmask & crate::audio::OPTION_HIDE_WINDOW_DURING_VOICE) == 0 {
            return false;
        }
        let playing = if self.audio_driven {
            self.voice_playing
        } else {
            !self.vm.audio_state.voice_bank.is_empty()
        };
        playing
    }

    pub fn effective_skip_flags(&self) -> i32 {
        self.skip_flags | self.vm.shared_skip_flags
    }

    pub fn auto_mode_flag(&self) -> bool {
        self.auto_flags & 0x02 != 0
    }

    pub fn skip_mode_flag(&self) -> bool {
        self.effective_skip_flags() & 0x02 != 0
    }

    pub fn set_auto_mode_flag(&mut self, enabled: bool) {
        if enabled {
            self.auto_flags |= 0x02;
        } else {
            self.auto_flags &= !0x02;
        }
    }

    pub fn set_skip_mode_flag(&mut self, enabled: bool) {
        if enabled {
            self.skip_flags |= 0x02;
            self.vm.shared_skip_flags |= 0x02;
        } else {
            self.skip_flags &= !0x02;
            self.vm.shared_skip_flags &= !0x02;
        }
    }

    pub fn skip_stop_sounds_enabled(&self) -> bool {
        (self.vm.shared_option_bits | self.option_bits) & 0x04 != 0
    }

    /// Whether the auto delay has passed: the callback decides, and without one
    /// any nonzero value counts.
    pub fn auto_callback_ready(&self, value: i32) -> bool {
        match self.auto_callback {
            Some(callback) => callback(value),
            None => value != 0,
        }
    }

    pub fn set_auto_callback(&mut self, callback: Option<fn(i32) -> bool>) {
        self.auto_callback = callback;
    }

    /// Auto-advance readiness predicate (the delay itself is the callback).
    pub fn auto_advance_ready(&self, input: &InputState, any_sound_playing: bool) -> bool {
        if input.held(6) || input.ctrl_edge() {
            return false;
        }
        if self.effective_skip_flags() & 0x03 == 0x03 {
            return false;
        }
        if self.auto_flags & 0x02 == 0 {
            return false;
        }
        if self.auto_hold != 0 {
            return false;
        }
        if self.line_ready == 0 {
            return false;
        }
        if !self.auto_callback_ready(self.line_ready) {
            return false;
        }
        !any_sound_playing
    }

    /// Select mouse click assignment preset 0..5, storing it and emitting a
    /// structured event.
    pub fn select_click_preset(&mut self, preset: u8) -> bool {
        let Some(assignments) = ClickAssignments::for_preset(preset) else {
            return false;
        };
        self.mouse_preset = preset;
        self.click_assignments = assignments;
        self.vm.emit(
            "click_preset",
            map_of(vec![
                ("preset", json!(preset)),
                ("marker", json!(assignments.preset_marker)),
                ("mouse_preset", json!(preset)),
                ("assignments", assignments.to_json()),
            ]),
        );
        true
    }

    /// Queue a scene key.
    pub fn queue_scene_key(&mut self, screen_name: &str, source: &str) -> bool {
        if self.queued_scenes.iter().any(|name| name == screen_name) {
            return false;
        }
        self.queued_scenes.push(screen_name.to_string());
        self.vm.emit(
            "scene_queue",
            map_of(vec![
                ("screen_name", json!(screen_name)),
                ("source", json!(source)),
            ]),
        );
        true
    }

    pub fn take_queued_scenes(&mut self) -> Vec<String> {
        std::mem::take(&mut self.queued_scenes)
    }

    pub fn register_screen_hook(&mut self, screen_name: impl Into<String>) {
        self.title_screen_hooks.insert(screen_name.into());
    }

    pub fn has_screen_hook(&self, screen_name: &str) -> bool {
        self.title_screen_hooks.contains(screen_name)
    }

    pub fn dispatch_optional_screen_hook(&mut self, status: i32, screen_name: &str) -> bool {
        let registered = self.has_screen_hook(screen_name);
        self.vm.emit(
            "controller_optional_hook",
            map_of(vec![
                ("status", json!(status)),
                ("screen_name", json!(screen_name)),
                ("registered", json!(registered)),
                ("action", json!(if registered { "hook" } else { "optional_noop" })),
            ]),
        );
        if !registered {
            self.vm.add_diagnostic_simple(
                "runtime.optional_screen_hook_noop",
                format!(
                    "status {status} optional title hook {screen_name:?} is not registered; treating as immediate/no-op"
                ),
                "info",
            );
        }
        registered
    }

    /// Handle an action chosen on the selection menu.
    pub fn selection_menu_handle_action(&mut self, action: &str) -> Option<String> {
        let key = self.selection_menu.handle_action(action)?;
        self.save_chosen = self.selection_menu.save_chosen;
        self.queue_scene_key(&key, "selection_menu_action");
        Some(key)
    }

    pub fn enter_map_scene(&mut self) -> serde_json::Value {
        let old_skip_flags = self.skip_flags;
        let old_auto_flags = self.auto_flags;
        let shared = self.vm.shared_skip_flags;
        let (new_skip_flags, new_auto_flags, new_input_flag, page, new_overlay_visible) =
            self.map_screen_state
                .enter(old_skip_flags, old_auto_flags, shared);
        self.skip_flags = new_skip_flags;
        self.auto_flags = new_auto_flags;
        self.selection_input_flag = new_input_flag;
        self.overlay_visible = new_overlay_visible;
        let payload = map_of(vec![
            ("state", json!(self.map_screen_state.state)),
            ("skip_flags", json!(self.skip_flags)),
            ("auto_flags", json!(self.auto_flags)),
            ("selection_input_flag", json!(self.selection_input_flag)),
            ("page_place", json!(page)),
            ("shared_flags", json!(shared)),
            ("base_asset", json!(self.map_screen_state.base_asset_name())),
            ("locations", json!(self.map_screen_state.locations.len())),
            ("base_asset_contract", json!("1280x720 full-screen / per-location AP-2 hitcheck/click/target/lock title data")),
        ]);
        self.vm.emit("map_scene_enter", payload.clone());
        self.vm.add_diagnostic_simple(
            "app.map_scene_placeholder",
            "map screen entered: skip/auto flags kept to bit 2, overlay hidden; map art and result variables are title data",
            "info",
        );
        Value::Object(payload)
    }

    pub fn map_update_time(&mut self, raw: i32) -> (u8, bool) {
        let (index, out_of_range) = self.map_screen_state.update_time(raw);
        let base = self.map_screen_state.base_asset_name();
        self.vm.emit(
            "map_time_base",
            map_of(vec![
                ("raw_time", json!(raw)),
                ("time_index", json!(index)),
                ("out_of_range", json!(out_of_range)),
                ("base_asset", json!(base)),
            ]),
        );
        if out_of_range {
            self.vm.add_diagnostic_simple(
                "app.map_time_out_of_range",
                format!("map time variable {raw} outside 0..2; clamped to {index}"),
                "warning",
            );
        }
        (index, out_of_range)
    }

    pub fn map_queue_system_command(&mut self, command: &str) -> Option<String> {
        let key = self.map_screen_state.queue_system_command(command)?;
        self.queue_scene_key(&key, "map_command");
        Some(key)
    }

    pub fn map_add_location(&mut self, location: crate::system::MapLocation) {
        self.map_screen_state.add_location(location);
    }

    pub fn map_select_location(&mut self, id: i32) -> std::result::Result<(), String> {
        let result = self.map_screen_state.select_location(id);
        match &result {
            Ok(()) => {
                let selected = self.map_screen_state.locations.iter().find(|loc| loc.id == id);
                self.vm.emit(
                    "map_location_selected",
                    map_of(vec![
                        ("id", json!(id)),
                        (
                            "hitcheck_asset",
                            json!(selected.map(|l| l.hitcheck_asset.clone())),
                        ),
                        (
                            "target_asset",
                            json!(selected.map(|l| l.target_asset.clone())),
                        ),
                        (
                            "click_asset",
                            json!(selected.map(|l| l.click_asset.clone())),
                        ),
                    ]),
                );
            }
            Err(message) => {
                self.vm.add_diagnostic_simple(
                    "app.map_location_rejected",
                    message.clone(),
                    "warning",
                );
            }
        }
        result
    }

    pub fn complete_map_scene(&mut self) -> Option<MapCompletion> {
        let completion = self.map_screen_state.complete_selection()?;
        self.after_choice_or_map_selection();
        self.vm.emit(
            "map_complete",
            map_of(vec![
                ("location_id", json!(completion.location_id)),
                (
                    "result_write_branch_unknown",
                    json!(completion.result_write_branch_unknown),
                ),
                ("note", json!("which variable receives the selected location is title data; nothing was written")),
            ]),
        );
        self.vm.add_diagnostic_simple(
            "app.map_completion_result_unwritten",
            format!(
                "map selection completed for location {}; no result variable was written",
                completion.location_id
            ),
            "info",
        );
        Some(completion)
    }

    /// Open the status 16 modal page screen.
    pub fn begin_scribble_page(&mut self) -> Result<ScribblePageState> {
        let profile = self.vm.game.build_profile.clone();
        let resolved = resolve_controller_status(16, Some(profile.as_str()));
        let is_build_c_page = resolved
            .as_ref()
            .map(|info| info.action == "page_screen")
            .unwrap_or(false);
        if !is_build_c_page {
            self.vm.add_diagnostic_simple(
                "app.page_scene_unavailable",
                format!("status 16 page scene is unavailable for build profile {profile:?}"),
                "info",
            );
            return Err(KaguyaError::Value(format!(
                "status 16 page scene is unavailable for build profile {profile:?}"
            )));
        }
        let saved = self.overlay_visible;
        let mut state = ScribblePageState::construct(saved);
        self.overlay_visible = 0;
        let state0 = state.poll_dialog(true); // shows the dialog
        self.vm.emit(
            "scribble_page",
            map_of(vec![
                ("action", json!("construct_attach")),
                ("state", json!(state0)),
                ("background", json!(state.background)),
                ("saved_handoff", json!(saved)),
                ("overlay_visible", json!(self.overlay_visible)),
                ("selection_unsupported", json!(true)),
            ]),
        );
        self.vm.add_diagnostic_simple(
            "app.scribble_page_placeholder",
            "page screen opened with a bg_black.bgd placeholder and the overlay hidden; page contents and selection are title data",
            "info",
        );
        self.scribble_page = Some(state.clone());
        Ok(state)
    }

    pub fn poll_scribble_page_dialog(&mut self, dialog_busy: bool) -> Option<u8> {
        let state = self.scribble_page.as_mut()?;
        let new_state = state.poll_dialog(dialog_busy);
        let payload = state.to_json();
        self.vm.emit(
            "scribble_page",
            map_of(vec![
                ("action", json!("poll")),
                ("state", json!(new_state)),
                ("dialog_visible", json!(state.dialog_visible)),
                ("dialog_busy", json!(dialog_busy)),
            ]),
        );
        let _ = payload;
        Some(new_state)
    }

    pub fn finish_scribble_page(&mut self) -> Option<i32> {
        let mut state = self.scribble_page.take()?;
        let restored = state.restore_handoff();
        self.overlay_visible = restored;
        self.vm.emit(
            "scribble_page",
            map_of(vec![
                ("action", json!("restore_finish")),
                ("state", json!(state.state)),
                ("restored_handoff", json!(restored)),
                ("overlay_visible", json!(self.overlay_visible)),
            ]),
        );
        Some(restored)
    }

    pub fn request_host_command(&mut self, command: HostCommand) {
        self.host_commands.push(command);
        self.vm.emit(
            "host_command",
            map_of(vec![
                ("command", json!(format!("{command:?}"))),
            ]),
        );
    }

    /// Enter the title screen and reset the title-entry flags and the replay
    /// variable.
    pub fn enter_title_scene(&mut self) -> serde_json::Value {
        self.enter_title_scene_with_replay_variable(None)
    }

    pub fn enter_title_scene_with_replay_variable(
        &mut self,
        replay_variable: Option<i32>,
    ) -> serde_json::Value {
        let replay = match replay_variable {
            Some(index) if index >= 0 => self.vm.vars.get(i64::from(index)).unwrap_or(0),
            _ => self.vm.variable(ScriptVariable::Replay).unwrap_or(0) as i32,
        };
        let (new_skip_flags, new_value_c, new_flag_e, new_flag_f, new_flag_b) = self.title_screen.reset_for_entry(replay);
        self.title_screen.state = 0;
        // Title entry resets the overlay, skip, auto and title flags and sets the
        // replay variable to 0.
        self.overlay_visible = 0;
        self.title_value_a = 0;
        self.title_value_b = 1;
        self.selection_input_flag = 0;
        self.skip_flags = new_skip_flags;
        self.auto_flags = 0;
        self.title_value_c = new_value_c;
        self.title_flag_a = 1;
        self.title_flag_b = 1;
        self.title_flag_c = 1;
        self.title_flag_d = 0;
        self.title_flag_e = new_flag_e;
        self.title_flag_f = new_flag_f;
        self.overlay_flag_a = 0;
        self.overlay_flag_b = new_flag_b;
        self.modal_flag_a = 0;
        self.modal_flag_b = new_flag_b;
        if let Some(index) = replay_variable.filter(|index| *index >= 0) {
            let _ = self.vm.vars.set(i64::from(index), 0);
        } else {
            let _ = self.vm.set_variable(ScriptVariable::Replay, 0);
        }
        let payload = map_of(vec![
            ("state", json!(self.title_screen.state)),
            ("replay", json!(0)),
            ("replay_before", json!(replay)),
            ("replay_entry", json!(self.title_screen.replay_entry)),
            ("overlay_visible", json!(self.overlay_visible)),
            ("title_value_a", json!(self.title_value_a)),
            ("title_value_b", json!(self.title_value_b)),
            ("selection_input_flag", json!(self.selection_input_flag)),
            ("skip_flags", json!(self.skip_flags)),
            ("auto_flags", json!(self.auto_flags)),
            ("title_value_c", json!(self.title_value_c)),
            ("title_flag_a", json!(self.title_flag_a)),
            ("title_flag_b", json!(self.title_flag_b)),
            ("title_flag_c", json!(self.title_flag_c)),
            ("title_flag_d", json!(self.title_flag_d)),
            ("title_flag_e", json!(self.title_flag_e)),
            ("title_flag_f", json!(self.title_flag_f)),
            ("overlay_flag_a", json!(self.overlay_flag_a)),
            ("overlay_flag_b", json!(self.overlay_flag_b)),
            ("modal_flag_a", json!(self.modal_flag_a)),
            ("modal_flag_b", json!(self.modal_flag_b)),
            ("title_assets", json!("title-specific pack/discovery")),
        ]);
        self.vm.emit("title_scene_enter", payload.clone());
        Value::Object(payload)
    }

    pub fn apply_title_action(&mut self, action: TitleStateAction) -> Option<String> {
        let state = self.title_screen.enter_action(action);
        if action == TitleStateAction::ContinueLoad {
            self.session_flag = 0;
        }
        if action == TitleStateAction::NewGame {
            self.session_flag = 0;
        }
        let scene_key = title_action_scene_key(action).map(|key| key.to_string());
        if let Some(key) = &scene_key {
            self.queue_scene_key(key, "title_scene_action");
        }
        if action == TitleStateAction::ContinueLoad {
            // Continue also queues the load-after-processing screen key.
            self.queue_scene_key("after load", "title_post_load_helper");
        }
        self.vm.emit(
            "title_state_action",
            map_of(vec![
                ("action", json!(format!("{action:?}"))),
                ("state", json!(state)),
                ("scene_key", json!(scene_key)),
                (
                    "post_load_key",
                    json!(if action == TitleStateAction::ContinueLoad {
                        Some("after load")
                    } else {
                        None
                    }),
                ),
                ("replay_entry", json!(self.title_screen.replay_entry)),
            ]),
        );
        scene_key
    }

    /// Handle a window menu command. Mode commands queue scene keys; the
    /// others emit an event for the host screen to act on.
    pub fn handle_menu_command(
        &mut self,
        command: crate::system::MenuCommand,
    ) -> Option<crate::system::MenuCommand> {
        let scene_key = command.scene_key();
        if let Some(key) = scene_key {
            self.queue_scene_key(key, "menu_command");
        }
        self.vm.emit(
            "menu_command",
            map_of(vec![
                ("command", json!(command.as_str())),
                ("scene_key", json!(scene_key)),
                ("gui_label", json!(command.gui_command_label())),
            ]),
        );
        Some(command)
    }

    /// Begin the post-load progress/cleanup sequence for a completed load.
    pub fn start_post_load(&mut self, timestamp: impl Into<String>) -> PostLoadState {
        let mut state = PostLoadState::new(timestamp);
        state.post_load_value = self.post_load_value;
        self.post_load = Some(state.clone());
        self.emit_post_load(&state, "start");
        state
    }

    fn emit_post_load(&mut self, state: &PostLoadState, action: &str) {
        self.vm.emit(
            "post_load",
            map_of(vec![
                ("action", json!(action)),
                ("state", json!(state.state)),
                ("counter", json!(state.counter)),
                ("post_load_value", json!(state.post_load_value)),
                ("progress", json!(state.progress)),
                ("target", json!(state.target)),
                ("timestamp", json!(state.timestamp)),
                ("cleanup_runs", json!(state.cleanup_runs)),
            ]),
        );
    }

    /// Advance one post-load step; step 2 performs the cleanup (stops tracked
    /// sounds and emits a GUI/cursor refresh).
    pub fn advance_post_load(&mut self) -> Option<PostLoadState> {
        let mut state = self.post_load.take()?;
        let (new_state, cleaned) = state.step();
        if cleaned {
            let had_bgm = self.vm.audio_state.bgm.is_some();
            let had_voice = !self.vm.audio_state.voice_bank.is_empty()
                || self.vm.audio_state.voice.is_some();
            let had_se = !self.vm.audio_state.se_first_bank.is_empty()
                || !self.vm.audio_state.se_second_bank.is_empty()
                || !self.vm.audio_state.se_third_bank.is_empty();
            self.vm.stop_voice_bank_command("post_load_cleanup");
            self.vm.audio_state = Default::default();
            self.vm.emit(
                "post_load_cleanup",
                map_of(vec![
                    ("action", json!("reset_scene_sound_context")),
                    ("stopped_tracked_sounds", json!(true)),
                    ("stopped_bgm", json!(had_bgm)),
                    ("stopped_voice", json!(had_voice)),
                    ("stopped_se", json!(had_se)),
                    ("gui_cursor_refresh", json!(true)),
                    ("note", json!("scene sound state reset")),
                ]),
            );
        }
        self.emit_post_load(&state, if new_state == 4 { "complete" } else { "step" });
        if new_state == 4 {
            self.vm.add_diagnostic_simple(
                "app.post_load_complete",
                "post-load progress and cleanup completed",
                "info",
            );
            self.last_post_load = Some(state);
            self.post_load = None;
            return None;
        }
        self.post_load = Some(state.clone());
        Some(state)
    }

    /// Run the post-load sequence synchronously for native own-format loads.
    pub fn complete_post_load(&mut self, timestamp: impl Into<String>) -> PostLoadState {
        let mut state = self.start_post_load(timestamp);
        let mut guard = 0;
        while state.state != 4 && guard < 16 {
            if let Some(next) = self.advance_post_load() {
                state = next;
            } else if let Some(done) = self.last_post_load.clone() {
                state = done;
            }
            guard += 1;
        }
        self.last_post_load = Some(state.clone());
        self.post_load = None;
        state
    }

    /// Track the most recent VM `voice`/play event metadata for command-strip
    /// voice replay (runtime-level counterpart to AudioPlayer's last clip).
    pub fn sync_last_voice_event(&mut self) {
        let len = self.vm.events.len();
        if self.voice_event_cursor > len {
            self.voice_event_cursor = 0;
        }
        for event in &self.vm.events[self.voice_event_cursor..len] {
            if event.kind == "voice"
                && event
                    .data
                    .get("action")
                    .and_then(Value::as_str)
                    .unwrap_or("play")
                    == "play"
            {
                self.last_voice_event = Some(Value::Object(event.data.clone()));
            }
        }
        self.voice_event_cursor = len;
    }

    /// Option controlling whether the skip-mode flag survives the selection
    /// modal: settings mask bit 0x08 ("continue skipping after a choice or map
    /// selection"), with the `selection_options` bit 0x08 fallback kept for
    /// existing synthetic fixtures. Off by default.
    pub fn selection_continue_skip_option(&self) -> i32 {
        if (self.options_bitmask & crate::audio::OPTION_CONTINUE_SKIP_AFTER_CHOICE) != 0
            || (self.selection_options & 0x08) != 0
        {
            0x08
        } else {
            0
        }
    }

    /// Open the interactive selection screen (build C/D): saves and normalizes
    /// the skip flag, hides the overlay and emits `selection_menu_enter`. No
    /// script variable is written.
    pub fn enter_selection_menu(&mut self) -> Value {
        let profile = self.vm.game.build_profile.clone();
        let info = resolve_controller_status(13, Some(profile.as_str()));
        let screen_name = info
            .as_ref()
            .and_then(|info| info.screen_name.clone())
            .unwrap_or_else(|| "selection_screen".into());
        let old_skip_flags = self.skip_flags;
        let old_overlay_visible = self.overlay_visible;
        let old_auto_flags = self.auto_flags;
        let skip_option = self.selection_continue_skip_option();
        let (new_skip_flags, new_overlay_visible) = self.selection_menu.enter(
            self.skip_flags,
            self.overlay_visible,
            skip_option,
        );
        self.skip_flags = new_skip_flags;
        self.overlay_visible = new_overlay_visible;
        // No menu input is taken from the scene while the modal screen is active.
        self.selection_input_flag = 0;
        let payload = map_of(vec![
            ("state", json!(self.selection_menu.state)),
            ("screen_name", json!(screen_name)),
            ("interactive", json!(true)),
            ("selection_options", json!(self.selection_options)),
            ("saved_skip_flags", json!(self.selection_menu.saved_skip_flags)),
            ("saved_overlay_visible", json!(self.selection_menu.saved_overlay_visible)),
            ("skip_flags_before", json!(old_skip_flags)),
            ("skip_flags", json!(self.skip_flags)),
            ("overlay_visible_before", json!(old_overlay_visible)),
            ("overlay_visible", json!(self.overlay_visible)),
            ("selection_input_flag", json!(self.selection_input_flag)),
            ("auto_flags_before", json!(old_auto_flags)),
        ]);
        self.vm.emit("selection_menu_enter", payload.clone());
        Value::Object(payload)
    }

    /// Interactive status-13 finish hook: writes **only** the configured
    /// result variable (default `call_result` index 12), restores the flags
    /// and emits `selection_menu_exit`.
    pub fn complete_selection_menu(
        &mut self,
        result: i32,
        result_variable_index: i32,
    ) -> Result<()> {
        if result_variable_index < 0
            || result_variable_index as usize > crate::variables::MAX_VARIABLE_INDEX
        {
            return Err(KaguyaError::Vm(format!(
                "selection result variable index {result_variable_index} is outside supported range"
            )));
        }
        self.vm
            .vars
            .set(i64::from(result_variable_index), i64::from(result))?;
        let skip_option = self.selection_continue_skip_option();
        let (exit_skip_flags, exit_input_flag, exit_auto_flags, exit_overlay_visible) = self.selection_menu.exit(
            self.skip_flags,
            self.auto_flags,
            skip_option,
        );
        self.skip_flags = exit_skip_flags;
        self.selection_input_flag = exit_input_flag;
        self.auto_flags = exit_auto_flags;
        self.overlay_visible = exit_overlay_visible;
        self.vm.emit(
            "selection_menu_exit",
            map_of(vec![
                ("state", json!(self.selection_menu.state)),
                ("interactive", json!(true)),
                ("result", json!(result)),
                ("result_variable_index", json!(result_variable_index)),
                ("selection_options", json!(self.selection_options)),
                ("skip_flags", json!(self.skip_flags)),
                ("selection_input_flag", json!(self.selection_input_flag)),
                ("auto_flags", json!(self.auto_flags)),
                ("overlay_visible", json!(self.overlay_visible)),
            ]),
        );
        Ok(())
    }

    /// Close an interactive status-13 modal without a selection result (for
    /// example after a confirmed external title/exit request). No script
    /// variable is written; the flags are still restored.
    pub fn abort_selection_interactive(&mut self) -> Value {
        if !self.selection_menu.entered {
            return json!(null);
        }
        let skip_option = self.selection_continue_skip_option();
        let (exit_skip_flags, exit_input_flag, exit_auto_flags, exit_overlay_visible) = self.selection_menu.exit(
            self.skip_flags,
            self.auto_flags,
            skip_option,
        );
        self.skip_flags = exit_skip_flags;
        self.selection_input_flag = exit_input_flag;
        self.auto_flags = exit_auto_flags;
        self.overlay_visible = exit_overlay_visible;
        let payload = map_of(vec![
            ("state", json!(self.selection_menu.state)),
            ("interactive", json!(true)),
            ("result", Value::Null),
            ("aborted", json!(true)),
            ("skip_flags", json!(self.skip_flags)),
            ("selection_input_flag", json!(self.selection_input_flag)),
            ("auto_flags", json!(self.auto_flags)),
            ("overlay_visible", json!(self.overlay_visible)),
        ]);
        self.vm.emit("selection_menu_exit", payload.clone());
        Value::Object(payload)
    }

    /// Update script variable `skipped_wait` and emit a structured event when a
    /// timed/text wait is released early.
    /// Non-blocking pass-through for ordinary controller status 13
    /// (`program call 14` selection screen). The title-specific selection UI
    /// and its effects are unknown; route scripts read `call_result` (0 is a
    /// valid continue branch), so play must not open a blocking placeholder.
    pub fn pass_through_controller_status13(&mut self) {
        let call_result = self.vm.variable(ScriptVariable::CallResult).unwrap_or(0);
        let profile = self.vm.game.build_profile.clone();
        let info = resolve_controller_status(13, Some(profile.as_str()));
        let screen_name = info
            .as_ref()
            .and_then(|info| info.screen_name.clone())
            .unwrap_or_else(|| "selection_screen".into());
        let old_skip_flags = self.skip_flags;
        let old_overlay_visible = self.overlay_visible;
        let old_auto_flags = self.auto_flags;
        if info.as_ref().is_some_and(|info| info.has_screen) {
            let skip_option = self.selection_continue_skip_option();
            let (new_skip_flags, new_overlay_visible) = self.selection_menu.enter(
                self.skip_flags,
                self.overlay_visible,
                skip_option,
            );
            self.skip_flags = new_skip_flags;
            self.overlay_visible = new_overlay_visible;
            self.vm.emit(
                "selection_menu_enter",
                map_of(vec![
                    ("state", json!(self.selection_menu.state)),
                    ("screen_name", json!(screen_name)),
                    ("selection_options", json!(self.selection_options)),
                    ("saved_skip_flags", json!(self.selection_menu.saved_skip_flags)),
                    ("saved_overlay_visible", json!(self.selection_menu.saved_overlay_visible)),
                    ("skip_flags", json!(self.skip_flags)),
                    ("overlay_visible", json!(self.overlay_visible)),
                    ("title_specific_ui_skipped", json!(true)),
                ]),
            );
            let (exit_skip_flags, exit_input_flag, exit_auto_flags, exit_overlay_visible) =
                self.selection_menu
                    .exit(self.skip_flags, self.auto_flags, skip_option);
            self.skip_flags = exit_skip_flags;
            self.selection_input_flag = exit_input_flag;
            self.auto_flags = exit_auto_flags;
            self.overlay_visible = exit_overlay_visible;
        }
        let mut data = Map::new();
        data.insert("status".into(), json!(13));
        data.insert("action".into(), json!("selection_screen_passthrough"));
        data.insert("screen_name".into(), json!(screen_name));
        data.insert("skipped".into(), json!(true));
        data.insert("call_result".into(), json!(call_result));
        data.insert("build_profile".into(), json!(profile));
        data.insert("skip_flags_before".into(), json!(old_skip_flags));
        data.insert("skip_flags_after".into(), json!(self.skip_flags));
        data.insert("auto_flags_before".into(), json!(old_auto_flags));
        data.insert("auto_flags_after".into(), json!(self.auto_flags));
        data.insert("selection_input_flag".into(), json!(self.selection_input_flag));
        data.insert("overlay_visible_before".into(), json!(old_overlay_visible));
        data.insert("overlay_visible_after".into(), json!(self.overlay_visible));
        data.insert(
            "note".into(),
            json!("title-specific UI is a non-blocking pass-through; selection flags were saved and restored and call_result is preserved"),
        );
        self.vm.emit("controller_passthrough", data.clone());
        if info.as_ref().is_some_and(|info| info.has_screen) {
            self.vm.emit(
                "selection_menu_exit",
                map_of(vec![
                    ("state", json!(self.selection_menu.state)),
                    ("skip_flags", json!(self.skip_flags)),
                    ("selection_input_flag", json!(self.selection_input_flag)),
                    ("auto_flags", json!(self.auto_flags)),
                    ("overlay_visible", json!(self.overlay_visible)),
                    ("call_result", json!(call_result)),
                ]),
            );
        }
        let mut extra = Map::new();
        extra.insert("status".into(), json!(13));
        extra.insert("screen_name".into(), json!(screen_name));
        extra.insert("call_result".into(), json!(call_result));
        self.vm.add_diagnostic(
            "runtime.controller_status13_passthrough",
            format!(
                "controller status 13 ({screen_name}) title-specific UI is skipped as non-blocking pass-through leaving call_result={call_result}; selection flags saved and restored"
            ),
            "info",
            extra,
        );
    }

    /// Debug preview for `--preview-controller-status`: resolve the status
    /// with the active build profile, emit a preview event/diagnostic and set
    /// controller state immediately without running script startup first.
    pub fn preview_controller_status(&mut self, status: i32) -> Result<()> {
        let profile = self.vm.game.build_profile.clone();
        let Some(info) = resolve_controller_status(status, Some(profile.as_str())) else {
            return Err(KaguyaError::Value(format!(
                "controller status {status} is not available for build profile {profile:?} (status 16 requires newer builds C/D; statuses 6, 8..13 and 15 are valid)"
            )));
        };
        let kind = info.screen_kind();
        self.last_controller_status = Some(status);
        if let Some(state) = info.state {
            self.controller_state = state;
        }
        let mut data = Map::new();
        data.insert("status".into(), json!(status));
        data.insert("debug_preview".into(), json!(true));
        data.insert("build_profile".into(), json!(profile));
        data.insert("action".into(), json!(info.action));
        data.insert("screen_name".into(), json!(info.screen_name));
        data.insert("screen_kind".into(), json!(kind.as_str()));
        data.insert("controller_state".into(), json!(info.state));
        self.vm.emit("controller_preview", data.clone());
        let mut extra = Map::new();
        extra.insert("status".into(), json!(status));
        extra.insert("debug_preview".into(), json!(true));
        extra.insert("build_profile".into(), json!(profile));
        extra.insert("screen_kind".into(), json!(kind.as_str()));
        self.vm.add_diagnostic(
            "runtime.controller_preview_debug",
            format!(
                "DEBUG PREVIEW --preview-controller-status {status} ({}) opened immediately for inspection (build profile {profile:?}, screen_kind {}); headless run emits this event/diagnostic and continues without an interactive screen",
                info.action,
                kind.as_str()
            ),
            "info",
            extra,
        );
        Ok(())
    }

    /// Advance active `0x06` mode-4 transition effects by `frames` 60 Hz
    /// frames. Expired effects
    /// clear their resource so stale transition art can never cover the scene
    /// permanently.
    pub fn advance_transition_effects(&mut self, frames: i32) -> usize {
        if frames <= 0 {
            return 0;
        }
        let mut expired = Vec::new();
        for (slot, state) in self.vm.layer_runtime_state.iter_mut() {
            let universal_running = state.effect_class == Some(EffectClass::Universal)
                && state.effect_progress >= -128;
            if state.effect_progress < 0 && !universal_running {
                // Legacy/imported state may carry a mode-4 resource without
                // progress metadata; clear it so it can never become stale.
                if state.resource.is_some() {
                    let resource = state.resource.clone();
                    state.clear_effect();
                    expired.push((*slot, resource));
                }
                continue;
            }
            let resource = state.resource.clone();
            let mut remaining = frames;
            let mut cleaned = false;
            while remaining > 0 && (state.resource.is_some() || state.effect_class.is_some()) {
                let finished = state.advance_effect(1);
                remaining -= 1;
                if finished {
                    cleaned = true;
                    break;
                }
            }
            if cleaned {
                expired.push((*slot, resource));
            }
        }
        for (slot, resource) in &expired {
            let mut data = Map::new();
            data.insert("slot".into(), json!(slot));
            data.insert(
                "resource".into(),
                resource
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
            self.vm.emit("transition_effect_expired", data);
        }
        expired.len()
    }

    /// Motion and animation playback for `frames` frames.
    fn advance_scene_frames(&mut self, frames: i32) {
        for _ in 0..frames {
            self.vm.advance_scene_frame();
        }
    }

    /// Start a menu on its preselected row, or on none (-1).
    pub fn select_preselected_row(&mut self, menu: &Value) {
        self.menu_selected_index = menu
            .get("preselected")
            .and_then(Value::as_i64)
            .map_or(-1, |row| row as i32);
    }

    pub fn ending_sequence_active(&self) -> bool {
        self.ending_sequence.is_some()
    }

    /// Begin playback of the ending for controller status 8 using
    /// `params.dat` `sequences`. Prefers the `エンディング` entry, falls
    /// back to the last available sequence with a diagnostic, and never opens the
    /// debug placeholder during normal play.
    pub fn start_ending_sequence(&mut self) -> bool {
        self.start_named_sequence(
            "エンディング",
            "controller_status_8",
            true,
            "ending",
            "controller status 8 ending sequence",
        )
    }

    /// Begin logo sequence playback for the
    /// `params.dat` `sequences` entry named `ロゴ`; no fallback is applied.
    pub fn start_logo_sequence(&mut self) -> bool {
        self.start_named_sequence(
            "ロゴ",
            "title_logo",
            false,
            "logo",
            "title logo sequence",
        )
    }

    fn start_named_sequence(
        &mut self,
        target_name: &str,
        source: &str,
        allow_fallback: bool,
        kind: &str,
        display_name: &str,
    ) -> bool {
        let sequences = self.vm.game.params.sequences.clone();
        let selected = sequences
            .iter()
            .find(|sequence| sequence.name == target_name)
            .cloned();
        let (sequence, fallback) = match selected {
            Some(sequence) => (Some(sequence), false),
            None if allow_fallback => {
                if let Some(last) = sequences.last() {
                    self.vm.add_diagnostic_simple(
                        &format!("runtime.sequence_{kind}_fallback"),
                        format!(
                            "params.dat sequences has no {target_name:?} entry; falling back to last sequence {:?} with diagnostic",
                            last.name
                        ),
                        "warning",
                    );
                    (Some(last.clone()), true)
                } else {
                    (None, true)
                }
            }
            None => (None, false),
        };
        let Some(sequence) = sequence else {
            let summary = json!({
                "active": false,
                "name": Value::Null,
                "reason": "missing_sequence",
                "frames": 0,
                "fallback": true,
                "skipped": true,
            });
            self.last_ending_sequence = Some(summary.clone());
            self.vm.emit("sequence_complete", {
                let mut data = Map::new();
                data.insert("name".into(), Value::Null);
                data.insert("reason".into(), json!("missing_sequence"));
                data.insert("frames".into(), json!(0));
                data.insert("fallback".into(), json!(true));
                data.insert("skipped".into(), json!(true));
                data.insert("source".into(), json!(source));
                data
            });
            self.vm.add_diagnostic_simple(
                &format!("runtime.sequence_{kind}_missing"),
                format!(
                    "{display_name} {target_name:?} missing (params.dat sequences has no such entry); skipping sequence and resuming"
                ),
                "warning",
            );
            return false;
        };
        let name = sequence.name.clone();
        let command_count = sequence.commands.len();
        self.ending_sequence = Some(EndingSequenceState {
            name: name.clone(),
            commands: sequence.commands,
            command_index: 0,
            wait_frames: 0,
            transition_remaining: 0,
            transition_total: 0,
            transition_style: None,
            transition_asset: None,
            loaded_image_name: None,
            loaded_image: None,
            presented_image_name: None,
            presented_image: None,
            frames_elapsed: 0,
            fallback,
        });
        let mut start = Map::new();
        start.insert("name".into(), json!(name));
        start.insert("command_count".into(), json!(command_count));
        start.insert("fallback".into(), json!(fallback));
        start.insert("source".into(), json!(source));
        self.vm.emit("sequence_start", start);
        self.vm.add_diagnostic_simple(
            "runtime.sequence_started",
            format!(
                "{display_name} {name:?} started ({command_count} commands, fallback={fallback}); 60 Hz wait/transition timing with approximated blending"
            ),
            "info",
        );
        self.process_ending_sequence_commands();
        self.ending_sequence.is_some()
    }

    pub fn complete_ending_sequence(&mut self, reason: &str) {
        let Some(state) = self.ending_sequence.take() else {
            return;
        };
        let summary = json!({
            "active": false,
            "name": state.name,
            "reason": reason,
            "frames": state.frames_elapsed,
            "command_index": state.command_index,
            "command_count": state.commands.len(),
            "fallback": state.fallback,
            "skipped": reason == "skipped_input",
        });
        self.last_ending_sequence = Some(summary.clone());
        let mut data = Map::new();
        data.insert("name".into(), json!(state.name));
        data.insert("reason".into(), json!(reason));
        data.insert("frames".into(), json!(state.frames_elapsed));
        data.insert("command_index".into(), json!(state.command_index));
        data.insert("fallback".into(), json!(state.fallback));
        data.insert("skipped".into(), json!(reason == "skipped_input"));
        self.vm.emit("sequence_complete", data);
        let mut extra = Map::new();
        extra.insert("name".into(), json!(state.name));
        extra.insert("reason".into(), json!(reason));
        extra.insert("frames".into(), json!(state.frames_elapsed));
        self.vm.add_diagnostic(
            if reason == "skipped_input" {
                "runtime.sequence_skipped"
            } else {
                "runtime.sequence_complete"
            },
            format!(
                "ending sequence {:?} completed ({reason}) after {} frame(s); resuming VM/script",
                state.name, state.frames_elapsed
            ),
            "info",
            extra,
        );
    }

    pub fn skip_ending_sequence(&mut self, _source: &str) -> bool {
        if self.ending_sequence.is_some() {
            self.complete_ending_sequence("skipped_input");
            true
        } else {
            false
        }
    }

    fn process_ending_sequence_commands(&mut self) {
        loop {
            let Some(state) = self.ending_sequence.as_ref() else {
                break;
            };
            if state.wait_frames > 0 || state.transition_remaining > 0 {
                break;
            }
            let Some(cmd) = state.commands.get(state.command_index).cloned() else {
                self.complete_ending_sequence("natural_end");
                break;
            };
            let command_index = state.command_index;
            let mut advance = true;
            match &cmd {
                command if command.defect().is_some() => {
                    let code = command.code();
                    let defect = command.defect().unwrap_or_default();
                    self.vm.add_diagnostic_simple(
                        "runtime.sequence_command_skipped",
                        format!(
                            "ending sequence command {code} at index {command_index} {defect}; skipped"
                        ),
                        "warning",
                    );
                    let mut data = Map::new();
                    data.insert("command_index".into(), json!(command_index));
                    data.insert("code".into(), json!(code));
                    data.insert("skipped".into(), json!(true));
                    self.vm.emit("sequence_command_skipped", data);
                }
                SequenceCommand::End => {
                    self.complete_ending_sequence("natural_end");
                    break;
                }
                SequenceCommand::WaitForMotion => {
                    self.vm.add_diagnostic_simple(
                        "runtime.sequence_motion_wait_unsupported",
                        format!(
                            "ending sequence command 1 (wait for motion) at index {command_index} is unsupported; skipping command"
                        ),
                        "info",
                    );
                }
                SequenceCommand::Wait { frames } => {
                    let frames = i32::try_from(*frames).unwrap_or(i32::MAX);
                    if let Some(state) = self.ending_sequence.as_mut() {
                        state.wait_frames = frames;
                    }
                    let mut data = Map::new();
                    data.insert("command_index".into(), json!(command_index));
                    data.insert("frames".into(), json!(frames));
                    self.vm.emit("sequence_wait", data);
                    if frames > 0 {
                        advance = false;
                    }
                }
                SequenceCommand::Sound { name, .. } => {
                    let path = name.clone();
                    let mut diags = Vec::new();
                    let resolved = self.vm.game.resolve_name(&path, Some(&mut diags));
                    self.vm.diagnostics.extend(diags);
                    let resolved_ok = resolved.kind == "archive" || resolved.kind == "loose";
                    let mut data = Map::new();
                    data.insert("command_index".into(), json!(command_index));
                    data.insert("path".into(), json!(path));
                    data.insert("resolved_name".into(), json!(resolved.resolved_name));
                    data.insert("resolved".into(), json!(resolved_ok));
                    self.vm.emit("sequence_sound", data);
                    if resolved_ok {
                        self.vm.add_diagnostic_simple(
                            "runtime.sequence_sound_unsupported",
                            format!(
                                "ending sequence sound path {path:?} resolved as {:?}; sequence BGM playback is not supported",
                                resolved.resolved_name
                            ),
                            "info",
                        );
                    } else {
                        self.vm.add_diagnostic_simple(
                            "runtime.sequence_sound_unresolved",
                            format!(
                                "ending sequence sound path {path:?} did not resolve; continuing silently"
                            ),
                            "warning",
                        );
                    }
                }
                SequenceCommand::LoadPicture { name, .. } => {
                    let path = name.clone();
                    let mut diags = Vec::new();
                    let resolved = self.vm.game.resolve_name(&path, Some(&mut diags));
                    let mut loaded = false;
                    let mut image_opt = None;
                    let mut resolved_name = resolved.resolved_name.clone();
                    if resolved.kind == "archive" || resolved.kind == "loose" {
                        match self.vm.game.get_image(&resolved, &mut diags) {
                            Ok(image) => {
                                loaded = true;
                                resolved_name = Some(
                                    resolved
                                        .resolved_name
                                        .clone()
                                        .unwrap_or_else(|| resolved.name.clone()),
                                );
                                image_opt = Some(Rc::unwrap_or_clone(image));
                            }
                            Err(exc) => {
                                diags.push(Diagnostic::new(
                                    "warning",
                                    "runtime.sequence_picture_decode_failed",
                                    format!("ending sequence picture {path:?} could not decode: {exc}"),
                                    None,
                                ));
                            }
                        }
                    } else {
                        diags.push(Diagnostic::new(
                            "warning",
                            "runtime.sequence_picture_unresolved",
                            format!("ending sequence picture {path:?} did not resolve"),
                            None,
                        ));
                    }
                    self.vm.diagnostics.extend(diags);
                    if let Some(state) = self.ending_sequence.as_mut() {
                        state.loaded_image_name = Some(path.clone());
                        state.loaded_image = image_opt;
                    }
                    let mut data = Map::new();
                    data.insert("command_index".into(), json!(command_index));
                    data.insert("path".into(), json!(path));
                    data.insert("resolved_name".into(), json!(resolved_name));
                    data.insert("loaded".into(), json!(loaded));
                    self.vm.emit("sequence_picture", data);
                }
                SequenceCommand::Transition {
                    method,
                    progress,
                    mask,
                } => {
                    let style = Some(method.clone());
                    let duration = i32::try_from(*progress).unwrap_or(i32::MAX);
                    let asset = Some(mask.clone()).filter(|s| !s.is_empty());
                    if let Some(state) = self.ending_sequence.as_mut() {
                        state.transition_total = duration;
                        state.transition_remaining = duration;
                        state.transition_style = style.clone();
                        state.transition_asset = asset.clone();
                    }
                    let mut data = Map::new();
                    data.insert("command_index".into(), json!(command_index));
                    data.insert("style".into(), json!(style));
                    data.insert("duration".into(), json!(duration));
                    data.insert("asset".into(), json!(asset));
                    self.vm.emit("sequence_transition", data);
                    self.vm.add_diagnostic_simple(
                        "runtime.sequence_transition_approximated",
                        format!(
                            "ending sequence transition method {:?} duration {duration} frame(s) asset {:?} approximated as bounded 60 Hz timing",
                            style, asset
                        ),
                        "info",
                    );
                    if duration > 0 {
                        advance = false;
                    }
                }
                SequenceCommand::Redraw => {
                    let (image, name) = match self.ending_sequence.as_ref() {
                        Some(state) => (
                            state.loaded_image.clone(),
                            state.loaded_image_name.clone(),
                        ),
                        None => (None, None),
                    };
                    let presented = image.is_some();
                    if let Some(state) = self.ending_sequence.as_mut() {
                        if image.is_some() {
                            state.presented_image = image;
                            state.presented_image_name = name.clone();
                        }
                    }
                    let mut data = Map::new();
                    data.insert("command_index".into(), json!(command_index));
                    data.insert("image".into(), json!(name));
                    data.insert("presented".into(), json!(presented));
                    self.vm.emit("sequence_redraw", data);
                    if !presented {
                        self.vm.add_diagnostic_simple(
                            "runtime.sequence_redraw_without_picture",
                            format!(
                                "ending sequence redraw at index {command_index} had no loaded image; leaving previous/blank frame"
                            ),
                            "warning",
                        );
                    }
                }
                other => {
                    let other = other.code();
                    self.vm.add_diagnostic_simple(
                        "runtime.sequence_command_unsupported",
                        format!(
                            "ending sequence command code {other} at index {command_index} is unsupported; skipped"
                        ),
                        "warning",
                    );
                    let mut data = Map::new();
                    data.insert("command_index".into(), json!(command_index));
                    data.insert("code".into(), json!(other));
                    data.insert("skipped".into(), json!(true));
                    self.vm.emit("sequence_command_skipped", data);
                }
            }
            if let Some(state) = self.ending_sequence.as_mut() {
                state.command_index = state.command_index.saturating_add(1);
            }
            // If a wait/transition just paused playback, keep the command index
            // pointing at the next command for when the timer expires.
            if !advance {
                break;
            }
        }
    }

    /// Advance the active ending sequence by one 60 Hz logic frame. Returns true
    /// while a sequence was active for this frame.
    pub fn advance_ending_sequence_frame(&mut self) -> bool {
        if self.ending_sequence.is_none() {
            return false;
        }
        {
            let state = self.ending_sequence.as_mut().unwrap();
            state.frames_elapsed += 1;
            if state.transition_remaining > 0 {
                state.transition_remaining -= 1;
                if state.transition_remaining > 0 {
                    return true;
                }
            } else if state.wait_frames > 0 {
                state.wait_frames -= 1;
                if state.wait_frames > 0 {
                    return true;
                }
            }
        }
        self.process_ending_sequence_commands();
        true
    }

    /// Deterministically advance an active sequence by up to `frames` logic
    /// frames. Returns the number of frames consumed.
    pub fn advance_ending_sequence_frames(&mut self, frames: i32) -> i32 {
        let limit = frames.max(0);
        let mut consumed = 0;
        while consumed < limit && self.ending_sequence.is_some() {
            self.advance_ending_sequence_frame();
            consumed += 1;
        }
        consumed
    }

    /// `ウィンドウ消去`: hide the current message window overlay (click
    /// assignment, command strip or menu command) until the next text advance.
    pub fn erase_message_window(&mut self, source: &str) -> bool {
        let changed = !self.message_window_erased;
        self.message_window_erased = true;
        self.vm.emit(
            "window_erase",
            map_of(vec![
                ("source", json!(source)),
                ("erased", json!(true)),
                ("already_erased", json!(!changed)),
                ("queued_label", json!("ウィンドウ消去")),
            ]),
        );
        changed
    }

    /// Hint that a UI screen closed; the headless runtime has no mouse state,
    /// so this does nothing.
    /// bookkeeping only.
    pub fn input_state_ui_close_lock_hint(&mut self) {
        // Host InteractiveApp applies the actual MouseSnapshot lock write.
    }

    pub fn restore_message_window(&mut self) -> bool {
        let changed = self.message_window_erased;
        self.message_window_erased = false;
        changed
    }

    pub fn mark_wait_skipped(&mut self, source: &str) {
        let _ = self.vm.set_variable(ScriptVariable::SkippedWait, 1);
        let skip_value = self.vm.variable(ScriptVariable::SkippedWait).unwrap_or(1);
        self.vm.emit(
            "wait_skip",
            map_of(vec![
                ("source", json!(source)),
                ("skipped_wait", json!(skip_value)),
            ]),
        );
    }

    pub fn skip_current_wait(&mut self, source: &str) -> bool {
        if self.wait_frames <= 0 {
            return false;
        }
        self.wait_frames = 0;
        self.mark_wait_skipped(source);
        true
    }

    /// Enabling skip with the stop-sounds option set stops ONLY the voice
    /// bank (BGM/SE remain playing).
    pub fn apply_skip_stop_sounds(&mut self) -> bool {
        if !self.skip_stop_sounds_enabled() {
            return false;
        }
        let had_voice = self.vm.stop_voice_bank_command("skip_mode_stop_sounds");
        self.vm.emit(
            "skip_stop_sounds",
            map_of(vec![
                ("flag", json!("option_bit_0x04")),
                ("action", json!("stop_voice_bank")),
                ("had_voice", json!(had_voice)),
            ]),
        );
        self.vm.add_diagnostic_simple(
            "runtime.skip_stop_sounds",
            "skip mode was enabled with the stop-sounds option: stopped the voice bank; BGM and SE banks were preserved",
            "info",
        );
        true
    }

    fn reset_runtime_clock(&mut self) {
        self.last_rendered_frame = None;
        self.transition_old_frame = None;
        self.tick = 0;
        self.steps = 0;
        self.wait_frames = 0;
        self.ended = false;
        self.last_reason = None;
        self.last_error = None;
        self.last_wait_state = None;
        self.controller_state = 0;
        self.last_controller_status = None;
        self.ending_sequence = None;
        self.click_assignments = ClickAssignments::default();
        self.skip_flags = 0;
        self.auto_flags = 0;
        self.overlay_visible = 0;
        self.title_value_a = 0;
        self.title_value_b = 1;
        self.selection_input_flag = 0;
        self.title_value_c = 1;
        self.title_flag_a = 1;
        self.title_flag_b = 1;
        self.title_flag_c = 1;
        self.title_flag_d = 0;
        self.title_flag_e = 0;
        self.title_flag_f = 0;
        self.auto_hold = 0;
        self.line_ready = 1;
        self.queued_scenes.clear();
        self.selection_menu = SelectionMenuState::new();
        self.map_call_active = false;
        self.selection_advisory = None;
        self.map_screen_state = MapScreenState::new();
        self.scribble_page = None;
        self.post_load = None;
        self.last_post_load = None;
        self.host_commands.clear();
        self.title_screen = TitleScreenState::new();
        self.backlog_modal = BacklogModalLifecycle::new();
        self.message_window_erased = false;
        self.fast_forwarding = false;
        self.voice_playing = false;
        self.last_voice_event = None;
        self.voice_event_cursor = 0;
        self.vm.tick = 0;
    }

    fn absorb(&mut self, diagnostics: &[Diagnostic]) {
        for diagnostic in diagnostics {
            self.vm.diagnostics.push(diagnostic.clone());
            let data = map_of(vec![
                ("level", json!(diagnostic.level)),
                ("code", json!(diagnostic.code)),
                ("message", json!(diagnostic.message)),
                (
                    "offset",
                    diagnostic.offset.map(|o| json!(o)).unwrap_or(Value::Null),
                ),
            ]);
            self.vm.emit("diagnostic", data);
        }
    }

    pub fn start_new_game(&mut self, script_index: Option<i32>) -> Result<()> {
        self.reset_runtime_clock();
        self.vm.reset_for_new_game()?;
        let mut local_diags = Vec::new();
        let mut selected_index = script_index;
        let mut name = String::new();
        let mut script: Option<Script> = None;
        let mut fallback = false;
        if selected_index.is_none() {
            if let Some(role_index) = self.vm.game.startup_script_index("normal_start") {
                match self
                    .vm
                    .game
                    .load_script_by_files_index(role_index, Some(&mut local_diags))
                {
                    Ok(s) => {
                        script = Some(s);
                        selected_index = Some(role_index);
                        name = self.vm.game.script_name_for_files_index(role_index);
                    }
                    Err(_) => script = None,
                }
            }
        } else {
            let idx = selected_index.ok_or_else(|| {
                KaguyaError::Value("new-game script selection is unavailable".into())
            })?;
            let file_count = self
                .vm
                .game
                .params
                .file_table.len() as i32;
            if idx < 0 || idx >= file_count {
                return Err(KaguyaError::Value(format!(
                    "new-game script Files index out of range: {idx}"
                )));
            }
            script = Some(
                self.vm
                    .game
                    .load_script_by_files_index(idx, Some(&mut local_diags))?,
            );
            name = self.vm.game.script_name_for_files_index(idx);
        }
        if script.is_none() {
            fallback = true;
            let (kind, index, fallback_name) = self.vm.game.default_script_spec()?;
            if kind == "files_index" {
                if let Some(idx) = index {
                    script = Some(
                        self.vm
                            .game
                            .load_script_by_files_index(idx, Some(&mut local_diags))?,
                    );
                    selected_index = Some(idx);
                    name = self.vm.game.script_name_for_files_index(idx);
                }
            }
            if script.is_none() {
                let fallback_name = fallback_name.unwrap_or_default();
                let (s, _, entry) = self
                    .vm
                    .game
                    .load_script_by_entry_name(&fallback_name, Some(&mut local_diags))?;
                script = Some(s);
                selected_index = None;
                name = entry.name;
            }
        }
        self.absorb(&local_diags);
        let script = script
            .ok_or_else(|| KaguyaError::Value("no script could be loaded for new game".into()))?;
        self.vm
            .load_script(script, selected_index, Some(name.clone()), None, None, true)?;
        let prologue_value = self.vm.copy_global_prologue_word_to_variable();
        self.startup_mode = Some("new".into());
        if fallback {
            self.vm.add_diagnostic_simple(
                "runtime.startup_fallback",
                "normal-start control script Files[4] unavailable; fell back to named position/first-script selection",
                "info",
            );
            self.vm.add_diagnostic_simple(
                "runtime.default_script",
                format!("no --script supplied; selected {name:?}"),
                "info",
            );
        }
        let global_word = self.vm.first_program_word;
        self.vm.emit(
            "startup",
            map_of(vec![
                ("mode", json!("new")),
                (
                    "script_index",
                    selected_index.map(|v| json!(v)).unwrap_or(Value::Null),
                ),
                ("script_name", json!(name)),
                ("prologue_seen", json!(prologue_value)),
                ("first_program_word", json!(global_word)),
            ]),
        );
        Ok(())
    }

    /// Start a new game using an optional title-pack logical start-script
    /// reference (path, archive entry name, or Files index). Falls back to the
    /// normal configured start script with a diagnostic when unresolved.
    pub fn start_new_game_with_script_spec(&mut self, script_ref: Option<&str>) -> Result<()> {
        let Some(spec) = script_ref.map(str::trim).filter(|s| !s.is_empty()) else {
            return self.start_new_game(None);
        };
        self.reset_runtime_clock();
        self.vm.reset_for_new_game()?;
        let mut local_diags = Vec::new();
        let loaded = self.vm.game.load_script_spec(spec, Some(&mut local_diags));
        match loaded {
            Ok((script, selected_index, name)) => {
                self.absorb(&local_diags);
                self.vm
                    .load_script(script, selected_index, Some(name.clone()), None, None, true)?;
                let prologue_value = self.vm.copy_global_prologue_word_to_variable();
                self.startup_mode = Some("new".into());
                let global_word = self.vm.first_program_word;
                self.vm.add_diagnostic_simple(
                    "runtime.title_start_script",
                    format!("title new-game resolved configured start script {spec:?} -> {name:?}"),
                    "info",
                );
                self.vm.emit(
                    "startup",
                    map_of(vec![
                        ("mode", json!("new")),
                        (
                            "script_index",
                            selected_index.map(|v| json!(v)).unwrap_or(Value::Null),
                        ),
                        ("script_name", json!(name)),
                        ("script_ref", json!(spec)),
                        ("prologue_seen", json!(prologue_value)),
                        ("first_program_word", json!(global_word)),
                    ]),
                );
                Ok(())
            }
            Err(exc) => {
                self.vm.add_diagnostic_simple(
                    "runtime.title_start_script_fallback",
                    format!(
                        "title pack start_script {spec:?} could not be loaded ({exc}); falling back to runtime configured build-D start script"
                    ),
                    "warning",
                );
                self.start_new_game(None)
            }
        }
    }

    /// Import a decoded original build-D save `.dat` into the runtime.
    /// Restores the 512 variables, loads `Files[script_index]` at the
    /// save-point offset resolved from the script `[SAVE]` table, and records
    /// the block-2 command-ID snapshot. Original saves contain no layer/audio/
    /// UI/global-record payload, so scene state is rebuilt by executing from
    /// the restored save point; the original's replay behaviour is not
    /// reproduced exactly, which diagnostics/events report.
    pub fn load_original_save_dat(
        &mut self,
        dat: &OriginalSaveDat,
        family: SlotFamily,
    ) -> Result<OriginalSaveLoadInfo> {
        let version = self.vm.game.params.version;
        let profile = self.vm.game.build_profile.as_str();
        if version < (5, 8)
            && !matches!(profile, "C" | "D" | "C/D")
            && family != SlotFamily::Quick
        {
            return Err(KaguyaError::Unsupported(format!(
                "original build-D save import requires a v5.8/new-family game (active params version {:?}, profile {profile:?})",
                version
            )));
        }
        let script_index_i32 = i32::try_from(dat.script_index).map_err(|_| {
            KaguyaError::Value(format!(
                "original save script_index {} exceeds i32 range",
                dat.script_index
            ))
        })?;
        let file_count = self
            .vm
            .game
            .params
            .file_table.len();
        if script_index_i32 < 0 || script_index_i32 as usize >= file_count {
            return Err(KaguyaError::Value(format!(
                "original save script_index {} is outside params Files table length {file_count}",
                dat.script_index
            )));
        }
        let mut script_diags = Vec::new();
        let script = self
            .vm
            .game
            .load_script_by_files_index(script_index_i32, Some(&mut script_diags))?;
        let offsets = script
            .segment("[SAVE]")
            .map(|segment| segment.offsets.clone())
            .unwrap_or_default();
        let restart_index = ScriptVariable::ResumePosition.index(&self.vm.vars.layout) as i32;
        let resume_position = if restart_index >= 0 {
            dat.variables.get(restart_index as usize).copied()
        } else if self.vm.vars.layout.name == "new_cd" {
            dat.variables.get(54).copied()
        } else {
            None
        };
        let opcode_by_offset: std::collections::HashMap<u32, u16> = script
            .instructions
            .iter()
            .filter_map(|instruction| {
                u32::try_from(instruction.file_offset)
                    .ok()
                    .map(|offset| (offset, instruction.opcode))
            })
            .collect();
        let (resolution, legacy_auto_fallback) =
            resolve_original_import_save_point_with_script(
                &offsets,
                dat.save_point_index,
                resume_position,
                family,
                |offset| opcode_by_offset.get(&offset).copied(),
            )?;
        let resolved_opcode = opcode_by_offset.get(&resolution.resume_offset).copied();
        let script_name = self
            .vm
            .game
            .script_name_for_files_index(script_index_i32);
        self.reset_runtime_clock();
        self.vm.reset_for_new_game()?;
        self.absorb(&script_diags);
        self.vm.load_script(
            script,
            Some(script_index_i32),
            Some(script_name.clone()),
            Some(resolution.resume_offset as usize),
            None,
            true,
        )?;
        let variables: Vec<i32> = dat.variables.to_vec();
        self.vm.vars.restore(&variables)?;
        self.end_replay_state_after_load();
        self.vm.save_metadata = json!({
            "title": dat.title,
            "comment": dat.comment,
            "point_value": Value::Null,
        });
        self.vm.load_replay_state = false;
        self.startup_mode = Some("load".into());
        self.tick = 0;
        self.vm.tick = 0;
        self.sync_tick();
        self.ended = false;
        self.last_error = None;
        self.original_read_command_ids = dat.command_ids.clone();

        let mut extra = Map::new();
        extra.insert("script_index".into(), json!(dat.script_index));
        extra.insert("save_point_index".into(), json!(dat.save_point_index));
        extra.insert(
            "save_table_index".into(),
            json!(resolution.save_table_index),
        );
        extra.insert("resume_offset".into(), json!(resolution.resume_offset));
        extra.insert("script_name".into(), json!(script_name));
        extra.insert("family".into(), json!(family.as_str()));
        extra.insert(
            "auto_relation_applied".into(),
            json!(resolution.auto_relation_applied),
        );
        extra.insert("legacy_auto_fallback".into(), json!(legacy_auto_fallback));
        extra.insert("direct_save_w1_resolution".into(), json!(!legacy_auto_fallback));
        extra.insert("resolved_opcode".into(), json!(resolved_opcode));
        extra.insert(
            "variables_restored".into(),
            json!(ORIGINAL_SAVE_VARIABLE_COUNT),
        );
        extra.insert("command_ids_count".into(), json!(dat.command_ids.len()));
        extra.insert(
            "read_command_ids".into(),
            json!(dat.command_ids),
        );
        self.vm.add_diagnostic(
            "runtime.original_save_loaded",
            format!(
                "decoded original build-D save restored script Files[{}] ({}) at save_point_index {} -> [SAVE][{}] offset 0x{:X}, all {} variables, and {} command ID(s); block 2 is not merged into the global read state",
                dat.script_index,
                script_name,
                dat.save_point_index,
                resolution.save_table_index,
                resolution.resume_offset,
                ORIGINAL_SAVE_VARIABLE_COUNT,
                dat.command_ids.len()
            ),
            "info",
            extra,
        );
        if legacy_auto_fallback {
            self.vm.add_diagnostic(
                "original_save.auto_w1_fallback",
                format!(
                    "direct [SAVE][w1] resolution failed for auto slot save_point_index {}; using documented legacy [SAVE][w1-1] mapping to [SAVE][{}] offset 0x{:X}",
                    dat.save_point_index,
                    resolution.save_table_index,
                    resolution.resume_offset
                ),
                "warning",
                Map::new(),
            );
            self.vm.add_diagnostic(
                "runtime.original_auto_save_w1_fallback",
                format!(
                    "original auto-save save_point_index {} read as one past [SAVE], resuming at [SAVE][{}] offset 0x{:X}",
                    dat.save_point_index,
                    resolution.save_table_index,
                    resolution.resume_offset
                ),
                "warning",
                Map::new(),
            );
        } else {
            self.vm.add_diagnostic(
                "original_save.replay_direct",
                format!(
                    "original {} save restored via direct [SAVE][w1] resolution: save_point_index {} -> [SAVE][{}] offset 0x{:X} opcode 0x{:02X}",
                    family.as_str(),
                    dat.save_point_index,
                    resolution.save_table_index,
                    resolution.resume_offset,
                    resolved_opcode.unwrap_or(0)
                ),
                "info",
                Map::new(),
            );
            if family == SlotFamily::Auto {
                self.vm.add_diagnostic(
                    "runtime.original_auto_save_w1_direct",
                    format!(
                        "original auto-save save_point_index {} resolved directly to [SAVE][{}] offset 0x{:X} (opcode 0x{:02X})",
                        dat.save_point_index,
                        resolution.save_table_index,
                        resolution.resume_offset,
                        resolved_opcode.unwrap_or(0)
                    ),
                    "info",
                    Map::new(),
                );
            }
        }
        self.vm.add_diagnostic(
            "runtime.original_replay_note",
            "original build-D .dat stores no layer/audio/UI/global-record snapshot; the saved script, position and variables were loaded and the scene is rebuilt by executing from that save point",
            "warning",
            Map::new(),
        );
        self.vm.emit(
            "original_save_load",
            Map::from_iter([
                ("script_index".to_string(), json!(dat.script_index)),
                ("script_name".to_string(), json!(script_name)),
                ("save_point_index".to_string(), json!(dat.save_point_index)),
                (
                    "resume_offset".to_string(),
                    json!(resolution.resume_offset),
                ),
                (
                    "variables_restored".to_string(),
                    json!(ORIGINAL_SAVE_VARIABLE_COUNT),
                ),
                (
                    "command_ids_count".to_string(),
                    json!(dat.command_ids.len()),
                ),
                (
                    "auto_relation_applied".to_string(),
                    json!(resolution.auto_relation_applied),
                ),
                (
                    "legacy_auto_fallback".to_string(),
                    json!(legacy_auto_fallback),
                ),
                ("direct_save_w1_resolution".to_string(), json!(!legacy_auto_fallback)),
                ("exact_replay".to_string(), json!(false)),
            ]),
        );
        self.vm.mark_resumed_from_load();
        self.vm.scene_from_last_text = true;
        self.vm.current_music = None;
        self.vm.scene.restoring = true;
        Ok(OriginalSaveLoadInfo {
            script_index: dat.script_index,
            save_point_index: dat.save_point_index,
            save_table_index: resolution.save_table_index,
            resume_offset: resolution.resume_offset,
            script_name,
            auto_relation_applied: resolution.auto_relation_applied,
            legacy_auto_fallback,
            variables_restored: ORIGINAL_SAVE_VARIABLE_COUNT,
            command_ids: dat.command_ids.clone(),
        })
    }

    /// A load always continues a story, so variable 5 must be 0 afterwards.
    /// Earlier versions could save during a replay.
    fn end_replay_state_after_load(&mut self) {
        if self.vm.variable(ScriptVariable::Replay).unwrap_or(0) == 0 {
            return;
        }
        let _ = self.vm.set_variable(ScriptVariable::Replay, 0);
        self.vm.add_diagnostic_simple(
            "runtime.loaded_replay_flag_cleared",
            "the loaded save had script variable 5 (replay) set; it was cleared and the story goes on",
            "info",
        );
    }

    pub fn start_load_replay(&mut self, script_index: i32, position: i32) -> Result<()> {
        if position < 0 {
            return Err(KaguyaError::Value(
                "load/replay startup requires a non-negative script position".into(),
            ));
        }
        let file_count = self
            .vm
            .game
            .params
            .file_table.len() as i32;
        if script_index < 0 || script_index >= file_count {
            return Err(KaguyaError::Value(format!(
                "replay script Files index out of range: {script_index}"
            )));
        }
        let mut local_diags = Vec::new();
        self.vm.load_replay_state = true;
        self.vm
            .set_variable(ScriptVariable::ReplayScript, i64::from(script_index))?;
        self.vm
            .set_variable(ScriptVariable::ReplayOffset, i64::from(position))?;
        let wrapper_index = self.vm.game.startup_script_index("load_wrapper");
        let mut wrapper_loaded = false;
        let mut wrapper_name = String::new();
        if let Some(wrapper_idx) = wrapper_index {
            if wrapper_idx >= 0 && wrapper_idx < file_count {
                if let Ok(wrapper_script) = self
                    .vm
                    .game
                    .load_script_by_files_index(wrapper_idx, Some(&mut local_diags))
                {
                    wrapper_name = self.vm.game.script_name_for_files_index(wrapper_idx);
                    self.absorb(&local_diags);
                    self.vm.load_script(
                        wrapper_script,
                        Some(wrapper_idx),
                        Some(wrapper_name.clone()),
                        None,
                        None,
                        true,
                    )?;
                    wrapper_loaded = true;
                    // The wrapper's next script load still belongs to resuming.
                    self.vm.scene.load_resume_pending = true;
                }
            }
        }
        if !wrapper_loaded {
            local_diags.clear();
            let target_script = self
                .vm
                .game
                .load_script_by_files_index(script_index, Some(&mut local_diags))
                .map_err(|exc| {
                    KaguyaError::Value(format!(
                        "could not load replay target Files[{script_index}]: {exc}"
                    ))
                })?;
            self.absorb(&local_diags);
            let target_name = self.vm.game.script_name_for_files_index(script_index);
            self.vm.load_script(
                target_script,
                Some(script_index),
                Some(target_name.clone()),
                if position > 0 {
                    Some(position as usize)
                } else {
                    None
                },
                None,
                true,
            )?;
            self.vm.add_diagnostic_simple(
                "runtime.startup_fallback",
                "load-wrapper Files[5] unavailable or invalid; loaded replay target directly",
                "info",
            );
            wrapper_name = target_name;
        }
        if !wrapper_loaded {
            self.vm.mark_resumed_from_load();
        }
        // A replayed scene starts silent. Its opening runs as a restore, and
        // its first text line brings in the music and loops already running.
        self.vm.stop_scene_sounds();
        self.vm.scene_from_last_text = false;
        self.vm.scene.restoring = true;
        self.vm.scene.replay_first_text = true;
        self.startup_mode = Some("load".into());
        let replay = self.vm.variable(ScriptVariable::Replay).unwrap_or(0);
        let end_action = self.vm.variable(ScriptVariable::EndAction).unwrap_or(0);
        self.vm.emit(
            "startup",
            map_of(vec![
                ("mode", json!("load")),
                (
                    "wrapper_index",
                    if wrapper_loaded {
                        wrapper_index.map(|v| json!(v)).unwrap_or(Value::Null)
                    } else {
                        Value::Null
                    },
                ),
                (
                    "wrapper_script",
                    if wrapper_loaded {
                        json!(wrapper_name)
                    } else {
                        Value::Null
                    },
                ),
                ("replay_script", json!(script_index)),
                ("replay_offset", json!(position)),
                ("replay", json!(replay)),
                ("end_action", json!(end_action)),
            ]),
        );
        Ok(())
    }

    pub fn load_script_spec(&mut self, spec: Option<&str>) -> Result<()> {
        let mut local_diags = Vec::new();
        if spec.is_none() || spec == Some("") {
            let (kind, index, name) = self.vm.game.default_script_spec()?;
            if kind == "files_index" {
                if let Some(idx) = index {
                    let script = self
                        .vm
                        .game
                        .load_script_by_files_index(idx, Some(&mut local_diags))?;
                    let script_name = self.vm.game.script_name_for_files_index(idx);
                    self.absorb(&local_diags);
                    self.vm.load_script(
                        script,
                        Some(idx),
                        Some(script_name.clone()),
                        None,
                        None,
                        true,
                    )?;
                    self.vm.add_diagnostic_simple(
                        "runtime.default_script",
                        format!(
                            "no --script supplied; selected Files index {idx} ({script_name:?})"
                        ),
                        "info",
                    );
                    return Ok(());
                }
            }
            let fallback_name = name.unwrap_or_default();
            let (script, _, entry) = self
                .vm
                .game
                .load_script_by_entry_name(&fallback_name, Some(&mut local_diags))?;
            self.absorb(&local_diags);
            self.vm
                .load_script(script, None, Some(entry.name.clone()), None, None, true)?;
            self.vm.add_diagnostic_simple(
                "runtime.default_script",
                format!(
                    "no --script supplied; selected archive entry {:?}",
                    entry.name
                ),
                "info",
            );
            return Ok(());
        }
        let Some(spec) = spec else {
            return Ok(());
        };
        let (script, index, name) = self
            .vm
            .game
            .load_script_spec(spec, Some(&mut local_diags))?;
        self.absorb(&local_diags);
        let mut script_path: Option<String> = None;
        let candidate = Path::new(spec);
        if candidate.is_file() {
            script_path = Some(candidate.to_string_lossy().into_owned());
        } else if !candidate.is_absolute() {
            let rooted = self.vm.game.root.join(candidate);
            if rooted.is_file() {
                script_path = Some(rooted.to_string_lossy().into_owned());
            }
        }
        self.vm
            .load_script(script, index, Some(name), None, script_path, true)?;
        Ok(())
    }

    pub(crate) fn sync_tick(&mut self) {
        self.vm.tick = self.tick;
    }

    pub(crate) fn advance_frames(&mut self, frames: i32, time_limit: Option<f64>) -> i32 {
        if frames <= 0 {
            return 0;
        }
        let Some(time_limit) = time_limit else {
            self.tick += i64::from(frames);
            self.sync_tick();
            return frames;
        };
        let max_tick = (time_limit * 60.0 + 1e-9).floor() as i64;
        if self.tick >= max_tick {
            return 0;
        }
        let allowed = i64::from(frames).min(max_tick - self.tick);
        if allowed > 0 {
            self.tick += allowed;
            self.sync_tick();
        }
        allowed as i32
    }

    fn emit_error(&mut self, code: &str, message: impl Into<String>) {
        let message = message.into();
        self.last_error = Some(message.clone());
        self.vm.diagnostics.push(Diagnostic::new(
            "error",
            code,
            message.clone(),
            Some(self.vm.pc),
        ));
        self.vm.emit(
            "error",
            map_of(vec![("code", json!(code)), ("message", json!(message))]),
        );
    }

    fn choose_menu(&mut self, _menu: &Value) -> (Option<i32>, bool) {
        if !self.menu_inputs.is_empty() {
            (Some(self.menu_inputs.remove(0)), false)
        } else {
            (self.auto_menu_choice, true)
        }
    }

    fn handle_menu_selection(&mut self, menu: &Value) -> Result<Option<&'static str>> {
        if let Some(buttons) = picture_choice::buttons_of(menu) {
            // The automatic choice only applies to a button that is offered.
            let offered = |n: i32| buttons.iter().any(|&b| i32::from(b) == n);
            if buttons.is_empty()
                || (self.menu_inputs.is_empty() && !self.auto_menu_choice.is_some_and(offered))
            {
                return Ok(Some("menu_input_required"));
            }
            let choice = self.choose_menu(menu).0.unwrap_or(-1);
            if let Err(exc) = self.vm.complete_menu(i64::from(choice)) {
                self.emit_error("runtime.invalid_menu_choice", exc.to_string());
                return Ok(Some("error"));
            }
            self.after_choice_or_map_selection();
            return Ok(None);
        }
        let (choice, auto) = self.choose_menu(menu);
        let option_count = menu
            .get("options")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        let Some(choice) = choice else {
            return Ok(Some("menu_input_required"));
        };
        if choice < 0 || choice as usize >= option_count {
            self.emit_error(
                "runtime.invalid_menu_choice",
                format!(
                    "menu choice {choice} is outside 0..{}",
                    option_count.saturating_sub(1)
                ),
            );
            return Ok(Some("error"));
        }
        if auto {
            self.vm.add_diagnostic_simple(
                "runtime.menu_auto_selected",
                format!(
                    "headless menu auto-selected choice {choice}"
                ),
                "info",
            );
        }
        if let Err(exc) = self.vm.complete_menu(i64::from(choice)) {
            self.emit_error("runtime.menu_error", exc.to_string());
            return Ok(Some("error"));
        }
        self.after_choice_or_map_selection();
        Ok(None)
    }

    #[allow(unused_assignments)]
    pub fn run(&mut self, max_steps: u64, time_limit: Option<f64>) -> Result<RunResult> {
        if max_steps == 0 {
            return Err(KaguyaError::Value("max_steps must be positive".into()));
        }
        if let Some(limit) = time_limit {
            if !limit.is_finite() || limit < 0.0 {
                return Err(KaguyaError::Value(
                    "time_limit must be finite and non-negative".into(),
                ));
            }
        }
        let mut run_steps: u64 = 0;
        self.ended = false;
        self.last_error = None;
        let mut reason = "completed".to_string();
        let mut error: Option<String> = None;
        loop {
            if let Some(limit) = time_limit {
                if self.tick as f64 / 60.0 > limit + 1e-9 {
                    reason = "time_limit".into();
                    break;
                }
            }
            self.vm.options_bitmask = self.options_bitmask;
            self.vm.current_line_read = self.text_already_read;
            let fast_forwarding = self.is_fast_forwarding(false);
            self.update_fast_forwarding(fast_forwarding);
            if self.wait_frames > 0 {
                let advanced = self.advance_frames(self.wait_frames, time_limit);
                self.advance_scene_frames(advanced);
                self.wait_frames -= advanced;
                if self.wait_frames > 0 {
                    reason = "time_limit".into();
                    break;
                }
                continue;
            }
            if let Some(menu) = self.vm.current_menu.clone() {
                let menu_reason = self.handle_menu_selection(&menu)?;
                if menu_reason == Some("error") {
                    reason = "error".into();
                    self.ended = true;
                    break;
                }
                if menu_reason == Some("menu_input_required") {
                    reason = "menu_input_required".into();
                    break;
                }
                continue;
            }
            if run_steps >= max_steps {
                reason = "step_budget".into();
                break;
            }
            if let Some(limit) = time_limit {
                if self.tick as f64 / 60.0 > limit + 1e-9 {
                    reason = "time_limit".into();
                    break;
                }
            }
            // The script waits for a running effect to finish.
            if self.vm.effect_running() {
                if self.skip_mode_flag() {
                    self.vm.finish_effects();
                }
                if self.advance_frames(1, time_limit) == 0 {
                    reason = "time_limit".into();
                    break;
                }
                self.vm.advance_scene_frame();
                self.advance_transition_effects(1);
                continue;
            }
            self.sync_tick();
            self.vm.runtime_skip_flags = self.skip_flags;
            self.vm.update_audio_gate(false);
            let result = self.vm.step();
            self.steps += 1;
            run_steps += 1;
            self.sync_last_voice_event();
            let status = result.status;
            let controller =
                resolve_controller_status(status, Some(self.vm.game.build_profile.as_str()));
            if status == 0 {
                self.controller_state = 0;
                continue;
            }
            if status == 2 {
                self.ended = true;
                self.controller_state = 0;
                reason = if result.scene_end == Some(SceneEnd::Replay) {
                    "scene_replay_end".into()
                } else {
                    "scene_end".into()
                };
                error = result.error.clone();
                if let Some(err) = &result.error {
                    self.last_error = Some(err.clone());
                }
                break;
            }
            let Some(controller) = controller else {
                self.emit_error(
                    "runtime.invalid_status",
                    format!("program call returned unexpected status {status}"),
                );
                reason = "error".into();
                self.ended = true;
                error = Some(format!("unexpected status {status}"));
                break;
            };
            self.last_controller_status = Some(status);
            if status == 13 {
                self.controller_state = 0;
                let version = self.vm.game.params.version;
                if version < (5, 8) {
                    self.vm.add_diagnostic(
                        "runtime.selection_older_title_unsupported",
                        format!(
                            "older title params v{}.{} called program call 14 selection modal; older titles have no selection screen, continuing without a modal",
                            version.0, version.1
                        ),
                        "warning",
                        Map::new(),
                    );
                    self.vm.emit(
                        "selection_older_title_skipped",
                        Map::from_iter([
                            ("program_id".to_string(), json!(14)),
                            (
                                "version".to_string(),
                                json!(format!("{}.{}", version.0, version.1)),
                            ),
                            ("result_written".to_string(), json!(false)),
                        ]),
                    );
                    self.pass_through_controller_status13();
                    continue;
                }
                self.pass_through_controller_status13();
                continue;
            }
            if status == 10 || status == 15 {
                let screen = controller
                    .screen_name
                    .clone()
                    .unwrap_or_else(|| format!("status_{status}"));
                let registered = self.dispatch_optional_screen_hook(status, &screen);
                if !registered {
                    self.controller_state = 0;
                    continue;
                }
            }
            if status == 9 {
                self.enter_map_scene();
                let raw_time = self.vm.variable(ScriptVariable::Time).unwrap_or(0) as i32;
                self.map_update_time(raw_time);
            }
            // A headless run has no UI pack, so the gauge popup has no data.
            if crate::page_screen::is_popup_call(
                self.vm.game.params.version,
                status,
                result.program_id,
            ) {
                self.controller_state = 0;
                self.vm.add_diagnostic_simple(
                    "page_screen.data_missing",
                    "program 23: no page_screen data; continuing without the popup",
                    "warning",
                );
                continue;
            }
            if status == 16 && controller.action == "page_screen" {
                if self.begin_scribble_page().is_ok() {
                    self.poll_scribble_page_dialog(false);
                    self.finish_scribble_page();
                }
            }
            if status == 8 {
                self.controller_state = 0;
                let started = self.start_ending_sequence();
                if started {
                    let mut hit_time_limit = false;
                    while self.ending_sequence.is_some() {
                        if let Some(limit) = time_limit {
                            if self.tick as f64 / 60.0 > limit + 1e-9 {
                                hit_time_limit = true;
                                break;
                            }
                        }
                        self.advance_ending_sequence_frame();
                        let advanced = self.advance_frames(1, time_limit);
                        self.advance_scene_frames(advanced);
                        if advanced == 0 && time_limit.is_some() {
                            hit_time_limit = true;
                            break;
                        }
                    }
                    if hit_time_limit && self.ending_sequence.is_some() {
                        reason = "time_limit".into();
                        break;
                    }
                }
                continue;
            }
            if status == 3 {
                self.controller_state = controller.state.unwrap_or(0);
                continue;
            }
            if status == 4 {
                self.controller_state = controller.state.unwrap_or(4);
                let menu = result.menu.clone().or_else(|| self.vm.current_menu.clone());
                let Some(menu) = menu else {
                    self.emit_error("runtime.menu_missing", "status 4 without menu state");
                    reason = "error".into();
                    self.ended = true;
                    error = Some("status 4 without menu state".into());
                    break;
                };
                self.select_preselected_row(&menu);
                let menu_reason = self.handle_menu_selection(&menu)?;
                if menu_reason == Some("error") {
                    reason = "error".into();
                    self.ended = true;
                    error = self.last_error.clone();
                    break;
                }
                if menu_reason == Some("menu_input_required") {
                    reason = "menu_input_required".into();
                    break;
                }
                continue;
            }
            if status == 5 {
                self.controller_state = controller.state.unwrap_or(3);
                // First frame of text presentation triggers the message-block
                // voice list, never text instruction execution.
                self.vm.options_bitmask = self.options_bitmask;
                self.vm.current_line_read = self.text_already_read;
                let fast_forwarding = self.is_fast_forwarding(false);
                self.update_fast_forwarding(fast_forwarding);
                self.vm.present_text_voice_frame();
                self.sync_last_voice_event();
                if self.text_delay_frames > 0 {
                    self.wait_frames += self.text_delay_frames;
                }
                continue;
            }
            if status == 7 {
                self.controller_state = controller.state.unwrap_or(5);
                self.last_wait_state = Some(result.wait_state);
                self.wait_frames = result.wait_frames.max(0);
                if self.wait_frames == 0 {
                    continue;
                }
                let advanced = self.advance_frames(self.wait_frames, time_limit);
                self.advance_scene_frames(advanced);
                self.wait_frames -= advanced;
                if self.wait_frames > 0 {
                    reason = "time_limit".into();
                    break;
                }
                continue;
            }
            if let Some(state) = controller.state {
                self.controller_state = state;
            }
            let mut data = Map::new();
            data.insert("status".into(), json!(status));
            data.insert(
                "program_id".into(),
                result.program_id.map(|v| json!(v)).unwrap_or(Value::Null),
            );
            data.insert(
                "controller_state".into(),
                controller.state.map(|v| json!(v)).unwrap_or(Value::Null),
            );
            data.insert(
                "mapped_state".into(),
                controller.state.map(|v| json!(v)).unwrap_or(Value::Null),
            );
            data.insert(
                "screen_name".into(),
                controller
                    .screen_name
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
            data.insert("action".into(), json!(controller.action));
            data.insert(
                "screen_kind".into(),
                json!(controller.screen_kind().as_str()),
            );
            data.insert(
                "note".into(),
                json!(controller.note.clone().unwrap_or_else(|| {
                    "external controller screen/status stubbed in headless runtime".into()
                })),
            );
            self.vm.emit("controller_stub", data);
            let diagnostic_code = if controller.kind == "noop" {
                "runtime.controller_status_noop"
            } else {
                "runtime.controller_status_stub"
            };
            let mut extra = Map::new();
            extra.insert("status".into(), json!(status));
            extra.insert(
                "screen_name".into(),
                controller
                    .screen_name
                    .clone()
                    .map(Value::String)
                    .unwrap_or(Value::Null),
            );
            extra.insert(
                "controller_state".into(),
                controller.state.map(|v| json!(v)).unwrap_or(Value::Null),
            );
            self.vm.add_diagnostic(
                diagnostic_code,
                if controller.kind == "noop" {
                    format!(
                        "controller status {status} ({}) screen={:?}; continuing (no-op)",
                        controller.action, controller.screen_name
                    )
                } else {
                    format!(
                        "controller status {status} ({}) has no screen of its own; continuing",
                        controller.action
                    )
                },
                "info",
                extra,
            );
            if controller.stub_placeholder && self.stub_status_frames > 0 {
                self.wait_frames += self.stub_status_frames;
            }
            continue;
        }
        self.sync_tick();
        self.last_reason = Some(reason.clone());
        if error.is_some() && self.last_error.is_none() {
            self.last_error = error.clone();
        }
        Ok(RunResult {
            reason,
            steps: self.steps,
            ticks: self.tick,
            time: self.tick as f64 / 60.0,
            ended: self.ended,
            error: error.or_else(|| self.last_error.clone()),
        })
    }

    fn layout_vars(&mut self) -> BTreeMap<String, i64> {
        let mut values = BTreeMap::new();
        for (key, variable) in [
            ("free_text_x", ScriptVariable::FreeTextX),
            ("free_text_y", ScriptVariable::FreeTextY),
            ("free_text_centred", ScriptVariable::FreeTextCentered),
            ("free_text_effect", ScriptVariable::FreeTextEffect),
            ("window_style", ScriptVariable::WindowStyle),
        ] {
            if let Ok(value) = self.vm.variable(variable) {
                values.insert(key.to_string(), i64::from(value));
            }
        }
        values.insert(
            "text_already_read".into(),
            i64::from(self.text_already_read),
        );
        values.insert("text_read_style_bypass".into(), 0);
        values
    }

    pub fn render_frame(
        &mut self,
        overlay: bool,
        menu_hit_regions: Option<&mut Vec<MenuHitRegion>>,
    ) -> Result<(FrameBuffer, Vec<Diagnostic>)> {
        self.render_frame_with_renderer(overlay, menu_hit_regions, None)
    }

    pub fn render_frame_with_renderer(
        &mut self,
        overlay: bool,
        mut menu_hit_regions: Option<&mut Vec<MenuHitRegion>>,
        text_renderer: Option<&mut TextRenderer>,
    ) -> Result<(FrameBuffer, Vec<Diagnostic>)> {
        let (width, height) = self.vm.game.params.screen_size();
        if let Some(sequence) = self.ending_sequence.clone() {
            let mut frame = FrameBuffer::new(width, height)?;
            if let Some(image) = sequence.presented_image.as_ref() {
                frame.draw_image_scaled(image, 0, 0, width, height);
            } else {
                frame.clear([0, 0, 0, 255]);
            }
            let mut diagnostics = vec![Diagnostic::new(
                "info",
                "render.sequence_image_scaled",
                format!(
                    "ending sequence {:?} full-screen image {:?} scaled to {width}x{height}",
                    sequence.name, sequence.presented_image_name
                ),
                None,
            )];
            if sequence.transition_remaining > 0 {
                diagnostics.push(Diagnostic::new(
                    "info",
                    "render.sequence_transition_approximated",
                    format!(
                        "ending sequence transition style {:?} remaining {}/{} frame(s); bounded timing only",
                        sequence.transition_style,
                        sequence.transition_remaining,
                        sequence.transition_total
                    ),
                    None,
                ));
            }
            if let Some(out) = menu_hit_regions {
                out.clear();
            }
            return Ok((frame, diagnostics));
        }
        let mut menu_state = self.vm.current_menu.clone();
        let highlighted = menu_state
            .as_ref()
            .map(|menu| self.vm.menu_highlights(menu));
        if let Some(Value::Object(obj)) = menu_state.as_mut() {
            obj.insert("highlighted".to_string(), json!(highlighted));
            obj.entry("selected_index".to_string())
                .or_insert_with(|| json!(self.menu_selected_index));
        }
        let mut layout_vars = self.layout_vars();
        if let Some(glyphs) = self.reveal_glyphs {
            layout_vars.insert("text_reveal".into(), glyphs as i64);
        }
        if self.voice_window_hidden() {
            layout_vars.insert("window_hidden".into(), 1);
        }
        let ui_assets = self.ui_assets.clone();
        let theme = self.ui_theme.clone();
        let selected = self.menu_selected_index;
        let layer_state = self.vm.layer_state.clone();
        let text_state = self.vm.current_text.clone();
        self.vm.sync_animations();
        if self.vm.effect_running() {
            self.capture_old_frame(width, height)?;
        } else {
            self.transition_old_frame = None;
        }
        let hooks = RenderHooks {
            animation: Some(&self.vm.scene.animations),
            motion_offset: self.vm.scene.motion.offset(),
            layer_update: Some(&self.vm.layer_runtime_state),
            old_screen: self.transition_old_frame.as_ref().map(|old| &old.1),
        };
        let result = compose_scene_with_hooks(
            &self.vm.game,
            &layer_state,
            width,
            height,
            text_state.as_ref(),
            menu_state.as_ref(),
            overlay && !self.message_window_erased,
            Some(&theme),
            &layout_vars,
            &ui_assets,
            selected,
            menu_hit_regions.as_deref_mut(),
            text_renderer,
            hooks,
        );
        let mut result = result;
        if let (Ok((frame, _)), Some(buttons), false) = (
            &mut result,
            self.vm.current_menu.as_ref().and_then(picture_choice::buttons_of),
            self.message_window_erased,
        ) {
            let buttons =
                picture_choice::layout(&self.vm.game, &buttons, frame.width, frame.height);
            picture_choice::draw(frame, &buttons, self.picture_pointer);
        }
        if let Ok((frame, _)) = &result {
            // While an effect runs, this is not yet a finished screen.
            self.last_rendered_frame = Some(frame.clone());
        }
        result
    }

    /// Keep the screen as it was before the running effect: the last drawn
    /// frame, or the earlier scene drawn now if nothing was drawn.
    fn capture_old_frame(&mut self, width: i32, height: i32) -> Result<()> {
        let serial = self.vm.scene.effect_serial;
        if self
            .transition_old_frame
            .as_ref()
            .is_some_and(|old| old.0 == serial)
        {
            return Ok(());
        }
        let frame = match self.last_rendered_frame.take() {
            Some(frame) => Some(frame),
            None => match self.vm.scene.transition_old.as_ref() {
                Some((layers, text)) => {
                    let layers = layers.clone();
                    let text = text.clone();
                    let layout_vars = self.layout_vars();
                    let (frame, _) = compose_scene_with_hooks(
                        &self.vm.game,
                        &layers,
                        width,
                        height,
                        text.as_ref(),
                        None,
                        true,
                        Some(&self.ui_theme),
                        &layout_vars,
                        &self.ui_assets,
                        -1,
                        None,
                        None,
                        RenderHooks::default(),
                    )?;
                    Some(frame)
                }
                None => None,
            },
        };
        self.transition_old_frame = frame.map(|frame| Box::new((serial, frame)));
        Ok(())
    }

    pub fn render_to_png(
        &mut self,
        path: impl AsRef<Path>,
        overlay: bool,
    ) -> Result<(FrameBuffer, Vec<Diagnostic>)> {
        let (frame, diagnostics) = self.render_frame(overlay, None)?;
        frame.to_png(path)?;
        Ok((frame, diagnostics))
    }

    pub fn snapshot(&self) -> Value {
        let mut state = self.vm.export_state();
        if let Some(obj) = state.as_object_mut() {
            obj.insert(
                "runtime".into(),
                json!({
                    "tick": self.tick,
                    "steps": self.steps,
                    "wait_frames": self.wait_frames,
                    "ended": self.ended,
                    "reason": self.last_reason,
                    "startup_mode": self.startup_mode,
                    "menu_inputs": self.menu_inputs,
                    "auto_menu_choice": self.auto_menu_choice,
                    "menu_selected_index": self.menu_selected_index,
                    "controller_state": self.controller_state,
                    "last_controller_status": self.last_controller_status,
                    "animation_fps": self.animation_fps,
                    "mouse_click_assignments": self.click_assignments.to_json(),
                    "skip_flags": self.skip_flags,
                    "auto_flags": self.auto_flags,
                    "auto_hold": self.auto_hold,
                    "line_ready": self.line_ready,
                    "selection_options": self.selection_options,
                    "confirm_leave_setting": self.confirm_leave_setting,
                    "post_load_value": self.post_load_value,
                    "spare_value": self.spare_value,
                    "mouse_preset": self.mouse_preset,
                    "overlay_visible": self.overlay_visible,
                    "title_value_a": self.title_value_a,
                    "title_value_b": self.title_value_b,
                    "selection_input_flag": self.selection_input_flag,
                    "title_value_c": self.title_value_c,
                    "title_flag_a": self.title_flag_a,
                    "title_flag_b": self.title_flag_b,
                    "title_flag_c": self.title_flag_c,
                    "title_flag_d": self.title_flag_d,
                    "overlay_flag_a": self.overlay_flag_a,
                    "overlay_flag_b": self.overlay_flag_b,
                    "modal_flag_a": self.modal_flag_a,
                    "modal_flag_b": self.modal_flag_b,
                    "session_flag": self.session_flag,
                    "save_chosen": self.save_chosen,
                    "options_bitmask": self.options_bitmask,
                    "selection_menu": {
                        "state": self.selection_menu.state,
                        "entered": self.selection_menu.entered,
                        "saved_skip_flags": self.selection_menu.saved_skip_flags,
                        "saved_overlay_visible": self.selection_menu.saved_overlay_visible,
                        "exit_prompt_active": self.selection_menu.exit_prompt_active,
                        "queued": self.selection_menu.queued.iter().cloned().collect::<Vec<_>>(),
                        "save_chosen": self.selection_menu.save_chosen,
                    },
                    "given_name": self.vm.given_name,
                    "family_name": self.vm.family_name,
                }),
            );
        }
        state
    }

    pub fn save_state(&self, path: impl AsRef<Path>) -> Result<()> {
        let text = serde_json::to_string_pretty(&self.snapshot())
            .map_err(|e| KaguyaError::Value(format!("state serialization failed: {e}")))?;
        fs::write(path, text)?;
        Ok(())
    }

    pub fn load_state(&mut self, path: impl AsRef<Path>) -> Result<()> {
        let path = path.as_ref();
        let metadata = fs::metadata(path)?;
        if metadata.len() > crate::persistence::MAX_STATE_FILE_BYTES {
            return Err(KaguyaError::Vm(format!(
                "saved-state file {} is too large ({} bytes; safety limit {})",
                path.display(),
                metadata.len(),
                crate::persistence::MAX_STATE_FILE_BYTES
            )));
        }
        let text = fs::read_to_string(path)?;
        let state: Value = serde_json::from_str(&text)
            .map_err(|e| KaguyaError::Vm(format!("invalid saved-state JSON: {e}")))?;
        self.load_state_value(&state)
    }

    pub fn load_state_value(&mut self, state: &Value) -> Result<()> {
        let state = &crate::legacy_keys::upgrade_state(state);
        let Some(obj) = state.as_object() else {
            return Err(KaguyaError::Vm("saved state must be a JSON object".into()));
        };
        if obj.get("format").and_then(Value::as_str) != Some("kaguya-headless-state-v1") {
            return Err(KaguyaError::Vm("unsupported saved-state format".into()));
        }
        if let Some(saved_layout) = obj.get("variable_layout").and_then(Value::as_str) {
            if saved_layout != self.vm.vars.layout.name {
                return Err(KaguyaError::Vm(format!(
                    "saved state variable layout {saved_layout:?} does not match runtime layout {:?}",
                    self.vm.vars.layout.name
                )));
            }
        }
        let saved_pc = obj
            .get("pc")
            .and_then(Value::as_i64)
            .ok_or_else(|| KaguyaError::Vm("saved state is missing the pc field".into()))?;
        if saved_pc < 0 || saved_pc > i64::from(i32::MAX) {
            return Err(KaguyaError::Vm(format!(
                "saved state pc {saved_pc} is outside supported range"
            )));
        }
        let script_ref = obj
            .get("script")
            .filter(|v| v.is_object())
            .ok_or_else(|| KaguyaError::Vm("saved state is missing a script reference".into()))?;
        let raw_vars = obj
            .get("variables")
            .and_then(Value::as_array)
            .ok_or_else(|| KaguyaError::Vm("saved state variables must be a list".into()))?;
        if raw_vars.iter().any(|v| v.as_i64().is_none()) {
            return Err(KaguyaError::Vm(
                "saved state contains non-integer variables".into(),
            ));
        }
        if raw_vars.len() > self.vm.vars.max_count {
            return Err(KaguyaError::Vm(format!(
                "saved state has {} variables; maximum is {}",
                raw_vars.len(),
                self.vm.vars.max_count
            )));
        }
        let target_index = match script_ref.get("script_index") {
            None | Some(Value::Null) => None,
            Some(value) => {
                let raw = value.as_i64().ok_or_else(|| {
                    KaguyaError::Vm("saved state script_index must be an integer".into())
                })?;
                let index = i32::try_from(raw).map_err(|_| {
                    KaguyaError::Vm(format!("saved state script_index {raw} is out of range"))
                })?;
                Some(index)
            }
        };
        let backup_state = self.vm.export_state();
        let backup_message_body = self.vm.last_message_body.clone();
        let backup_selection_menu = self.selection_menu.clone();
        let backup_options_bitmask = self.options_bitmask;
        let backup_restore = (self.vm.scene.restoring, self.vm.scene.replay_first_text);
        let backup_runtime = (
            self.tick,
            self.steps,
            self.wait_frames,
            self.ended,
            self.last_reason.clone(),
            self.last_error.clone(),
            self.last_wait_state,
            self.startup_mode.clone(),
            self.menu_inputs.clone(),
            self.auto_menu_choice,
            self.menu_selected_index,
            self.controller_state,
            self.last_controller_status,
            self.click_assignments,
            self.skip_flags,
            self.auto_flags,
            self.auto_hold,
            self.line_ready,
        );
        let result = (|| -> Result<()> {
            self.ending_sequence = None;
            self.vm.import_runtime_state(state, true)?;
            let runtime_state = obj.get("runtime").cloned().unwrap_or_else(|| json!({}));
            self.steps = runtime_state
                .get("steps")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            self.ended = runtime_state
                .get("ended")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            self.last_reason = runtime_state
                .get("reason")
                .and_then(Value::as_str)
                .map(|s| s.to_string());
            self.startup_mode = runtime_state
                .get("startup_mode")
                .and_then(Value::as_str)
                .map(|s| s.to_string());
            if self.menu_inputs.is_empty() {
                if let Some(items) = runtime_state.get("menu_inputs").and_then(Value::as_array) {
                    self.menu_inputs = items
                        .iter()
                        .filter_map(Value::as_i64)
                        .map(|v| v as i32)
                        .collect();
                }
            }
            if let Some(value) = runtime_state.get("auto_menu_choice") {
                self.auto_menu_choice = value.as_i64().map(|v| v as i32);
            }
            self.menu_selected_index = runtime_state
                .get("menu_selected_index")
                .and_then(Value::as_i64)
                .map(|v| v as i32)
                .unwrap_or(self.menu_selected_index);
            self.last_error = None;
            // Native own-format restore is an exact snapshot: bypass the
            // startup load-wrapper/initial-settings scripts so their variable
            // writes (notably end_action=0) cannot clobber saved follow context
            // (`end_action=3`, `return_script`/`return_position`) or other variables.
            self.vm.import_state(state)?;
            self.end_replay_state_after_load();
            self.vm.add_diagnostic_simple(
                "runtime.state_load_direct",
                format!(
                    "native own-format state restored directly at script {:?} position 0x{saved_pc:X}, preserving all saved variables and follow context (end_action/return_script/return_position); startup load-wrapper/initial-settings scripts are bypassed for native slots"
                    , target_index
                ),
                "info",
            );
            self.tick = runtime_state
                .get("tick")
                .and_then(Value::as_i64)
                .unwrap_or(self.vm.tick);
            self.sync_tick();
            self.wait_frames = runtime_state
                .get("wait_frames")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.last_wait_state = runtime_state
                .get("last_wait_state")
                .and_then(Value::as_i64)
                .map(|v| v as i32);
            self.controller_state = runtime_state
                .get("controller_state")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.last_controller_status = runtime_state
                .get("last_controller_status")
                .and_then(Value::as_i64)
                .map(|v| v as i32);
            if let Some(value) = runtime_state.get("mouse_click_assignments") {
                self.click_assignments = ClickAssignments::from_json(value);
            }
            self.skip_flags = runtime_state
                .get("skip_flags")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.auto_flags = runtime_state
                .get("auto_flags")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.auto_hold = runtime_state
                .get("auto_hold")
                .and_then(Value::as_i64)
                .map(|v| v as i32)
                .unwrap_or(0);
            self.line_ready = runtime_state
                .get("line_ready")
                .and_then(Value::as_i64)
                .map(|v| v as i32)
                .unwrap_or(1);
            self.selection_options = runtime_state
                .get("selection_options")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.confirm_leave_setting = runtime_state
                .get("confirm_leave_setting")
                .and_then(Value::as_i64)
                .unwrap_or(self.confirm_leave_setting as i64) as i32;
            self.post_load_value = runtime_state
                .get("post_load_value")
                .and_then(Value::as_i64)
                .unwrap_or(2) as i32;
            self.spare_value = runtime_state
                .get("spare_value")
                .and_then(Value::as_i64)
                .unwrap_or(0x32) as i32;
            self.mouse_preset = runtime_state
                .get("mouse_preset")
                .and_then(Value::as_u64)
                .unwrap_or(u64::from(self.mouse_preset as u8)) as u8;
            self.overlay_visible = runtime_state
                .get("overlay_visible")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.title_value_a = runtime_state
                .get("title_value_a")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.title_value_b = runtime_state
                .get("title_value_b")
                .and_then(Value::as_i64)
                .unwrap_or(1) as i32;
            self.selection_input_flag = runtime_state
                .get("selection_input_flag")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.title_value_c = runtime_state
                .get("title_value_c")
                .and_then(Value::as_i64)
                .unwrap_or(1) as i32;
            self.title_flag_a = runtime_state
                .get("title_flag_a")
                .and_then(Value::as_i64)
                .unwrap_or(1) as i32;
            self.title_flag_b = runtime_state
                .get("title_flag_b")
                .and_then(Value::as_i64)
                .unwrap_or(1) as i32;
            self.title_flag_c = runtime_state
                .get("title_flag_c")
                .and_then(Value::as_i64)
                .unwrap_or(1) as i32;
            self.title_flag_d = runtime_state
                .get("title_flag_d")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.overlay_flag_a = runtime_state
                .get("overlay_flag_a")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.overlay_flag_b = runtime_state
                .get("overlay_flag_b")
                .and_then(Value::as_i64)
                .unwrap_or(1) as i32;
            self.modal_flag_a = runtime_state
                .get("modal_flag_a")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.modal_flag_b = runtime_state
                .get("modal_flag_b")
                .and_then(Value::as_i64)
                .unwrap_or(1) as i32;
            self.session_flag = runtime_state
                .get("session_flag")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            self.save_chosen = runtime_state
                .get("save_chosen")
                .and_then(Value::as_i64)
                .unwrap_or(0) as i32;
            if let Some(options) = runtime_state
                .get("options_bitmask")
                .and_then(Value::as_u64)
            {
                self.options_bitmask = options as u32;
            }
            self.selection_menu = match runtime_state.get("selection_menu") {
                Some(ps) if ps.is_object() => {
                    let mut state = crate::system::SelectionMenuState::new();
                    state.state = ps
                        .get("state")
                        .and_then(Value::as_u64)
                        .unwrap_or(0) as u8;
                    state.entered = ps
                        .get("entered")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    state.saved_skip_flags = ps
                        .get("saved_skip_flags")
                        .and_then(Value::as_i64)
                        .unwrap_or(0) as i32;
                    state.saved_overlay_visible = ps
                        .get("saved_overlay_visible")
                        .and_then(Value::as_i64)
                        .unwrap_or(0) as i32;
                    state.exit_prompt_active = ps
                        .get("exit_prompt_active")
                        .and_then(Value::as_bool)
                        .unwrap_or(false);
                    if let Some(items) = ps.get("queued").and_then(Value::as_array) {
                        state.queued = items
                            .iter()
                            .filter_map(Value::as_str)
                            .map(|s| s.to_string())
                            .collect();
                    }
                    state.save_chosen = ps
                        .get("save_chosen")
                        .and_then(Value::as_i64)
                        .unwrap_or(0) as i32;
                    state
                }
                _ => crate::system::SelectionMenuState::new(),
            };
            if let Some(first) = runtime_state.get("given_name") {
                self.vm.given_name = first.as_str().map(|s| s.to_string());
            }
            if let Some(last) = runtime_state.get("family_name") {
                self.vm.family_name = last.as_str().map(|s| s.to_string());
            }
            Ok(())
        })();
        if let Err(exc) = result {
            let _ = self.vm.import_runtime_state(&backup_state, false);
            if let Some(script_ref) = backup_state.get("script").filter(|v| !v.is_null()) {
                let pc = backup_state
                    .get("pc")
                    .and_then(Value::as_i64)
                    .unwrap_or(0x10) as usize;
                if self.vm.restore_ref(script_ref, pc).is_ok() {
                    self.vm.current_position = backup_state
                        .get("position")
                        .and_then(Value::as_i64)
                        .unwrap_or(self.vm.pc as i64)
                        as usize;
                }
            }
            (
                self.tick,
                self.steps,
                self.wait_frames,
                self.ended,
                self.last_reason,
                self.last_error,
                self.last_wait_state,
                self.startup_mode,
                self.menu_inputs,
                self.auto_menu_choice,
                self.menu_selected_index,
                self.controller_state,
                self.last_controller_status,
                self.click_assignments,
                self.skip_flags,
                self.auto_flags,
                self.auto_hold,
                self.line_ready,
            ) = backup_runtime;
            self.vm.last_message_body = backup_message_body;
            (self.vm.scene.restoring, self.vm.scene.replay_first_text) = backup_restore;
            self.selection_menu = backup_selection_menu;
            self.options_bitmask = backup_options_bitmask;
            self.sync_tick();
            return Err(exc);
        }
        if let Some(runtime_state) = obj.get("runtime") {
            if let Some(fps) = runtime_state.get("animation_fps").and_then(Value::as_f64) {
                if fps.is_finite() && fps > 0.0 {
                    self.animation_fps = fps;
                }
            }
        }
        // A resumed menu starts without a preselection.
        if self.vm.current_menu.is_some() {
            self.menu_selected_index = -1;
        }
        self.last_rendered_frame = None;
        self.transition_old_frame = None;
        Ok(())
    }

    pub fn state_summary(&self) -> Value {
        let export = self.vm.export_state();
        let mut summary = json!({
            "tick": self.tick,
            "time": self.tick as f64 / 60.0,
            "steps": self.steps,
            "wait_frames": self.wait_frames,
            "ended": self.ended,
            "reason": self.last_reason,
            "error": self.last_error,
            "last_wait_state": self.last_wait_state,
            "startup_mode": self.startup_mode,
            "build_profile": self.vm.game.build_profile,
            "variable_layout": self.vm.vars.layout.name,
            "first_program_word": self.vm.first_program_word,
            "program_words": self.vm.program_table,
            "program_table": self.vm.program_table,
            "shared_option_bits": self.vm.shared_option_bits,
            "shared_setting_value": self.vm.shared_setting_value,
            "shared_skip_movies": self.vm.shared_skip_movies,
            "shared_skip_flags": self.vm.shared_skip_flags,
            "map_context": self.vm.map_context,
            "controller_state": self.controller_state,
            "last_controller_status": self.last_controller_status,
            "ending_sequence": self.ending_sequence.as_ref().map(EndingSequenceState::to_json),
            "last_ending_sequence": self.last_ending_sequence,
            "click_assignments": self.click_assignments.to_json(),
            "skip_flags": self.skip_flags,
            "auto_flags": self.auto_flags,
            "audio_settings": self.audio_settings.to_json(),
            "script_index": self.vm.script_index,
            "script_name": self.vm.script_name,
            "pc": self.vm.pc,
            "position": self.vm.current_position,
            "variables": self.vm.variable_snapshot(),
            "layer_state": export.get("layer_state").cloned().unwrap_or(json!({})),
            "layer_update_state": export.get("layer_update_state").cloned().unwrap_or(json!({})),
            "audio_state": self.vm.audio_state.to_json(),
            "current_text": self.vm.current_text,
            "current_menu": self.vm.current_menu,
            "save_metadata": self.vm.save_metadata,
            "registered_scenes": self.vm.registered_scenes,
            "diagnostics": diagnostics_to_json(&self.vm.diagnostics),
        });
        if let Some(obj) = summary.as_object_mut() {
            obj.insert(
                "message_encoding".into(),
                json!(self.vm.game.text_config.encoding),
            );
            obj.insert(
                "encoding_error_policy".into(),
                json!(self.vm.game.text_config.error_policy.as_str()),
            );
            obj.insert(
                "message_encoding_error_count".into(),
                json!(self.vm.game.messages.encoding_error_count),
            );
            obj.insert("auto_hold".into(), json!(self.auto_hold));
            obj.insert("line_ready".into(), json!(self.line_ready));
            obj.insert("mouse_preset".into(), json!(self.mouse_preset));
            obj.insert("overlay_visible".into(), json!(self.overlay_visible));
            obj.insert("title_value_a".into(), json!(self.title_value_a));
            obj.insert("title_value_b".into(), json!(self.title_value_b));
            obj.insert("selection_input_flag".into(), json!(self.selection_input_flag));
            obj.insert("title_flag_a".into(), json!(self.title_flag_a));
            obj.insert("title_flag_b".into(), json!(self.title_flag_b));
            obj.insert("title_flag_c".into(), json!(self.title_flag_c));
            obj.insert("title_flag_d".into(), json!(self.title_flag_d));
            obj.insert("overlay_flag_a".into(), json!(self.overlay_flag_a));
            obj.insert("overlay_flag_b".into(), json!(self.overlay_flag_b));
            obj.insert("modal_flag_a".into(), json!(self.modal_flag_a));
            obj.insert("modal_flag_b".into(), json!(self.modal_flag_b));
            obj.insert("given_name".into(), json!(self.vm.effective_given_name()));
            obj.insert("family_name".into(), json!(self.vm.effective_family_name()));
            obj.insert("session_flag".into(), json!(self.session_flag));
            obj.insert("save_chosen".into(), json!(self.save_chosen));
            obj.insert(
                "last_voice_event".into(),
                self.last_voice_event.clone().unwrap_or(Value::Null),
            );
            obj.insert("queued_scenes".into(), json!(self.queued_scenes));
            obj.insert("map_scene".into(), self.map_screen_state.to_json());
            obj.insert(
                "selection_menu".into(),
                json!({
                    "state": self.selection_menu.state,
                    "entered": self.selection_menu.entered,
                    "queued": self.selection_menu.queued.iter().cloned().collect::<Vec<_>>(),
                }),
            );
            obj.insert(
                "selection_advisory".into(),
                self.selection_advisory.clone().unwrap_or(Value::Null),
            );
            obj.insert(
                "post_load".into(),
                self.last_post_load
                    .as_ref()
                    .map(PostLoadState::to_json)
                    .unwrap_or(Value::Null),
            );
            obj.insert(
                "last_load_after".into(),
                self.last_post_load
                    .as_ref()
                    .map(PostLoadState::to_json)
                    .unwrap_or(Value::Null),
            );
            obj.insert(
                "title_scene".into(),
                json!({
                    "state": self.title_screen.state,
                    "replay_entry": self.title_screen.replay_entry,
                }),
            );
            obj.insert(
                "extension_table_entries".into(),
                json!(self.vm.game.text_config.extension_table.len()),
            );
        }
        summary
    }
}

fn map_of(pairs: Vec<(&str, Value)>) -> Map<String, Value> {
    let mut map = Map::new();
    for (key, value) in pairs {
        map.insert(key.to_string(), value);
    }
    map
}
