use super::messages::AfterMessage;
use super::*;

/// Reject option values that no app can run with.
fn validate_play_options(options: &PlayOptions) -> Result<(), String> {
    if let Some(max_frames) = options.max_frames {
        if max_frames == 0 {
            return Err("max_frames must be positive".into());
        }
    }
    if !options.fps.is_finite() || options.fps <= 0.0 {
        return Err("fps must be positive".into());
    }
    if options.max_steps_per_tick == 0 {
        return Err("max_steps_per_tick must be positive".into());
    }
    if !(0.0..=1.0).contains(&options.volume) {
        return Err("volume must be between 0.0 and 1.0".into());
    }
    if options.font_size <= 0 {
        return Err("font_size must be positive".into());
    }
    if options.audio_sample_rate == 0 {
        return Err("audio_sample_rate must be positive".into());
    }
    if !(options.animation_fps > 0.0) || !options.animation_fps.is_finite() {
        return Err("animation_fps must be positive".into());
    }
    Ok(())
}

fn backlog_visual_repeat(id: u8) -> HeldRepeat {
    HeldRepeat::with_intervals(
        id,
        BACKLOG_VISUAL_REPEAT_INITIAL_DELAY_FRAMES,
        BACKLOG_VISUAL_REPEAT_INTERVAL_FRAMES,
    )
}

