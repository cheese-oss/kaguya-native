use super::*;

impl InteractiveApp {
    // -- Stylized Music gallery modal screen --------------------------------

    pub fn ensure_music_screen(&mut self) -> bool {
        if self.music_screen.is_some() {
            return false;
        }
        let mut screen = MusicScreen::build(self.runtime.game(), self.ui_pack.as_ref());
        let diagnostics = screen.drain_diagnostics();
        for diagnostic in &diagnostics {
            if diagnostic.level == "warning" {
                self.log(format!("warning: {}", diagnostic.message));
            }
        }
        self.runtime.vm.diagnostics.extend(diagnostics);
        self.music_screen = Some(screen);
        true
    }

    pub fn open_music_gallery(&mut self) -> bool {
        self.open_music_gallery_with_focus(None)
    }

    pub(super) fn open_music_gallery_with_focus(&mut self, focus_row: Option<usize>) -> bool {
        self.ensure_music_screen();
        let Some(screen) = self.music_screen.as_ref() else {
            return false;
        };
        let track_count = screen.tracks.len();
        let asset_count = screen.assets.assets.len();
        let stylized = screen.stylized;
        if self.gallery_active {
            self.leave_gallery_mode("music_open");
        }
        if self.music_gallery_active {
            return true;
        }
        if self.music_mode_active {
            // Drop any placeholder state before opening the real screen.
            self.music_mode_active = false;
            self.music_mode_held_button = None;
            self.last_music_hits.clear();
        }
        if self.system_active {
            self.system_active = false;
            self.system_system_page_reset_after_gallery();
        }
        self.music_view = MusicView::new();
        if let Some(row) = focus_row.filter(|row| *row < track_count) {
            self.music_view.focus_row = Some(row);
        }
        self.music_gallery_active = true;
        self.music_mode_active = true;
        self.music_from_title = self.title_menu_active;
        self.music_scene_bgm =
            (!self.music_from_title).then(|| self.runtime.vm.audio_state.bgm.clone());
        self.begin_gallery_modal_flags();
        self.last_music_hits.clear();
        if self.music_from_title {
            self.enter_screen_music(MusicScreenKind::MusicGallery);
        }
        self.runtime.vm.emit(
            "music_gallery_open",
            Map::from_iter([
                ("kind".to_string(), json!("music")),
                ("mode".to_string(), json!("music gallery")),
                ("screen_key".to_string(), json!("music gallery")),
                ("track_count".to_string(), json!(track_count)),
                ("asset_count".to_string(), json!(asset_count)),
                ("stylized".to_string(), json!(stylized)),
                ("from_title".to_string(), json!(self.music_from_title)),
                ("placeholder".to_string(), json!(!stylized)),
            ]),
        );
        self.log(format!(
            "music gallery opened: tracks={track_count} assets={asset_count} stylized={stylized}"
        ));
        true
    }

    fn stop_music_gallery_playback(&mut self, reason: &str) -> Option<usize> {
        let active = self.music_view.active_track.take();
        // Over the title the next screen replaces the picked track.
        if self.music_from_title {
            return active;
        }
        let audio_stopped = self
            .audio_player
            .as_mut()
            .map(|player| player.stop_bgm_channel())
            .unwrap_or(false);
        if active.is_some() || audio_stopped {
            self.runtime.vm.audio_state.bgm = None;
            self.runtime.vm.emit(
                "music_gallery_stop",
                Map::from_iter([
                    ("row".to_string(), json!(active)),
                    ("reason".to_string(), json!(reason)),
                    ("channel_stopped".to_string(), json!(audio_stopped)),
                    ("looped".to_string(), json!(false)),
                ]),
            );
            self.log(format!(
                "music gallery BGM stopped: reason={reason} row={active:?} channel={audio_stopped}"
            ));
        }
        self.resume_scene_music();
        active
    }

    /// The story's later lines do not restart its music, so put it back.
    fn resume_scene_music(&mut self) {
        let Some(bgm) = self.music_scene_bgm.take() else {
            return;
        };
        if self.runtime.vm.audio_state.bgm == bgm {
            return;
        }
        self.runtime.vm.audio_state.bgm = bgm.clone();
        let mut data = match bgm {
            Some(Value::Object(map)) => map,
            _ => Map::new(),
        };
        let action = if data.is_empty() { "stop" } else { "play" };
        data.insert("command".into(), json!("bgm"));
        data.insert("action".into(), json!(action));
        self.runtime.vm.emit("audio", data);
        self.process_audio_events();
    }

