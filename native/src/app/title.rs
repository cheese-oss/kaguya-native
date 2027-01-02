use super::messages::AfterMessage;
use super::*;

impl InteractiveApp {
    pub fn open_title_menu(&mut self) {
        self.show_title_menu();
        self.enter_screen_music(MusicScreenKind::Title);
    }

    /// The title screen without its music, for a screen on the way elsewhere.
    pub(super) fn show_title_menu(&mut self) {
        self.abort_music_gallery_for_transition("open_title");
        self.invalidate_slot_entries_cache();
        self.quick_loading_enabled = true;
        self.quick_state.dialog = None;
        self.quick_state.pending_title_load = None;
        self.title_start_pending = None;
        self.title_closing_transition_remaining = 0;
        self.title_opening_transition_remaining = TITLE_TRANSITION_FRAMES;
        self.quick_state.priority_frame = false;
        self.quick_state.click_frame_action = None;
        self.likability_active = false;
        self.likability_screen = None;
        self.likability_detail = false;
        self.last_likability_hits.clear();
        self.last_likability_text_regions.clear();
        self.title_return_confirm_active = false;
        self.last_title_return_hits.clear();
        self.transparency_popup_active = false;
        self.last_transparency_hits.clear();
        let replay_variable = self.replay_variable;
        let build = TitleScreen::build_with_overlay(
            self.runtime.game(),
            self.title_pack.clone(),
            self.title_label_overlay.clone(),
        );
        self.runtime
            .enter_title_scene_with_replay_variable(replay_variable);
        self.write_pre_text_transition_mouse_lock("open_title_menu");
        self.title_menu_active = true;
        self.title_menu_selected = 0;
        self.name_dialog = None;
        self.last_name_dialog_hits.clear();
        self.runtime
            .vm
            .diagnostics
            .extend(build.diagnostics.clone());
        match build.mode {
            TitleScreenMode::LegacyPlaceholder => {
                self.title_screen = None;
                self.title_menu_options = TITLE_MENU_LABELS
                    .iter()
                    .map(|label| (*label).to_string())
                    .collect();
                if !self.title_menu_noted {
                    self.title_menu_noted = true;
                    self.runtime.vm.add_diagnostic(
                        "app.title_screen_layout",
                        "title screen uses the menu-button geometry (277x59-66 at x=0, y=262/325/394/463/534/602) and title panel (748x291@(260,212)); entries without title art are placeholders, and Config sits on the settings-button rect",
                        "info",
                        Map::new(),
                    );
                }
            }
            TitleScreenMode::Stylized => {
                let mut screen = build.screen.expect("stylized title screen");
                self.title_menu_options = crate::title::TITLE_BUTTON_ROLES
                    .iter()
                    .map(|role| screen.display_label(role))
                    .collect();
                let open_event = json!({
                    "mode": "stylized",
                    "background": screen.assets.background.as_ref().map(|a| a.label().to_string()),
                    "buttons": screen.assets.buttons.iter().map(|(role, button)| {
                        json!({
                            "role": role,
                            "id": button.id,
                            "rect": [button.rect.x, button.rect.y, button.rect.width, button.rect.height],
                            "states": {
                                "off": button.states.off.as_ref().map(|a| a.label().to_string()),
                                "lock": button.states.lock.as_ref().map(|a| a.label().to_string()),
                                "target": button.states.target.as_ref().map(|a| a.label().to_string()),
                                "click": button.states.click.as_ref().map(|a| a.label().to_string()),
                            }
                        })
                    }).collect::<Vec<_>>(),
                    "family_prefix": screen.assets.family_prefix,
                    "name_family_prefix": screen.name_assets.family_prefix,
                    "overlays": screen.assets.overlays.len(),
                });
                self.emit_json("title_screen_open", open_event);
                self.runtime.vm.add_diagnostic(
                    "title.screen_ready",
                    format!(
                        "stylized title screen opened with {} button(s), background={}, name_dialog_family={:?}",
                        screen.assets.buttons.len(),
                        screen
                            .assets
                            .background
                            .as_ref()
                            .map(|a| a.label())
                            .unwrap_or("fallback"),
                        screen.name_assets.family_prefix
                    ),
                    "info",
                    Map::new(),
                );
                screen.diagnostics.clear();
                self.title_screen = Some(screen);
            }
        }
        self.title_menu_message = None;
        self.last_title_hits.clear();
        self.end_map_black_hold();
        // Entering the title always resets the replay variable (variable 5
        // unless the pack configures another index) to 0 so quick loading is
        // enabled on the title. The runtime entry above does this.
        self.log("title screen opened");
    }

