use super::*;
use crate::input::ClickAction;

impl InteractiveApp {
    /// Cached localized likability labels. sound tree character mappings
    /// and message.dat are static for a game session, so the full
    /// message/voice correlation scan runs at most once; config volume
    /// changes do not alter character names.
    pub fn likability_character_names(&self) -> Vec<String> {
        if let Some(cached) = self.likability_names_cache.borrow().as_ref() {
            return cached.clone();
        }
        let expanded_names: Vec<String> = {
            let messages = &self.runtime.vm.game.messages;
            messages
                .names
                .iter()
                .enumerate()
                .map(|(index, fallback)| match messages.name_raw.get(index) {
                    Some(raw) => self.runtime.vm.expand_raw_display_text(raw, fallback),
                    None => fallback.clone(),
                })
                .collect()
        };
        let mut names: Vec<String> = localize_character_names_with_table(
            &self.runtime.audio_settings,
            &self.runtime.vm.game.messages,
            &expanded_names,
        )
        .into_iter()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .take(5)
        .collect();
        for index in names.len()..5 {
            names.push(format!("Character {}", index + 1));
        }
        *self.likability_names_cache.borrow_mut() = Some(names.clone());
        self.likability_names_cache_builds
            .set(self.likability_names_cache_builds.get() + 1);
        names
    }

    /// Number of times the localized likability-name cache has been built.
    /// Exposed for diagnostics/performance tests; normally 0 or 1.
    pub fn likability_names_cache_builds(&self) -> u64 {
        self.likability_names_cache_builds.get()
    }

    /// User-facing details for the selected character. Only
    /// available state (localized name, voice configuration) is shown;
    /// technical caveats remain in diagnostics/events.
    pub fn likability_detail_lines(&self) -> Vec<String> {
        let names = self.likability_character_names();
        let selected_name = names
            .get(self.likability_selected)
            .cloned()
            .unwrap_or_else(|| "Character".into());
        let mut lines = vec![
            format!("Selected: {selected_name}"),
            "Affection: —".to_string(),
        ];
        if !self.likability_detail {
            lines.push("Details: off".to_string());
            lines.push("Press Enter or Detail to view profile.".to_string());
            return lines;
        }
        lines.push("Details: on".to_string());
        if let Some(character) = self
            .runtime
            .audio_settings
            .characters
            .get(self.likability_selected)
        {
            lines.push(format!(
                "Voice: {}",
                if character.enabled && character.using {
                    "on"
                } else {
                    "off"
                }
            ));
            let voice_mapping_count = character
                .mappings
                .iter()
                .filter(|mapping| {
                    mapping.iter().any(|(key, value)| {
                        let key = key.trim().to_lowercase();
                        matches!(key.as_str(), "value" | "値" | "key" | "prefix" | "キー")
                            && !value.trim().is_empty()
                            && !value.trim().to_lowercase().starts_with("bgf_")
                    })
                })
                .count();
            lines.push(format!("Voice mappings: {voice_mapping_count}"));
            let keys: Vec<String> = character_voice_mapping_keys(character)
                .into_iter()
                .filter(|key| !key.trim().to_lowercase().starts_with("bgf_"))
                .collect();
            if keys.is_empty() {
                lines.push("Voice key: —".to_string());
            } else {
                lines.push(format!("Voice key: {}", keys.join(", ")));
            }
        } else {
            lines.push("Voice: not configured".to_string());
        }
        lines.push("Relationship artwork and affinity values are title data.".to_string());
        lines
    }

    fn likability_pack_config(&self) -> LikabilityPack {
        self.ui_pack
            .as_ref()
            .and_then(|pack| pack.likability.clone())
            .unwrap_or_default()
    }

    fn ensure_likability_assets(&mut self) -> Rc<LikabilityAssets> {
        if let Some(cached) = self.likability_root_assets.as_ref() {
            return cached.clone();
        }
        let pack = self.likability_pack_config();
        let assets = resolve_likability_assets(self.runtime.game(), Some(&pack));
        for diagnostic in &assets.diagnostics {
            if diagnostic.level == "warning" {
                self.log(format!("warning: {}", diagnostic.message));
            }
        }
        self.runtime
            .vm
            .diagnostics
            .extend(assets.diagnostics.clone());
        let assets = Rc::new(assets);
        self.likability_root_assets = Some(assets.clone());
        assets
    }

