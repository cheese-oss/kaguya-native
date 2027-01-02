use super::messages::AfterMessage;
use super::*;

impl InteractiveApp {
    pub(super) fn note_overlay_diag_once(&mut self, key: String, code: &str, message: String) {
        if self.overlay_state.overlay_diag_keys.insert(key) {
            self.runtime
                .vm
                .add_diagnostic(code, message, "warning", Map::new());
        }
    }

    pub(super) fn log(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.logs.push(message.clone());
        if self.log_to_stderr {
            eprintln!("[play] {message}");
        }
    }

    /// Log a message and record it as a diagnostic without extra data.
    pub(super) fn log_diagnostic(&mut self, code: &str, message: String, level: &str) {
        self.log(message.clone());
        self.runtime.vm.add_diagnostic(code, message, level, Map::new());
    }

    pub(super) fn game_resolution(&self) -> (i32, i32) {
        self.runtime.game().params.screen_size()
    }

    pub(super) fn clamp_index(index: i32, count: usize) -> i32 {
        if count == 0 {
            0
        } else {
            index.clamp(0, count as i32 - 1)
        }
    }

    pub(super) fn finish(&mut self, reason: &str) {
        if self.music_gallery_active {
            self.abort_music_gallery_for_transition("finish");
        }
        if self.finish_reason.is_none() {
            self.finish_reason = Some(reason.to_string());
        }
        self.write_legacy_sosf_if_needed();
        self.write_unread_ini();
    }

    pub(super) fn is_finished(&self) -> bool {
        self.finish_reason.is_some()
    }

    pub(super) fn set_error(&mut self, code: &str, message: impl Into<String>) {
        let message = message.into();
        self.error = Some(message.clone());
        self.runtime.last_error = Some(message.clone());
        self.runtime.vm.diagnostics.push(Diagnostic::new(
            "error",
            code,
            message.clone(),
            Some(self.runtime.vm.pc),
        ));
        let mut data = Map::new();
        data.insert("code".into(), json!(code));
        data.insert("message".into(), json!(message));
        self.runtime.vm.emit("error", data);
        self.log(format!("error: {message}"));
        self.finish("error");
    }

    pub(super) fn emit_app_diagnostic(&mut self, code: &str, message: impl Into<String>, level: &str) {
        let message = message.into();
        self.runtime
            .vm
            .add_diagnostic(code, message.clone(), level, Map::new());
        let prefix = if level == "warning" {
            "warning"
        } else {
            "info"
        };
        self.log(format!("{prefix}: {message}"));
    }

    pub fn setup_display(&mut self) {
        if self.display_ready {
            return;
        }
        let (game_w, game_h) = self.game_resolution();
        let (width, height) = self.window_size;
        if let Err(exc) = self.sdl.init() {
            let _ = self.setup_display_error(exc.to_string());
            return;
        }
        let mut flags = SDL_WINDOW_RESIZABLE;
        if self.options.fullscreen {
            flags |= SDL_WINDOW_FULLSCREEN;
        }
        if let Err(exc) = self
            .sdl
            .create_window(&self.options.title, width, height, flags)
        {
            let _ = self.setup_display_error(exc.to_string());
            return;
        }
        if let Err(exc) = self.sdl.create_renderer() {
            let _ = self.setup_display_error(exc.to_string());
            return;
        }
        if let Err(exc) = self.sdl.create_streaming_texture(game_w, game_h) {
            let _ = self.setup_display_error(exc.to_string());
            return;
        }
        if self.options.fullscreen {
            self.set_full_screen(true);
        }
        let surface = self.sdl.get_surface_size();
        if surface.0 > 0 && surface.1 > 0 {
            self.output_size = surface;
        }
        self.display_ready = true;
        let backend = self.sdl.library_path();
        self.log(format!(
            "display ready: {game_w}x{game_h} frame, {}x{} output, backend={backend}",
            self.output_size.0, self.output_size.1
        ));
        self.setup_audio();
        self.setup_font();
    }

    pub(super) fn toggle_full_screen(&mut self) {
        let enabled = !self.sdl.is_fullscreen();
        self.set_full_screen(enabled);
    }

