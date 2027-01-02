use super::*;

impl InteractiveApp {
    pub(super) fn setup_audio(&mut self) {
        if !self.options.audio {
            if let Some(mut player) = self.audio_player.take() {
                player.close();
            }
            self.emit_app_diagnostic(
                "app.audio_disabled",
                "audio disabled by --no-audio; runtime audio events are recorded but not played",
                "info",
            );
            return;
        }
        let backend: Box<dyn AudioBackend> = match self.injected_audio_backend.take() {
            Some(backend) => backend,
            None => Box::new(SDL3AudioBackend::new(self.sdl.clone())),
        };
        let mut player = match AudioPlayer::new(
            Some(backend),
            self.options.audio_sample_rate,
            DEFAULT_CHANNELS,
            self.options.volume,
        ) {
            Ok(player) => player,
            Err(exc) => {
                self.emit_app_diagnostic(
                    "app.audio_backend_unavailable",
                    format!("audio output unavailable ({exc}); continuing with silent playback"),
                    "warning",
                );
                return;
            }
        };
        let audio_settings = self.runtime.audio_settings.clone();
        player.set_audio_settings(audio_settings.clone());
        player.set_duck_mode(self.runtime.vm.audio_layout().ducking_mode);
        if audio_settings.from_settings {
            let raw = format!(
                "bgm={:?} se={:?} voice={:?}",
                audio_settings.bgm_volume, audio_settings.se_volume, audio_settings.voice_volume
            );
            self.runtime.vm.add_diagnostic(
                "audio.settings_volumes",
                format!(
                    "using sound tree volumes ({raw}); converted with the stored value-to-decibel formula; the native mixer sums independent channels (no DSP or crossfade)"
                ),
                "info",
                Map::new(),
            );
            self.log(format!(
                "sound tree master volumes: {raw} (value-to-dB conversion; independent channels)"
            ));
        }
        let opened = player.open();
        let backend_name = player
            .backend
            .as_ref()
            .map(|b| b.name().to_string())
            .unwrap_or_else(|| "none".into());
        let player_diags = std::mem::take(&mut player.diagnostics);
        self.forward_audio_diagnostics(player_diags);
        let rate = player.sample_rate;
        let channels = player.channels;
        let volume = player.master_volume;
        self.audio_player = Some(player);
        self.audio_event_cursor = 0;
        if opened {
            self.log(format!(
                "audio ready: backend={backend_name} rate={rate} channels={channels} volume={volume:.2}"
            ));
            self.runtime.vm.add_diagnostic(
                "app.audio_ready",
                format!(
                    "audio playback ready via {backend_name} ({rate} Hz, {channels} ch, volume {volume:.2})"
                ),
                "info",
                Map::new(),
            );
        } else {
            self.log("audio unavailable; continuing with silent fallback");
        }
        // The title screen may have opened before there was audio output.
        if self.title_menu_active && !self.gallery_active && !self.music_gallery_active {
            self.enter_screen_music(MusicScreenKind::Title);
        }
    }

