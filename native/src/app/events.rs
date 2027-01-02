use std::panic::{AssertUnwindSafe, catch_unwind};

use super::*;

impl InteractiveApp {
    pub fn handle_event(&mut self, event: &InputEvent) {
        let result = catch_unwind(AssertUnwindSafe(|| {
            self.handle_event_inner(event);
            self.reopen_selection_unshown();
            self.forget_wheel_on_screen_change();
        }));
        if let Err(payload) = result {
            self.report_internal_error(&messages::panic_text(payload.as_ref()));
        }
    }

    fn handle_event_inner(&mut self, event: &InputEvent) {
        // Full screen belongs to the window, not to the screen shown in it.
        if event.key == Some(SDLK_F11) && self.handle_full_screen_key(event) {
            return;
        }
        if self.replay_transition_blocks_input() && self.handle_blocked_event(event) {
            return;
        }
        if self.message_box.is_some() && self.handle_message_event(event) {
            return;
        }
        match event.kind.as_str() {
            "quit" => {
                self.quit_requested = true;
                self.log("window close/quit requested");
                self.finish("quit");
            }
            "windowresize" => self.handle_window_resize(event),
            "keyup" => self.handle_key_up(event),
            "keydown" => self.handle_key_down(event),
            "mousemotion" => self.handle_pointer_motion(event),
            "textinput" => self.handle_text_input(event),
            "mousebuttonup" => self.handle_button_up(event),
            "mousewheel" => self.handle_wheel(event),
            "mousebuttondown" => self.handle_button_down(event),
            _ => {}
        }
    }

    /// F11 switches between window and full screen, once per press, and
    /// nothing else sees the key. Returns whether the event was used up.
    fn handle_full_screen_key(&mut self, event: &InputEvent) -> bool {
        match event.kind.as_str() {
            "keydown" => {
                let was_down = !self.keys_down.insert(SDLK_F11);
                if !event.repeat && !was_down && !self.input.keyboard.ctrl_down() {
                    self.toggle_full_screen();
                }
                true
            }
            "keyup" => {
                self.keys_down.remove(&SDLK_F11);
                true
            }
            _ => false,
        }
    }