    pub(super) fn title_select_delta(&mut self, delta: i32) {
        let count = self.title_menu_options.len();
        if count == 0 {
            self.title_menu_selected = 0;
            return;
        }
        let current = self.title_menu_selected.min(count - 1) as i32;
        self.title_menu_selected = ((current + delta).rem_euclid(count as i32)) as usize;
        self.title_menu_message = None;
    }

    pub(super) fn emit_title_action(&mut self, action: &str, detail: impl Into<String>) {
        let mut data = Map::new();
        data.insert("action".into(), json!(action));
        data.insert("selected".into(), json!(self.title_menu_selected as i64));
        data.insert(
            "label".into(),
            json!(
                self.title_menu_options
                    .get(self.title_menu_selected)
                    .cloned()
                    .unwrap_or_default()
            ),
        );
        data.insert("detail".into(), json!(detail.into()));
        self.runtime.vm.emit("title_action", data);
    }

    pub(super) fn reset_transient_app_state_for_play_split(&mut self) {
        self.abort_selection_for_reset();
        self.abort_map_for_reset();
        self.new_game_starting = false;
        self.replay_starting = false;
        self.waiting_text = self.runtime.vm.current_menu.is_none()
            && self.runtime.vm.current_text.is_some()
            && !self.runtime.ended;
        self.menu_waiting = self.runtime.vm.current_menu.is_some();
        self.current_text_signature = self.current_text_signature_from_runtime();
        self.reveal_glyphs = None;
        self.auto_wait_counter = -1;
        if self.waiting_text {
            self.start_text_line();
            self.seed_current_line_backlog();
        }
        self.pending_slot = None;
        self.picture_pressed = None;
        self.system_message = None;
        self.system_selected_index = 0;
        self.system_scroll = 0;
        self.last_menu_hits.clear();
        self.last_controller_hits.clear();
        self.last_title_hits.clear();
        self.backlog_event_cursor = self.runtime.vm.events.len();
        self.audio_event_cursor = self.runtime.vm.events.len();
        self.gallery_event_cursor = self.gallery_event_cursor.min(self.runtime.vm.events.len());
        self.process_gallery_events();
    }

    /// Stop audio and drop the state of the running scene, before showing the
    /// title menu or the gallery.
    pub(super) fn clear_running_scene(&mut self) {
        self.stop_audio_and_reset_runtime_audio();
        self.reset_scene_state();
    }

    /// Everything of a running scene except its sounds.
    pub(super) fn reset_scene_state(&mut self) {
        self.abort_map_for_reset();
        self.runtime.vm.scene.restoring = false;
        self.runtime.vm.scene.replay_first_text = false;
        self.runtime.vm.current_text = None;
        self.runtime.vm.current_menu = None;
        self.runtime.vm.current_command = None;
        self.runtime.wait_frames = 0;
        self.runtime.controller_state = 0;
        self.runtime.last_controller_status = None;
        self.runtime.vm.layer_runtime_state.clear();
        self.waiting_text = false;
        self.menu_waiting = false;
        self.current_text_signature = None;
        self.backlog.clear();
        self.backlog_voices.clear();
        self.backlog_event_cursor = self.runtime.vm.events.len();
        self.audio_event_cursor = self.runtime.vm.events.len();
        self.reveal_glyphs = None;
        self.auto_wait_counter = -1;
        self.skip_wait_counter = self.skip_delay_frames;
        self.controller_screen_active = false;
        self.controller_screen_selected = 0;
        self.last_controller_hits.clear();
        self.system_active = false;
        self.pause_active = false;
        self.new_game_starting = false;
        self.replay_starting = false;
    }

