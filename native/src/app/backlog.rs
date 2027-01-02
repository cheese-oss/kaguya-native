use super::*;

impl InteractiveApp {
    pub(super) fn ensure_backlog_visual_resolution(&mut self) {
        if self.backlog_visual_resolved {
            return;
        }
        let pack = self
            .ui_pack
            .as_ref()
            .and_then(|ui| ui.backlog.as_ref());
        let assets = resolve_backlog_assets(self.runtime.game(), pack);
        // Without any art the panels are drawn plain, and held repeat uses the
        // slower interval of that plain-panel fallback.
        if !assets.any_resolved {
            for repeat in self
                .backlog_visual_key_repeats
                .iter_mut()
                .chain(&mut self.backlog_visual_button_repeats)
            {
                repeat.repeat_interval = HELD_REPEAT_INTERVAL_FRAMES;
            }
        }
        let diagnostics = assets.diagnostics.clone();
        self.backlog_visual_assets = Some(assets);
        self.backlog_visual_resolved = true;
        self.forward_audio_diagnostics(diagnostics);
    }

    pub fn backlog_visual_assets(&self) -> Option<&BacklogAssets> {
        self.backlog_visual_assets.as_ref()
    }

    pub fn backlog_visual_scroll(&self) -> usize {
        backlog_clamp_scroll(self.system_scroll as i32, self.backlog.len())
    }

    pub fn backlog_visual_max_scroll(&self) -> usize {
        backlog_max_scroll(self.backlog.len())
    }

    pub fn set_backlog_entry_voices(&mut self, index: usize, voices: Vec<String>) {
        if index >= self.backlog_voices.len() {
            self.backlog_voices.resize(index + 1, Vec::new());
        }
        self.backlog_voices[index] = voices;
    }

    pub fn set_backlog_voices(&mut self, voices: Vec<Vec<String>>) {
        self.backlog_voices = voices;
    }

    fn backlog_visual_layout(&self, width: i32, height: i32) -> crate::backlog::ScaledBacklogLayout {
        let layout = self
            .ui_pack
            .as_ref()
            .and_then(|ui| ui.backlog.as_ref())
            .map(|pack| pack.layout.clone())
            .unwrap_or_default();
        layout.scaled(width.max(1), height.max(1))
    }

