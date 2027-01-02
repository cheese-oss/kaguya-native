use super::*;

impl InteractiveApp {
    pub fn current_command_strip_regions(&self) -> Vec<MenuHitRegion> {
        let (width, height) = if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        };
        crate::ui::COMMAND_BUTTONS
            .iter()
            .enumerate()
            .map(|(slot, button)| MenuHitRegion {
                index: slot as i32,
                label: COMMAND_STRIP_LABELS
                    .get(slot)
                    .copied()
                    .unwrap_or(button.name)
                    .to_string(),
                rect: scaled_rect(button.rect, width, height),
            })
            .collect()
    }

    /// Command strip visibility: normal gameplay/text overlay only,
    /// hidden on title/system/backlog/controller/menu/pause modals, when no
    /// text overlay is active, or while the message window is erased.
    pub fn command_strip_visible(&self) -> bool {
        self.command_strip_active
            && !self.screen_over_play()
            && !self.message_window_erased
            && !self.runtime.ended
            && ((self.waiting_text && self.runtime.vm.current_menu.is_none())
                || self.picture_buttons().is_some())
    }

    /// Whether another screen or popup covers the game.
    pub(super) fn screen_over_play(&self) -> bool {
        !(self.selection_screen.is_none()
            && self.map_screen.is_none()
            && self.page_popup.is_none()
            && !self.title_menu_active
            && !self.system_active
            && !self.controller_screen_active
            && !self.music_mode_active
            && !self.pause_active
            && !self.transparency_popup_active
            && !self.likability_active
            && !self.title_return_confirm_active
            && self.message_box.is_none())
    }

    /// Save, load and likability are unavailable during a scene replay.
    pub(super) fn command_slot_disabled(&self, slot: usize) -> bool {
        matches!(slot, 0..=3 | 8) && self.scene_replay_running()
    }

    pub(super) fn command_strip_hit_at(&self, x: f32, y: f32) -> Option<u8> {
        if !self.command_strip_visible() {
            return None;
        }
        Self::hit_test(&self.current_command_strip_regions(), x, y)
            .and_then(|hit| (hit >= 0).then_some(hit as u8))
    }

    pub(super) fn command_strip_pointer_move(&mut self, x: f32, y: f32) {
        let hit = self.command_strip_hit_at(x, y);
        self.command_strip.hover(hit);
    }

    pub fn command_strip_activate(&mut self, slot: u8) -> CommandStripAction {
        let action = self.command_strip.activate(slot);
        if self.command_slot_disabled(slot as usize) {
            return action;
        }
        self.last_command_strip_action = Some(action);
        if slot == 11 {
            self.command_strip_active = false;
            self.runtime.vm.emit(
                "command_strip",
                Map::from_iter([
                    ("slot".to_string(), json!(slot)),
                    ("action".to_string(), json!("close_sentinel")),
                ]),
            );
            return action;
        }
        self.emit_input_action(5, format!("command strip slot {slot}: {}", action.as_str()));
        let mut payload = Map::new();
        payload.insert("slot".into(), json!(slot));
        payload.insert("action".into(), json!(action.as_str()));
        payload.insert("scene_key".into(), json!(action.scene_key()));
        self.runtime.vm.emit("command_strip_action", payload);
        match action {
            CommandStripAction::QuickLoad => {
                if let Some(key) = action.scene_key() {
                    self.runtime.queue_scene_key(key, "command_strip");
                }
                self.quick_load();
            }
            CommandStripAction::QuickSave => {
                if let Some(key) = action.scene_key() {
                    self.runtime.queue_scene_key(key, "command_strip");
                }
                self.quick_save();
            }
            CommandStripAction::Load => {
                self.runtime.queue_scene_key("load screen", "command_strip");
                self.open_system_page(SystemPage::Load, 0);
            }
            CommandStripAction::Save => {
                self.runtime.queue_scene_key("save screen", "command_strip");
                self.open_system_page(SystemPage::Save, 0);
            }
            CommandStripAction::Auto => {
                self.runtime.auto_flags ^= 0x02;
                self.auto_mode = self.runtime.auto_mode_flag();
                self.command_strip.refresh();
                self.runtime.vm.emit(
                    "command_strip_refresh",
                    Map::from_iter([("source".to_string(), json!("slot_auto"))]),
                );
            }
            CommandStripAction::Skip if self.picture_buttons().is_some() => {}
            CommandStripAction::Skip => {
                let was_skip = self.runtime.skip_mode_flag();
                self.toggle_skip_mode();
                let now_skip = self.runtime.skip_mode_flag();
                if now_skip && !was_skip {
                    // toggle_skip_mode already ran the enabling side effects.
                }
                self.command_strip.refresh();
                self.runtime.vm.emit(
                    "command_strip_refresh",
                    Map::from_iter([
                        ("source".to_string(), json!("slot_skip")),
                        ("skip_mode".to_string(), json!(now_skip)),
                    ]),
                );
            }
            CommandStripAction::Voice => {
                if self.runtime.auto_flags & 0x02 != 0 {
                    self.runtime.vm.emit(
                        "voice_replay",
                        Map::from_iter([
                            ("skipped".to_string(), json!(true)),
                            ("reason".to_string(), json!("auto_mode_bit2_set")),
                        ]),
                    );
                } else if self.runtime.line_ready == 0 {
                    self.runtime.vm.emit(
                        "voice_replay",
                        Map::from_iter([
                            ("skipped".to_string(), json!(true)),
                            ("reason".to_string(), json!("no_line_ready")),
                        ]),
                    );
                } else if self.current_line_voice_names().is_empty() {
                    self.runtime.vm.emit(
                        "voice_replay",
                        Map::from_iter([
                            ("skipped".to_string(), json!(true)),
                            ("replayed".to_string(), json!(false)),
                            ("reason".to_string(), json!("no_voice_available")),
                        ]),
                    );
                    self.runtime.vm.add_diagnostic(
                        "app.voice_replay_unavailable",
                        "command-strip voice replay skipped: current line has no voice",
                        "warning",
                        Map::new(),
                    );
                } else {
                    self.runtime.sync_last_voice_event();
                    self.process_audio_events();
                    let last_event = self.runtime.last_voice_event.clone();
                    let last_name = last_event
                        .as_ref()
                        .and_then(|v| {
                            v.get("resolved_name")
                                .or_else(|| v.get("file"))
                                .or_else(|| v.get("name"))
                        })
                        .and_then(Value::as_str)
                        .map(|s| s.to_string());
                    let replayed_voice = match self.audio_player.as_mut() {
                        Some(player) => player
                            .replay_last_voice(Some(self.runtime.game()))
                            .map_err(|message| (message, "no_voice_available")),
                        None => Err((
                            "audio playback is disabled/unavailable; voice replay could not be started".to_string(),
                            if last_event.is_some() {
                                "audio_playback_unavailable"
                            } else {
                                "no_voice_available"
                            },
                        )),
                    };
                    match replayed_voice {
                        Ok(name) => {
                            if let Some(event) = last_event.clone() {
                                self.runtime.vm.audio_state.voice = Some(event);
                            }
                            self.runtime.vm.refresh_ducking_for_voice_playing(true);
                            self.runtime.vm.emit(
                                "voice_replay",
                                Map::from_iter([
                                    ("skipped".to_string(), json!(false)),
                                    ("replayed".to_string(), json!(true)),
                                    ("file".to_string(), json!(name)),
                                    ("last_event_file".to_string(), json!(last_name)),
                                    (
                                        "line_ready".to_string(),
                                        json!(self.runtime.line_ready),
                                    ),
                                ]),
                            );
                            self.runtime.vm.add_diagnostic_simple(
                                "app.voice_replay",
                                format!("command-strip voice slot replayed last/current voice clip {name:?} from start on the voice channel"),
                                "info",
                            );
                        }
                        Err((message, reason)) => {
                            self.runtime.vm.emit(
                                "voice_replay",
                                Map::from_iter([
                                    ("skipped".to_string(), json!(true)),
                                    ("replayed".to_string(), json!(false)),
                                    ("reason".to_string(), json!(reason)),
                                    ("file".to_string(), json!(last_name)),
                                    ("message".to_string(), json!(message)),
                                ]),
                            );
                            self.runtime.vm.add_diagnostic(
                                "app.voice_replay_unavailable",
                                format!("command-strip voice replay did not start: {message}"),
                                "warning",
                                Map::new(),
                            );
                            self.log(format!("voice replay unavailable: {message}"));
                        }
                    }
                }
            }
            CommandStripAction::Transparency => {
                self.transparency_saved_overlay = self.runtime.overlay_visible;
                self.runtime.overlay_visible = 0;
                let secondary = self.active_message_window_is_secondary();
                let percent = if secondary {
                    self.runtime.ui_theme.second_transparency
                } else {
                    self.runtime.ui_theme.main_transparency
                };
                let stored = if secondary {
                    self.runtime.ui_theme.second_transparency_stored
                } else {
                    self.runtime.ui_theme.main_transparency_stored
                };
                let raw = stored
                    .unwrap_or_else(|| crate::ui::stored_transparency_alpha(percent))
                    .clamp(0, 255);
                self.transparency_popup_value = raw;
                self.runtime
                    .ui_theme
                    .set_message_window_raw_transparency(secondary, raw);
                self.transparency_popup_dragging = false;
                self.transparency_popup_grab_offset_x = 0;
                self.transparency_popup_one_shot_latch = false;
                self.transparency_popup_active = true;
                self.last_transparency_hits.clear();
                self.runtime.vm.emit(
                    "transparency_popup",
                    Map::from_iter([
                        ("state".to_string(), json!("enter")),
                        ("value".to_string(), json!(self.transparency_popup_value)),
                        ("raw".to_string(), json!(self.transparency_popup_value)),
                        ("active_slot".to_string(), json!(if secondary { 1 } else { 0 })),
                        (
                            "saved_overlay_visible".to_string(),
                            json!(self.transparency_saved_overlay),
                        ),
                    ]),
                );
            }
            CommandStripAction::Likability => {
                self.runtime.queue_scene_key("likability screen", "command_strip");
                self.open_likability_screen();
            }
            CommandStripAction::StopTitle if self.scene_replay_running() => {
                // Stop: no confirmation.
                self.stop_scene_replay();
            }
            CommandStripAction::StopTitle => {
                self.runtime.queue_scene_key("return to title", "command_strip");
                self.runtime.vm.emit(
                    "title_confirm_prompt",
                    Map::from_iter([("source".to_string(), json!("command_strip_stop_title"))]),
                );
                self.open_title_return_confirm();
            }
            CommandStripAction::HideEvent => {
                self.runtime
                    .erase_message_window("command_strip_hide_event");
                self.message_window_erased = true;
                self.runtime.vm.emit(
                    "gui_event_dispatch",
                    Map::from_iter([
                        ("label".to_string(), json!("ウィンドウ消去")),
                    ]),
                );
            }
            CommandStripAction::CloseSentinel => {}
        }
        action
    }

    fn active_message_window_is_secondary(&mut self) -> bool {
        self.runtime
            .vm
            .variable(ScriptVariable::WindowStyle)
            .map(|value| value == 1)
            .unwrap_or(false)
    }

    /// Active transparency target slot index: 0=primary, 1=secondary/alternate.
    pub fn transparency_popup_active_slot(&mut self) -> usize {
        if self.active_message_window_is_secondary() {
            1
        } else {
            0
        }
    }

    fn apply_transparency_popup_raw(&mut self, raw: i32, state: &str) {
        let raw = raw.clamp(0, 255);
        let changed = raw != self.transparency_popup_value;
        self.transparency_popup_value = raw;
        let secondary = self.active_message_window_is_secondary();
        self.runtime
            .ui_theme
            .set_message_window_raw_transparency(secondary, raw);
        if changed {
            self.persist_config();
        }
        self.runtime.vm.emit(
            "transparency_popup",
            Map::from_iter([
                ("state".to_string(), json!(state)),
                ("value".to_string(), json!(raw)),
                ("raw".to_string(), json!(raw)),
                ("active_slot".to_string(), json!(if secondary { 1 } else { 0 })),
                (
                    "main_transparency".to_string(),
                    json!(self.runtime.ui_theme.main_transparency),
                ),
                (
                    "second_transparency".to_string(),
                    json!(self.runtime.ui_theme.second_transparency),
                ),
            ]),
        );
    }

    pub fn adjust_transparency_popup(&mut self, delta: i32) {
        if !self.transparency_popup_active {
            return;
        }
        let raw = (self.transparency_popup_value + delta).clamp(0, 255);
        self.apply_transparency_popup_raw(raw, "adjust");
    }

    pub fn close_transparency_popup(&mut self) {
        if !self.transparency_popup_active {
            return;
        }
        self.transparency_popup_active = false;
        self.transparency_popup_dragging = false;
        self.transparency_popup_grab_offset_x = 0;
        self.transparency_popup_one_shot_latch = false;
        self.runtime.overlay_visible = self.transparency_saved_overlay;
        self.last_transparency_hits.clear();
        self.runtime.vm.emit(
            "transparency_popup",
            Map::from_iter([
                ("state".to_string(), json!("close")),
                (
                    "overlay_visible".to_string(),
                    json!(self.runtime.overlay_visible),
                ),
                ("value".to_string(), json!(self.transparency_popup_value)),
                ("raw".to_string(), json!(self.transparency_popup_value)),
            ]),
        );
    }

    pub(super) fn handle_transparency_popup_key(&mut self, key: u32) {
        match key {
            SDLK_LEFT | SDLK_UP => self.adjust_transparency_popup(-1),
            SDLK_RIGHT | SDLK_DOWN => self.adjust_transparency_popup(1),
            SDLK_RETURN | SDLK_ESCAPE | SDLK_SPACE => self.close_transparency_popup(),
            _ => {}
        }
    }

    fn frame_to_design_point(&self, x: f32, y: f32) -> Option<(i32, i32)> {
        let (fw, fh) = if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        };
        if fw <= 0 || fh <= 0 {
            return None;
        }
        Some((
            (x * 1280.0 / fw as f32).round() as i32,
            (y * 720.0 / fh as f32).round() as i32,
        ))
    }

    pub(super) fn transparency_popup_pointer_down(&mut self, point: (f32, f32), button: Option<u32>) {
        if matches!(button, Some(SDL_BUTTON_RIGHT)) {
            self.close_transparency_popup();
            return;
        }
        if !matches!(button, Some(SDL_BUTTON_LEFT)) {
            return;
        }
        let Some((design_x, design_y)) = self.frame_to_design_point(point.0, point.1) else {
            return;
        };
        let popup = TRANSPARENCY_POPUP;
        let inside_popup = design_x >= popup.x
            && design_x < popup.x + popup.width
            && design_y >= popup.y
            && design_y < popup.y + popup.height;
        if !inside_popup {
            self.close_transparency_popup();
            return;
        }
        let local_x = design_x - popup.x;
        let local_y = design_y - popup.y;
        let slider = crate::ui::TRANSPARENCY_POPUP_SLIDER_LOCAL;
        let inside_slider = local_x >= slider.x
            && local_x < slider.x + slider.width
            && local_y >= slider.y
            && local_y < slider.y + slider.height;
        if !inside_slider {
            // Popup background press keeps the popup open and does nothing.
            return;
        }
        let cursor = crate::ui::transparency_popup_cursor_local_rect(self.transparency_popup_value);
        let inside_handle = local_x >= cursor.x
            && local_x < cursor.x + cursor.width
            && local_y >= cursor.y
            && local_y < cursor.y + cursor.height;
        if inside_handle {
            let anchor = crate::ui::transparency_popup_cursor_anchor_local_x(
                self.transparency_popup_value,
            );
            self.transparency_popup_dragging = true;
            self.transparency_popup_grab_offset_x = local_x - anchor;
            self.transparency_popup_one_shot_latch = false;
        } else {
            self.transparency_popup_dragging = false;
            self.transparency_popup_one_shot_latch = true;
            let raw = crate::ui::transparency_popup_raw_from_local_x(local_x);
            self.apply_transparency_popup_raw(raw, "track_click");
        }
    }

    pub(super) fn transparency_popup_pointer_motion(&mut self, point: (f32, f32)) {
        if self.transparency_popup_one_shot_latch || !self.transparency_popup_dragging {
            return;
        }
        let Some((design_x, _)) = self.frame_to_design_point(point.0, point.1) else {
            return;
        };
        let local_x = design_x - TRANSPARENCY_POPUP.x;
        let anchor_x = local_x - self.transparency_popup_grab_offset_x;
        let raw = crate::ui::transparency_popup_raw_from_local_x(anchor_x);
        if raw != self.transparency_popup_value {
            self.apply_transparency_popup_raw(raw, "drag");
        }
    }

    pub(super) fn transparency_popup_pointer_up(&mut self) {
        self.transparency_popup_dragging = false;
        self.transparency_popup_grab_offset_x = 0;
        self.transparency_popup_one_shot_latch = false;
    }

    pub fn transparency_popup_region(&self) -> Rect {
        let (width, height) = if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        };
        scaled_rect(TRANSPARENCY_POPUP, width.max(1), height.max(1))
    }
}