    /// Interactive `play` behavior at normal scene end: stop/clear playback
    /// and return to the title/main menu instead of exiting the launcher.
    pub(super) fn return_to_title_after_scene_end(&mut self) {
        if let Some(marker) = self.gallery_replay_return.take() {
            self.return_to_gallery_after_replay(marker);
            return;
        }
        if self.music_gallery_active {
            self.abort_music_gallery_to_menu("return_to_title");
        }
        if self.title_menu_active {
            return;
        }
        self.abort_selection_for_reset();
        let script = self.runtime.vm.script_name.clone();
        self.log(format!(
            "scene ended at script={script:?}; returning to title menu"
        ));
        self.abort_music_gallery_for_transition("scene_end_to_title");
        self.clear_running_scene();
        self.music_mode_active = false;
        let mut data = Map::new();
        data.insert("reason".into(), json!("scene_end"));
        data.insert("script".into(), json!(script));
        data.insert("returned_to_title".into(), json!(true));
        self.runtime.vm.emit("scene_end_to_title", data);
        let mut extra = Map::new();
        extra.insert("reason".into(), json!("scene_end"));
        extra.insert("returned_to_title".into(), json!(true));
        self.runtime.vm.add_diagnostic(
            "app.scene_end_returns_to_title",
            "interactive play scene_end returned to the title menu instead of finishing the process; new game/continue paths reset runtime state",
            "info",
            extra,
        );
        self.open_title_menu();
        self.title_menu_selected = 0;
        self.title_menu_message = None;
    }

    /// Close the title to black; the start script runs when it has closed.
    pub(super) fn begin_title_start(&mut self, script_ref: Option<String>) {
        self.title_start_pending = Some(script_ref);
        // One more than the wipe, so that the fully black frame is shown.
        self.title_closing_transition_remaining = REPLAY_WIPE_FRAMES + 1;
        self.log("title: closing before the new game");
    }

    pub(super) fn finish_title_start(&mut self) {
        if let Some(script_ref) = self.title_start_pending.take() {
            self.runtime.apply_title_action(TitleStateAction::NewGame);
            self.title_start_new_game_with_script(script_ref);
        }
    }

    pub(super) fn cancel_title_start(&mut self) {
        if self.title_start_pending.take().is_some() {
            self.title_closing_transition_remaining = 0;
        }
    }

    /// Vertical bands, each covered from its left edge at the same time.
    pub(super) fn draw_title_start_wipe(&self, frame: &mut FrameBuffer) {
        if self.title_start_pending.is_none() {
            return;
        }
        let elapsed = REPLAY_WIPE_FRAMES + 1 - self.title_closing_transition_remaining;
        super::replay::draw_closing_wipe(frame, elapsed);
    }