impl InteractiveApp {
    pub fn new(
        mut runtime: HeadlessRuntime,
        sdl: Sdl,
        options: PlayOptions,
    ) -> Result<Self, String> {
        validate_play_options(&options)?;
        let (game_w, game_h) = runtime.game().params.screen_size();
        let window_size = options
            .window_size
            .map(|(w, h)| (w.max(1), h.max(1)))
            .unwrap_or((game_w, game_h));
        let game_root = runtime.game().root.clone();
        let mut save_store = SaveStore::new(
            &game_root,
            options.save_dir.as_deref().map(std::path::Path::new),
        );
        if let Some(banner) = options.original_save_banner {
            let source = options
                .original_save_banner_source
                .as_deref()
                .unwrap_or("configured");
            save_store.set_original_save_banner_with_source(banner, source);
        }
        save_store.original_save_export = options.original_save_export;
        save_store.original_save_delete = options.original_save_delete;
        let config_path = options
            .config_path
            .as_deref()
            .map(PathBuf::from)
            .unwrap_or_else(|| save_store.config_path());
        let config_enabled = options.config_enabled;
        let config_explicit = options.save_dir.is_some() || options.config_path.is_some();
        let auto_mode = options.auto_mode;
        let skip_mode = options.skip_mode;
        let auto_delay_frames = options.auto_delay_frames;
        let skip_delay_frames = options.skip_delay_frames.max(0);
        let animation_fps = options.animation_fps;
        runtime.animation_fps = animation_fps;
        runtime.set_options_bitmask(options.options_bitmask);
        runtime.set_voice_repeat(options.voice_repeat);
        let waiting_text = runtime.vm.current_menu.is_none()
            && runtime.vm.current_text.is_some()
            && !runtime.ended;
        let menu_waiting = runtime.vm.current_menu.is_some();
        let mut selection_pack = options.selection_pack.clone().map(Box::new);
        if selection_pack.is_none() {
            if let Some(path) = options.selection_pack_path.as_deref() {
                selection_pack = Some(Box::new(
                    crate::selection::load_selection_pack_file(path).map_err(|e| e.to_string())?,
                ));
            }
        }
        let mut title_pack = options.title_pack.clone();
        if title_pack.is_none() {
            if let Some(path) = options.title_pack_path.as_deref() {
                title_pack =
                    Some(crate::title::load_title_pack_file(path).map_err(|e| e.to_string())?);
            }
        }
        let title_pack_path = options.title_pack_path.clone();
        let mut ui_pack = options.ui_pack.clone();
        if ui_pack.is_none() {
            if let Some(path) = options.ui_pack_path.as_deref() {
                ui_pack = Some(UiPack::load_file(path).map_err(|e| e.to_string())?);
            }
        }
        let ui_pack_path = options.ui_pack_path.clone();
        let player_profile = PlayerProfile::from_params(&runtime.game().params);
        let mut app = Box::new(Self {
            runtime,
            sdl,
            options: Box::new(options),
            clock: Box::new({
                let start = Instant::now();
                move || start.elapsed().as_secs_f64()
            }),
            sleep_fn: Box::new(|seconds| {
                if seconds > 0.0 {
                    std::thread::sleep(Duration::from_secs_f64(seconds));
                }
            }),
            log_to_stderr: false,
            logs: Vec::new(),
            frames: 0,
            present_frames: 0,
            elapsed: 0.0,
            resize_count: 0,
            finish_reason: None,
            quit_requested: false,
            error: None,
            pause_active: false,
            pause_selected_index: 0,
            pause_options: vec!["Resume".into(), "Quit".into()],
            waiting_text,
            menu_waiting,
            window_size,
            output_size: window_size,
            last_frame: None,
            covered_frame: None,
            last_frame_size: (game_w, game_h),
            last_present_rect: None,
            last_menu_hits: Vec::new(),
            last_pause_hits: Vec::new(),
            last_render_diagnostics: Vec::new(),
            audio_player: None,
            text_renderer: None,
            save_store,
            slot_entries_cache: RefCell::new(None),
            slot_entries_cache_v58: RefCell::new(BTreeMap::new()),
            slot_entries_scan_count: Cell::new(0),
            config_path,
            config_enabled,
            config_explicit,
            config_loaded: false,
            config_dirty: false,
            config: GameConfig::default(),
            legacy_env: None,
            env_settings: None,
            system_active: false,
            system_page: SystemPage::Main,
            system_selected_index: 0,
            system_scroll: 0,
            system_message: None,
            pending_slot: None,
            pending_family: SlotFamily::Normal,
            pending_save: None,
            pending_save_key: None,
            pending_original_overwrite_once: false,
            wall_clock_epoch: None,
            original_banner_source: "unavailable".into(),
            original_banner_available: false,
            save_load_state: SaveLoadScreenState::new(SaveLoadMode::Save),
            save_load_tab: SaveLoadTab::Normal,
            save_load_page: ThreePageSelector::new(),
            save_load_error_prompt: None,
            ui_pack,
            ui_pack_path,
            save_load_screen: None,
            save_load_hover: None,
            save_load_pressed: None,
            older_paging: Default::default(),
            save_load_popup: None,
            page_list_held: None,
            remembered_pages: [0; 2],
            wheel: Default::default(),
            save_load_from_title: false,
            save_load_modal_flags: None,
            last_save_load_hits: Vec::new(),
            last_system_hits: Vec::new(),
            last_system_options: Vec::new(),
            backlog: Vec::new(),
            backlog_event_cursor: 0,
            backlog_voices: Vec::new(),
            backlog_visual_assets: None,
            backlog_visual_resolved: false,
            last_backlog_visual: None,
            backlog_visual_hover_voice: None,
            backlog_visual_pressed_voice: None,
            backlog_visual_hover_scroll_up: false,
            backlog_visual_hover_scroll_down: false,
            backlog_visual_pressed_scroll_up: false,
            backlog_visual_pressed_scroll_down: false,
            backlog_visual_dragging_cursor: false,
            backlog_visual_key_repeats: [backlog_visual_repeat(1), backlog_visual_repeat(2)],
            backlog_visual_button_repeats: [backlog_visual_repeat(101), backlog_visual_repeat(102)],
            current_text_signature: None,
            read_signatures: BTreeSet::new(),
            read_command_ids_order: Vec::new(),
            line_already_read: false,
            read_messages: BTreeSet::new(),
            pending_choice_autosave: false,
            pointer_position: None,
            picture_pressed: None,
            auto_save_ring_index: -1,
            auto_save_ring_initialized: false,
            auto_mode,
            skip_mode,
            auto_delay_frames,
            skip_delay_frames,
            auto_wait_counter: -1,
            text_speed: crate::persistence::ENV_DEFAULT_TEXT_SPEED,
            auto_wait: crate::persistence::ENV_DEFAULT_AUTO_WAIT,
            reveal_glyphs: None,
            reveal_idle: 0,
            skip_wait_counter: 0,
            animation_fps,
            message_window_erased: false,
            command_strip: CommandStripState::new(),
            command_strip_active: false,
            last_command_strip_hits: Vec::new(),
            last_command_strip_action: None,
            command_strip_visuals_noted: false,
            transparency_popup_active: false,
            transparency_saved_overlay: 0,
            transparency_popup_value: 0,
            transparency_popup_dragging: false,
            transparency_popup_grab_offset_x: 0,
            transparency_popup_one_shot_latch: false,
            last_transparency_hits: Vec::new(),
            likability_active: false,
            likability_selected: 0,
            likability_detail: false,
            likability_page: 0,
            last_likability_hits: Vec::new(),
            last_likability_text_regions: Vec::new(),
            likability_noted: false,
            likability_names_cache: RefCell::new(None),
            likability_names_cache_builds: Cell::new(0),
            likability_root_assets: None,
            likability_screen: None,
            likability_modal_flags: None,
            title_return_confirm_active: false,
            title_return_confirm_selected: 0,
            last_title_return_hits: Vec::new(),
            backlog_modal_from_game: false,
            backlog_composition: BacklogComposition::default(),
            system_repeats: [1u8, 2, 3, 4, 8, 9, 10]
                .into_iter()
                .map(|slot| {
                    if matches!(slot, 1 | 2 | 3 | 4 | 8) {
                        HeldRepeat::with_intervals(
                            slot,
                            crate::system::HELD_REPEAT_INITIAL_DELAY_FRAMES,
                            crate::system::HELD_REPEAT_INTERVAL_FRAMES,
                        )
                    } else {
                        HeldRepeat::save_load(slot)
                    }
                })
                .collect(),
            gallery_page: GalleryPageController::new(0, 1),
            map_selected_location: None,
            controller_screen_active: false,
            controller_screen_status: None,
            controller_screen_kind: None,
            controller_screen_info: None,
            controller_screen_message: None,
            controller_screen_selected: 0,
            controller_screen_options: vec!["Continue".into()],
            last_controller_hits: Vec::new(),
            gallery_screen: None,
            gallery_view: GalleryView::default(),
            gallery_active: false,
            gallery_from_title: false,
            gallery_modal_flags: None,
            gallery_replay_return: None,
            replay_transition: None,
            screen_music_playing: false,
            gallery_replay_flag: 0,
            gallery_unlocks_present_in_config: false,
            gallery_event_cursor: 0,
            gallery_gameplay_index: None,
            gallery_gameplay_diag_seen: BTreeSet::new(),
            last_gallery_hits: Vec::new(),
            music_screen: None,
            music_view: MusicView::new(),
            music_gallery_active: false,
            music_from_title: false,
            music_scene_bgm: None,
            selection_screen: None,
            selection_pack,
            selection_preview: false,
            last_selection_hits: Vec::new(),
            map_screen: None,
            page_popup: None,
            last_map_hits: Vec::new(),
            map_previous_frame: None,
            swallowed_keys: Default::default(),
            map_black_hold: false,
            title_pack,
            replay_variable: None,
            title_pack_path,
            ui_label_overlay: ResolvedUiLabelOverlay::default(),
            title_label_overlay: ResolvedUiLabelOverlay::default(),
            selection_label_overlay: ResolvedUiLabelOverlay::default(),
            overlay_state: Box::new(OverlayRuntimeState::default()),
            title_screen: None,
            name_dialog: None,
            player_profile,
            last_name_dialog_hits: Vec::new(),
            quick_load_cursor: None,
            quick_loading_enabled: false,
            last_quick_load_error: None,
            title_opening_transition_remaining: 0,
            title_closing_transition_remaining: 0,
            title_start_pending: None,
            quick_state: Box::new(QuickLoadState::default()),
            title_menu_active: false,
            title_menu_selected: 0,
            title_menu_options: Vec::new(),
            title_menu_message: None,
            message_box: None,
            selection_unshown: false,
            selection_unshown_choice: 0,
            reported_files: HashSet::new(),
            problem_cursor: 0,
            replay_starting: false,
            new_game_starting: false,
            title_failures: 0,
            controller_screen_debug: false,
            movie_noted: false,
            new_game_needs_reload: false,
            last_title_hits: Vec::new(),
            input: InputState::new(),
            music_mode_active: false,
            music_mode_selected: 0,
            music_mode_held_button: None,
            last_music_hits: Vec::new(),
            space_fallback_noted: false,
            backspace_fallback_noted: false,
            music_mode_noted: false,
            title_menu_noted: false,
            click_defaults_noted: false,
            system_menu_noted: false,
            auto_mode_noted: false,
            skip_mode_noted: false,
            injected_audio_backend: None,
            injected_text_renderer: None,
            audio_event_cursor: 0,
            display_ready: false,
            backend_closed: false,
            frame_step_budget_noted: false,
            pre_resize_output: None,
            resize_event_size: None,
            keys_down: HashSet::new(),
            close_backend: true,
        });
        app.command_strip_active = true;
        if app.config_enabled {
            match GameConfig::load_optional_with_warnings(&app.config_path) {
                Ok(Some((config, warnings))) => {
                    for warning in warnings {
                        app.log(format!("warning: {warning}"));
                        app.runtime.vm.add_diagnostic(
                            "app.config_original_save_warning",
                            warning,
                            "warning",
                            Map::new(),
                        );
                    }
                    app.apply_loaded_config(config);
                }
                Ok(None) => {}
                Err(exc) => {
                    app.log(format!("config load failed: {exc}"));
                    app.runtime.vm.add_diagnostic(
                        "app.config_load_failed",
                        format!("could not load native config: {exc}"),
                        "warning",
                        Map::new(),
                    );
                    let path = app.config_path.clone();
                    app.keep_unreadable_settings(&path, &exc.to_string());
                }
            }
        }
        let (banner_source, banner_available) = app.save_store.describe_original_banner_source();
        app.original_banner_source = banner_source;
        app.original_banner_available = banner_available;
        app.load_config_ui_pack();
        app.apply_pack_roles();
        app.configure_gallery_unlocks_from_config();
        app.process_gallery_events();
        app.resolve_ui_label_overlay();
        app.initialize_quick_save_state();
        if app.options.show_title_menu {
            app.open_title_menu();
        }
        if app.runtime.vm.current_menu.is_some() && app.runtime.menu_selected_index >= 0 {
            app.runtime.menu_selected_index = Self::clamp_index(
                app.runtime.menu_selected_index,
                app.current_menu_option_count(),
            );
        }
        app.load_custom_profile_config_keys();
        app.sync_profile_to_runtime();
        app.seed_legacy_save_helpers();
        app.seed_current_line_backlog();
        app.backlog_event_cursor = app.runtime.vm.events.len();
        app.note_startup_assumptions();
        app.sync_mode_flags_to_runtime();
        if app.waiting_text {
            app.start_text_line();
        }
        app.absorb_persistence_diagnostics();
        app.initialize_auto_save_ring();
        Ok(*app)
    }