    fn backlog_visual_frame_size(&self) -> (i32, i32) {
        if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        }
    }

    pub(super) fn backlog_visual_controls(&self) -> BacklogVisualControls {
        let total = self.backlog.len();
        let max_scroll = backlog_max_scroll(total);
        BacklogVisualControls {
            scroll: self.system_scroll.min(max_scroll),
            max_scroll,
            hover_voice_row: self.backlog_visual_hover_voice,
            pressed_voice_row: self.backlog_visual_pressed_voice,
            hover_scroll_up: self.backlog_visual_hover_scroll_up,
            hover_scroll_down: self.backlog_visual_hover_scroll_down,
            pressed_scroll_up: self.backlog_visual_pressed_scroll_up,
            pressed_scroll_down: self.backlog_visual_pressed_scroll_down,
        }
    }

    fn reset_backlog_visual_controls(&mut self) {
        self.backlog_visual_hover_voice = None;
        self.backlog_visual_pressed_voice = None;
        self.backlog_visual_hover_scroll_up = false;
        self.backlog_visual_hover_scroll_down = false;
        self.backlog_visual_pressed_scroll_up = false;
        self.backlog_visual_pressed_scroll_down = false;
        self.backlog_visual_dragging_cursor = false;
        for repeat in &mut self.backlog_visual_key_repeats {
            repeat.reset();
        }
        for repeat in &mut self.backlog_visual_button_repeats {
            repeat.reset();
        }
        self.last_backlog_visual = None;
    }

    fn stop_backlog_voice_replay(&mut self) {
        if let Some(player) = self.audio_player.as_mut() {
            if player.stop_backlog_voice() {
                self.runtime.vm.emit(
                    "voice_replay",
                    Map::from_iter([
                        ("source".to_string(), json!("backlog_close")),
                        ("stopped".to_string(), json!(true)),
                    ]),
                );
            }
        }
    }

    fn begin_backlog_modal(&mut self, from_game: bool) {
        self.reset_all_held_repeats();
        self.ensure_backlog_visual_resolution();
        self.reset_backlog_visual_controls();
        self.backlog_modal_from_game = from_game;
        let (overlay_visible, overlay_flag_a, overlay_flag_b) = self.runtime.backlog_modal.open(
            self.runtime.overlay_visible,
            self.runtime.overlay_flag_a,
            self.runtime.overlay_flag_b,
        );
        // Opening completes; the modal now waits for it to be closed.
        self.runtime.backlog_modal.poll(true);
        self.runtime.overlay_visible = overlay_visible;
        self.runtime.overlay_flag_a = overlay_flag_a;
        self.runtime.overlay_flag_b = overlay_flag_b;
        self.backlog_composition = BacklogComposition::from_count(self.backlog.len());
        let mut data = Map::new();
        data.insert("state".into(), json!(self.runtime.backlog_modal.state));
        data.insert("entries".into(), json!(self.backlog.len()));
        data.insert(
            "composition".into(),
            json!({
                "whole_set_call": self.backlog_composition.whole_set_call,
                "range_start": self.backlog_composition.range_start,
                "range_end": self.backlog_composition.range_end,
                "scroll_offset": self.backlog_composition.scroll_offset,
            }),
        );
        data.insert(
            "overlay_visible".into(),
            json!(self.runtime.overlay_visible),
        );
        data.insert("overlay_flag_a".into(), json!(self.runtime.overlay_flag_a));
        data.insert("overlay_flag_b".into(), json!(self.runtime.overlay_flag_b));
        data.insert("from_game".into(), json!(from_game));
        self.runtime.vm.emit("backlog_modal", data);
    }

    pub fn open_backlog_from_system(&mut self) {
        self.system_active = true;
        self.begin_backlog_modal(false);
        self.system_set_page(SystemPage::Backlog);
        self.system_selected_index = 0;
        self.system_scroll = self.backlog_composition.scroll_offset;
        self.runtime.vm.emit(
            "scene_queue",
            Map::from_iter([
                ("screen_name".to_string(), json!("history log")),
                ("source".to_string(), json!("system_menu")),
            ]),
        );
    }

    pub fn open_backlog_from_backspace(&mut self) {
        if self.controller_screen_active || self.music_mode_active || self.title_menu_active {
            return;
        }
        // Backspace hides the overlay and queues the log screen.
        self.runtime.overlay_visible = 0;
        self.system_active = true;
        self.pause_active = false;
        self.begin_backlog_modal(true);
        self.system_page = SystemPage::Backlog;
        self.system_selected_index = 0;
        self.system_scroll = self.backlog_composition.scroll_offset;
        self.system_message = None;
        self.pending_slot = None;
        self.last_system_hits.clear();
        self.runtime.queue_scene_key("history log", "backspace");
        self.runtime.vm.emit(
            "backlog_open",
            Map::from_iter([
                ("source".to_string(), json!("backspace")),
                (
                    "overlay_visible".to_string(),
                    json!(self.runtime.overlay_visible),
                ),
            ]),
        );
        self.runtime.vm.add_diagnostic_simple(
            "input.backlog_backspace",
            "Backspace hid the overlay and queued history log; the log opened with the overlay flags cleared, to be restored on close",
            "info",
        );
        self.log("backlog opened via Backspace");
    }

    pub(super) fn restore_backlog_modal_if_active(&mut self) {
        if !self.runtime.backlog_modal.active {
            return;
        }
        self.stop_backlog_voice_replay();
        self.runtime.backlog_modal.poll(false);
        let (overlay_visible, overlay_flag_a, overlay_flag_b) = self.runtime.backlog_modal.restore();
        self.runtime.overlay_visible = overlay_visible;
        self.runtime.overlay_flag_a = overlay_flag_a;
        self.runtime.overlay_flag_b = overlay_flag_b;
        self.reset_backlog_visual_controls();
        self.runtime.vm.emit(
            "backlog_modal",
            Map::from_iter([
                ("state".to_string(), json!(2)),
                ("action".to_string(), json!("restore_close")),
                ("overlay_visible".to_string(), json!(overlay_visible)),
                ("overlay_flag_a".to_string(), json!(overlay_flag_a)),
                ("overlay_flag_b".to_string(), json!(overlay_flag_b)),
            ]),
        );
        self.write_ui_close_mouse_lock("close_backlog_modal");
    }

    pub(super) fn close_backlog_modal(&mut self) {
        self.reset_all_held_repeats();
        self.stop_backlog_voice_replay();
        self.restore_backlog_modal_if_active();
        self.reset_backlog_visual_controls();
        if self.backlog_modal_from_game {
            self.backlog_modal_from_game = false;
            self.system_active = false;
            self.system_page = SystemPage::Main;
            self.pending_slot = None;
            self.system_message = None;
            self.last_system_hits.clear();
            self.log("backlog closed; resuming script context");
        } else {
            self.system_set_page(SystemPage::Main);
        }
    }

    fn backlog_visual_scroll_to(&mut self, scroll: i32) {
        let total = self.backlog.len();
        let max_scroll = backlog_max_scroll(total);
        let next = scroll.clamp(0, max_scroll as i32) as usize;
        self.system_scroll = next;
        self.backlog_composition.scroll_offset = next;
        self.system_selected_index = if total == 0 { 0 } else { next.min(total - 1) };
        self.backlog_visual_hover_voice = None;
        self.backlog_visual_pressed_voice = None;
    }

    pub(super) fn backlog_scroll_step(&mut self, delta: i32) {
        self.backlog_visual_scroll_to(self.system_scroll as i32 + delta);
    }

    pub(super) fn backlog_repeat_tick(&mut self) {
        if self.system_page != SystemPage::Backlog {
            return;
        }
        // Held Up/Down keys: 30-frame initial delay, then repeat.
        for (index, slot) in [1u8, 2].iter().enumerate() {
            let held = self.slot_key_held(*slot);
            let fire = if !held {
                self.backlog_visual_key_repeats[index].reset();
                false
            } else {
                self.backlog_visual_key_repeats[index].tick(true)
            };
            if fire {
                self.backlog_scroll_step(if *slot == 1 { -1 } else { 1 });
            }
        }
        // Held scrollbar buttons likewise.
        for (index, held) in [
            self.backlog_visual_pressed_scroll_up,
            self.backlog_visual_pressed_scroll_down,
        ]
        .into_iter()
        .enumerate()
        {
            let fire = if !held {
                self.backlog_visual_button_repeats[index].reset();
                false
            } else {
                self.backlog_visual_button_repeats[index].tick(true)
            };
            if fire {
                self.backlog_scroll_step(if index == 0 { -1 } else { 1 });
            }
        }
    }

    pub(super) fn backlog_visual_note_key_edge(&mut self, index: usize) {
        if let Some(repeat) = self.backlog_visual_key_repeats.get_mut(index) {
            repeat.edge(true);
        }
    }

    pub(super) fn handle_backlog_visual_mouse_move(&mut self, x: f32, y: f32) {
        let (width, height) = self.backlog_visual_frame_size();
        let layout = self.backlog_visual_layout(width, height);
        let max_scroll = backlog_max_scroll(self.backlog.len());
        if self.backlog_visual_dragging_cursor {
            let scroll = layout.scroll_from_pointer_y(y as i32, max_scroll);
            self.backlog_visual_scroll_to(scroll as i32);
        }
        let contains = |rect: Rect| rect.contains_point(x, y);
        self.backlog_visual_hover_scroll_up = contains(layout.scroll_up);
        self.backlog_visual_hover_scroll_down = contains(layout.scroll_down);
        let scroll = self.system_scroll.min(max_scroll);
        let mut hover_voice = None;
        for row in 0..4 {
            let index = scroll + row;
            if index >= self.backlog.len() {
                break;
            }
            let has_voice = self
                .backlog_voices
                .get(index)
                .map(|voices| !voices.is_empty())
                .unwrap_or(false);
            if has_voice && contains(layout.voice_buttons[row]) {
                hover_voice = Some(row);
                break;
            }
        }
        self.backlog_visual_hover_voice = hover_voice;
    }

    pub(super) fn handle_backlog_visual_mouse_down(&mut self, x: f32, y: f32) {
        if self.backlog_visual_pressed_scroll_up
            || self.backlog_visual_pressed_scroll_down
            || self.backlog_visual_pressed_voice.is_some()
            || self.backlog_visual_dragging_cursor
        {
            return;
        }
        let (width, height) = self.backlog_visual_frame_size();
        let layout = self.backlog_visual_layout(width, height);
        let max_scroll = backlog_max_scroll(self.backlog.len());
        let contains = |rect: Rect| rect.contains_point(x, y);
        if contains(layout.scroll_up) {
            self.backlog_visual_hover_scroll_up = true;
            self.backlog_visual_pressed_scroll_up = true;
            self.backlog_visual_button_repeats[0].edge(true);
            self.backlog_scroll_step(-1);
            self.emit_input_action(1, "backlog scroll-up button step -1");
            return;
        }
        if contains(layout.scroll_down) {
            self.backlog_visual_hover_scroll_down = true;
            self.backlog_visual_pressed_scroll_down = true;
            self.backlog_visual_button_repeats[1].edge(true);
            self.backlog_scroll_step(1);
            self.emit_input_action(2, "backlog scroll-down button step +1");
            return;
        }
        let cursor = layout.cursor_rect(self.system_scroll.min(max_scroll), max_scroll);
        if contains(layout.scroll_track) || contains(cursor) {
            self.backlog_visual_dragging_cursor = true;
            let scroll = layout.scroll_from_pointer_y(y as i32, max_scroll);
            self.backlog_visual_scroll_to(scroll as i32);
            return;
        }
        let scroll = self.system_scroll.min(max_scroll);
        for row in 0..4 {
            let index = scroll + row;
            if index >= self.backlog.len() {
                break;
            }
            let has_voice = self
                .backlog_voices
                .get(index)
                .map(|voices| !voices.is_empty())
                .unwrap_or(false);
            if has_voice && contains(layout.voice_buttons[row]) {
                self.backlog_visual_pressed_voice = Some(row);
                self.backlog_visual_hover_voice = Some(row);
                self.activate_backlog_visual_voice(index);
                return;
            }
        }
    }

    pub(super) fn handle_backlog_visual_mouse_up(&mut self) {
        self.backlog_visual_pressed_voice = None;
        self.backlog_visual_pressed_scroll_up = false;
        self.backlog_visual_pressed_scroll_down = false;
        self.backlog_visual_dragging_cursor = false;
        for repeat in &mut self.backlog_visual_button_repeats {
            repeat.reset();
        }
    }

    fn activate_backlog_visual_voice(&mut self, entry_index: usize) {
        let Some(voice_name) = self
            .backlog_voices
            .get(entry_index)
            .and_then(|voices| voices.first())
            .cloned()
        else {
            return;
        };
        let replayed_voice = match self.audio_player.as_mut() {
            Some(player) => player
                .play_backlog_voice(Some(self.runtime.game()), &voice_name)
                .map_err(|message| (message, "voice_unavailable")),
            None => Err((
                "audio playback is disabled/unavailable; backlog voice replay could not be started"
                    .to_string(),
                "audio_playback_unavailable",
            )),
        };
        match replayed_voice {
            Ok(name) => {
                self.runtime.vm.emit(
                    "voice_replay",
                    Map::from_iter([
                        ("source".to_string(), json!("backlog")),
                        ("row_entry".to_string(), json!(entry_index)),
                        ("file".to_string(), json!(name)),
                        ("replayed".to_string(), json!(true)),
                        ("skipped".to_string(), json!(false)),
                    ]),
                );
                self.runtime.vm.add_diagnostic_simple(
                    "app.backlog_voice_replay",
                    format!(
                        "backlog row entry {entry_index} replayed voice clip {name:?} on the dedicated backlog channel (modal stays open; BGM/script voice untouched)"
                    ),
                    "info",
                );
                self.log(format!(
                    "backlog voice replay row entry {entry_index}: {name:?}"
                ));
            }
            Err((message, reason)) => {
                self.runtime.vm.emit(
                    "voice_replay",
                    Map::from_iter([
                        ("source".to_string(), json!("backlog")),
                        ("row_entry".to_string(), json!(entry_index)),
                        ("file".to_string(), json!(voice_name)),
                        ("replayed".to_string(), json!(false)),
                        ("skipped".to_string(), json!(true)),
                        ("reason".to_string(), json!(reason)),
                        ("message".to_string(), json!(message)),
                    ]),
                );
                self.runtime.vm.add_diagnostic(
                    "app.backlog_voice_replay_unavailable",
                    format!("backlog voice replay did not start: {message}"),
                    "warning",
                    Map::new(),
                );
                self.log(format!("backlog voice replay unavailable: {message}"));
            }
        }
    }

    pub(super) fn capture_backlog_events(&mut self) {
        let len = self.runtime.vm.events.len();
        if self.backlog_event_cursor > len {
            self.backlog_event_cursor = 0;
        }
        let mut entries = Vec::new();
        let mut voices_list = Vec::new();
        for event in &self.runtime.vm.events[self.backlog_event_cursor..len] {
            if event.kind != "text" {
                continue;
            }
            let speaker = event
                .data
                .get("speaker")
                .and_then(Value::as_str)
                .map(|s| s.to_string())
                .filter(|s| !s.is_empty());
            let text = event
                .data
                .get("text")
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string();
            if text.is_empty() && speaker.is_none() {
                continue;
            }
            let voices: Vec<String> = event
                .data
                .get("voices")
                .and_then(Value::as_array)
                .map(|items| {
                    items
                        .iter()
                        .filter_map(Value::as_str)
                        .map(|s| s.to_string())
                        .collect()
                })
                .unwrap_or_default();
            let command = event
                .data
                .get("command_index")
                .and_then(Value::as_i64)
                .or_else(|| self.runtime.vm.current_command.map(i64::from))
                .unwrap_or(-1);
            let signature = format!(
                "{}|{}|{}",
                command,
                speaker.clone().unwrap_or_default(),
                text
            );
            entries.push(BacklogEntry {
                tick: event.tick,
                speaker,
                text,
                signature,
            });
            voices_list.push(voices);
        }
        self.backlog_event_cursor = len;
        if self.backlog_voices.len() < self.backlog.len() {
            self.backlog_voices.resize(self.backlog.len(), Vec::new());
        }
        self.backlog.extend(entries);
        self.backlog_voices.extend(voices_list);
    }
}