    pub(super) fn title_start_new_game_with_script(&mut self, script_ref: Option<String>) {
        self.abort_music_gallery_for_transition("new_game");
        self.stop_audio_and_reset_runtime_audio();
        self.new_game_starting = false;
        if script_ref.is_some() {
            if let Err(exc) = self
                .runtime
                .start_new_game_with_script_spec(script_ref.as_deref())
            {
                self.report_new_game_failure(exc.to_string());
                return;
            }
        } else if self.new_game_needs_reload
            || self.runtime.steps > 0
            || self.runtime.ended
            || self.runtime.startup_mode.as_deref() == Some("load")
        {
            if let Err(exc) = self.runtime.start_new_game(None) {
                self.report_new_game_failure(exc.to_string());
                return;
            }
        } else {
            // Fresh initial title launch already has the new-game runtime loaded;
            // make sure transient state is brand new.
            self.runtime.ended = false;
            self.runtime.last_error = None;
            self.runtime.last_reason = None;
            self.runtime.wait_frames = 0;
        }
        self.stop_audio_and_reset_runtime_audio();
        // Starting a fresh runtime clears queued screen keys; preserve the
        // title menu's script-processing screen request across the reset.
        self.runtime
            .queue_scene_key("story", "title_scene_action");
        self.error = None;
        self.runtime.last_error = None;
        self.runtime.ended = false;
        self.title_menu_active = false;
        self.name_dialog = None;
        self.last_name_dialog_hits.clear();
        self.title_menu_message = None;
        self.last_title_hits.clear();
        self.backlog.clear();
        self.backlog_voices.clear();
        self.current_text_signature = None;
        self.runtime.menu_selected_index = 0;
        self.reset_transient_app_state_for_play_split();
        self.new_game_needs_reload = false;
        self.new_game_starting = true;
        self.log("title: new game");
        self.emit_title_action(
            "new_game",
            match script_ref {
                Some(spec) => format!("starting configured title start script {spec:?}"),
                None => "starting normal-start flow".into(),
            },
        );
    }

    /// The start script could not be loaded: the title stays.
    fn report_new_game_failure(&mut self, reason: String) {
        self.new_game_needs_reload = true;
        self.name_dialog = None;
        self.last_name_dialog_hits.clear();
        self.record_script_error("app.title_new_game_failed", &reason);
        let mut details = Map::new();
        details.insert("reason".into(), json!(reason));
        self.show_message(
            MessageId::NewGame,
            MessageId::NewGame.text().into(),
            AfterMessage::Title,
            details,
        );
    }

    fn title_activate(&mut self) {
        let selected = self
            .title_menu_selected
            .min(self.title_menu_options.len().saturating_sub(1));
        let label = self
            .title_menu_options
            .get(selected)
            .cloned()
            .unwrap_or_default();
        self.quick_state.click_frame_action = match selected {
            0 => Some(TitleAction::NewGame),
            1 => Some(TitleAction::Continue),
            2 => Some(TitleAction::CgGallery),
            3 => Some(TitleAction::SceneReplay),
            4 => Some(TitleAction::MusicGallery),
            _ => None,
        };
        if self.quick_state.click_frame_action.is_some() {
            self.quick_state.click_event_checkpoint = Some(self.runtime.vm.events.len());
            self.quick_state.click_queued_snapshot = Some(self.runtime.queued_scenes.clone());
        }
        match selected {
            0 => self.begin_title_start(None),
            1 => {
                self.title_continue_action();
            }
            2 | 3 => {
                let title_action = if selected == 2 {
                    TitleStateAction::CgMode
                } else {
                    TitleStateAction::ReplayMode
                };
                self.runtime.apply_title_action(title_action);
                let kind = if selected == 2 {
                    GalleryKind::Cg
                } else {
                    GalleryKind::Scene
                };
                if self.change_screen(ScreenChange::Gallery(kind)) {
                    self.title_menu_message = None;
                    self.emit_title_action(
                        if selected == 2 {
                            "cg_gallery"
                        } else {
                            "scene_replay"
                        },
                        format!("opening {} gallery", kind.as_str()),
                    );
                    self.log(format!("title: {} gallery opened", kind.as_str()));
                } else {
                    let action = if selected == 2 {
                        "cg_placeholder"
                    } else {
                        "replay_placeholder"
                    };
                    let message = format!(
                        "{label} is a placeholder; the title has no data for this screen"
                    );
                    self.title_menu_message = Some(MessageId::GalleryUnavailable.text().into());
                    self.runtime.vm.add_diagnostic(
                        "app.title_placeholder",
                        message.clone(),
                        "info",
                        Map::new(),
                    );
                    self.emit_title_action(action, message);
                    self.log(format!("title: {label} placeholder selected"));
                }
            }
            4 => {
                self.runtime.apply_title_action(TitleStateAction::MusicMode);
                self.change_screen(ScreenChange::Music(None));
                self.emit_title_action("music", "opening stylized music gallery");
                self.log("title: music gallery");
            }
            5 => {
                self.runtime
                    .apply_title_action(TitleStateAction::PromptConfirm);
                self.quit_requested = true;
                self.emit_title_action("exit", "quit requested from title screen");
                self.log("title: exit selected");
                self.finish("quit");
            }
            6 => {
                self.runtime
                    .apply_title_action(TitleStateAction::SettingsReturn);
                self.title_menu_message = None;
                self.open_system_page(SystemPage::Config, 0);
                self.emit_title_action("config", "opening config system page");
                self.log("title: config");
            }
            _ => {}
        }
    }