    /// Load the UI pack the config names, unless the options supplied one.
    fn load_config_ui_pack(&mut self) {
        if self.ui_pack.is_none() {
            if let Some(path) = self.config.ui_pack.clone() {
                let resolved = self.resolve_config_relative(&path);
                match UiPack::load_file(&resolved) {
                    Ok(pack) => {
                        self.log(format!(
                            "UI pack loaded from config: {}",
                            resolved.display()
                        ));
                        self.ui_pack = Some(pack);
                        self.ui_pack_path = Some(resolved.to_string_lossy().into_owned());
                    }
                    Err(exc) => {
                        self.log(format!("config UI pack load failed: {exc}"));
                        self.runtime.vm.add_diagnostic(
                            "app.ui_pack_load_failed",
                            format!("could not load config ui_pack {path:?}: {exc}; continuing with discovery/fallback"),
                            "warning",
                            Map::new(),
                        );
                    }
                }
            }
        }
    }

    /// Settle which file supplies the title data and the selection data, and
    /// report each unknown root key of a file once.
    fn apply_pack_roles(&mut self) {
        self.report_unknown_pack_keys();
        let Some(ui) = self.ui_pack.as_ref() else {
            self.replay_variable = self
                .title_pack
                .as_ref()
                .and_then(|pack| pack.replay_variable)
                .or_else(|| {
                    self.selection_pack
                        .as_ref()
                        .and_then(|pack| pack.replay_variable)
                });
            return;
        };
        let mut invalid = Vec::new();
        if self.title_pack.is_none() {
            match ui.title_data.as_deref() {
                Some(Ok(pack)) => {
                    let mut pack = pack.clone();
                    pack.source_path = ui.source_path.clone();
                    // The UI pack's own warnings already cover these.
                    pack.warnings.retain(|warning| !ui.warnings.contains(warning));
                    self.title_pack = Some(pack);
                }
                Some(Err(error)) => invalid.push(("title", error.clone())),
                None => {}
            }
        }
        if self.selection_pack.is_none() {
            match ui.selection_data.as_deref() {
                Some(Ok(pack)) => {
                    let mut pack = pack.clone();
                    pack.source_path = ui.source_path.clone();
                    self.selection_pack = Some(Box::new(pack));
                }
                Some(Err(error)) => invalid.push(("selection", error.clone())),
                None => {}
            }
        }
        self.replay_variable = self
            .title_pack
            .as_ref()
            .and_then(|pack| pack.replay_variable)
            .or(ui.replay_variable)
            .or_else(|| {
                self.selection_pack
                    .as_ref()
                    .and_then(|pack| pack.replay_variable)
            });
        for (data, error) in invalid {
            self.runtime.vm.add_diagnostic(
                "app.ui_pack_section_invalid",
                format!("UI pack {data} data is invalid and is not used: {error}"),
                "warning",
                Map::new(),
            );
        }
    }

