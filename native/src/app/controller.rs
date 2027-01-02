use super::*;

impl InteractiveApp {
    fn current_controller_regions(&self) -> Vec<MenuHitRegion> {
        let (width, height) = if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        };
        let kind = self
            .controller_screen_kind
            .unwrap_or(ControllerScreenKind::DateChange);
        let label = self
            .controller_screen_options
            .first()
            .cloned()
            .unwrap_or_else(|| "Continue".into());
        if kind.is_fullscreen() {
            let rect = scaled_rect(crate::ui::FULLSCREEN_BASE, width, height);
            return vec![MenuHitRegion {
                index: 0,
                label,
                rect,
            }];
        }
        system_overlay_layout(
            width,
            height,
            &self.controller_screen_options,
            self.controller_screen_selected,
            0,
        )
        .1
    }

    /// Debug preview entry point for `--preview-controller-status`: resolve
    /// with the active build profile and open the existing controller screen
    /// immediately, bypassing title/startup gating while keeping normal
    /// dismiss/input behavior.
    pub fn preview_controller_status(&mut self, status: i32) -> Result<(), String> {
        let profile = self.runtime.vm.game.build_profile.clone();
        let Some(info) = resolve_controller_status(status, Some(profile.as_str())) else {
            return Err(format!(
                "controller status {status} is not available for build profile {profile:?} (status 16 requires newer builds C/D; statuses 6, 8..13 and 15 are valid)"
            ));
        };
        let kind = info.screen_kind();
        self.title_menu_active = false;
        self.title_menu_message = None;
        self.last_title_hits.clear();
        self.system_active = false;
        self.pause_active = false;
        self.runtime.last_controller_status = Some(status);
        if let Some(state) = info.state {
            self.runtime.controller_state = state;
        }
        let mut selection_opened = false;
        if status == 13 && info.has_screen {
            selection_opened = self.try_start_selection_screen(true);
            if selection_opened {
                self.controller_screen_active = false;
                self.controller_screen_status = Some(13);
                self.controller_screen_kind = Some(kind);
                self.controller_screen_info = Some(info.clone());
                self.controller_screen_selected = 0;
                self.controller_screen_message = None;
                self.controller_screen_options = vec!["Continue".into()];
                self.last_controller_hits.clear();
            }
        }
        if !selection_opened {
            self.open_controller_screen(info);
            self.controller_screen_debug = true;
        }
        let mut data = Map::new();
        data.insert("status".into(), json!(status));
        data.insert("debug_preview".into(), json!(true));
        data.insert("build_profile".into(), json!(profile));
        data.insert("screen_kind".into(), json!(kind.as_str()));
        data.insert(
            "screen_name".into(),
            json!(
                self.controller_screen_info
                    .as_ref()
                    .and_then(|info| info.screen_name.clone())
            ),
        );
        data.insert("selection_screen".into(), json!(selection_opened));
        self.runtime.vm.emit("controller_preview", data);
        let mut extra = Map::new();
        extra.insert("status".into(), json!(status));
        extra.insert("debug_preview".into(), json!(true));
        extra.insert("build_profile".into(), json!(profile));
        extra.insert("screen_kind".into(), json!(kind.as_str()));
        extra.insert("selection_screen".into(), json!(selection_opened));
        self.runtime.vm.add_diagnostic(
            "app.controller_preview_debug",
            format!(
                "DEBUG PREVIEW --preview-controller-status {status} opened controller screen immediately (build profile {profile:?}, screen_kind {}, selection_screen={selection_opened}); bypassed script startup/title gating and uses normal dismiss/input behavior",
                kind.as_str()
            ),
            "info",
            extra,
        );
        self.log(format!(
            "debug preview: controller status {status} screen opened (build profile {profile:?})"
        ));
        Ok(())
    }

    pub(super) fn open_controller_screen(&mut self, info: ControllerStatusInfo) {
        let kind = info.screen_kind();
        self.controller_screen_active = true;
        self.controller_screen_debug = false;
        self.controller_screen_status = Some(info.status);
        self.controller_screen_kind = Some(kind);
        self.controller_screen_info = Some(info.clone());
        self.controller_screen_selected = 0;
        self.controller_screen_message = None;
        self.controller_screen_options = vec!["Continue".into()];
        self.last_controller_hits.clear();
        self.write_pre_text_transition_mouse_lock("open_controller_screen");
        match info.status {
            9 => {
                let map_payload = self.runtime.enter_map_scene();
                let raw_time = self.runtime.vm.variable(ScriptVariable::Time).unwrap_or(0) as i32;
                self.runtime.map_update_time(raw_time);
                self.controller_screen_message = Some(format!(
                    "map screen opened: state {} base {} time {} locations {}",
                    map_payload
                        .get("state")
                        .and_then(Value::as_i64)
                        .unwrap_or(0),
                    map_payload
                        .get("base_asset")
                        .and_then(Value::as_str)
                        .unwrap_or(""),
                    self.runtime.map_screen_state.time_index,
                    self.runtime.map_screen_state.locations.len()
                ));
            }
            16 => {
                if let Ok(page) = self.runtime.begin_scribble_page() {
                    self.controller_screen_message = Some(format!(
                        "page screen opened: background={} state={} saved_handoff={} (page selection is not supported)",
                        page.background, page.state, page.saved_handoff
                    ));
                }
            }
            _ => {}
        }
        if let Some(info) = self.controller_screen_info.as_ref() {
            let title = info
                .screen_name
                .clone()
                .unwrap_or_else(|| format!("Controller Status {}", info.status));
            let detail = match kind {
                ControllerScreenKind::Ending => format!(
                    "controller status 8 queues ending screen {title:?} (full-screen 1280x720); artwork and text are title data; it closes on Esc, right-click or click"
                ),
                ControllerScreenKind::Map => format!(
                    "controller status 9 queues map screen {title:?}; location rectangles, map art and result variables are title data"
                ),
                ControllerScreenKind::Page => format!(
                    "controller status 16 queues page screen {title:?}; bg_black.bgd placeholder, overlay state saved and restored; page contents are title data"
                ),
                ControllerScreenKind::Movie => format!(
                    "controller status 11 queues movie scene {title:?}; media playback is not supported"
                ),
                ControllerScreenKind::TextScreen => format!(
                    "controller status 12 queues text-display processing {title:?} (dedicated text screen with a plain layout)"
                ),
                _ => format!(
                    "controller status {} ({}) placeholder screen {title:?}",
                    info.status, info.action
                ),
            };
            self.runtime.vm.add_diagnostic(
                "app.controller_placeholder",
                detail,
                "info",
                Map::new(),
            );
        }
    }

    pub(super) fn close_controller_screen(&mut self) {
        if !self.controller_screen_active {
            return;
        }
        let status = self.controller_screen_status;
        self.controller_screen_active = false;
        self.controller_screen_selected = 0;
        self.controller_screen_kind = None;
        self.controller_screen_message = None;
        self.last_controller_hits.clear();
        self.write_transition_complete_mouse_lock("close_controller_screen");
        if status == Some(9) {
            if self.runtime.map_screen_state.selected_location.is_some() {
                let _ = self.runtime.complete_map_scene();
            }
            self.map_selected_location = self.runtime.map_screen_state.completed_location;
            let state = self.runtime.map_screen_state.to_json();
            self.runtime.vm.emit(
                "map_scene_exit",
                Map::from_iter([
                    ("state".to_string(), json!(self.runtime.map_screen_state.state)),
                    ("map".to_string(), state),
                ]),
            );
        }
        if status == Some(16) {
            let restored = self.runtime.finish_scribble_page();
            self.runtime.vm.emit(
                "controller_page_resume",
                Map::from_iter([
                    ("restored_handoff".to_string(), json!(restored)),
                    (
                        "overlay_visible".to_string(),
                        json!(self.runtime.overlay_visible),
                    ),
                ]),
            );
        }
        if status == Some(13) {
            let _ = self
                .runtime
                .selection_menu
                .begin_exit_prompt(self.runtime.confirm_leave_setting);
            if let Some(choice) = self.runtime.selection_menu.resolve_exit_prompt(6) {
                self.runtime.request_host_command(choice);
            }
        }
        let mut data = Map::new();
        data.insert(
            "status".into(),
            status.map(|v| json!(v)).unwrap_or(Value::Null),
        );
        data.insert(
            "note".into(),
            json!("queued screen dismissed"),
        );
        self.runtime.vm.emit("controller_resume", data);
        self.log("controller screen dismissed; resuming VM");
    }

    pub(super) fn handle_controller_event(&mut self, event: &InputEvent) {
        let kind = self
            .controller_screen_kind
            .unwrap_or(ControllerScreenKind::DateChange);
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                match key {
                    SDLK_UP | SDLK_DOWN | SDLK_LEFT | SDLK_RIGHT => {
                        self.controller_screen_selected = 0;
                    }
                    SDLK_RETURN | SDLK_ESCAPE => self.close_controller_screen(),
                    SDLK_SPACE => {
                        self.note_space_fallback();
                        self.close_controller_screen();
                    }
                    _ => {}
                }
            }
            "mousebuttondown" => {
                let right_or_left =
                    matches!(event.button, Some(SDL_BUTTON_LEFT) | Some(SDL_BUTTON_RIGHT));
                if kind == ControllerScreenKind::Ending {
                    // The ending screen completes on an Esc press or
                    // right-click/snapshot click fields.
                    if right_or_left {
                        self.close_controller_screen();
                    }
                } else {
                    if event.button == Some(SDL_BUTTON_LEFT) {
                        if let Some(point) = self.event_point(event) {
                            if let Some(hit) =
                                Self::hit_test(&self.current_controller_regions(), point.0, point.1)
                            {
                                if hit >= 0 {
                                    self.controller_screen_selected = hit as usize;
                                }
                            }
                        }
                    }
                    if right_or_left {
                        self.close_controller_screen();
                    }
                }
            }
            _ => {}
        }
    }
}