    /// Switch the display mode. If that fails the game stays as it is and the
    /// player is told.
    fn set_full_screen(&mut self, enabled: bool) {
        let refused = match self.sdl.set_fullscreen(enabled) {
            Ok(now) if now == enabled => return,
            Ok(_) => "the display mode did not change".to_string(),
            Err(exc) => exc.to_string(),
        };
        let mut details = Map::new();
        details.insert("component".into(), json!("window"));
        details.insert("error".into(), json!(refused));
        self.show_message(
            MessageId::Fullscreen,
            MessageId::Fullscreen.text().into(),
            AfterMessage::Stay,
            details,
        );
    }

    fn setup_display_error(&mut self, message: String) -> Result<(), String> {
        self.fail_with_system_box(MessageId::Startup, "app.display_error", &message);
        Err("display failed".into())
    }

    fn setup_font(&mut self) {
        if !self.options.font {
            self.emit_app_diagnostic(
                "app.font_disabled",
                "TrueType font rendering disabled; using the 5x7 fallback font",
                "info",
            );
            return;
        }
        if let Some(renderer) = self.injected_text_renderer.take() {
            self.log(format!(
                "font ready: injected renderer={}",
                renderer.font_path
            ));
            self.text_renderer = Some(renderer);
            return;
        }
        if self.text_renderer.is_some() {
            self.log("font ready: already configured");
            return;
        }
        if let Some(renderer) = self.load_font_renderer() {
            self.text_renderer = Some(renderer);
        } else {
            self.runtime.vm.add_diagnostic(
                "app.font_fallback",
                "TrueType font unavailable; using the 5x7 bitmap fallback font",
                "info",
                Map::new(),
            );
            self.log("font unavailable; using 5x7 fallback font");
        }
    }

    pub fn close(&mut self) {
        self.write_legacy_sosf_if_needed();
        if self.backend_closed {
            return;
        }
        self.backend_closed = true;
        self.write_unread_ini();
        if self.config_enabled && (self.config_dirty || self.config_explicit || self.config_loaded)
        {
            self.persist_config();
        }
        self.persist_legacy_env_if_loaded();
        if let Some(mut player) = self.audio_player.take() {
            player.close();
            if let Some(error) = player.backend.as_ref().and_then(|b| b.error()) {
                if !error.is_empty() {
                    self.log(format!("audio shutdown failed: {error}"));
                }
            }
        }
        if let Some(mut renderer) = self.text_renderer.take() {
            let _ = &mut renderer;
        }
        self.sdl.close();
        self.display_ready = false;
    }

    pub(super) fn window_to_game(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        let (frame_w, frame_h) = self.last_frame_size;
        let rect = match self.last_present_rect {
            Some(rect) => rect,
            None => letterbox_rect(frame_w, frame_h, self.output_size.0, self.output_size.1),
        };
        let (dx, dy, dw, dh) = rect;
        if dw <= 0 || dh <= 0 {
            return None;
        }
        let (dx_f, dy_f, dw_f, dh_f) = (dx as f32, dy as f32, dw as f32, dh as f32);
        if !(x >= dx_f && x <= dx_f + dw_f && y >= dy_f && y <= dy_f + dh_f) {
            return None;
        }
        Some((
            (x - dx_f) * frame_w as f32 / dw_f,
            (y - dy_f) * frame_h as f32 / dh_f,
        ))
    }

    /// Create the configured font renderer, reporting what happened.
    pub(super) fn load_font_renderer(&mut self) -> Option<TextRenderer> {
        let game_root = self.runtime.game().root.clone();
        let mut diagnostics = Vec::new();
        let renderer = create_text_renderer(
            Some(&game_root),
            self.options.font_path.as_deref(),
            self.options.font_size,
            &mut diagnostics,
        );
        for diagnostic in diagnostics {
            self.runtime.vm.diagnostics.push(diagnostic.clone());
            self.log(format!("font {}: {}", diagnostic.level, diagnostic.message));
        }
        if let Some(renderer) = &renderer {
            self.log(format!(
                "font ready: {} ({}, {}px base)",
                renderer.font_path, renderer.family_name, renderer.pixel_size
            ));
        }
        renderer
    }

    /// The pointer position of a mouse event in frame coordinates.
    pub(super) fn event_point(&self, event: &InputEvent) -> Option<(f32, f32)> {
        self.window_to_game(event.x.unwrap_or(0.0), event.y.unwrap_or(0.0))
    }

    pub(super) fn hit_test(regions: &[MenuHitRegion], x: f32, y: f32) -> Option<i32> {
        for region in regions {
            let rect = region.rect;
            if rect.contains_point(x, y) {
                return Some(region.index);
            }
        }
        None
    }
}