    pub fn close_music_gallery(&mut self, reason: &str) {
        let was_active = self.music_gallery_active;
        self.leave_music_gallery(reason);
        if was_active && self.title_menu_active {
            self.enter_screen_music(MusicScreenKind::Title);
        }
    }

    /// Close the music gallery, leaving the music to the screen that follows.
    fn leave_music_gallery(&mut self, reason: &str) {
        if !self.music_gallery_active {
            if self.music_mode_active {
                self.close_music_mode();
            }
            return;
        }
        let active = self.stop_music_gallery_playback(reason);
        let from_title = self.music_from_title || self.title_menu_active;
        self.music_gallery_active = false;
        self.music_mode_active = false;
        self.music_from_title = false;
        self.music_view = MusicView::new();
        self.finish_gallery_modal_flags(true, "close_music_gallery");
        self.last_music_hits.clear();
        self.write_ui_close_mouse_lock("close_music_gallery");
        let returned_to_title = self.title_menu_active || from_title;
        if from_title && !self.title_menu_active && !self.is_finished() {
            self.show_title_menu();
        }
        self.runtime.vm.emit(
            "music_gallery_close",
            Map::from_iter([
                ("reason".to_string(), json!(reason)),
                ("kind".to_string(), json!("music")),
                ("active_row".to_string(), json!(active)),
                ("returned_to_title".to_string(), json!(returned_to_title)),
            ]),
        );
        self.log(format!("music gallery closed: reason={reason}"));
    }

    pub(super) fn abort_music_gallery_for_transition(&mut self, reason: &str) {
        if self.music_gallery_active {
            let active = self.stop_music_gallery_playback(reason);
            self.finish_gallery_modal_flags(true, "music_transition");
            self.music_gallery_active = false;
            self.music_mode_active = false;
            self.music_from_title = false;
            self.music_view = MusicView::new();
            self.last_music_hits.clear();
            self.runtime.vm.emit(
                "music_gallery_close",
                Map::from_iter([
                    ("reason".to_string(), json!(reason)),
                    ("kind".to_string(), json!("music")),
                    ("active_row".to_string(), json!(active)),
                    ("returned_to_title".to_string(), json!(false)),
                ]),
            );
        } else if self.music_mode_active {
            self.music_mode_active = false;
            self.music_mode_held_button = None;
            self.last_music_hits.clear();
        }
    }

