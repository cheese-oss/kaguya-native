use std::panic::{AssertUnwindSafe, catch_unwind};

use super::messages::AfterMessage;
use super::*;
use crate::vm::SceneEnd;

impl InteractiveApp {
    pub(super) fn emit_json(&mut self, kind: &str, value: Value) {
        let map = match value {
            Value::Object(map) => map,
            _ => Map::new(),
        };
        self.runtime.vm.emit(kind, map);
    }

    pub(super) fn absorb_persistence_diagnostics(&mut self) {
        let mut diagnostics = self.save_store.collect_legacy_diagnostics_with_picture_key(
            self.runtime.vm.game.params.picture_key(),
        );
        for family in [SlotFamily::Normal, SlotFamily::Quick, SlotFamily::Auto] {
            let (_, merged_diags) = self
                .save_store
                .list_merged_slots_for_family_v58(family, "is_new");
            for diagnostic in merged_diags {
                if matches!(
                    diagnostic.code.as_str(),
                    "persistence.original_save_precedence_native"
                        | "persistence.original_save_duplicate_slot"
                ) {
                    diagnostics.push(diagnostic);
                }
            }
        }
        for diagnostic in diagnostics {
            if self.runtime.vm.diagnostics.iter().any(|existing| {
                existing.code == diagnostic.code && existing.message == diagnostic.message
            }) {
                continue;
            }
            self.runtime.vm.diagnostics.push(diagnostic.clone());
            let prefix = if diagnostic.level == "warning" {
                "warning"
            } else {
                "info"
            };
            self.log(format!("{prefix}: {}", diagnostic.message));
        }
    }

    /// Lock mouse clicks briefly before text or a transition, unless a bound
    /// key is currently held.
    pub fn write_pre_text_transition_mouse_lock(&mut self, source: &str) -> bool {
        let key_active = self.input.any_binding_held();
        let wrote = self.input.mouse.write_pre_text_transition_lock(key_active);
        let mut data = Map::new();
        data.insert("write".into(), json!(5));
        data.insert("source".into(), json!(source));
        data.insert("key_binding_active".into(), json!(key_active));
        data.insert("applied".into(), json!(wrote));
        data.insert("lock_counter".into(), json!(self.input.mouse.lock_counter));
        self.runtime.vm.emit("mouse_lock", data);
        wrote
    }

    /// Release the mouse lock when a transition or input completes.
    pub fn write_transition_complete_mouse_lock(&mut self, source: &str) {
        self.input.mouse.write_transition_complete_lock();
        self.runtime.vm.emit(
            "mouse_lock",
            Map::from_iter([
                ("write".to_string(), json!(0)),
                ("source".to_string(), json!(source)),
                (
                    "lock_counter".to_string(),
                    json!(self.input.mouse.lock_counter),
                ),
            ]),
        );
    }

    /// Suppress mouse clicks for one frame after a UI screen closes.
    pub fn write_ui_close_mouse_lock(&mut self, source: &str) {
        self.input.mouse.write_ui_close_lock();
        self.runtime.vm.emit(
            "mouse_lock",
            Map::from_iter([
                ("write".to_string(), json!(1)),
                ("source".to_string(), json!(source)),
                (
                    "lock_counter".to_string(),
                    json!(self.input.mouse.lock_counter),
                ),
            ]),
        );
    }

    /// Advance one 60 Hz logic tick unless paused on text/menu/overlay.
    pub fn logic_tick(&mut self) -> bool {
        let result = match catch_unwind(AssertUnwindSafe(|| self.logic_tick_inner())) {
            Ok(result) => {
                if self.message_box.is_none() {
                    self.title_failures = 0;
                }
                result
            }
            Err(payload) => {
                self.report_internal_error(&messages::panic_text(payload.as_ref()));
                false
            }
        };
        self.forget_wheel_on_screen_change();
        self.wheel.gallery_stepped = false;
        self.note_new_asset_problems();
        self.input.poll();
        result
    }

