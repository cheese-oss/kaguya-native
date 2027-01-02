use super::*;

impl InteractiveApp {
    pub(super) fn sync_mode_flags_to_runtime(&mut self) {
        self.runtime.set_auto_mode_flag(self.auto_mode);
        self.runtime.set_skip_mode_flag(self.skip_mode);
    }

    pub(super) fn sync_mode_flags_to_app(&mut self) {
        self.auto_mode = self.runtime.auto_mode_flag();
        self.skip_mode = self.runtime.skip_mode_flag();
    }

    pub(super) fn enable_skip_side_effects(&mut self) {
        let legacy_flag = self.runtime.skip_stop_sounds_enabled();
        let option_bit4 = (self.runtime.options_bitmask
            & crate::audio::OPTION_STOP_VOICE_ON_ADVANCE)
            != 0;
        if !legacy_flag && !option_bit4 {
            return;
        }
        let applied = if legacy_flag {
            self.runtime.apply_skip_stop_sounds()
        } else {
            false
        };
        if option_bit4 {
            let had = self
                .runtime
                .vm
                .stop_voice_bank_command("skip_mode_option_bit4");
            if had {
                self.runtime.vm.add_diagnostic(
                    "app.skip_stop_voice_option",
                    "skip-mode enabled with options bit 4; stopped the voice bank (BGM/SE preserved)",
                    "info",
                    Map::new(),
                );
            }
        }
        self.process_audio_events();
        let stopped = self
            .audio_player
            .as_mut()
            .map(|player| player.stop_voice_bank())
            .unwrap_or_default();
        if applied {
            self.runtime.vm.add_diagnostic(
                "app.skip_stop_sounds",
                format!(
                    "skip-mode enabled with the stop-sounds option set; stopped {} voice-bank channel(s): {:?} (BGM/SE preserved)",
                    stopped.len(),
                    stopped
                ),
                "info",
                Map::new(),
            );
            self.log(format!(
                "skip-mode stopped {} voice-bank channel(s)",
                stopped.len()
            ));
        }
    }

    pub(super) fn current_text_signature_from_runtime(&self) -> Option<String> {
        let text = self.runtime.vm.current_text.as_ref()?;
        let speaker = text.get("speaker").and_then(Value::as_str).unwrap_or("");
        let body = text.get("text").and_then(Value::as_str)?;
        if body.is_empty() && speaker.is_empty() {
            return None;
        }
        let command = self.runtime.vm.current_command.unwrap_or(-1);
        Some(format!("{command}|{speaker}|{body}"))
    }