    fn activate_music_gallery_row(&mut self, index: usize) {
        self.ensure_music_screen();
        let previous_active = self.music_view.active_track;
        let outcome = self
            .music_screen
            .as_ref()
            .map(|screen| screen.toggle_track(&mut self.music_view, index))
            .unwrap_or(MusicTrackActivation::OutOfRange { index });
        match outcome {
            MusicTrackActivation::Start {
                index,
                bgm_ref,
                resolved_ref,
            } => {
                if let Some(previous) = previous_active.filter(|previous| *previous != index) {
                    self.runtime.vm.emit(
                        "music_gallery_stop",
                        Map::from_iter([
                            ("row".to_string(), json!(previous)),
                            ("reason".to_string(), json!("switch_track")),
                            (
                                "channel_stopped".to_string(),
                                json!(self.audio_player.is_some()),
                            ),
                            ("looped".to_string(), json!(false)),
                        ]),
                    );
                }
                let resolved = self
                    .music_screen
                    .as_ref()
                    .and_then(|screen| screen.track(index))
                    .and_then(|track| track.resolved_audio_file());
                let audio_enabled = self.audio_player.is_some();
                let mut played = true;
                if audio_enabled {
                    played = match resolved.as_ref() {
                        Some(file) => self
                            .audio_player
                            .as_mut()
                            .map(|player| {
                                player.play_bgm_resolved(self.runtime.game(), file, "music_gallery")
                            })
                            .unwrap_or(false),
                        None => false,
                    };
                    self.drain_audio_diagnostics();
                }
                if !played {
                    self.music_view.active_track = None;
                    self.runtime.vm.audio_state.bgm = None;
                    self.runtime.vm.add_diagnostic(
                        "music.playback_failed",
                        format!(
                            "music gallery BGM playback failed for row {index} ({bgm_ref:?}); row reset to inactive"
                        ),
                        "warning",
                        Map::from_iter([("row".to_string(), json!(index))]),
                    );
                    self.runtime.vm.emit(
                        "music_gallery_play_failed",
                        Map::from_iter([
                            ("row".to_string(), json!(index)),
                            ("bgm_ref".to_string(), json!(bgm_ref)),
                            ("resolved_ref".to_string(), json!(resolved_ref)),
                            ("reason".to_string(), json!("audio_load_failed")),
                        ]),
                    );
                    self.log(format!("music gallery play failed: row={index}"));
                    return;
                }
                self.screen_music_playing = self.music_from_title;
                let name = resolved_ref.clone().unwrap_or_else(|| bgm_ref.clone());
                self.runtime.vm.audio_state.bgm = Some(json!({
                    "bank": "bgm",
                    "routing": "bgm_loop",
                    "looped": true,
                    "loop": true,
                    "slot": 0,
                    "source": "music_gallery",
                    "name": name,
                    "row": index,
                }));
                self.runtime.vm.emit(
                    "music_gallery_play",
                    Map::from_iter([
                        ("row".to_string(), json!(index)),
                        ("index".to_string(), json!(index)),
                        ("bgm_ref".to_string(), json!(bgm_ref)),
                        ("resolved_ref".to_string(), json!(resolved_ref)),
                        ("name".to_string(), json!(name)),
                        ("source".to_string(), json!("music_gallery")),
                        ("bank".to_string(), json!("bgm")),
                        ("slot".to_string(), json!(0)),
                        ("looped".to_string(), json!(true)),
                        ("loop".to_string(), json!(true)),
                        ("available".to_string(), json!(true)),
                        ("played".to_string(), json!(played)),
                        ("audio_enabled".to_string(), json!(audio_enabled)),
                    ]),
                );
                self.log(format!(
                    "music gallery play: row={index} bgm_ref={bgm_ref:?} resolved={resolved_ref:?}"
                ));
            }
            MusicTrackActivation::Stop { index } => {
                let audio_stopped = self
                    .audio_player
                    .as_mut()
                    .map(|player| player.stop_bgm_channel())
                    .unwrap_or(false);
                self.runtime.vm.audio_state.bgm = None;
                self.runtime.vm.emit(
                    "music_gallery_stop",
                    Map::from_iter([
                        ("row".to_string(), json!(index)),
                        ("reason".to_string(), json!("toggle_same_row")),
                        ("channel_stopped".to_string(), json!(audio_stopped)),
                        ("looped".to_string(), json!(false)),
                    ]),
                );
                self.log(format!("music gallery stop: row={index}"));
            }
            MusicTrackActivation::Unavailable { index } => {
                self.runtime.vm.add_diagnostic(
                    "music.track_unavailable_click",
                    format!("music gallery row {index} is unavailable/disabled; selection is a no-op"),
                    "warning",
                    Map::from_iter([("row".to_string(), json!(index))]),
                );
                self.runtime.vm.emit(
                    "music_gallery_track_unavailable",
                    Map::from_iter([
                        ("row".to_string(), json!(index)),
                        ("action".to_string(), json!("noop")),
                        ("active_reset".to_string(), json!(false)),
                        ("channel_stopped".to_string(), json!(false)),
                    ]),
                );
                self.log(format!("music gallery row unavailable: {index}"));
            }
            MusicTrackActivation::OutOfRange { index } => {
                self.runtime.vm.emit(
                    "music_gallery_track_unavailable",
                    Map::from_iter([
                        ("row".to_string(), json!(index)),
                        ("action".to_string(), json!("out_of_range")),
                        ("active_reset".to_string(), json!(false)),
                        ("channel_stopped".to_string(), json!(false)),
                    ]),
                );
            }
        }
    }

    pub(super) fn switch_music_gallery_target(&mut self, target: GallerySwitchTarget) {
        self.runtime.vm.emit(
            "music_gallery_switch",
            Map::from_iter([
                ("from".to_string(), json!("music")),
                ("to".to_string(), json!(target.as_str())),
            ]),
        );
        match target {
            GallerySwitchTarget::Cg | GallerySwitchTarget::Scene => {
                let kind = if target == GallerySwitchTarget::Cg {
                    GalleryKind::Cg
                } else {
                    GalleryKind::Scene
                };
                self.ensure_gallery_screen();
                let available = self
                    .gallery_screen
                    .as_ref()
                    .is_some_and(|screen| !screen.data.groups(kind).is_empty());
                if !available {
                    self.runtime.vm.add_diagnostic(
                        "gallery.mode_switch_unavailable",
                        format!(
                            "music gallery switch target {} has no params groups; staying on music",
                            kind.as_str()
                        ),
                        "info",
                        Map::new(),
                    );
                    return;
                }
                let from_title = self.music_from_title || self.title_menu_active;
                self.leave_music_gallery("switch_gallery");
                if self.open_gallery_mode(kind, from_title) {
                    self.log(format!(
                        "music gallery switched to {} gallery",
                        kind.as_str()
                    ));
                }
            }
            GallerySwitchTarget::Title => {
                self.close_music_gallery("switch_title");
                if !self.title_menu_active {
                    self.open_title_menu();
                }
                self.log("music gallery switched to title");
            }
            GallerySwitchTarget::Music => {}
        }
    }