    pub(super) fn forward_audio_diagnostics(&mut self, diagnostics: Vec<Diagnostic>) {
        for diagnostic in diagnostics {
            match self.repeated_audio_problem(&diagnostic) {
                Some(true) => continue,
                // The first report is logged by the helper.
                Some(false) => {
                    self.runtime.vm.diagnostics.push(diagnostic);
                    continue;
                }
                None => {}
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

    pub(super) fn drain_audio_diagnostics(&mut self) {
        let diagnostics = match self.audio_player.as_mut() {
            Some(player) => std::mem::take(&mut player.diagnostics),
            None => return,
        };
        self.forward_audio_diagnostics(diagnostics);
    }

    pub(super) fn process_audio_events(&mut self) {
        self.runtime.sync_last_voice_event();
        if self.audio_player.is_none() {
            return;
        }
        let len = self.runtime.vm.events.len();
        if self.audio_event_cursor > len {
            self.audio_event_cursor = 0;
        }
        let pending: Vec<crate::vm::Event> =
            self.runtime.vm.events[self.audio_event_cursor..len].to_vec();
        let game = &self.runtime.vm.game;
        if let Some(player) = self.audio_player.as_mut() {
            for event in &pending {
                if event.kind == "audio" || event.kind == "voice" {
                    player.handle_event(event, Some(game));
                }
            }
        }
        self.audio_event_cursor = len;
        self.drain_audio_diagnostics();
        self.sync_audio_playback_state();
    }

    /// Consume new runtime audio events and pump the output stream at
    /// monotonic time `now_seconds`, filling the bounded lookahead queue.
    pub fn update_audio_paced(&mut self, now_seconds: f64) -> Vec<u8> {
        if self.audio_player.is_none() {
            return Vec::new();
        }
        self.process_audio_events();
        let pcm = match self.audio_player.as_mut() {
            Some(player) => player.pump_audio(now_seconds),
            None => Vec::new(),
        };
        self.drain_audio_diagnostics();
        self.sync_audio_playback_state();
        pcm
    }

    /// Consume new runtime audio events and push mixed PCM to the backend.
    /// `Some(frames)` keeps deterministic fixed-frame behavior for tests and
    /// tooling; `None` uses monotonic real-time pacing/lookahead.
    pub fn update_audio(&mut self, frames: Option<usize>) -> Vec<u8> {
        if self.audio_player.is_none() {
            return Vec::new();
        }
        match frames {
            Some(frames) => {
                self.process_audio_events();
                let pcm = match self.audio_player.as_mut() {
                    Some(player) => player.update(Some(frames)),
                    None => Vec::new(),
                };
                self.drain_audio_diagnostics();
                self.sync_audio_playback_state();
                pcm
            }
            None => {
                let now = self.now();
                self.update_audio_paced(now)
            }
        }
    }

    /// Re-establish music and looping sounds from a loaded snapshot after the
    /// load-after cleanup cleared transient audio context.
    pub(super) fn reestablish_loaded_looping_audio(&mut self, state: crate::vm::AudioState) {
        let mut emit_events: Vec<(String, Map<String, Value>)> = Vec::new();
        if let Some(Value::Object(map)) = state.bgm.clone() {
            let mut data = map;
            data.remove("volume");
            data.insert("command".into(), json!("bgm"));
            data.insert("action".into(), json!("play"));
            emit_events.push(("audio".into(), data));
        }
        for (slot, value) in &state.se_first_bank {
            if let Value::Object(map) = value {
                let mut data = map.clone();
                data.insert("command".into(), json!("se"));
                data.insert("action".into(), json!("play"));
                data.insert("bank".into(), json!("first"));
                data.insert("slot".into(), json!(slot));
                emit_events.push(("audio".into(), data));
            }
        }
        for (slot, value) in &state.se_second_bank {
            if let Value::Object(map) = value {
                let mut data = map.clone();
                data.insert("command".into(), json!("se"));
                data.insert("action".into(), json!("play"));
                data.insert("bank".into(), json!("second"));
                data.insert("slot".into(), json!(slot));
                emit_events.push(("audio".into(), data));
            }
        }
        let mut restored = state;
        restored.se_third_bank.clear();
        restored.voice_bank.clear();
        restored.voice = None;
        restored.script_voices.clear();
        self.runtime.vm.audio_state = restored;
        for (kind, data) in emit_events {
            self.runtime.vm.emit(&kind, data);
        }
        self.apply_current_music();
    }

    /// A load has succeeded: the old sounds stop, and what follows starts its
    /// own. A failed load never gets here.
    pub(super) fn stop_audio_for_load(&mut self) {
        if let Some(player) = self.audio_player.as_mut() {
            player.stop_all_tracked_sounds();
            player.clear_last_voice_replay();
        }
        self.music_scene_bgm = None;
        self.screen_music_playing = false;
        self.runtime.last_voice_event = None;
    }

    /// Nothing was stopped, so only the record of what sounds is put back.
    pub(super) fn keep_audio_after_failed_load(&mut self, before: crate::vm::AudioState) {
        self.runtime.vm.audio_state = before;
        self.audio_event_cursor = self.runtime.vm.events.len();
    }

    pub(super) fn stop_audio_and_reset_runtime_audio(&mut self) {
        if let Some(player) = self.audio_player.as_mut() {
            player.stop_all_tracked_sounds();
            player.clear_last_voice_replay();
        }
        self.runtime.vm.audio_state = Default::default();
        self.music_scene_bgm = None;
        self.screen_music_playing = false;
        self.runtime.last_voice_event = None;
        self.audio_event_cursor = self.runtime.vm.events.len();
    }
}