    pub(super) fn stylized_title_screen(&self) -> bool {
        matches!(
            self.title_screen.as_ref().map(|screen| screen.mode),
            Some(TitleScreenMode::Stylized)
        )
    }

    pub(super) fn title_frame_size(&self) -> (i32, i32) {
        if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        }
    }

    pub(super) fn current_title_regions(&self) -> Vec<MenuHitRegion> {
        let (width, height) = self.title_frame_size();
        if let Some(screen) = self
            .title_screen
            .as_ref()
            .filter(|s| s.mode == TitleScreenMode::Stylized)
        {
            return screen.hit_regions(width, height);
        }
        title_overlay_layout(
            width,
            height,
            &self.title_menu_options,
            self.title_menu_selected,
        )
        .1
    }

    fn title_roles_selected_id(&self) -> Option<u32> {
        let screen = self.title_screen.as_ref()?;
        let role = crate::title::TITLE_BUTTON_ROLES
            .get(self.title_menu_selected)
            .copied()?;
        screen.assets.buttons.get(role).map(|button| button.id)
    }

    pub(super) fn emit_title_menu_action(&mut self, source: &str, pending: Option<u8>) {
        let role = pending
            .and_then(|code| crate::title::TITLE_BUTTON_ROLES.get(code as usize).copied())
            .unwrap_or("");
        self.runtime.vm.emit(
            "title_menu_action",
            Map::from_iter([
                ("source".to_string(), json!(source)),
                ("action_code".to_string(), json!(pending)),
                ("role".to_string(), json!(role)),
            ]),
        );
    }

    pub(super) fn rollback_title_click_for_quick_load(&mut self, action: TitleAction) {
        let checkpoint = self.quick_state.click_event_checkpoint.take();
        let queued_snapshot = self.quick_state.click_queued_snapshot.take();
        match action {
            TitleAction::OpenNameDialog => {
                self.name_dialog = None;
                self.last_name_dialog_hits.clear();
            }
            TitleAction::NewGame => {
                self.cancel_title_start();
                if !self.title_menu_active {
                    self.open_title_menu();
                    self.title_opening_transition_remaining = 0;
                }
                self.name_dialog = None;
                self.last_name_dialog_hits.clear();
            }
            TitleAction::Continue => {
                if self.system_active && self.title_menu_active {
                    self.close_system_menu();
                }
            }
            TitleAction::CgGallery | TitleAction::SceneReplay => {
                if self.gallery_active {
                    self.close_gallery_mode("quick_load_priority");
                }
            }
            TitleAction::MusicGallery => {
                if self.music_mode_active {
                    self.close_music_mode();
                }
            }
            _ => {
                if self.system_active && self.title_menu_active {
                    self.close_system_menu();
                }
            }
        }
        if let Some(checkpoint) = checkpoint {
            if self.runtime.vm.events.len() > checkpoint {
                self.runtime.vm.events.truncate(checkpoint);
            }
        }
        if let Some(scenes) = queued_snapshot {
            self.runtime.queued_scenes = scenes;
        }
        self.quick_state.dialog = None;
        self.title_menu_message = None;
        self.last_title_hits.clear();
    }

    pub(super) fn try_accept_title_quick_load_key(&mut self) -> bool {
        if !self.title_menu_active {
            return false;
        }
        if self.name_dialog.is_some()
            || self.system_active
            || self.music_mode_active
            || self.gallery_active
            || self.controller_screen_active
            || self.pause_active
            || self.title_return_confirm_active
            || self.transparency_popup_active
            || self.likability_active
            || self.selection_screen.is_some()
        {
            return false;
        }
        if !self.title_is_newer() {
            // Older titles ignore F8 on the title screen.
            return false;
        }
        if !self.quick_loading_enabled {
            return false;
        }
        if self.title_opening_transition_remaining > 0
            || self.title_closing_transition_remaining > 0
        {
            return false;
        }
        let replay_variable = self.replay_variable.unwrap_or(5);
        if self
            .runtime
            .vm
            .vars
            .get(i64::from(replay_variable))
            .unwrap_or(0)
            != 0
        {
            return false;
        }
        if self.input.keyboard.ctrl_down()
            || self.keys_down.contains(&SDLK_LCTRL)
            || self.keys_down.contains(&SDLK_RCTRL)
        {
            return false;
        }
        self.quick_state.priority_frame = true;
        self.quick_state.click_frame_action = None;
        self.quick_state.click_event_checkpoint = None;
        self.quick_state.click_queued_snapshot = None;
        self.quick_load();
        true
    }

    fn title_f6_opens_load_screen(&mut self) {
        if self.title_opening_transition_remaining > 0
            || self.title_closing_transition_remaining > 0
            || self.quick_state.priority_frame
        {
            return;
        }
        self.title_continue_action();
    }

    fn activate_stylized_title_id(&mut self, id: u32) {
        let skip = self.player_profile.name_registration_skip;
        let event_checkpoint = self.runtime.vm.events.len();
        let queued_snapshot = self.runtime.queued_scenes.clone();
        let action = match self.title_screen.as_mut() {
            Some(screen) => screen.activate_hit(id, skip),
            None => return,
        };
        if !matches!(
            action,
            TitleAction::None | TitleAction::Disabled | TitleAction::Exit
        ) {
            self.quick_state.click_frame_action = Some(action);
            self.quick_state.click_event_checkpoint = Some(event_checkpoint);
            self.quick_state.click_queued_snapshot = Some(queued_snapshot);
        }
        let pending = self
            .title_screen
            .as_mut()
            .and_then(|screen| screen.poll_pending_action());
        if action != TitleAction::None {
            self.runtime.vm.emit(
                "title_click",
                Map::from_iter([
                    ("id".to_string(), json!(id)),
                    ("role".to_string(), json!(action.role())),
                    ("action".to_string(), json!(format!("{action:?}"))),
                    ("pending_action".to_string(), json!(pending)),
                ]),
            );
        }
        match action {
            TitleAction::None => {}
            TitleAction::Disabled => {
                self.runtime.vm.emit(
                    "title_click_disabled",
                    Map::from_iter([("id".to_string(), json!(id))]),
                );
            }
            TitleAction::OpenNameDialog => {
                self.open_name_dialog();
            }
            TitleAction::NewGame => {
                self.emit_title_menu_action("title_start_skip_flag", pending);
                let start_script = self
                    .title_screen
                    .as_ref()
                    .and_then(|screen| screen.assets.start_script.clone());
                self.begin_title_start(start_script);
            }
            TitleAction::Continue => {
                self.emit_title_menu_action("title_continue", pending);
                self.title_continue_action();
            }
            TitleAction::CgGallery | TitleAction::SceneReplay => {
                let state_action = if action == TitleAction::CgGallery {
                    TitleStateAction::CgMode
                } else {
                    TitleStateAction::ReplayMode
                };
                self.emit_title_menu_action("title_gallery", pending);
                self.runtime.apply_title_action(state_action);
                let (event_name, scene_key) = if action == TitleAction::CgGallery {
                    ("cg_gallery", "picture gallery")
                } else {
                    ("scene_replay", "scene gallery")
                };
                let kind = if action == TitleAction::CgGallery {
                    GalleryKind::Cg
                } else {
                    GalleryKind::Scene
                };
                if self.change_screen(ScreenChange::Gallery(kind)) {
                    self.title_menu_message = None;
                    self.emit_title_action(
                        event_name,
                        format!(
                            "queued scene key {scene_key:?}; opening {} gallery",
                            kind.as_str()
                        ),
                    );
                    self.log(format!("title: {event_name} gallery opened"));
                } else {
                    let message = format!(
                        "{event_name} requested: queued {scene_key:?} screen key (gallery content/layout remains a later milestone)"
                    );
                    self.title_menu_message = Some(MessageId::GalleryUnavailable.text().into());
                    self.runtime.vm.add_diagnostic(
                        "app.title_gallery_placeholder",
                        message.clone(),
                        "info",
                        Map::new(),
                    );
                    self.emit_title_action(event_name, format!("queued scene key {scene_key:?}"));
                    self.log(format!("title: {event_name}"));
                }
            }
            TitleAction::MusicGallery => {
                self.emit_title_menu_action("title_music", pending);
                self.runtime.apply_title_action(TitleStateAction::MusicMode);
                self.change_screen(ScreenChange::Music(None));
                self.emit_title_action("music", "opening stylized music gallery");
                self.log("title: music gallery");
            }
            TitleAction::Exit => {
                self.runtime
                    .request_host_command(crate::system::HostCommand::Quit);
                self.quit_requested = true;
                self.emit_title_action("exit", "quit requested from title screen");
                self.log("title: exit selected");
                self.finish("quit");
            }
        }
    }

    fn title_continue_action(&mut self) {
        self.runtime
            .apply_title_action(TitleStateAction::ContinueLoad);
        self.title_menu_message = None;
        // Continue/F6 always open the load screen and never check for or load
        // a save by themselves, including with no saves present.
        self.open_system_page(SystemPage::Load, 0);
        self.emit_title_action("continue", "opening load screen");
        self.log("title: continue -> load screen");
    }

    fn handle_stylized_title_event(&mut self, event: &InputEvent) {
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                match key {
                    SDLK_UP | SDLK_LEFT => self.title_select_delta(-1),
                    SDLK_DOWN | SDLK_RIGHT => self.title_select_delta(1),
                    SDLK_RETURN => {
                        if let Some(id) = self.title_roles_selected_id() {
                            self.activate_stylized_title_id(id);
                        }
                    }
                    SDLK_SPACE => {
                        self.note_space_fallback();
                        if let Some(id) = self.title_roles_selected_id() {
                            self.activate_stylized_title_id(id);
                        }
                    }
                    _ => self.handle_title_shortcut_key(key),
                }
            }
            "mousemotion" => {
                if let Some((x, y)) = self.event_point(event) {
                    let (fw, fh) = self.title_frame_size();
                    let hit = self
                        .title_screen
                        .as_ref()
                        .and_then(|screen| screen.hit_at(x, y, fw, fh));
                    if let Some(screen) = self.title_screen.as_mut() {
                        screen.set_hover(hit);
                    }
                    if let Some(pos) = hit.and_then(|id| self.title_button_position(id)) {
                        self.title_menu_selected = pos;
                        self.title_menu_message = None;
                    }
                }
            }
            "mousebuttondown" => {
                if self.accepts_title_click(event) {
                    if let Some((x, y)) = self.event_point(event) {
                        let (fw, fh) = self.title_frame_size();
                        let hit = self
                            .title_screen
                            .as_ref()
                            .and_then(|screen| screen.hit_at(x, y, fw, fh));
                        if let Some(id) = hit {
                            if let Some(screen) = self.title_screen.as_mut() {
                                screen.set_hover(Some(id));
                                screen.set_pressed(Some(id));
                            }
                            if let Some(pos) = self.title_button_position(id) {
                                self.title_menu_selected = pos;
                            }
                            self.activate_stylized_title_id(id);
                        }
                    }
                }
            }
            "mousebuttonup" => {
                if let Some(screen) = self.title_screen.as_mut() {
                    screen.clear_pressed();
                }
            }
            _ => {}
        }
    }

    /// Title menu keys that do not depend on how the menu is drawn.
    fn handle_title_shortcut_key(&mut self, key: u32) {
        match key {
            SDLK_ESCAPE | SDLK_TAB | SDLK_F10 => self.open_system_menu(),
            SDLK_F1 | SDLK_F2 | SDLK_F3 | SDLK_F4 => {
                let button = match key {
                    SDLK_F1 => 0,
                    SDLK_F2 => 1,
                    SDLK_F3 => 2,
                    _ => 3,
                };
                self.change_screen(ScreenChange::Music(Some(button)));
            }
            SDLK_F5 => {
                let page = self.gallery_page.on_f5_edge();
                self.emit_gallery_page_event("F5", page);
            }
            SDLK_F6 => {
                self.title_f6_opens_load_screen();
            }
            _ => {}
        }
    }

    fn title_button_position(&self, id: u32) -> Option<usize> {
        let button = self.title_screen.as_ref()?.button_for_id(id)?;
        crate::title::TITLE_BUTTON_ROLES
            .iter()
            .position(|role| *role == button.role)
    }

    /// Only the left button acts on the title menu, and not while a quick
    /// load or the closing transition takes precedence.
    fn accepts_title_click(&mut self, event: &InputEvent) -> bool {
        if event.button != Some(SDL_BUTTON_LEFT) {
            return false;
        }
        if self.quick_state.priority_frame {
            self.log("title click discarded: quick-load request takes precedence");
            return false;
        }
        self.title_closing_transition_remaining <= 0
    }

    pub(super) fn handle_title_event(&mut self, event: &InputEvent) {
        if self.name_dialog.is_some() {
            self.handle_name_dialog_event(event);
            return;
        }
        if self.title_closing_transition_remaining > 0 {
            return;
        }
        if self.stylized_title_screen() {
            self.handle_stylized_title_event(event);
            return;
        }
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                match key {
                    SDLK_UP | SDLK_LEFT => self.title_select_delta(-1),
                    SDLK_DOWN | SDLK_RIGHT => self.title_select_delta(1),
                    SDLK_RETURN => self.title_activate(),
                    SDLK_SPACE => {
                        self.note_space_fallback();
                        self.title_activate();
                    }
                    _ => self.handle_title_shortcut_key(key),
                }
            }
            "mousemotion" => {
                if let Some(point) = self.event_point(event) {
                    if let Some(hit) =
                        Self::hit_test(&self.current_title_regions(), point.0, point.1)
                    {
                        if hit >= 0 {
                            self.title_menu_selected = hit as usize;
                            self.title_menu_message = None;
                        }
                    }
                }
            }
            "mousebuttondown" => {
                if self.accepts_title_click(event) {
                    if let Some(point) = self.event_point(event) {
                        if let Some(hit) =
                            Self::hit_test(&self.current_title_regions(), point.0, point.1)
                        {
                            if hit >= 0 {
                                self.title_menu_selected = hit as usize;
                                self.title_activate();
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Begin the logo sequence.
    pub fn start_title_logo_sequence(&mut self) -> bool {
        self.runtime.start_logo_sequence()
    }
}