    fn handle_music_gallery_event(&mut self, event: &InputEvent) {
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                match key {
                    SDLK_ESCAPE | SDLK_BACKSPACE => {
                        self.change_screen(ScreenChange::Close("escape"));
                    }
                    SDLK_LEFT => {
                        self.ensure_music_screen();
                        if let Some(screen) = self.music_screen.as_ref() {
                            let _ = screen.move_focus(&mut self.music_view, -1, 0);
                        }
                    }
                    SDLK_RIGHT | SDLK_TAB => {
                        self.ensure_music_screen();
                        if let Some(screen) = self.music_screen.as_ref() {
                            let _ = screen.move_focus(&mut self.music_view, 1, 0);
                        }
                    }
                    SDLK_UP => {
                        self.ensure_music_screen();
                        if let Some(screen) = self.music_screen.as_ref() {
                            let _ = screen.move_focus(&mut self.music_view, 0, -1);
                        }
                    }
                    SDLK_DOWN => {
                        self.ensure_music_screen();
                        if let Some(screen) = self.music_screen.as_ref() {
                            let _ = screen.move_focus(&mut self.music_view, 0, 1);
                        }
                    }
                    SDLK_RETURN | SDLK_SPACE => {
                        if key == SDLK_SPACE {
                            self.note_space_fallback();
                        }
                        let focus = self.music_view.focus_row.unwrap_or(0);
                        self.music_view.focus_row = Some(focus);
                        self.activate_music_gallery_row(focus);
                    }
                    SDLK_F1 | SDLK_F2 | SDLK_F3 | SDLK_F4 => {
                        let row = match key {
                            SDLK_F1 => 0,
                            SDLK_F2 => 1,
                            SDLK_F3 => 2,
                            _ => 3,
                        };
                        self.activate_music_gallery_row(row);
                    }
                    _ => {}
                }
            }
            "mousemotion" => {
                if let Some(point) = self.event_point(event) {
                    let (w, h) = self.gallery_frame_size();
                    let hit = self
                        .music_screen
                        .as_ref()
                        .and_then(|screen| screen.hit_at(&self.music_view, point.0, point.1, w, h));
                    self.music_view.hover = hit;
                    if let Some(row) = hit.filter(|id| *id >= MUSIC_HIT_ROW_BASE) {
                        let row = (row - MUSIC_HIT_ROW_BASE) as usize;
                        if self
                            .music_screen
                            .as_ref()
                            .is_some_and(|screen| row < screen.tracks.len())
                        {
                            self.music_view.focus_row = Some(row);
                        }
                    }
                }
            }
            "mousebuttondown" => {
                if event.button == Some(SDL_BUTTON_RIGHT) || event.button == Some(SDL_BUTTON_MIDDLE)
                {
                    self.change_screen(ScreenChange::Close("right_click"));
                    return;
                }
                if event.button != Some(SDL_BUTTON_LEFT) {
                    return;
                }
                let hit = self.event_point(event)
                    .and_then(|(x, y)| {
                        let (w, h) = self.gallery_frame_size();
                        self.music_screen
                            .as_ref()
                            .and_then(|screen| screen.hit_at(&self.music_view, x, y, w, h))
                    });
                self.music_view.pressed = hit;
                let Some(hit) = hit else {
                    return;
                };
                if hit >= MUSIC_HIT_ROW_BASE {
                    let row = (hit - MUSIC_HIT_ROW_BASE) as usize;
                    self.music_view.focus_row = Some(row);
                    self.activate_music_gallery_row(row);
                } else if let Some(target) = GallerySwitchTarget::from_hit_id(hit) {
                    self.change_screen(ScreenChange::Switch(target));
                }
            }
            "mousebuttonup" => {
                self.music_view.pressed = None;
            }
            _ => {}
        }
    }

    pub(super) fn music_menu_options(&self) -> Vec<String> {
        let mut options = Vec::new();
        for (index, slot) in MUSIC_BUTTON_STRIP_SLOTS.iter().enumerate() {
            let held = if self.music_mode_held_button == Some(index) || self.input.held(*slot) {
                " *"
            } else {
                ""
            };
            options.push(format!("Music Button {} (F{}){held}", index, index + 1));
        }
        options.push("Back".into());
        options
    }

    pub(super) fn open_music_mode(&mut self, button: usize) {
        self.music_mode_active = true;
        let button = button.min(3);
        self.music_mode_selected = button;
        self.music_mode_held_button = Some(button);
        self.last_music_hits.clear();
        if !self.music_mode_noted {
            self.music_mode_noted = true;
            self.runtime.vm.add_diagnostic(
                "input.music_mode_keys",
                "F1..F4 act as the four music-screen beat buttons (held state and press)",
                "info",
                Map::new(),
            );
        }
        let slot = 14 + button as u8;
        self.emit_input_action(slot, format!("music mode button {button}"));
        self.log(format!(
            "music mode: selected button {button} (slot {slot})"
        ));
    }

    pub(super) fn close_music_mode(&mut self) {
        if !self.music_mode_active {
            return;
        }
        self.music_mode_active = false;
        self.music_mode_held_button = None;
        self.last_music_hits.clear();
        self.write_ui_close_mouse_lock("close_music_mode");
        self.log("music mode closed");
    }

    fn current_music_regions(&self) -> Vec<MenuHitRegion> {
        let options = self.music_menu_options();
        let (width, height) = if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        };
        music_overlay_layout(width, height, &options, self.music_mode_selected).1
    }

    fn activate_music_mode_button(&mut self) {
        let index = self.music_mode_selected;
        let mut data = Map::new();
        data.insert("button".into(), json!(index));
        data.insert("slot".into(), json!(14 + index as u8));
        self.runtime.vm.emit("music_button_activated", data);
        self.log(format!("music mode: activated button {index}"));
    }

    pub(super) fn handle_music_event(&mut self, event: &InputEvent) {
        if self.music_gallery_active {
            self.handle_music_gallery_event(event);
            return;
        }
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                match key {
                    SDLK_F1 => self.open_music_mode(0),
                    SDLK_F2 => self.open_music_mode(1),
                    SDLK_F3 => self.open_music_mode(2),
                    SDLK_F4 => self.open_music_mode(3),
                    SDLK_ESCAPE => self.close_music_mode(),
                    SDLK_UP | SDLK_LEFT => {
                        self.music_mode_selected = (self.music_mode_selected + 4) % 5;
                        self.music_mode_held_button =
                            (self.music_mode_selected < 4).then_some(self.music_mode_selected);
                    }
                    SDLK_DOWN | SDLK_RIGHT => {
                        self.music_mode_selected = (self.music_mode_selected + 1) % 5;
                        self.music_mode_held_button =
                            (self.music_mode_selected < 4).then_some(self.music_mode_selected);
                    }
                    SDLK_RETURN | SDLK_SPACE => {
                        if key == SDLK_SPACE {
                            self.note_space_fallback();
                        }
                        if self.music_mode_selected < 4 {
                            self.activate_music_mode_button();
                        } else {
                            self.close_music_mode();
                        }
                    }
                    _ => {}
                }
            }
            "mousemotion" => {
                if let Some(point) = self.event_point(event) {
                    if let Some(hit) =
                        Self::hit_test(&self.current_music_regions(), point.0, point.1)
                    {
                        self.music_mode_selected = hit as usize;
                        self.music_mode_held_button =
                            (self.music_mode_selected < 4).then_some(self.music_mode_selected);
                    }
                }
            }
            "mousebuttondown" => {
                if event.button == Some(SDL_BUTTON_RIGHT) {
                    self.close_music_mode();
                    return;
                }
                if event.button == Some(SDL_BUTTON_LEFT) {
                    if let Some(point) = self.event_point(event) {
                        if let Some(hit) =
                            Self::hit_test(&self.current_music_regions(), point.0, point.1)
                        {
                            self.music_mode_selected = hit as usize;
                            self.music_mode_held_button =
                                (self.music_mode_selected < 4).then_some(self.music_mode_selected);
                        }
                    }
                    if self.music_mode_selected < 4 {
                        self.activate_music_mode_button();
                    } else {
                        self.close_music_mode();
                    }
                }
            }
            _ => {}
        }
    }
}