    fn logic_tick_inner(&mut self) -> bool {
        self.reopen_selection_unshown();
        // Nothing advances while a message is open.
        if self.is_finished() || self.message_box.is_some() {
            return false;
        }
        self.quick_state.priority_frame = false;
        self.quick_state.click_frame_action = None;
        self.quick_state.click_event_checkpoint = None;
        self.quick_state.click_queued_snapshot = None;
        if self.title_opening_transition_remaining > 0 {
            self.title_opening_transition_remaining -= 1;
        }
        if self.title_closing_transition_remaining > 0 {
            self.title_closing_transition_remaining -= 1;
            if self.title_closing_transition_remaining <= 0 {
                self.finish_title_quick_load();
                self.finish_title_start();
            }
            return false;
        }
        if let Some(result) = self.tick_replay_transition() {
            return result;
        }
        self.process_gallery_events();
        self.sync_mode_flags_to_app();
        if self.title_menu_active
            || self.controller_screen_active
            || self.music_mode_active
            || self.system_active
            || self.pause_active
            || self.transparency_popup_active
            || self.likability_active
            || self.title_return_confirm_active
            || self.gallery_active
            || self.selection_screen.is_some()
            || self.selection_unshown
            || self.map_screen.is_some()
        {
            self.tick_open_screen();
            return false;
        }
        if self.runtime.ending_sequence_active() {
            self.runtime.advance_ending_sequence_frame();
            return true;
        }
        if self.runtime.ended {
            self.leave_ended_runtime();
            return false;
        }
        self.runtime.vm.runtime_skip_flags = self.runtime.skip_flags;
        self.update_current_line_read_status();
        self.runtime.vm.options_bitmask = self.runtime.options_bitmask;
        let ctrl_held = self.input.held(6);
        self.runtime.vm.update_audio_gate(ctrl_held);
        let fast_forwarding = self.runtime.is_fast_forwarding(ctrl_held);
        self.runtime.update_fast_forwarding(fast_forwarding);
        self.process_audio_events();
        self.runtime.vm.advance_scene_frame();
        if self.runtime.vm.effect_running() {
            // The script waits for the effect. Ctrl or skip mode jumps to its
            // final frame, which is drawn before the script goes on.
            if !self.fast_forward_effect() {
                self.runtime.advance_transition_effects(1);
            }
            if self.runtime.vm.effect_running() {
                return true;
            }
        }
        if self.page_popup.is_some() {
            self.tick_page_popup();
            return true;
        }
        // A fast-forwarded line is left and the next one reached in the same
        // update, so one line passes per update.
        if self.waiting_text && !self.tick_text_wait(fast_forwarding) {
            return false;
        }
        if self.runtime.vm.current_menu.is_some() {
            self.tick_choice_menu();
            return false;
        }
        if self.runtime.wait_frames > 0 {
            let skip_flags = self.runtime.effective_skip_flags();
            if let Some(source) = self.input.wait_skip_source(skip_flags) {
                self.log(format!(
                    "wait skipped by input ({source})"
                ));
                self.emit_input_action(5, format!("wait skip predicate: {source}"));
                self.runtime.skip_current_wait(source);
            } else {
                self.runtime.wait_frames -= 1;
                self.runtime.advance_frames(1, None);
                if self.runtime.wait_frames > 0 {
                    return true;
                }
            }
        }
        self.run_script_steps()
    }

    fn tick_choice_menu(&mut self) {
        if !self.runtime.vm.text_voice_presented {
            self.runtime.vm.present_text_voice_frame();
        }
        self.menu_waiting = true;
        let count = self.current_menu_option_count();
        if self.runtime.menu_selected_index >= 0 {
            self.runtime.menu_selected_index =
                Self::clamp_index(self.runtime.menu_selected_index, count);
        }
        self.autosave_choice_menu();
    }

    /// One update of a displayed line. Returns whether fast-forwarding left it.
    fn tick_text_wait(&mut self, fast_forwarding: bool) -> bool {
        if !self.runtime.vm.text_voice_presented {
            self.runtime.vm.present_text_voice_frame();
            self.process_audio_events();
        }
        self.repeat_line_voice();
        let ctrl_held = self.input.held(6);
        let skip_flag = self.runtime.skip_mode_flag();
        // Option bit 1 restricts skip-mode fast-forwarding to lines whose
        // command row was already read; an unread line is revealed at the text
        // speed and waits for the player while skip mode stays on.
        if fast_forwarding && self.reveal_glyphs.is_some() {
            self.complete_reveal();
            return false;
        }
        if ctrl_held {
            self.log("ctrl held skipped text wait");
            self.emit_input_action(6, "ctrl held skipped text wait");
            self.runtime.mark_wait_skipped("ctrl_held");
            return self.advance_text();
        }
        if skip_flag && fast_forwarding {
            self.skip_wait_counter -= 1;
            if self.skip_wait_counter > 0 {
                return false;
            }
            self.log("skip-mode flag advanced text");
            self.runtime.mark_wait_skipped("skip_flag");
            return self.advance_text();
        }
        if self.reveal_glyphs.is_some() {
            self.step_reveal();
            return false;
        }
        if skip_flag || !self.runtime.auto_mode_flag() {
            return false;
        }
        if self.auto_wait_counter < 0 {
            // Auto was switched on after the reveal: count from here.
            self.arm_auto_wait();
            return false;
        }
        // The countdown runs while a voice plays; only the advance waits.
        self.auto_wait_counter = (self.auto_wait_counter - 1).max(0);
        let voice_playing = self
            .audio_player
            .as_ref()
            .is_some_and(|player| player.voice_bank_playing());
        if self.auto_wait_counter == 0
            && self
                .runtime
                .auto_advance_ready(&self.input, voice_playing)
        {
            self.log("auto-advanced text");
            self.advance_text();
        }
        false
    }

