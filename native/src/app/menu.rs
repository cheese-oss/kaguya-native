use super::*;

impl InteractiveApp {
    pub(super) fn current_menu_hit_regions(&self) -> Vec<MenuHitRegion> {
        if let Some(buttons) = self.picture_buttons() {
            let (width, height) = self.game_resolution();
            return picture_choice::layout(&self.runtime.vm.game, &buttons, width, height)
                .into_iter()
                .map(|button| MenuHitRegion {
                    index: i32::from(button.number),
                    label: String::new(),
                    rect: button.rect,
                })
                .collect();
        }
        if !self.last_menu_hits.is_empty() {
            return self.last_menu_hits.clone();
        }
        let Some(menu) = self.runtime.vm.current_menu.as_ref() else {
            return Vec::new();
        };
        let options: Vec<String> = menu
            .get("options")
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .map(|v| v.as_str().unwrap_or("").to_string())
                    .collect()
            })
            .unwrap_or_default();
        let (width, height) = if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        };
        compute_menu_hit_regions(width, height, &options)
    }

    pub(super) fn current_pause_hit_regions(&self) -> Vec<MenuHitRegion> {
        if !self.last_pause_hits.is_empty() {
            return self.last_pause_hits.clone();
        }
        let (width, height) = if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        };
        pause_overlay_layout(width, height, &self.pause_options).1
    }

    /// The buttons of the open picture prompt, if that is the open menu.
    pub(super) fn picture_buttons(&self) -> Option<Vec<u8>> {
        let menu = self.runtime.vm.current_menu.as_ref()?;
        picture_choice::buttons_of(menu)
    }

    /// The offered picture button under the pointer.
    pub(super) fn picture_button_at_pointer(&self) -> Option<i32> {
        self.picture_buttons()?;
        let (x, y) = self.pointer_position?;
        Self::hit_test(&self.current_menu_hit_regions(), x, y)
    }

    /// What the picture prompt should show as pointed at or pressed.
    pub(super) fn picture_pointer_state(&self) -> Option<(u8, bool)> {
        if self.screen_over_play() {
            return None;
        }
        let hit = self.picture_button_at_pointer()?;
        match self.picture_pressed {
            None => Some((hit as u8, false)),
            Some(pressed) => (pressed == hit).then_some((hit as u8, true)),
        }
    }

    /// Choose a picture button. Without a number nothing is chosen, as keys
    /// cannot choose one; a hidden window comes back instead.
    fn confirm_picture(&mut self, choice: Option<i32>) -> bool {
        let Some(choice) = choice else {
            if self.message_window_erased {
                self.message_window_erased = false;
                self.runtime.restore_message_window();
            }
            return false;
        };
        if self.runtime.vm.complete_menu(i64::from(choice)).is_err() {
            return false;
        }
        self.runtime.after_choice_or_map_selection();
        self.sync_mode_flags_to_app();
        self.menu_waiting = false;
        self.log(format!("picture button {choice} chosen"));
        true
    }

    /// Options of the open script menu; 0 without one.
    pub(super) fn current_menu_option_count(&self) -> usize {
        self.runtime
            .vm
            .current_menu
            .as_ref()
            .and_then(|m| m.get("options"))
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0)
    }

    pub(super) fn select_menu_index(&mut self, index: i32) {
        let options = self.current_menu_option_count();
        if options == 0 {
            return;
        }
        self.runtime.menu_selected_index = Self::clamp_index(index, options);
    }

    pub(super) fn select_menu_delta(&mut self, delta: i32) {
        let options = self.current_menu_option_count();
        if options == 0 {
            return;
        }
        let count = options as i32;
        if self.runtime.menu_selected_index < 0 {
            // Nothing selected yet: Down takes the first row, Up the last.
            self.runtime.menu_selected_index = if delta > 0 { 0 } else { count - 1 };
            return;
        }
        let current = Self::clamp_index(self.runtime.menu_selected_index, options);
        self.runtime.menu_selected_index = ((current + delta) % count + count) % count;
    }

    pub fn advance_text(&mut self) -> bool {
        if !self.waiting_text {
            return false;
        }
        if (self.runtime.options_bitmask & crate::audio::OPTION_STOP_VOICE_ON_ADVANCE) != 0 {
            let had = self.runtime.vm.stop_voice_bank_command("advance_option_bit4");
            self.process_audio_events();
            if had {
                self.runtime.vm.emit(
                    "voice_stop",
                    Map::from_iter([
                        ("reason".to_string(), json!("advance_option_bit4")),
                        ("had_voice".to_string(), json!(true)),
                    ]),
                );
            }
        }
        self.current_text_signature = None;
        self.waiting_text = false;
        if self.message_window_erased {
            self.message_window_erased = false;
            self.runtime.restore_message_window();
        }
        self.reveal_glyphs = None;
        self.auto_wait_counter = -1;
        self.skip_wait_counter = self.skip_delay_frames;
        self.log("text advanced");
        if self.runtime.text_delay_frames > 0 {
            self.runtime.wait_frames += self.runtime.text_delay_frames;
        }
        true
    }

    pub fn confirm_menu(&mut self, choice_index: Option<i32>) -> bool {
        if self.picture_buttons().is_some() {
            return self.confirm_picture(choice_index);
        }
        let Some(menu) = self.runtime.vm.current_menu.as_ref() else {
            return false;
        };
        let options = menu
            .get("options")
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        if options == 0 {
            self.report_script_error("runtime.menu_missing", "menu has no options".into());
            return false;
        }
        let index = choice_index.unwrap_or(self.runtime.menu_selected_index);
        if choice_index.is_none() && index < 0 {
            return false;
        }
        let index = Self::clamp_index(index, options);
        if let Err(exc) = self.runtime.vm.complete_menu(i64::from(index)) {
            self.report_script_error("runtime.menu_error", exc.to_string());
            return false;
        }
        self.last_menu_hits.clear();
        self.runtime.after_choice_or_map_selection();
        self.sync_mode_flags_to_app();
        self.runtime.menu_selected_index = index;
        self.menu_waiting = false;
        self.pending_choice_autosave = false;
        self.remember_read_choices();
        self.log(format!("menu selected option {index}"));
        true
    }
}
