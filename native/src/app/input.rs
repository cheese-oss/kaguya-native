use super::*;

impl InteractiveApp {
    pub(super) fn slot_key_held(&self, slot: u8) -> bool {
        if self.input.held(slot) {
            return true;
        }
        crate::input::keycode_for_slot(slot)
            .map(|vk| {
                self.keys_down
                    .iter()
                    .any(|key| sdl_keycode_to_vk(*key) == Some(vk))
            })
            .unwrap_or(false)
    }

    pub(super) fn reset_system_repeat_for_vk(&mut self, vk: u8) {
        let slot = crate::input::slot_for_keycode(vk).unwrap_or(255);
        if let Some(repeat) = self.system_repeats.iter_mut().find(|r| r.slot == slot) {
            repeat.reset();
        }
        if vk == crate::input::VK_UP {
            self.backlog_visual_key_repeats[0].reset();
        } else if vk == crate::input::VK_DOWN {
            self.backlog_visual_key_repeats[1].reset();
        }
    }

    pub(super) fn note_system_repeat_edge(&mut self, slot: u8) {
        if let Some(repeat) = self.system_repeats.iter_mut().find(|r| r.slot == slot) {
            repeat.edge(true);
        }
    }

    pub(super) fn system_repeat_tick(&mut self) {
        if self.system_page == SystemPage::Backlog {
            self.backlog_repeat_tick();
            return;
        }
        if !matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
            return;
        }
        // Nothing under the page list repeats.
        if self.save_load_popup.is_some() {
            self.page_list_repeat_tick();
            return;
        }
        let slots = [1u8, 2, 3, 4, 8, 9, 10];
        let mut fired = Vec::new();
        for slot in slots {
            let held = self.slot_key_held(slot);
            if let Some(repeat) = self.system_repeats.iter_mut().find(|r| r.slot == slot) {
                if !held {
                    repeat.reset();
                } else if repeat.tick(true) {
                    fired.push(slot);
                }
            }
        }
        for slot in fired {
            match slot {
                1 => {
                    self.save_load_grid_delta(0, -1);
                }
                2 => {
                    self.save_load_grid_delta(0, 1);
                }
                3 => {
                    self.save_load_grid_delta(-1, 0);
                }
                4 => {
                    self.save_load_grid_delta(1, 0);
                }
                8 => {
                    let view = self.save_load_view();
                    let row = view.selected;
                    if let Some(slot_view) = view.slots.get(row) {
                        if slot_view.exists {
                            let slot_num = slot_view.slot;
                            self.request_delete_slot(slot_num);
                        }
                    }
                }
                9 => self.input_page_delta(-1, 9),
                10 => self.input_page_delta(1, 10),
                _ => {}
            }
            self.emit_input_action(slot, "held repeat fired");
        }
        if self.save_load_older() {
            self.older_repeat_tick();
        }
    }

    pub fn right_mouse_action(&self) -> i32 {
        self.env_settings
            .as_ref()
            .map(|settings| settings.right_mouse_action)
            .unwrap_or(1)
    }

    pub(super) fn emit_input_action(&mut self, slot: u8, detail: impl Into<String>) {
        let action = action_for_slot(slot);
        let mut data = Map::new();
        data.insert("slot".into(), json!(slot));
        data.insert("action".into(), json!(action.as_str()));
        data.insert("usage".into(), json!(action_usage_note(slot)));
        data.insert("detail".into(), json!(detail.into()));
        self.runtime.vm.emit("input_action", data);
    }

    pub(super) fn note_space_fallback(&mut self) {
        if self.space_fallback_noted {
            return;
        }
        self.space_fallback_noted = true;
        self.runtime.vm.add_diagnostic(
            "input.space_note",
            "Space advances and confirms",
            "info",
            Map::new(),
        );
    }

    pub(super) fn note_backspace_fallback(&mut self) {
        if self.backspace_fallback_noted {
            return;
        }
        self.backspace_fallback_noted = true;
        self.runtime.vm.add_diagnostic(
            "input.backspace_note",
            "Backspace opens the backlog (history log); inside native save/load pages it deletes or goes back",
            "info",
            Map::new(),
        );
    }

    pub(super) fn input_page_delta(&mut self, delta: i32, slot: u8) {
        self.emit_input_action(slot, format!("page delta {delta}"));
        if self.system_active {
            if self.system_page == SystemPage::Backlog {
                self.backlog_scroll_step(delta.signum() * 4);
                return;
            }
            if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
                self.save_load_page_jump(delta);
                return;
            }
            let options = self.system_menu_options();
            let (width, height) = self.last_frame_size;
            let step = system_overlay_layout(
                width.max(1),
                height.max(1),
                &options,
                self.system_selected_index,
                self.system_scroll,
            )
            .1
            .len()
            .max(1) as i32;
            self.system_select_delta(delta.signum() * step);
            return;
        }
        if self.music_mode_active {
            let step = delta.signum() * 4;
            self.music_mode_selected =
                ((self.music_mode_selected as i32 + step) % 5 + 5) as usize % 5;
            self.music_mode_held_button =
                (self.music_mode_selected < 4).then_some(self.music_mode_selected);
            return;
        }
        let menu_count = self
            .runtime
            .vm
            .current_menu
            .as_ref()
            .and_then(|menu| menu.get("options"))
            .and_then(Value::as_array)
            .map(|a| a.len())
            .unwrap_or(0);
        if menu_count > 0 {
            let current = Self::clamp_index(self.runtime.menu_selected_index, menu_count);
            let step = delta.signum() * 5;
            self.runtime.menu_selected_index = (current + step).rem_euclid(menu_count as i32);
            return;
        }
        self.log(format!(
            "input action slot {slot}: {}",
            action_usage_note(slot)
        ));
    }

    pub(super) fn open_pause(&mut self) {
        if self.pause_active
            || self.system_active
            || self.controller_screen_active
            || self.music_mode_active
        {
            return;
        }
        // Host feedback: Escape/right-click must expose full system actions.
        // Open the full system menu rather than the old Resume/Quit-only box.
        self.log("pause request: opening full system menu");
        self.open_system_menu();
    }

    fn close_pause(&mut self) {
        if !self.pause_active {
            return;
        }
        self.pause_active = false;
        self.log("pause overlay resumed");
    }

    fn confirm_pause(&mut self) {
        if self.pause_selected_index == 0 {
            self.close_pause();
        } else {
            self.quit_requested = true;
            self.log("quit selected in pause overlay");
            self.finish("quit");
        }
    }

    pub(super) fn handle_pause_event(&mut self, event: &InputEvent) {
        if event.kind == "keydown" {
            let key = event.key.unwrap_or(0);
            if key == SDLK_TAB || key == SDLK_F10 {
                self.close_pause();
                self.open_system_menu();
            } else if key == SDLK_ESCAPE {
                self.close_pause();
            } else if key == SDLK_UP {
                let count = self.pause_options.len().max(1);
                self.pause_selected_index = (self.pause_selected_index + count - 1) % count;
            } else if key == SDLK_DOWN {
                let count = self.pause_options.len().max(1);
                self.pause_selected_index = (self.pause_selected_index + 1) % count;
            } else if key == SDLK_RETURN || key == SDLK_SPACE {
                self.confirm_pause();
            }
            return;
        }
        if event.kind == "mousemotion" {
            if let Some(point) = self.event_point(event)
            {
                if let Some(hit) =
                    Self::hit_test(&self.current_pause_hit_regions(), point.0, point.1)
                {
                    self.pause_selected_index = hit as usize;
                }
            }
            return;
        }
        if event.kind == "mousebuttondown" {
            if event.button == Some(SDL_BUTTON_RIGHT) {
                self.close_pause();
                return;
            }
            if event.button == Some(SDL_BUTTON_LEFT) {
                if let Some(point) = self.event_point(event) {
                    if let Some(hit) =
                        Self::hit_test(&self.current_pause_hit_regions(), point.0, point.1)
                    {
                        self.pause_selected_index = hit as usize;
                    }
                }
                self.confirm_pause();
            }
        }
    }
}