    /// With voice repeat on and auto mode off, replay the line once it ends.
    fn repeat_line_voice(&mut self) {
        if self.runtime.voice_repeat
            && !self.runtime.auto_mode_flag()
            && !self.current_line_voice_names().is_empty()
        {
            let current_playing = self
                .audio_player
                .as_ref()
                .map(|player| player.voice_bank_playing())
                .unwrap_or(false);
            if !current_playing {
                let voices = self.current_line_voice_names();
                let replayed_voice = if let Some(player) = self.audio_player.as_mut() {
                    let last_matches = player.last_voice_replay_matches_names(&voices);
                    if last_matches {
                        player
                            .replay_last_voice(Some(self.runtime.game()))
                            .ok()
                    } else {
                        None
                    }
                } else {
                    None
                };
                if let Some(name) = replayed_voice {
                    self.runtime.vm.refresh_ducking_for_voice_playing(true);
                    self.runtime.vm.emit(
                        "voice_replay",
                        Map::from_iter([
                            ("replayed".to_string(), json!(true)),
                            ("source".to_string(), json!("voice_repeat")),
                            ("file".to_string(), json!(name)),
                        ]),
                    );
                    self.sync_audio_playback_state();
                }
            }
        }
    }

    /// Held-key repeats of the screens that pause the script.
    fn tick_open_screen(&mut self) {
        if self.map_screen.is_some()
            && !self.system_active
            && !self.likability_active
            && !self.title_return_confirm_active
            && !self.pause_active
            && !self.transparency_popup_active
        {
            self.tick_map_transition();
        }
        if self.system_active {
            self.system_repeat_tick();
        }
        // Title keys do nothing under the name dialog or the closing wipe.
        if self.title_menu_active
            && !self.system_active
            && !self.music_mode_active
            && self.name_dialog.is_none()
            && self.title_start_pending.is_none()
        {
            let f5 = self.input.held(18);
            let f6 = self.input.held(19);
            if let Some(page) = self.gallery_page.tick(f5, f6) {
                self.emit_gallery_page_event(if f5 { "F5" } else { "F6" }, page);
            }
        }
    }

    fn leave_ended_runtime(&mut self) {
        if self.runtime.last_error.is_none() && self.error.is_none() {
            self.return_to_title_after_scene_end();
            return;
        }
        let message = self
            .runtime
            .last_error
            .clone()
            .or_else(|| self.error.clone())
            .unwrap_or_else(|| "runtime ended with error".into());
        self.report_script_error("runtime.ended_error", message);
    }