    fn begin_likability_modal_flags(&mut self) {
        if self.likability_modal_flags.is_some() {
            return;
        }
        let before = self.modal_context();
        let flags = LikabilityModalFlags {
            modal_flag_a: self.runtime.modal_flag_a,
            modal_flag_b: self.runtime.modal_flag_b,
            overlay_visible: self.runtime.overlay_visible,
            skip_flags: self.runtime.skip_flags,
            auto_flags: self.runtime.auto_flags,
        };
        self.likability_modal_flags = Some(flags);
        self.runtime.modal_flag_a = 0;
        self.runtime.modal_flag_b = 0;
        self.emit_modal_enter("likability_modal_flags", before, true);
    }

    fn finish_likability_modal_flags(&mut self, restore: bool, action: &str) {
        let Some(flags) = self.likability_modal_flags.take() else {
            return;
        };
        if restore {
            self.runtime.modal_flag_a = flags.modal_flag_a;
            self.runtime.modal_flag_b = flags.modal_flag_b;
            self.runtime.overlay_visible = flags.overlay_visible;
            self.runtime.skip_flags = flags.skip_flags;
            self.runtime.auto_flags = flags.auto_flags;
        }
        self.emit_modal_leave("likability_modal_flags", action, restore, true);
    }

    pub(super) fn sync_likability_fields(&mut self) {
        if let Some(screen) = self.likability_screen.as_ref() {
            self.likability_page = screen.page;
            self.likability_selected = screen.selected_character();
            self.likability_detail = screen.page != 0;
        }
    }

    /// Whether the title exposes the likability screen (explicit UI pack
    /// section or discoverable likability artwork/variables).
    pub(super) fn likability_screen_available(&self) -> bool {
        if self.ui_pack.as_ref().and_then(|pack| pack.likability.as_ref()).is_some() {
            return true;
        }
        if let Some(assets) = self.likability_root_assets.as_ref() {
            return assets.family_found || assets.explicit_assets;
        }
        let pack = self.likability_pack_config();
        let assets = resolve_likability_assets(self.runtime.game(), Some(&pack));
        assets.family_found || assets.explicit_assets
    }

    pub fn open_likability_screen(&mut self) {
        if self.scene_replay_running() {
            return;
        }
        self.begin_likability_modal_flags();
        self.likability_active = true;
        self.last_likability_hits.clear();
        self.last_likability_text_regions.clear();
        let names = self.likability_character_names();
        let pack = self.likability_pack_config();
        let overlay = self.ui_label_overlay.clone();
        let assets = self.ensure_likability_assets();
        let mut screen = LikabilityScreen::build(
            assets.clone(),
            &pack,
            &overlay,
            names.clone(),
            &mut self.runtime.vm.vars,
        );
        let screen_diagnostics = screen.drain_diagnostics();
        for diagnostic in &screen_diagnostics {
            if diagnostic.level == "warning" {
                self.log(format!("warning: {}", diagnostic.message));
            }
        }
        self.runtime.vm.diagnostics.extend(screen_diagnostics);
        let page = screen.page;
        self.likability_screen = Some(Box::new(screen));
        self.likability_selected = crate::likability::page_to_selected_character(page);
        self.likability_detail = page != 0;
        self.likability_page = page;
        if !assets.family_found && !assets.explicit_assets || !assets.has_any_art() {
            if !self.likability_noted {
                self.likability_noted = true;
                let mut extra = Map::new();
                extra.insert("characters".into(), json!(names));
                extra.insert("fallback".into(), json!(true));
                self.runtime.vm.add_diagnostic(
                    "app.likability_fallback",
                    format!(
                        "likability screen uses the fallback layout and LIKABILITY_GEOMETRY with localized character labels [{}] taken from sound tree mapping keys and message.dat name and voice entries; the title's family artwork was not found (fallback: sound tree names/plain labels)",
                        names.join(", ")
                    ),
                    "info",
                    extra,
                );
            }
        }
        self.runtime.vm.emit(
            "likability_open",
            Map::from_iter([
                ("characters".to_string(), json!(names)),
                ("geometry".to_string(), json!("LIKABILITY_GEOMETRY")),
                ("page".to_string(), json!(page)),
                ("fallback".to_string(), json!(!assets.family_found && !assets.explicit_assets)),
            ]),
        );
        self.log("likability screen opened");
    }

    pub fn close_likability_screen(&mut self) {
        if !self.likability_active {
            return;
        }
        if let Some(screen) = self.likability_screen.as_ref() {
            self.likability_selected = screen.selected_character();
        }
        self.likability_active = false;
        self.likability_detail = false;
        self.likability_screen = None;
        self.finish_likability_modal_flags(true, "close_likability");
        self.last_likability_hits.clear();
        self.last_likability_text_regions.clear();
        let names = self.likability_character_names();
        let selected_name = names
            .get(self.likability_selected)
            .cloned()
            .unwrap_or_default();
        self.runtime.vm.emit(
            "likability_close",
            Map::from_iter([
                ("selected".to_string(), json!(self.likability_selected)),
                ("selected_name".to_string(), json!(selected_name)),
                ("page".to_string(), json!(self.likability_page)),
            ]),
        );
        self.log("likability screen closed");
    }