    /// During a transition nothing acts on a press; the keyboard state is
    /// still tracked so that Ctrl can complete it.
    fn handle_blocked_event(&mut self, event: &InputEvent) -> bool {
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                self.keys_down.insert(key);
                let ctrl_before = self.input.keyboard.ctrl_down();
                if let Some(vk) = sdl_keycode_to_vk(key) {
                    self.input.keydown(vk, ctrl_before, false);
                    self.input.poll();
                }
                true
            }
            "mousebuttondown" | "mousewheel" | "textinput" => true,
            _ => false,
        }
    }

    fn handle_window_resize(&mut self, event: &InputEvent) {
        let width = event.width.unwrap_or(0);
        let height = event.height.unwrap_or(0);
        if width > 0 && height > 0 {
            self.pre_resize_output = Some(self.output_size);
            self.resize_event_size = Some((width, height));
            self.window_size = (width, height);
            self.output_size = (width, height);
            self.last_present_rect = None;
            self.resize_count += 1;
            self.log(format!("window resized to {width}x{height}"));
        }
    }

    fn handle_key_up(&mut self, event: &InputEvent) {
        if let Some(key) = event.key {
            self.keys_down.remove(&key);
            self.swallowed_keys.remove(&key);
            self.page_list_key_up(key);
            if key == SDLK_F8 {
                self.quick_state.f8_held_before_ready = false;
            }
            if let Some(vk) = sdl_keycode_to_vk(key) {
                self.input.keyup(vk);
                self.input.poll();
                self.reset_system_repeat_for_vk(vk);
            }
        }
    }

    fn handle_key_down(&mut self, event: &InputEvent) {
        let key = event.key.unwrap_or(0);
        let key_was_down = self.keys_down.contains(&key);
        let key_is_repeat = event.repeat;
        if key == SDLK_F8 && !key_is_repeat && !key_was_down {
            let title_ready = self.title_menu_active
                && self.title_opening_transition_remaining <= 0
                && self.title_closing_transition_remaining <= 0
                && self.name_dialog.is_none()
                && !self.system_active
                && !self.music_mode_active
                && !self.gallery_active;
            if !title_ready {
                self.quick_state.f8_held_before_ready = true;
            }
        }
        self.keys_down.insert(key);
        let ctrl_before = self.input.keyboard.ctrl_down();
        if let Some(vk) = sdl_keycode_to_vk(key) {
            self.input.keydown(vk, ctrl_before, false);
            self.input.poll();
        }
        if self.page_popup.is_some() {
            self.handle_page_popup_key(key, key_is_repeat || key_was_down);
            return;
        }
        // A key pressed on a map screen or gauge popup does not repeat on
        // whatever it opened or loaded or what followed, and a second keydown while it is held (even
        // without the repeat flag) is not a new press.
        if self.swallowed_keys.contains(&key) && (key_is_repeat || key_was_down) {
            return;
        }
        if !key_is_repeat {
            self.swallowed_keys.remove(&key);
        }
        let ctrl_suppressed =
            !matches!(key, SDLK_LCTRL | SDLK_RCTRL) && self.input.keyboard.ctrl_down();
        if ctrl_suppressed {
            return;
        }
        // The menu key acts once per press on every screen.
        if key == SDLK_F10 && (key_is_repeat || key_was_down) {
            return;
        }
        // Over the selection screen a held key acts once: Esc would open and
        // close the menu in turn, Enter could answer the next prompt.
        if key_is_repeat
            && (self.selection_screen.is_some() || self.map_screen.is_some())
            && !self.selection_preview
            && matches!(key, SDLK_ESCAPE | SDLK_TAB | SDLK_RETURN | SDLK_SPACE)
        {
            return;
        }
        if self.runtime.ending_sequence_active() {
            if key == SDLK_ESCAPE {
                self.runtime.skip_ending_sequence("escape");
                self.log("ending sequence skipped via Esc");
            }
            return;
        }
        if self.gallery_active {
            self.handle_gallery_event(event);
            return;
        }
        if self.music_mode_active {
            self.handle_music_event(event);
            return;
        }
        if self.controller_screen_active {
            self.handle_controller_event(event);
            return;
        }
        if key == SDLK_F8
            && !key_is_repeat
            && !(key_was_down && self.quick_state.f8_held_before_ready)
        {
            let click_action = self.quick_state.click_frame_action;
            let title_context = self.title_menu_active || click_action.is_some();
            if title_context {
                let pre_accept_ok = if click_action.is_some() {
                    // If F8 would not be accepted (older title, opening/
                    // closing transition, disabled, replay flag, Ctrl),
                    // the earlier click must continue to work as usual.
                    if !self.title_is_newer()
                        || !self.quick_loading_enabled
                        || self.title_opening_transition_remaining > 0
                        // The wipe begun by this very click gives way.
                        || (self.title_closing_transition_remaining > 0
                            && self.title_start_pending.is_none())
                        || self.runtime.vm.vars.get(5).unwrap_or(0) != 0
                        || self.input.keyboard.ctrl_down()
                        || self.keys_down.contains(&SDLK_LCTRL)
                        || self.keys_down.contains(&SDLK_RCTRL)
                    {
                        false
                    } else {
                        true
                    }
                } else {
                    true
                };
                if pre_accept_ok {
                    if let Some(action) = self.quick_state.click_frame_action.take() {
                        self.rollback_title_click_for_quick_load(action);
                    }
                    if self.title_menu_active || self.system_active {
                        self.try_accept_title_quick_load_key();
                        return;
                    }
                }
            }
        }
        if self.system_active {
            self.handle_system_event(event);
            return;
        }
        if self.pause_active {
            self.handle_pause_event(event);
            return;
        }
        if self.title_menu_active {
            self.handle_title_event(event);
            return;
        }
        if self.transparency_popup_active {
            self.handle_transparency_popup_key(key);
            return;
        }
        if self.likability_active {
            self.handle_likability_key(key);
            return;
        }
        if self.title_return_confirm_active {
            self.handle_title_return_confirm_key(key);
            return;
        }
        if self.selection_screen.is_some() {
            if matches!(key, SDLK_F5 | SDLK_F6 | SDLK_F7 | SDLK_F8 | SDLK_F9) {
                // Once per press; a key already down does nothing.
                if !key_is_repeat && !key_was_down {
                    self.handle_selection_function_key(key);
                }
                return;
            }
            self.handle_selection_event(event);
            return;
        }
        if self.map_screen.is_some() {
            if !key_is_repeat
                && !key_was_down
                && matches!(key, SDLK_F5 | SDLK_F6 | SDLK_F7 | SDLK_F8 | SDLK_F9)
            {
                self.swallowed_keys.insert(key);
            }
            self.handle_map_event(event);
            return;
        }
        // Story-scene function keys: fixed F5-F9 bindings, rising-edge only,
        // Ctrl already suppressed above, and no action for F1-F4 and F12.
        if matches!(key, SDLK_F1 | SDLK_F2 | SDLK_F3 | SDLK_F4 | SDLK_F12) {
            return;
        }
        if matches!(key, SDLK_F5 | SDLK_F6 | SDLK_F7 | SDLK_F8 | SDLK_F9) {
            let story_ready =
                (self.waiting_text || self.runtime.vm.current_menu.is_some())
                    && !self.runtime.ended
                    && !self.scene_replay_running();
            if !story_ready || key_is_repeat || key_was_down {
                return;
            }
            self.handle_story_function_key(key);
            return;
        }
        if matches!(key, SDLK_PAGEUP | SDLK_PAGEDOWN) {
            let (delta, slot) = match key {
                SDLK_PAGEUP => (-1, 9),
                _ => (1, 10),
            };
            self.input_page_delta(delta, slot);
            return;
        }
        if key == SDLK_TAB || key == SDLK_F10 {
            self.open_system_menu();
            return;
        }
        if key == SDLK_ESCAPE {
            if self.transparency_popup_active {
                self.close_transparency_popup();
                return;
            }
            self.open_pause();
            return;
        }
        if key == SDLK_A {
            self.toggle_auto_mode();
            return;
        }
        if key == SDLK_S {
            self.toggle_skip_mode();
            return;
        }
        if key == SDLK_BACKSPACE {
            self.emit_input_action(7, "backlog key: open backlog (history log)");
            self.open_backlog_from_backspace();
            return;
        }
        if self.waiting_text {
            if key == SDLK_RETURN {
                self.advance_input();
            } else if key == SDLK_SPACE {
                self.note_space_fallback();
                self.advance_input();
            }
            return;
        }
        if self.runtime.vm.current_menu.is_some() {
            if key == SDLK_UP {
                self.select_menu_delta(-1);
            } else if key == SDLK_DOWN {
                self.select_menu_delta(1);
            } else if key == SDLK_RETURN {
                self.confirm_menu(None);
            } else if key == SDLK_SPACE {
                self.note_space_fallback();
                self.confirm_menu(None);
            }
        }
    }

    fn handle_story_function_key(&mut self, key: u32) {
        match key {
            SDLK_F5 => {
                self.runtime.queue_scene_key("save screen", "F5");
                self.open_system_page(SystemPage::Save, 0);
            }
            SDLK_F6 => {
                self.runtime.queue_scene_key("load screen", "F6");
                self.open_system_page(SystemPage::Load, 0);
            }
            SDLK_F7 => {
                self.runtime.queue_scene_key("quick save", "F7");
                self.quick_save();
            }
            SDLK_F8 => {
                self.runtime.queue_scene_key("quick load", "F8");
                self.quick_load();
            }
            SDLK_F9 => {
                if self.likability_screen_available() {
                    self.runtime.queue_scene_key("likability screen", "F9");
                    self.open_likability_screen();
                }
            }
            _ => {}
        }
    }

    fn handle_pointer_motion(&mut self, event: &InputEvent) {
        let x = event.x.unwrap_or(0.0) as i32;
        let y = event.y.unwrap_or(0.0) as i32;
        self.input.set_cursor(x, y);
        self.input.update_mouse_snapshot();
        self.pointer_position = self.event_point(event);
        if self.runtime.ending_sequence_active() {
            return;
        }
        if self.transparency_popup_active {
            self.transparency_popup_pointer_motion((
                event.x.unwrap_or(0.0),
                event.y.unwrap_or(0.0),
            ));
            return;
        }
        if self.likability_active {
            let hit = self.event_point(event)
                .and_then(|point| {
                    Self::hit_test(&self.current_likability_hits(), point.0, point.1)
                });
            if let Some(screen) = self.likability_screen.as_mut() {
                screen.set_hover(hit);
            }
            return;
        }
        if self.title_return_confirm_active {
            if let Some(point) = self.event_point(event) {
                if let Some(hit) = Self::hit_test(
                    &self.current_title_return_confirm_hits(),
                    point.0,
                    point.1,
                ) {
                    if hit >= 0 {
                        self.title_return_confirm_selected = hit as usize;
                    }
                }
            }
            return;
        }
        if self.gallery_active {
            self.handle_gallery_event(event);
            return;
        }
        if self.route_to_open_screen(event) {
            return;
        }
        if self.selection_screen.is_some() {
            self.handle_selection_event(event);
            return;
        }
        if self.map_screen.is_some() {
            self.handle_map_event(event);
            return;
        }
        if let Some(point) = self.event_point(event) {
            if self.command_strip_hit_at(point.0, point.1).is_some() {
                self.command_strip_pointer_move(point.0, point.1);
                return;
            }
            self.command_strip.hover(None);
            if self.runtime.vm.current_menu.is_some()
                && !self.waiting_text
                && matches!(
                    Self::hit_test(&self.current_menu_hit_regions(), point.0, point.1),
                    Some(index) if index >= 0
                )
            {
                if let Some(hit) =
                    Self::hit_test(&self.current_menu_hit_regions(), point.0, point.1)
                {
                    self.select_menu_index(hit);
                }
            }
        }
    }

    fn handle_text_input(&mut self, event: &InputEvent) {
        if self.title_menu_active && self.name_dialog.is_some() {
            self.handle_name_dialog_event(event);
            return;
        }
    }

    fn handle_button_up(&mut self, event: &InputEvent) {
        if let Some(button) = event.button {
            self.input.handle_sdl_mouse_button(button, false);
        }
        if let Some(x) = event.x {
            self.input
                .set_cursor(x as i32, event.y.unwrap_or(0.0) as i32);
        }
        self.input.update_mouse_snapshot();
        // A picture button is chosen by releasing over the button pressed.
        if event.button == Some(SDL_BUTTON_LEFT)
            && let Some(pressed) = self.picture_pressed.take()
        {
            self.pointer_position = self.event_point(event);
            if !self.screen_over_play() && self.picture_button_at_pointer() == Some(pressed) {
                self.confirm_menu(Some(pressed));
            }
        }
        if let Some(screen) = self.title_screen.as_mut() {
            screen.clear_pressed();
        }
        if let Some(screen) = self.likability_screen.as_mut() {
            screen.clear_pressed();
        }
        if let Some(dialog) = self.name_dialog.as_mut() {
            dialog.clear_pressed();
        }
        // The older save/load screen's controls act on release.
        if self.system_active
            && self.save_load_v58_modal_active()
            && let Some(button) = event.button
            && let Some(point) = self.event_point(event)
        {
            self.handle_save_load_v58_mouse_up(Some(button), point.0, point.1);
        }
        self.save_load_pressed = None;
        self.gallery_view.pressed = None;
        self.music_view.pressed = None;
        if self.system_active
            && self.system_page == SystemPage::Backlog
        {
            self.handle_backlog_visual_mouse_up();
        }
        if self.transparency_popup_active {
            self.transparency_popup_pointer_up();
            return;
        }
        if self.selection_screen.is_some()
            && !self.system_active
            && !self.music_mode_active
            && !self.pause_active
            && !self.title_menu_active
            && !self.likability_active
            && !self.title_return_confirm_active
            && !self.transparency_popup_active
            && !self.controller_screen_active
            && !self.gallery_active
        {
            self.handle_selection_event(event);
            return;
        }
        if self.map_screen.is_some()
            && !self.system_active
            && !self.music_mode_active
            && !self.pause_active
            && !self.title_menu_active
            && !self.likability_active
            && !self.title_return_confirm_active
            && !self.transparency_popup_active
            && !self.controller_screen_active
            && !self.gallery_active
        {
            self.handle_map_event(event);
            return;
        }
        if let Some(screen) = self.selection_screen.as_mut() {
            screen.clear_pressed();
        }
        if let Some(screen) = self.map_screen.as_mut() {
            screen.set_pressed(None);
        }
    }

    fn handle_wheel(&mut self, event: &InputEvent) {
        let x = event.x.unwrap_or(0.0) as i32;
        let y = event.y.unwrap_or(0.0) as i32;
        self.input.set_cursor(x, y);
        if self.page_popup.is_some() {
            return;
        }
        let steps = self.take_wheel_steps(event.yrel.unwrap_or(0.0));
        self.input.update_mouse_snapshot();
        if self.runtime.ending_sequence_active() {
            return;
        }
        self.wheel.step = steps.signum();
        for _ in 0..steps.abs() {
            self.handle_wheel_step(event);
        }
    }

    /// Act on one step, `self.wheel.step`.
    fn handle_wheel_step(&mut self, event: &InputEvent) {
        let step = self.wheel.step;
        if self.system_active
            && self.system_page == SystemPage::Backlog
        {
            // Visual-parity mapping: each wheel notch = +/-1 row.
            self.backlog_scroll_step(-step);
            return;
        }
        if self.system_active && self.save_load_popup.is_some() {
            self.page_list_wheel(step);
            return;
        }
        if self.gallery_active {
            self.handle_gallery_event(event);
            return;
        }
        // The music screens take no notice of the wheel.
        if self.music_mode_active {
            return;
        } else if self.controller_screen_active {
            self.controller_screen_selected = 0;
        } else if self.system_active {
            self.system_select_delta(-step * 2);
        } else if self.pause_active {
            let count = self.pause_options.len().max(1) as i32;
            self.pause_selected_index = ((self.pause_selected_index as i32 - step)
                % count
                + count) as usize
                % count as usize;
        } else if self.title_menu_active {
            // The title screen takes no notice of the wheel.
        } else if self.selection_screen.is_some() {
            // Selection modal consumes wheel input.
        } else if self.map_screen.is_some() {
            self.handle_map_event(event);
        } else if self.runtime.vm.current_menu.is_some() {
            self.select_menu_delta(-step);
        }
    }

    fn handle_button_down(&mut self, event: &InputEvent) {
        let x = event.x.unwrap_or(0.0) as i32;
        let y = event.y.unwrap_or(0.0) as i32;
        self.input.set_cursor(x, y);
        // The popup uses up every button press, so none reaches the story.
        if let Some(popup) = self.page_popup.as_mut() {
            if event.button == Some(SDL_BUTTON_LEFT) {
                popup.popup.press();
            }
            return;
        }
        if let Some(button) = event.button {
            self.input.handle_sdl_mouse_button(button, true);
        }
        self.input.update_mouse_snapshot();
        if self.runtime.ending_sequence_active() {
            if matches!(event.button, Some(SDL_BUTTON_LEFT) | Some(SDL_BUTTON_RIGHT)) {
                self.runtime.skip_ending_sequence("click");
                self.log("ending sequence skipped via mouse click");
            }
            return;
        }
        if event.button == Some(SDL_BUTTON_LEFT)
            && self.title_menu_active
            && self.quick_state.priority_frame
        {
            if let Some(point) = self.event_point(event) {
                if Self::hit_test(&self.current_title_regions(), point.0, point.1).is_some()
                {
                    self.log(
                        "title click discarded: quick-load request takes precedence",
                    );
                    return;
                }
            }
        }
        if self.gallery_active {
            self.handle_gallery_event(event);
            return;
        }
        if self.transparency_popup_active {
            self.transparency_popup_pointer_down(
                (event.x.unwrap_or(0.0), event.y.unwrap_or(0.0)),
                event.button,
            );
            return;
        }
        if self.likability_active {
            if matches!(event.button, Some(SDL_BUTTON_LEFT)) {
                if let Some(point) = self.event_point(event) {
                    if let Some(hit) =
                        Self::hit_test(&self.current_likability_hits(), point.0, point.1)
                    {
                        if hit >= 0 {
                            if let Some(screen) = self.likability_screen.as_mut() {
                                screen.set_hover(Some(hit));
                                screen.set_pressed(Some(hit));
                            }
                            self.activate_likability_hit(hit);
                        }
                    }
                }
            }
            return;
        }
        if self.title_return_confirm_active {
            if matches!(event.button, Some(SDL_BUTTON_RIGHT)) {
                self.activate_title_return_confirm(Some(1));
            } else if matches!(event.button, Some(SDL_BUTTON_LEFT)) {
                if let Some(point) = self.event_point(event) {
                    if let Some(hit) = Self::hit_test(
                        &self.current_title_return_confirm_hits(),
                        point.0,
                        point.1,
                    ) {
                        if hit >= 0 {
                            self.activate_title_return_confirm(Some(hit as usize));
                        }
                    }
                }
            }
            return;
        }
        if self.selection_screen.is_some()
            && !self.system_active
            && !self.music_mode_active
            && !self.pause_active
            && !self.title_menu_active
            && !self.likability_active
            && !self.title_return_confirm_active
            && !self.transparency_popup_active
        {
            self.handle_selection_event(event);
            return;
        }
        if self.map_screen.is_some()
            && !self.system_active
            && !self.music_mode_active
            && !self.pause_active
            && !self.title_menu_active
            && !self.likability_active
            && !self.title_return_confirm_active
            && !self.transparency_popup_active
            && !self.controller_screen_active
            && !self.gallery_active
        {
            self.handle_map_event(event);
            return;
        }
        if !self.controller_screen_active
            && !self.music_mode_active
            && !self.system_active
            && !self.pause_active
            && !self.title_menu_active
            && (self.waiting_text || self.runtime.vm.current_menu.is_some())
            && self.process_click_assignments()
        {
            return;
        }
        if !self.controller_screen_active
            && !self.music_mode_active
            && !self.system_active
            && !self.pause_active
            && !self.title_menu_active
            && self.input.mouse.lock_counter != 0
        {
            self.log("mouse click suppressed by the input lock counter");
            return;
        }
        if self.route_to_open_screen(event) {
            return;
        }
        if event.button == Some(SDL_BUTTON_RIGHT) {
            if self.runtime.wait_frames > 0 {
                let skip_flags = self.runtime.effective_skip_flags();
                if let Some(source) = self.input.wait_skip_source(skip_flags) {
                    self.log(format!("wait skipped via right-click predicate ({source})"));
                    self.emit_input_action(5, format!("wait skip predicate: {source}"));
                    self.runtime.skip_current_wait(source);
                    return;
                }
            }
            match self.right_mouse_action() {
                1 => {
                    if self.window_can_be_hidden() {
                        self.runtime.erase_message_window("right_mouse_action");
                        self.message_window_erased = true;
                    }
                }
                2 => {
                    self.open_system_page(SystemPage::Load, 0);
                }
                3 => {
                    self.open_system_page(SystemPage::Save, 0);
                }
                4 => {
                    if !self.runtime.skip_mode_flag() {
                        self.toggle_skip_mode();
                    }
                }
                5 => {
                    self.toggle_auto_mode();
                }
                // 0 and values outside 1..5 mean no action.
                _ => {}
            }
            return;
        }
        if event.button == Some(SDL_BUTTON_MIDDLE) {
            let action = self.right_mouse_action();
            if (2..=5).contains(&action) {
                if self.window_can_be_hidden() {
                    self.runtime.erase_message_window("right_mouse_middle");
                    self.message_window_erased = true;
                }
            }
            // With right-button action 1 the middle button does nothing.
            return;
        }
        if event.button == Some(SDL_BUTTON_LEFT) {
            if let Some(point) = self.event_point(event) {
                if let Some(slot) = self.command_strip_hit_at(point.0, point.1) {
                    self.command_strip_activate(slot);
                    return;
                }
            }
            if self.waiting_text {
                if self.message_window_erased {
                    self.message_window_erased = false;
                    self.runtime.restore_message_window();
                    return;
                }
                self.advance_input();
                return;
            }
            if self.picture_buttons().is_some() {
                if self.message_window_erased {
                    self.confirm_menu(None);
                } else {
                    self.pointer_position = self.event_point(event);
                    self.picture_pressed = self.picture_button_at_pointer();
                }
                return;
            }
            if self.runtime.vm.current_menu.is_some() {
                if let Some(point) = self.event_point(event) {
                    if let Some(hit) =
                        Self::hit_test(&self.current_menu_hit_regions(), point.0, point.1)
                    {
                        self.select_menu_index(hit);
                    }
                }
                self.confirm_menu(None);
            }
        }
    }

    pub(super) fn window_can_be_hidden(&self) -> bool {
        (self.waiting_text || self.picture_buttons().is_some()) && !self.message_window_erased
    }

    /// Give a pointer event to the open screen or menu, if there is one.
    fn route_to_open_screen(&mut self, event: &InputEvent) -> bool {
        if self.music_mode_active {
            self.handle_music_event(event);
        } else if self.controller_screen_active {
            self.handle_controller_event(event);
        } else if self.system_active {
            self.handle_system_event(event);
        } else if self.pause_active {
            self.handle_pause_event(event);
        } else if self.title_menu_active {
            self.handle_title_event(event);
        } else {
            return false;
        }
        true
    }
}