    /// Step the script until something needs a frame or the player.
    fn run_script_steps(&mut self) -> bool {
        let mut steps_this_tick = 0u64;
        while !self.is_finished() {
            if self.title_menu_active
                || self.pause_active
                || self.music_mode_active
                || self.system_active
                || self.controller_screen_active
                || self.gallery_active
                || self.selection_screen.is_some()
                || self.selection_unshown
                || self.map_screen.is_some()
                || self.page_popup.is_some()
            {
                return true;
            }
            if self.waiting_text {
                return true;
            }
            if self.runtime.vm.current_menu.is_some() {
                self.menu_waiting = true;
                return true;
            }
            if steps_this_tick >= self.options.max_steps_per_tick {
                if !self.frame_step_budget_noted {
                    let budget = self.options.max_steps_per_tick;
                    self.runtime.vm.add_diagnostic(
                        "app.frame_step_budget",
                        format!(
                            "stopped after {budget} VM steps in one 60 Hz tick; continuing next frame"
                        ),
                        "info",
                        Map::new(),
                    );
                    self.frame_step_budget_noted = true;
                }
                return true;
            }
            self.runtime.sync_tick();
            let result = self.runtime.vm.step();
            self.runtime.steps += 1;
            steps_this_tick += 1;
            if self.replay_starting {
                // The first stop of a replay has to be a layer update.
                let update = self.runtime.vm.current_opcode() == Some(0x06);
                if update && result.error.is_none() {
                    self.replay_starting = false;
                } else if result.status != 0 {
                    let reason = result.error.clone().unwrap_or_else(|| {
                        format!(
                            "instruction {:?} came before the first layer update",
                            self.runtime.vm.current_opcode()
                        )
                    });
                    self.report_script_error("app.replay_start", reason);
                    return true;
                }
            }
            if matches!(result.status, 4 | 5 | 7) {
                self.new_game_starting = false;
            }
            self.capture_backlog_events();
            self.process_gallery_events();
            if self.map_black_hold
                && matches!(
                    self.runtime.vm.current_opcode(),
                    Some(0x06) | Some(0x07) | Some(0x08)
                )
            {
                // A running effect takes the black picture as its start. A
                // change without one is on screen at once, drawn yet or not.
                if self.runtime.vm.effect_running() {
                    self.map_black_hold = false;
                } else {
                    self.end_map_black_hold();
                }
            }
            let status = result.status;
            let controller = resolve_controller_status(
                status,
                Some(self.runtime.vm.game.build_profile.as_str()),
            );
            if status == 0 {
                self.runtime.controller_state = 0;
                continue;
            }
            if status == 2 {
                self.runtime.controller_state = 0;
                if result.scene_end == Some(SceneEnd::Replay) {
                    self.runtime.last_reason = Some("scene_replay_end".into());
                    self.begin_scene_replay_end();
                    return true;
                }
                if result.scene_end == Some(SceneEnd::Script) {
                    let at_end = result.error_code.as_deref() == Some("vm.end_action_zero");
                    let replay = self.scene_replay_running();
                    match result.error.clone() {
                        Some(error) if at_end && replay => {
                            self.end_replay_at_script_end(error);
                            return true;
                        }
                        Some(error) if at_end => {
                            self.report_story_end_error(error);
                            return true;
                        }
                        None if replay => {
                            self.leave_replay_to_title();
                            return true;
                        }
                        _ => {}
                    }
                }
                self.runtime.ended = true;
                self.runtime.last_reason = Some("scene_end".into());
                if let Some(error) = result.error {
                    let code = result.error_code.as_deref().unwrap_or("runtime.scene_end_error");
                    self.report_script_error(code, error);
                    return true;
                }
                self.return_to_title_after_scene_end();
                return true;
            }
            let Some(controller) = controller else {
                self.report_script_error(
                    "runtime.invalid_status",
                    format!("program call returned unexpected status {status}"),
                );
                return true;
            };
            self.runtime.last_controller_status = Some(status);
            if status == 13 {
                self.runtime.controller_state = 0;
                let version = self.runtime.vm.game.params.version;
                if version < (5, 8) {
                    self.runtime.vm.add_diagnostic(
                        "runtime.selection_older_title_unsupported",
                        format!(
                            "older title params v{}.{} called program call 14 selection modal; older titles have no selection screen, continuing without a modal",
                            version.0, version.1
                        ),
                        "warning",
                        Map::new(),
                    );
                    self.runtime.vm.emit(
                        "selection_older_title_skipped",
                        Map::from_iter([
                            ("program_id".to_string(), json!(14)),
                            ("version".to_string(), json!(format!("{}.{}", version.0, version.1))),
                            ("result_written".to_string(), json!(false)),
                        ]),
                    );
                    self.runtime.pass_through_controller_status13();
                    continue;
                }
                let is_selection_call = result.program_id == Some(14);
                // Any compatible newer title opens the modal even if its
                // controller mapping has no screen. The call is never
                // passed over; other programs of this status still are.
                if is_selection_call && self.try_start_selection_screen(false) {
                    return true;
                }
                if controller.has_screen {
                    self.runtime.pass_through_controller_status13();
                }
                self.log(
                    "controller status 13: program without a screen skipped (non-blocking pass-through)",
                );
                continue;
            }
            if status == 10 || status == 15 {
                let screen = controller
                    .screen_name
                    .clone()
                    .unwrap_or_else(|| format!("status_{status}"));
                let registered = self.runtime.dispatch_optional_screen_hook(status, &screen);
                if !registered {
                    self.runtime.controller_state = 0;
                    self.log(format!(
                        "controller status {status}: optional screen hook {screen:?} not registered; no-op"
                    ));
                    continue;
                }
            }
            if status == 8 {
                self.runtime.controller_state = 0;
                self.controller_screen_active = false;
                self.controller_screen_status = None;
                self.controller_screen_kind = None;
                self.controller_screen_message = None;
                let started = self.runtime.start_ending_sequence();
                if started {
                    self.log("controller status 8: ending sequence started");
                    return true;
                }
                self.log("controller status 8: ending sequence missing/completed; resuming VM");
                continue;
            }
            if status == 3 {
                self.runtime.controller_state = controller.state.unwrap_or(0);
                if self.runtime.vm.effect_running() {
                    self.fast_forward_effect();
                    return true;
                }
                continue;
            }
            if status == 4 {
                self.runtime.controller_state = controller.state.unwrap_or(4);
                let menu = result
                    .menu
                    .clone()
                    .or_else(|| self.runtime.vm.current_menu.clone());
                let Some(menu) = menu else {
                    self.report_script_error(
                        "runtime.menu_missing",
                        "status 4 without menu state".into(),
                    );
                    return true;
                };
                let options = menu
                    .get("options")
                    .and_then(Value::as_array)
                    .map(|a| a.len())
                    .unwrap_or(0);
                self.runtime.select_preselected_row(&menu);
                self.pending_choice_autosave =
                    self.runtime.vm.scene.effect_settings.auto_save_choices
                        && menu.get("auto_save").and_then(Value::as_bool) == Some(true);
                self.menu_waiting = true;
                self.log(format!("menu waiting ({options} options)"));
                return true;
            }
            if status == 5 {
                self.runtime.controller_state = controller.state.unwrap_or(3);
                self.waiting_text = true;
                self.current_text_signature = self.current_text_signature_from_runtime();
                self.start_text_line();
                self.log("text waiting for player input");
                return true;
            }
            if status == 7 {
                self.runtime.controller_state = controller.state.unwrap_or(5);
                self.runtime.last_wait_state = Some(result.wait_state);
                self.runtime.wait_frames = result.wait_frames.max(0);
                if self.runtime.wait_frames == 0 {
                    continue;
                }
                return true;
            }
            if status == 9 && result.program_id == Some(2) {
                // Compatibility with the existing build-profile-C controller
                // placeholder fixture (no UI pack configured): when a UI pack
                // is present or the title is an older-format title, program
                // id 2 opens the location map screen / its choice-list
                // fallback instead of the generic placeholder.
                let legacy_placeholder = self.ui_pack.is_none()
                    && self.runtime.game().build_profile == "C"
                    && self.runtime.game().params.version >= (5, 8);
                if !legacy_placeholder {
                    self.runtime.controller_state = 0;
                    if self.try_start_map_screen() {
                        return true;
                    }
                }
            }
            if crate::page_screen::is_popup_call(
                self.runtime.vm.game.params.version,
                status,
                result.program_id,
            ) {
                self.runtime.controller_state = 0;
                if self.try_open_page_popup() {
                    return true;
                }
                continue;
            }
            self.report_stubbed_controller(status, result.program_id, &controller);
            if controller.kind == "noop" {
                continue;
            }
            // There is no movie playback: go on where the movie would end.
            if controller.screen_kind() == ControllerScreenKind::Movie {
                self.runtime.controller_state = 0;
                if !std::mem::replace(&mut self.movie_noted, true) {
                    let mut details = self.script_details();
                    details.insert("error".into(), json!("movie playback is not supported"));
                    self.log_player_message(MessageId::Silent, "continues", details);
                }
                continue;
            }
            self.new_game_starting = false;
            self.open_controller_screen(controller);
            return true;
        }
        true
    }