    pub(super) fn current_line_voice_names(&self) -> Vec<String> {
        let source = self
            .runtime
            .vm
            .current_text
            .as_ref()
            .or(self.runtime.vm.current_menu.as_ref());
        source
            .and_then(|value| value.get("voices"))
            .and_then(Value::as_array)
            .map(|items| {
                items
                    .iter()
                    .filter_map(Value::as_str)
                    .map(|s| s.to_string())
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(super) fn sync_audio_playback_state(&mut self) {
        let Some(player) = self.audio_player.as_ref() else {
            return;
        };
        self.runtime.audio_driven = true;
        let playing = player.voice_bank_playing();
        self.runtime.voice_playing = playing;
        if self.runtime.audio_settings.character_group_present() {
            self.runtime
                .vm
                .refresh_ducking_for_voice_playing(playing);
        }
    }

    /// Read-state key of the current row if it has two versions, so that
    /// either version counts for both.
    pub(super) fn current_two_version_row_key(&self) -> Option<String> {
        let command = usize::try_from(self.runtime.vm.current_command?).ok()?;
        let row = self.runtime.vm.game.messages.commands.get(command)?;
        (row.params.len() > 1).then(|| format!("row|{command}"))
    }

    /// Jump the running effect to its end while Ctrl is held or skip mode is
    /// on. Returns whether it jumped now.
    pub(super) fn fast_forward_effect(&mut self) -> bool {
        (self.input.held(6) || self.runtime.skip_mode_flag()) && self.runtime.vm.finish_effects()
    }

    fn auto_save_slot_capacity(&self) -> u32 {
        // 8 slots in newer titles (v5.8), 6 in older titles.
        if self.save_load_uses_v58() {
            8
        } else {
            6
        }
    }

    /// Initialize the auto-save ring index from the newest valid existing
    /// auto-save by stored timestamp, or -1 when none exists.
    pub(super) fn initialize_auto_save_ring(&mut self) {
        let capacity = self.auto_save_slot_capacity();
        let entries = if self.save_load_uses_v58() {
            self.save_store.list_slots_for_family_v58(SlotFamily::Auto)
        } else {
            self.save_store.list_slots_for_family_v57(SlotFamily::Auto)
        };
        let mut newest: Option<((i32, i32, i32, i32, i32), u32)> = None;
        for entry in entries {
            if !entry.exists || entry.slot == 0 || entry.slot > capacity {
                continue;
            }
            let Some(metadata) = entry.metadata.as_ref() else {
                continue;
            };
            let Some(timestamp) = crate::persistence::parse_stored_timestamp(&metadata.date) else {
                continue;
            };
            let replace = match newest {
                None => true,
                Some((best_ts, best_slot)) => {
                    timestamp > best_ts || (timestamp == best_ts && entry.slot < best_slot)
                }
            };
            if replace {
                newest = Some((timestamp, entry.slot));
            }
        }
        self.auto_save_ring_index = match newest {
            Some((_, slot)) => slot as i32 - 1,
            None => -1,
        };
        self.auto_save_ring_initialized = true;
    }

    /// Save once, when a choice menu has been displayed. Rotates through the
    /// auto-save slots as a ring.
    pub(super) fn autosave_choice_menu(&mut self) {
        if !std::mem::take(&mut self.pending_choice_autosave)
            || self.runtime.vm.variable(ScriptVariable::Replay).unwrap_or(0) != 0
        {
            return;
        }
        if !self.auto_save_ring_initialized {
            self.initialize_auto_save_ring();
        }
        let family = SlotFamily::Auto;
        let capacity = self.auto_save_slot_capacity() as i32;
        let next_index = (self.auto_save_ring_index + 1).rem_euclid(capacity);
        self.auto_save_ring_index = next_index;
        let slot = next_index as u32 + 1;
        let message = self.system_message.clone();
        let saved = self.save_slot_family_now(family, slot);
        self.system_message = message;
        self.runtime.vm.emit(
            "choice_auto_save",
            Map::from_iter([
                ("slot".to_string(), json!(slot)),
                ("saved".to_string(), json!(saved)),
            ]),
        );
    }

    /// Effect options: the program's own config wins over env.ini, which wins
    /// over the defaults.
    pub(super) fn apply_effect_settings(&mut self, env: Option<&LegacyEnvIni>) {
        let mut settings = EffectSettings::default();
        if let Some(env) = env {
            let effective = env.effective_settings();
            settings.speed = effective.effect_speed;
            settings.animations = effective.animations;
            settings.choice_animations = effective.choice_animations;
            settings.screen_effects = effective.screen_effects;
            settings.auto_save_choices = effective.auto_save_choices;
        }
        let config = &self.config;
        settings.speed = config.effect_speed.unwrap_or(settings.speed);
        settings.animations = config.animations.unwrap_or(settings.animations);
        settings.choice_animations = config
            .choice_animations
            .unwrap_or(settings.choice_animations);
        settings.screen_effects = config.screen_effects.unwrap_or(settings.screen_effects);
        settings.auto_save_choices = config
            .auto_save_choices
            .unwrap_or(settings.auto_save_choices);
        self.runtime.vm.scene.effect_settings = settings;
    }

    /// Text speed and auto wait, with the same precedence as the effect options.
    pub(super) fn apply_text_settings(&mut self, env: Option<&LegacyEnvIni>) {
        self.text_speed = self
            .config
            .text_speed
            .or(env.map(LegacyEnvIni::text_speed))
            .unwrap_or(crate::persistence::ENV_DEFAULT_TEXT_SPEED);
        self.auto_wait = self
            .config
            .auto_wait
            .or(env.map(LegacyEnvIni::auto_wait))
            .unwrap_or(crate::persistence::ENV_DEFAULT_AUTO_WAIT);
    }

    fn sync_config_from_current(&mut self) {
        self.config.audio = self.options.audio;
        self.config.volume = self.options.volume;
        self.config.bgm_volume = self.runtime.audio_settings.bgm_volume;
        self.config.se_volume = self.runtime.audio_settings.se_volume;
        self.config.voice_volume = self.runtime.audio_settings.voice_volume;
        self.config.options_bitmask = Some(self.runtime.options_bitmask);
        self.config.voice_repeat = Some(self.runtime.voice_repeat);
        self.config.font = self.options.font;
        self.config.font_path = self.options.font_path.clone();
        self.config.font_size = self.options.font_size;
        self.config.overlay = self.options.overlay;
        self.config.skip_delay_frames = self.skip_delay_frames.max(0);
        self.config.animation_fps = self.animation_fps;
        self.config.main_transparency = Some(self.runtime.ui_theme.main_transparency);
        self.config.second_transparency = Some(self.runtime.ui_theme.second_transparency);
        self.config.main_transparency_stored = self.runtime.ui_theme.main_transparency_stored;
        self.config.second_transparency_stored = self.runtime.ui_theme.second_transparency_stored;
        self.config.read_text = self.read_signatures.clone();
        self.config.read_order = self.read_command_ids_order.clone();
        self.config.read_messages = self.read_messages.clone();
        self.config.given_name = Some(self.player_profile.given_name.clone());
        self.config.family_name = Some(self.player_profile.family_name.clone());
        self.config.name_registration_skip = self.player_profile.name_registration_skip;
        if let Some(mode) = self.options.ui_label_overlay {
            self.config.ui_label_overlay = Some(mode.as_str().to_string());
        }
        if let Some(path) = self.options.ui_labels_path.clone() {
            self.config.ui_labels_file = Some(path);
        }
        self.config.original_save_export = self.save_store.original_save_export;
        self.config.original_save_delete = self.save_store.original_save_delete;
        let (pages, save_page, save_window, load_page, load_window) =
            self.older_export_state();
        self.config.save_load_v57_pages = pages;
        self.config.save_load_v57_save_page = save_page;
        self.config.save_load_v57_save_window = save_window;
        self.config.save_load_v57_load_page = load_page;
        self.config.save_load_v57_load_window = load_window;
    }

    pub(super) fn persist_legacy_env_if_loaded(&mut self) {
        let Some(env) = self.legacy_env.as_ref() else {
            return;
        };
        let result = self.save_store.write_legacy_env(env);
        match result {
            Ok(()) => self.log("env.ini written atomically (parsed file preserved)"),
            Err(exc) => {
                let message = format!("env.ini write skipped/failed: {exc}");
                self.log_diagnostic("app.legacy_env_write_failed", message, "warning");
            }
        }
    }

    pub(super) fn persist_config(&mut self) {
        if !self.config_enabled {
            return;
        }
        self.sync_config_from_current();
        let path = self.config_path.clone();
        match self.config.save(&path) {
            Ok(()) => {
                self.write_custom_profile_config_keys();
                self.config_dirty = false;
                self.config_loaded = true;
                self.log(format!("config saved: {}", path.display()));
            }
            Err(exc) => {
                let message = format!("config save failed: {exc}");
                self.log_diagnostic("app.config_save_failed", message, "warning");
            }
        }
    }

    pub(super) fn toggle_auto_mode(&mut self) {
        self.auto_mode = !self.auto_mode;
        self.runtime.set_auto_mode_flag(self.auto_mode);
        if !self.auto_mode_noted {
            self.auto_mode_noted = true;
            self.runtime.vm.add_diagnostic(
                "app.auto_mode_note",
                "auto mode waits for the auto and skip flags, a released Ctrl key and silent voices, then counts down the auto delay",
                "info",
                Map::new(),
            );
        }
        let message = format!(
            "auto-advance {}",
            if self.auto_mode {
                "enabled"
            } else {
                "disabled"
            }
        );
        self.runtime
            .vm
            .add_diagnostic("app.auto_mode", message.clone(), "info", Map::new());
        self.log(message);
        self.persist_config();
    }

    pub(super) fn toggle_skip_mode(&mut self) {
        self.skip_mode = !self.skip_mode;
        self.runtime.set_skip_mode_flag(self.skip_mode);
        self.skip_wait_counter = self.skip_delay_frames;
        if self.skip_mode {
            self.enable_skip_side_effects();
        }
        let ctrl_held = self.input.held(6);
        let fast_forwarding = self.runtime.is_fast_forwarding(ctrl_held);
        self.runtime.update_fast_forwarding(fast_forwarding);
        self.process_audio_events();
        if !self.skip_mode_noted {
            self.skip_mode_noted = true;
            self.runtime.vm.add_diagnostic(
                "app.skip_mode_note",
                "skip mode sets the skip flag, records skipped waits and stops voices when that option is set",
                "info",
                Map::new(),
            );
        }
        let message = format!(
            "skip-read {}",
            if self.skip_mode {
                "enabled"
            } else {
                "disabled"
            }
        );
        self.runtime
            .vm
            .add_diagnostic("app.skip_mode", message.clone(), "info", Map::new());
        self.log(message);
        self.persist_config();
    }

    pub(super) fn reload_font_renderer(&mut self) {
        if !self.options.font {
            self.text_renderer = None;
            return;
        }
        self.text_renderer = self.load_font_renderer();
        if self.text_renderer.is_none() {
            self.runtime.vm.add_diagnostic(
                "app.font_fallback",
                "TrueType font unavailable; using the 5x7 bitmap fallback font",
                "info",
                Map::new(),
            );
        }
    }

    pub(super) fn set_audio_enabled(&mut self, enabled: bool) {
        // Switching on what is on would restart every sound.
        let was_off = self.audio_player.is_none();
        self.options.audio = enabled;
        if was_off || !enabled {
            self.setup_audio();
        }
        if was_off && enabled {
            // Restore what should sound now instead of replaying the log.
            self.audio_event_cursor = self.runtime.vm.events.len();
            self.reestablish_loaded_looping_audio(self.runtime.vm.audio_state.clone());
        }
        self.persist_config();
    }

    pub(super) fn set_font_enabled(&mut self, enabled: bool) {
        self.options.font = enabled;
        if !enabled {
            self.text_renderer = None;
            self.runtime.vm.add_diagnostic(
                "app.font_disabled",
                "TrueType font rendering disabled in config menu; using the 5x7 fallback font",
                "info",
                Map::new(),
            );
            self.log("font disabled via config");
        } else {
            self.reload_font_renderer();
        }
        self.persist_config();
    }

    pub(super) fn set_category_volume(&mut self, category: &str, value: i32) {
        let value = value.clamp(0, 100);
        match category {
            "bgm" => self.runtime.audio_settings.bgm_volume = Some(value),
            "se" => self.runtime.audio_settings.se_volume = Some(value),
            "voice" => self.runtime.audio_settings.voice_volume = Some(value),
            _ => {}
        }
        self.runtime.audio_settings.from_settings = true;
        self.runtime
            .set_audio_settings(self.runtime.audio_settings.clone());
        if let Some(player) = self.audio_player.as_mut() {
            player.set_audio_settings(self.runtime.audio_settings.clone());
        }
        self.runtime.vm.add_diagnostic(
            "audio.settings_volumes",
            format!(
                "config override {category} volume set to {value}; converted with the decibel formula to a linear mixer amplitude"
            ),
            "info",
            Map::new(),
        );
        self.log(format!("config: {category} volume={value}"));
        self.persist_config();
    }

    pub(super) fn set_original_save_export_toggle(&mut self, enabled: bool) {
        self.save_store.original_save_export = enabled;
        self.options.original_save_export = enabled;
        self.config.original_save_export = enabled;
        self.invalidate_slot_entries_cache();
        let banner_available = self.original_banner_available;
        let persisted = self.config_enabled;
        let message = format!(
            "config: original save export={} (banner_available={banner_available}, persisted={persisted}); no original slot files scanned, written or deleted",
            if enabled { "ON" } else { "OFF" }
        );
        self.log(message.clone());
        self.runtime.vm.add_diagnostic(
            "app.original_save_export_toggled",
            message,
            "info",
            Map::from_iter([
                ("enabled".to_string(), json!(enabled)),
                ("banner_available".to_string(), json!(banner_available)),
                ("persisted".to_string(), json!(persisted)),
            ]),
        );
        if persisted {
            self.persist_config();
        }
        self.runtime.vm.emit(
            "original_save_export_toggled",
            Map::from_iter([
                ("enabled".to_string(), json!(enabled)),
                ("banner_available".to_string(), json!(banner_available)),
                ("persisted".to_string(), json!(persisted)),
                ("banner_source".to_string(), json!(self.original_banner_source)),
            ]),
        );
        self.emit_save_load_event(
            "original_save_export_toggled",
            Map::from_iter([
                ("enabled".to_string(), json!(enabled)),
                ("persisted".to_string(), json!(persisted)),
            ]),
        );
    }

    /// The "save message history" setting.
    pub(super) fn saves_history(&self) -> bool {
        self.env_settings
            .as_ref()
            .map(|settings| settings.save_history)
            .unwrap_or(true)
    }

    pub(super) fn app_saved_state_json(&self) -> Value {
        let backlog: Vec<Value> = if self.saves_history() {
            self.backlog.iter().map(BacklogEntry::to_json).collect()
        } else {
            Vec::new()
        };
        let selection = self.selection_screen.as_ref().map(|screen| {
            json!({
                "active": true,
                "preview": screen.preview,
                "view": match screen.view {
                    crate::selection::SelectionView::Main => json!({"kind": "main"}),
                    crate::selection::SelectionView::Branch { page } => {
                        json!({"kind": "branch", "page": page})
                    }
                },
                "call_position": self.runtime.vm.current_position,
                "call_pc": self.runtime.vm.pc,
                "result_variable_index": screen.roles.result,
                "skip_option": self.runtime.selection_continue_skip_option() != 0,
                "skip_before_entry": self.runtime.selection_menu.saved_skip_flags,
                "selection_entered": self.runtime.selection_menu.entered,
            })
        });
        let map = self.map_screen.as_ref().map(|screen| {
            json!({
                "active": true,
                "view": if screen.is_characters_mode() {
                    json!({"kind": "characters", "character": screen.selected_character})
                } else {
                    match screen.view {
                        crate::map_screen::MapView::Map => json!({"kind": "map"}),
                        crate::map_screen::MapView::Location(location) => {
                            json!({"kind": "location", "location": location})
                        }
                    }
                },
                "call_position": self.runtime.vm.current_position,
                "call_pc": self.runtime.vm.pc,
                "result_variable_index": screen.result_var,
                "kind_locations": screen.kind_locations,
                "selected_character": screen.selected_character,
                "skip_option": self.runtime.selection_continue_skip_option() != 0,
                "skip_before_entry": self.runtime.skip_mode_flag(),
            })
        });
        let read_command_ids = self.current_read_command_ids();
        json!({
            "backlog": backlog,
            "auto_mode": self.auto_mode,
            "skip_mode": self.skip_mode,
            "save_load_tab": self.save_load_tab.as_str(),
            "save_load_page": self.save_load_page.page(),
            "read_signatures": self.read_signatures.iter().cloned().collect::<Vec<_>>(),
            "read_command_ids": read_command_ids,
            "selection": selection,
            "map": map,
        })
    }
}