    fn report_unknown_pack_keys(&mut self) {
        type Source = Option<std::path::PathBuf>;
        let mut seen: Vec<(Source, String)> = Vec::new();
        let mut found: Vec<String> = Vec::new();
        let mut take =
            |source: &Source, keys: &[String], warnings: &mut Vec<String>| {
                for key in keys {
                    let warning = crate::pack_file::unknown_key_warning(key);
                    warnings.retain(|w| *w != warning);
                    let source = source
                        .as_ref()
                        .map(|path| std::fs::canonicalize(path).unwrap_or_else(|_| path.clone()));
                    if !seen.contains(&(source.clone(), key.clone())) {
                        seen.push((source, key.clone()));
                        found.push(warning);
                    }
                }
            };
        if let Some(pack) = self.ui_pack.as_mut() {
            take(&pack.source_path, &pack.unknown_root_keys, &mut pack.warnings);
        }
        if let Some(pack) = self.title_pack.as_mut() {
            take(&pack.source_path, &pack.unknown_root_keys, &mut pack.warnings);
        }
        if let Some(pack) = self.selection_pack.as_mut() {
            take(&pack.source_path, &pack.unknown_root_keys, &mut pack.warnings);
        }
        for warning in found {
            self.log(format!("warning: pack {warning}"));
            self.runtime
                .vm
                .add_diagnostic("pack.unknown_key", warning, "warning", Map::new());
        }
    }

    /// Keep startup or loaded text in the backlog if it is not captured yet.
    pub(super) fn seed_current_line_backlog(&mut self) {
        if let Some(text) = self.current_text_signature_from_runtime() {
            self.current_text_signature = Some(text.clone());
            if self.current_text_signature.is_some() && self.waiting_text {
                // Keep startup/load text in backlog if present but not yet captured.
                if self.backlog.is_empty() {
                    if let Some(value) = self.runtime.vm.current_text.clone() {
                        let speaker = value
                            .get("speaker")
                            .and_then(Value::as_str)
                            .map(|s| s.to_string())
                            .filter(|s| !s.is_empty());
                        let text_value = value
                            .get("text")
                            .and_then(Value::as_str)
                            .unwrap_or("")
                            .to_string();
                        if !text_value.is_empty() {
                            let voices: Vec<String> = value
                                .get("voices")
                                .and_then(Value::as_array)
                                .map(|items| {
                                    items
                                        .iter()
                                        .filter_map(Value::as_str)
                                        .map(|s| s.to_string())
                                        .collect()
                                })
                                .unwrap_or_default();
                            self.backlog.push(BacklogEntry {
                                tick: self.runtime.tick,
                                speaker,
                                text: text_value,
                                signature: text,
                            });
                            self.backlog_voices.push(voices);
                        }
                    }
                }
            }
        }
    }

    fn note_startup_assumptions(&mut self) {
        if self.auto_mode && !self.auto_mode_noted {
            self.auto_mode_noted = true;
            self.runtime.vm.add_diagnostic(
                "app.auto_mode_note",
                "auto-advance uses the fixed 60 Hz countdown",
                "info",
                Map::new(),
            );
        }
        if self.skip_mode && !self.skip_mode_noted {
            self.skip_mode_noted = true;
            self.runtime.vm.add_diagnostic(
                "app.skip_mode_note",
                "skip mode auto-advances only already-read text",
                "info",
                Map::new(),
            );
        }
        if !self.click_defaults_noted {
            self.click_defaults_noted = true;
            self.runtime.vm.add_diagnostic(
                "input.click_presets",
                "mouse click assignments use presets 0..5 with default preset 1 (right-click = ウィンドウ消去/window erase; save/load/skip/auto disabled unless a preset or --mouse-click changes them)",
                "info",
                Map::new(),
            );
        }
    }