    /// Record a controller status whose screen is only stubbed here.
    fn report_stubbed_controller(
        &mut self,
        status: i32,
        program_id: Option<i32>,
        controller: &ControllerStatusInfo,
    ) {
        if let Some(state) = controller.state {
            self.runtime.controller_state = state;
        }
        let mut data = Map::new();
        data.insert("status".into(), json!(status));
        data.insert(
            "program_id".into(),
            program_id.map(|v| json!(v)).unwrap_or(Value::Null),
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
                "external controller screen/status stubbed in interactive runtime".into()
            })),
        );
        self.runtime.vm.emit("controller_stub", data);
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
        extra.insert(
            "screen_kind".into(),
            json!(controller.screen_kind().as_str()),
        );
        self.runtime.vm.add_diagnostic(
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
    }
}

impl InteractiveApp {
    /// The story reached a script end that cannot end it.
    fn report_story_end_error(&mut self, error: String) {
        let script = self.runtime.vm.script_name.clone().unwrap_or_default();
        let mut details = self.script_details();
        details.insert("reason".into(), json!(error));
        self.record_script_error("vm.end_action_zero", &error);
        self.switch_auto_and_skip_off();
        self.waiting_text = false;
        let id = if std::mem::take(&mut self.new_game_starting) {
            MessageId::NewGame
        } else {
            MessageId::StoryEnd
        };
        self.show_message(id, id.with_file(&script), AfterMessage::Title, details);
    }
}