    pub fn switch_likability_page(&mut self, page: usize) -> bool {
        let changed = self
            .likability_screen
            .as_mut()
            .map(|screen| screen.switch_page(page, true))
            .unwrap_or(false);
        self.sync_likability_fields();
        changed
    }

    pub fn likability_control_state(&self, id: i32) -> Option<&'static str> {
        self.likability_screen
            .as_ref()
            .and_then(|screen| screen.control_state(id))
    }

    pub fn open_title_return_confirm(&mut self) {
        if self.title_return_confirm_active {
            return;
        }
        self.title_return_confirm_active = true;
        self.title_return_confirm_selected = 0;
        self.last_title_return_hits.clear();
        self.runtime.vm.emit(
            "title_confirm_prompt",
            Map::from_iter([
                ("state".to_string(), json!("open")),
                ("prompt".to_string(), json!("Return to Title?")),
                ("options".to_string(), json!(["Yes", "Cancel"])),
            ]),
        );
    }

    pub fn close_title_return_confirm(&mut self) {
        if !self.title_return_confirm_active {
            return;
        }
        self.title_return_confirm_active = false;
        self.last_title_return_hits.clear();
    }

    pub fn activate_title_return_confirm(&mut self, selected: Option<usize>) {
        if !self.title_return_confirm_active {
            return;
        }
        if let Some(index) = selected {
            self.title_return_confirm_selected = index.min(1);
        }
        let confirmed = self.title_return_confirm_selected == 0;
        self.close_title_return_confirm();
        self.runtime.vm.emit(
            "title_return_confirm",
            Map::from_iter([
                ("confirmed".to_string(), json!(confirmed)),
                (
                    "selection".to_string(),
                    json!(if confirmed { "yes" } else { "cancel" }),
                ),
            ]),
        );
        if self.selection_screen.is_some() {
            if confirmed {
                if let Some(command) = self.runtime.selection_menu.resolve_exit_prompt(6) {
                    self.runtime.request_host_command(command);
                }
            } else {
                let _ = self.runtime.selection_menu.resolve_exit_prompt(1);
            }
        }
        if confirmed {
            self.log("title return confirmed; returning to title menu");
            self.return_to_title_after_scene_end();
        } else {
            self.log("title return cancelled; resuming gameplay");
        }
    }

    pub(super) fn handle_title_return_confirm_key(&mut self, key: u32) {
        match key {
            SDLK_LEFT | SDLK_UP => self.title_return_confirm_selected = 0,
            SDLK_RIGHT | SDLK_DOWN => self.title_return_confirm_selected = 1,
            SDLK_RETURN | SDLK_SPACE => self.activate_title_return_confirm(None),
            SDLK_ESCAPE => self.activate_title_return_confirm(Some(1)),
            _ => {}
        }
    }

    pub(super) fn handle_likability_key(&mut self, key: u32) {
        if key == SDLK_ESCAPE {
            self.close_likability_screen();
            return;
        }
        if let Some(screen) = self.likability_screen.as_mut() {
            match key {
                SDLK_LEFT | SDLK_UP => {
                    screen.previous_page_cyclic();
                }
                SDLK_RIGHT | SDLK_DOWN => {
                    screen.next_page_cyclic();
                }
                SDLK_HOME => {
                    screen.home_page();
                }
                SDLK_RETURN | SDLK_SPACE => {
                    screen.toggle_overview();
                }
                _ => {}
            }
        }
        self.sync_likability_fields();
    }

    pub(super) fn current_likability_hits(&self) -> Vec<MenuHitRegion> {
        let (width, height) = if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        };
        let names = self.likability_character_names();
        self.likability_screen
            .as_ref()
            .map(|screen| screen.hit_regions(width, height, &names))
            .unwrap_or_default()
    }

    pub fn current_title_return_confirm_hits(&self) -> Vec<MenuHitRegion> {
        let (width, height) = if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        };
        let options = vec!["Yes".to_string(), "Cancel".to_string()];
        generic_confirm_hits(
            width,
            height,
            Some("title"),
            &options,
            self.title_return_confirm_selected,
        )
        .1
    }

    pub(super) fn activate_likability_hit(&mut self, hit: i32) {
        let action = self
            .likability_screen
            .as_mut()
            .map(|screen| screen.activate_hit(hit))
            .unwrap_or(LikabilityHitAction::None);
        self.sync_likability_fields();
        if action == LikabilityHitAction::Close {
            self.close_likability_screen();
        }
    }

    pub(super) fn process_click_assignments(&mut self) -> bool {
        let assignments = self.runtime.click_assignments;
        let mut handled = false;
        for (action, mode) in assignments.fields() {
            if mode == 0 || !self.input.press_flag(mode) {
                continue;
            }
            handled = true;
            self.emit_input_action(5, format!("click assignment {} mouse mode {mode}", action.word()));
            match action {
                // Buttons assigned to load or save do nothing in a replay.
                ClickAction::Load | ClickAction::Save if self.scene_replay_running() => {}
                ClickAction::Auto => {
                    self.runtime.auto_flags ^= 0x02;
                    self.auto_mode = self.runtime.auto_mode_flag();
                    let mut data = Map::new();
                    data.insert("assignment".into(), json!(ClickAction::Auto.key()));
                    data.insert("mode".into(), json!(mode));
                    data.insert("action".into(), json!("toggle_auto"));
                    data.insert(
                        "auto_flags".into(),
                        json!(self.runtime.auto_flags),
                    );
                    self.runtime.vm.emit("click_assignment", data);
                    self.command_strip.refresh();
                    self.runtime.vm.emit(
                        "command_strip_refresh",
                        Map::from_iter([("source".to_string(), json!("click_auto"))]),
                    );
                    self.runtime.vm.add_diagnostic(
                        "input.click_assignment",
                        "click assignment toggled auto mode and refreshed the command strip",
                        "info",
                        Map::from_iter([("assignment".to_string(), json!(ClickAction::Auto.key()))]),
                    );
                    self.log(format!(
                        "click assignment: toggled auto flag -> {}",
                        self.runtime.auto_flags
                    ));
                }
                ClickAction::Skip => {
                    let was_skip = self.runtime.skip_mode_flag();
                    self.runtime.skip_flags |= 0x02;
                    self.runtime.vm.shared_skip_flags |= 0x02;
                    self.skip_mode = true;
                    self.skip_wait_counter = self.skip_delay_frames;
                    if !was_skip {
                        self.enable_skip_side_effects();
                    }
                    let mut data = Map::new();
                    data.insert("assignment".into(), json!(ClickAction::Skip.key()));
                    data.insert("mode".into(), json!(mode));
                    data.insert("action".into(), json!("set_skip"));
                    data.insert(
                        "skip_flags".into(),
                        json!(self.runtime.skip_flags),
                    );
                    self.runtime.vm.emit("click_assignment", data);
                    self.command_strip.refresh();
                    self.runtime.vm.emit(
                        "command_strip_refresh",
                        Map::from_iter([("source".to_string(), json!("click_skip"))]),
                    );
                    self.runtime.vm.add_diagnostic(
                        "input.click_assignment",
                        "click assignment turned skip mode on and refreshed the command strip",
                        "info",
                        Map::from_iter([("assignment".to_string(), json!(ClickAction::Skip.key()))]),
                    );
                    self.log(format!(
                        "click assignment: set skip flag -> {}",
                        self.runtime.skip_flags
                    ));
                }
                ClickAction::Load => {
                    let mut data = Map::new();
                    data.insert("assignment".into(), json!(ClickAction::Load.key()));
                    data.insert("mode".into(), json!(mode));
                    data.insert("screen".into(), json!("load"));
                    self.runtime.vm.emit("click_assignment", data);
                    self.runtime.queue_scene_key("load screen", "click_assignment");
                    self.open_system_page(SystemPage::Load, 0);
                }
                ClickAction::Save => {
                    let mut data = Map::new();
                    data.insert("assignment".into(), json!(ClickAction::Save.key()));
                    data.insert("mode".into(), json!(mode));
                    data.insert("screen".into(), json!("save"));
                    self.runtime.vm.emit("click_assignment", data);
                    self.runtime.queue_scene_key("save screen", "click_assignment");
                    self.open_system_page(SystemPage::Save, 0);
                }
                ClickAction::WindowErase => {
                    let mut data = Map::new();
                    data.insert("assignment".into(), json!(ClickAction::WindowErase.key()));
                    data.insert("mode".into(), json!(mode));
                    data.insert("action".into(), json!("window_erase"));
                    data.insert("queued_label".into(), json!("ウィンドウ消去"));
                    self.runtime.vm.emit("click_assignment", data);
                    self.runtime.erase_message_window("click_erase");
                    self.message_window_erased = true;
                }
            }
        }
        handled
    }
}