    /// A path from the config: relative to the config file when that file
    /// exists, otherwise as written.
    fn resolve_config_relative(&self, path: &str) -> PathBuf {
        let p = PathBuf::from(path);
        let candidate = if p.is_absolute() {
            p
        } else {
            self.config_path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty())
                .map(|parent| parent.join(&p))
                .unwrap_or(p)
        };
        if candidate.is_file() {
            candidate
        } else {
            PathBuf::from(path)
        }
    }

    pub fn with_audio_backend(mut self, backend: Box<dyn AudioBackend>) -> Self {
        self.injected_audio_backend = Some(backend);
        self
    }

    pub fn with_text_renderer(mut self, renderer: TextRenderer) -> Self {
        self.injected_text_renderer = Some(renderer);
        self
    }

    pub fn with_driver<C, S>(mut self, clock: C, sleep: S) -> Self
    where
        C: FnMut() -> f64 + 'static,
        S: FnMut(f64) + 'static,
    {
        self.clock = Box::new(clock);
        self.sleep_fn = Box::new(sleep);
        self
    }

    pub fn with_log_to_stderr(mut self, enabled: bool) -> Self {
        self.log_to_stderr = enabled;
        self
    }

    pub fn with_close_backend(mut self, enabled: bool) -> Self {
        self.close_backend = enabled;
        self
    }

    fn explicit_config_field(&self, field: &str) -> bool {
        self.options
            .explicit_config_fields
            .iter()
            .any(|item| item == field)
    }

    fn apply_loaded_config(&mut self, config: GameConfig) {
        if !self.explicit_config_field("audio") {
            self.options.audio = config.audio;
        }
        if !self.explicit_config_field("volume") {
            self.options.volume = config.volume;
        }
        if !self.explicit_config_field("font") {
            self.options.font = config.font;
        }
        if !self.explicit_config_field("font_path") {
            self.options.font_path = config.font_path.clone();
        }
        if !self.explicit_config_field("font_size") {
            self.options.font_size = config.font_size;
        }
        if !self.explicit_config_field("overlay") {
            self.options.overlay = config.overlay;
        }
        if !self.explicit_config_field("skip_delay") {
            self.skip_delay_frames = config.skip_delay_frames.max(0);
        }
        if !self.explicit_config_field("animation_fps") {
            self.animation_fps = config.animation_fps;
            self.runtime.animation_fps = config.animation_fps;
        }
        if let Some(raw) = config.main_transparency_stored {
            self.runtime
                .ui_theme
                .set_message_window_raw_transparency(false, raw);
        } else if let Some(percent) = config.main_transparency {
            self.runtime.ui_theme.main_transparency = percent.clamp(0, 100);
            self.runtime.ui_theme.main_transparency_stored = None;
        }
        if let Some(raw) = config.second_transparency_stored {
            self.runtime
                .ui_theme
                .set_message_window_raw_transparency(true, raw);
        } else if let Some(percent) = config.second_transparency {
            self.runtime.ui_theme.second_transparency = percent.clamp(0, 100);
            self.runtime.ui_theme.second_transparency_stored = None;
        }
        if let Some(volume) = config.bgm_volume {
            self.runtime.audio_settings.bgm_volume = Some(volume);
            self.runtime.audio_settings.from_settings = true;
        }
        if let Some(volume) = config.se_volume {
            self.runtime.audio_settings.se_volume = Some(volume);
            self.runtime.audio_settings.from_settings = true;
        }
        if let Some(volume) = config.voice_volume {
            self.runtime.audio_settings.voice_volume = Some(volume);
            self.runtime.audio_settings.from_settings = true;
        }
        let options_explicit = self.explicit_config_field("options")
            || self.options.options_bitmask != crate::audio::DEFAULT_OPTIONS_BITMASK;
        if !options_explicit {
            if let Some(options_mask) = config.options_bitmask {
                self.options.options_bitmask = options_mask;
                self.runtime.set_options_bitmask(options_mask);
            }
        }
        let repeat_explicit =
            self.explicit_config_field("voice_repeat") || self.options.voice_repeat;
        if !repeat_explicit {
            if let Some(repeat) = config.voice_repeat {
                self.options.voice_repeat = repeat;
                self.runtime.set_voice_repeat(repeat);
            }
        }
        if let Some(name) = config.given_name.clone() {
            self.player_profile.given_name = name;
        }
        if let Some(name) = config.family_name.clone() {
            self.player_profile.family_name = name;
        }
        self.player_profile.name_registration_skip = config.name_registration_skip;
        self.sync_profile_to_runtime();
        self.read_signatures = config.read_text.clone();
        self.read_command_ids_order = config.read_order.clone();
        self.read_messages = config.read_messages.clone();
        if !self.explicit_config_field("original_save_export") {
            self.options.original_save_export = config.original_save_export;
            self.save_store.original_save_export = config.original_save_export;
        }
        if !self.explicit_config_field("original_save_delete") {
            self.options.original_save_delete = config.original_save_delete;
            self.save_store.original_save_delete = config.original_save_delete;
        }
        if self.save_store.original_save_banner.is_none() {
            if let Some(hex) = config.original_save_banner_hex.as_deref() {
                match crate::original_save::parse_original_banner_hex(hex) {
                    Ok(banner) => {
                        self.save_store
                            .set_original_save_banner_with_source(banner, "config");
                        let message = format!(
                            "loaded original build-D save banner from config original_save_banner_hex (32 bytes); source=config"
                        );
                        self.log_diagnostic("app.original_save_banner_configured", message, "info");
                    }
                    Err(exc) => {
                        self.runtime.vm.add_diagnostic(
                            "app.original_save_banner_config_invalid",
                            format!("config original_save_banner_hex ignored: {exc}"),
                            "warning",
                            Map::new(),
                        );
                    }
                }
            } else if let Some(path) = config.original_save_banner_file.as_deref() {
                let resolved = self.resolve_config_relative(path);
                match std::fs::read(&resolved) {
                    Ok(bytes) if bytes.len() == 32 => {
                        let mut banner = [0u8; 32];
                        banner.copy_from_slice(&bytes);
                        self.save_store
                            .set_original_save_banner_with_source(banner, "config");
                        let message = format!(
                            "loaded original build-D save banner from config original_save_banner_file {} (32 bytes); source=config",
                            resolved.display()
                        );
                        self.log_diagnostic("app.original_save_banner_configured", message, "info");
                    }
                    Ok(bytes) => {
                        self.runtime.vm.add_diagnostic(
                            "app.original_save_banner_config_invalid",
                            format!(
                                "config original_save_banner_file {} has {} byte(s), expected 32; ignored",
                                resolved.display(),
                                bytes.len()
                            ),
                            "warning",
                            Map::new(),
                        );
                    }
                    Err(exc) => {
                        self.runtime.vm.add_diagnostic(
                            "app.original_save_banner_config_invalid",
                            format!(
                                "config original_save_banner_file {} could not be read ({exc}); ignored",
                                resolved.display()
                            ),
                            "warning",
                            Map::new(),
                        );
                    }
                }
            }
        }
        self.runtime
            .set_audio_settings(self.runtime.audio_settings.clone());
        self.older_apply_config(&config);
        self.config = config;
        self.config_loaded = true;
        self.sync_mode_flags_to_runtime();
    }

    pub fn sync_profile_to_runtime(&mut self) {
        self.runtime.vm.set_player_names(
            Some(self.player_profile.given_name.clone()),
            Some(self.player_profile.family_name.clone()),
        );
    }
    fn resolve_ui_label_overlay(&mut self) {
        let sources = UiLabelRuntimeSources {
            cli_mode: self.options.ui_label_overlay,
            cli_labels_path: self.options.ui_labels_path.clone(),
            config_mode: self.config.ui_label_overlay.clone(),
            config_labels_path: self.config.ui_labels_file.clone(),
            pack_source_path: None,
        };
        // Each screen follows the file that supplies its data first.
        use crate::title::OverlayOwner;
        let mut diagnostics = Vec::new();
        let [title, selection, other] =
            [OverlayOwner::Title, OverlayOwner::Selection, OverlayOwner::Ui].map(|owner| {
                let mut found = Vec::new();
                let resolved = crate::title::resolve_ui_overlay_for(
                    owner,
                    self.title_pack.as_ref(),
                    self.ui_pack.as_ref(),
                    self.selection_pack.as_deref(),
                    &sources,
                    &mut found,
                );
                for diagnostic in found {
                    if !diagnostics.contains(&diagnostic) {
                        diagnostics.push(diagnostic);
                    }
                }
                resolved
            });
        self.runtime.vm.diagnostics.extend(diagnostics);
        self.title_label_overlay = title;
        self.selection_label_overlay = selection;
        self.ui_label_overlay = other;
        self.overlay_state
            .command_strip_overlay_cache
            .borrow_mut()
            .clear();
        self.overlay_state.opacity_popup_overlay_cache.clear();
        self.overlay_state.confirm_overlay_cache.clear();
        self.overlay_state.overlay_diag_keys.clear();
        self.overlay_state.command_strip_overlay_assets = None;
        self.overlay_state.command_strip_overlay_assets_resolved = false;
        self.overlay_state.opacity_popup_overlay_assets = OpacityPopupOverlayAssets::default();
        self.overlay_state.opacity_popup_overlay_assets_resolved = false;
        self.overlay_state.confirm_overlay_assets = ConfirmOverlayAssets::default();
        self.overlay_state.confirm_overlay_assets_resolved = false;
    }

    fn title_profile_config_keys(&self) -> crate::title::NameConfigKeys {
        self.title_pack
            .as_ref()
            .map(|pack| pack.name_dialog.config_keys.clone())
            .unwrap_or_default()
    }

    fn load_custom_profile_config_keys(&mut self) {
        if !self.config_enabled {
            return;
        }
        let keys = self.title_profile_config_keys();
        let defaults = crate::title::NameConfigKeys::default();
        if keys == defaults {
            return;
        }
        let Ok(text) = std::fs::read_to_string(&self.config_path) else {
            return;
        };
        let Ok(Value::Object(obj)) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        if let Some(name) = obj.get(&keys.given).and_then(Value::as_str) {
            self.player_profile.given_name = name.to_string();
        }
        if let Some(name) = obj.get(&keys.family).and_then(Value::as_str) {
            self.player_profile.family_name = name.to_string();
        }
        match obj.get(&keys.skip) {
            Some(Value::Bool(flag)) => self.player_profile.name_registration_skip = *flag,
            Some(Value::Number(n)) => {
                self.player_profile.name_registration_skip =
                    n.as_i64().map(|v| v != 0).unwrap_or(false);
            }
            _ => {}
        }
    }

    pub(super) fn write_custom_profile_config_keys(&mut self) {
        let keys = self.title_profile_config_keys();
        let defaults = crate::title::NameConfigKeys::default();
        if keys == defaults {
            return;
        }
        let Ok(text) = std::fs::read_to_string(&self.config_path) else {
            return;
        };
        let Ok(Value::Object(mut obj)) = serde_json::from_str::<Value>(&text) else {
            return;
        };
        let defaults_keys = [
            (
                "given_name",
                keys.given.as_str(),
                Value::String(self.player_profile.given_name.clone()),
            ),
            (
                "family_name",
                keys.family.as_str(),
                Value::String(self.player_profile.family_name.clone()),
            ),
            (
                "name_registration_skip",
                keys.skip.as_str(),
                Value::Bool(self.player_profile.name_registration_skip),
            ),
        ];
        for (default_key, custom_key, value) in defaults_keys {
            if custom_key != default_key {
                obj.remove(default_key);
                obj.insert(custom_key.to_string(), value);
            }
        }
        if let Ok(serialized) = serde_json::to_string_pretty(&Value::Object(obj)) {
            let _ = std::fs::write(&self.config_path, serialized);
        }
    }

    fn seed_legacy_save_helpers(&mut self) {
        let env = self.save_store.read_legacy_env();
        self.apply_effect_settings(env.as_ref().ok().and_then(Option::as_ref));
        self.apply_text_settings(env.as_ref().ok().and_then(Option::as_ref));
        match env {
            Ok(Some(env)) => {
                let settings = env.effective_settings();
                let params_first = self
                    .runtime
                    .vm
                    .game
                    .params
                    .given_name
                    .clone();
                let params_last = self
                    .runtime
                    .vm
                    .game
                    .params
                    .family_name
                    .clone();
                let profile_first_custom =
                    self.player_profile.given_name != params_first;
                let profile_last_custom = self.player_profile.family_name != params_last;
                let config_first_before = self.config.given_name.clone();
                let config_last_before = self.config.family_name.clone();
                let config_skip_before = self.config.name_registration_skip;
                let config_main_t = self.config.main_transparency;
                let config_main_s = self.config.main_transparency_stored;
                let config_second_t = self.config.second_transparency;
                let config_second_s = self.config.second_transparency_stored;
                let before = (
                    self.config.bgm_volume,
                    self.config.se_volume,
                    self.config.voice_volume,
                );

                // Apply env sound entries (including mute flags and named
                // character/effect entries) to the extracted params settings.
                crate::audio::apply_env_audio_settings(&mut self.runtime.audio_settings, &env);
                let changed = self.config.apply_legacy_env_defaults(&env);
                // Native config values win; config fields filled from env stay
                // identical to the env-applied defaults above.
                if let Some(value) = self.config.bgm_volume {
                    self.runtime.audio_settings.bgm_volume = Some(value);
                }
                if let Some(value) = self.config.se_volume {
                    self.runtime.audio_settings.se_volume = Some(value);
                }
                if let Some(value) = self.config.voice_volume {
                    self.runtime.audio_settings.voice_volume = Some(value);
                }
                self.runtime.audio_settings.from_settings = true;
                self.runtime
                    .set_audio_settings(self.runtime.audio_settings.clone());

                let options_explicit = self.explicit_config_field("options")
                    || self.options.options_bitmask != crate::audio::DEFAULT_OPTIONS_BITMASK;
                if !options_explicit {
                    if let Some(options_mask) = self.config.options_bitmask {
                        self.options.options_bitmask = options_mask;
                        self.runtime.set_options_bitmask(options_mask);
                    }
                }
                let repeat_explicit =
                    self.explicit_config_field("voice_repeat") || self.options.voice_repeat;
                if !repeat_explicit {
                    if let Some(repeat) = self.config.voice_repeat {
                        self.options.voice_repeat = repeat;
                        self.runtime.set_voice_repeat(repeat);
                    }
                }

                // Window colours/transparency and text appearance settings.
                self.runtime.ui_theme.window_background_color = settings.window_color;
                self.runtime.ui_theme.alternate_window_background_color =
                    settings.alternate_window_color;
                if config_main_t.is_none() && config_main_s.is_none() {
                    self.runtime
                        .ui_theme
                        .set_message_window_raw_transparency(false, settings.window_transparency);
                }
                if config_second_t.is_none() && config_second_s.is_none() {
                    self.runtime.ui_theme.set_message_window_raw_transparency(
                        true,
                        settings.alternate_window_transparency,
                    );
                }
                self.runtime.ui_theme.text_color = settings.unread_text_color;
                self.runtime.ui_theme.read_text_color = settings.read_text_color;
                self.runtime.ui_theme.name_text_color = settings.unread_text_color;
                self.runtime.ui_theme.text_shadow = settings.text_shadow;
                self.runtime.ui_theme.text_anti_aliasing = settings.text_anti_aliasing;

                // Protagonist names and skip-name-entry flag (native config and
                // custom profile keys win; empty env strings keep params names).
                if config_first_before.is_none()
                    && !profile_first_custom
                    && !settings.given_name.is_empty()
                {
                    self.player_profile.given_name = settings.given_name.clone();
                }
                if config_last_before.is_none()
                    && !profile_last_custom
                    && !settings.family_name.is_empty()
                {
                    self.player_profile.family_name = settings.family_name.clone();
                }
                if !config_skip_before && settings.skip_name_entry {
                    self.player_profile.name_registration_skip = true;
                }
                self.sync_profile_to_runtime();

                // Right mouse action maps directly to click presets 1..5;
                // 0 and other out-of-range values mean no action. Explicit
                // --mouse-click overrides win.
                let action = settings.right_mouse_action;
                if self.runtime.click_assignments
                    == crate::input::ClickAssignments::default()
                {
                    if (1..=5).contains(&action) {
                        if action != 1 {
                            self.runtime.select_click_preset(action as u8);
                        }
                    } else {
                        self.runtime.click_assignments =
                            crate::input::ClickAssignments::none();
                    }
                }

                self.runtime.confirm_leave_setting = i32::from(settings.confirm_leave);
                self.env_settings = Some(Box::new(settings));
                self.legacy_env = Some(Box::new(env.clone()));
                let found_defaults = [
                    self.runtime.vm.game.params.given_name.as_str(),
                    self.runtime.vm.game.params.family_name.as_str(),
                ]
                .into_iter()
                .filter(|name| !name.is_empty())
                .filter(|name| env.tail_contains_string(name))
                .count();
                let message = format!(
                    "read-only env.ini parsed: master volumes {:?} (applied={changed}, before={before:?}), header records={}, options section={} byte(s) at offset {}, names={:?}/{:?}, effect speed={} (step {}, slider {}), right mouse action={}, params default player names found in tail={found_defaults}/2",
                    env.master_volumes(),
                    env.record_count,
                    env.options_length,
                    env.options_offset,
                    env.tail.given_name,
                    env.tail.family_name,
                    env.effect_speed(),
                    env.effect_speed_step(),
                    env.effect_speed_slider_position(),
                    env.right_mouse_action(),
                );
                self.runtime.vm.add_diagnostic(
                    "app.legacy_env_imported",
                    message.clone(),
                    "info",
                    Map::new(),
                );
                self.log(message);
            }
            Ok(None) => {}
            Err(exc) => {
                let path = self
                    .save_store
                    .save_dir
                    .join(crate::persistence::LEGACY_ENV_FILENAME);
                self.report_unreadable_settings(&path, &exc.to_string());
                self.runtime.vm.add_diagnostic(
                    "app.legacy_env_invalid",
                    format!("Save/env.ini could not be parsed: {exc}; using params.dat/native config defaults"),
                    "warning",
                    Map::new(),
                );
            }
        }
        self.seed_legacy_global_state();
        self.seed_read_state_from_unread_ini();
    }

    fn seed_legacy_global_state(&mut self) {
        let Some(key) = self.runtime.vm.game.params.picture_key().map(<[u8]>::to_vec) else {
            return;
        };
        match self.save_store.read_legacy_global(&key) {
            Ok(Some(global)) => {
                let existing_nonzero = self.runtime.vm.program_table.iter().any(|word| *word != 0)
                    || self.runtime.vm.first_program_word != 0;
                if existing_nonzero {
                    let message = "read-only global.ini decoded but the native program word table is already nonzero; preserved existing state (original file not rewritten)".to_string();
                    self.runtime.vm.add_diagnostic(
                        "app.legacy_global_ini_preserved",
                        message.clone(),
                        "info",
                        Map::new(),
                    );
                    self.log(message);
                    return;
                }
                let non_zero = global.words.iter().filter(|word| **word != 0).count();
                for (index, word) in global.words.iter().enumerate() {
                    let _ = self
                        .runtime
                        .vm
                        .set_program_word(index as i64, i64::from(*word));
                }
                let prologue_value = self.runtime.vm.copy_global_prologue_word_to_variable();
                let prologue_name = Some(format!("prologue_seen={prologue_value}"));
                let message = format!(
                    "read-only global.ini decoded with params.dat picture key and seeded the native program word table (32 words, non_zero={non_zero}, word0={}); native runtime state remains authoritative and original global.ini is not rewritten{}",
                    global.words.first().copied().unwrap_or(0),
                    prologue_name
                        .map(|value| format!("; {value}"))
                        .unwrap_or_default()
                );
                self.runtime.vm.add_diagnostic(
                    "app.legacy_global_ini_seeded",
                    message.clone(),
                    "info",
                    Map::new(),
                );
                self.log(message);
            }
            Ok(None) => {}
            Err(exc) => {
                let message = format!(
                    "Save/global.ini could not be decoded read-only with params.dat picture key: {exc}; native program word table left unchanged"
                );
                self.runtime.vm.add_diagnostic(
                    "app.legacy_global_ini_invalid",
                    message.clone(),
                    "warning",
                    Map::new(),
                );
                self.log(message);
            }
        }
    }
}

impl InteractiveApp {
    /// Keep a copy of a settings file that did not load, since new settings
    /// may be written over it, and say that the defaults are in use.
    fn keep_unreadable_settings(&mut self, path: &std::path::Path, error: &str) {
        let mut name = path.as_os_str().to_owned();
        name.push(".unreadable");
        let mut copy = PathBuf::from(&name);
        let mut number = 1;
        while copy.exists() {
            let mut numbered = name.clone();
            numbered.push(number.to_string());
            copy = PathBuf::from(numbered);
            number += 1;
        }
        if let Err(exc) = std::fs::copy(path, &copy) {
            // Without a copy the old file must not be written over.
            self.config_enabled = false;
            self.log(format!("could not keep a copy of {}: {exc}", path.display()));
        }
        self.report_unreadable_settings(path, error);
    }

    fn report_unreadable_settings(&mut self, path: &std::path::Path, error: &str) {
        let mut details = Map::new();
        details.insert("path".into(), json!(path.to_string_lossy()));
        details.insert("error".into(), json!(error));
        self.show_message(
            MessageId::SystemData,
            MessageId::SystemData.text().into(),
            AfterMessage::Stay,
            details,
        );
    }
}
