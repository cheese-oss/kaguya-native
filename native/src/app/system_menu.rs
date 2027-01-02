use super::*;

#[derive(Debug, Clone, Copy)]
enum SelectionMenuEntry {
    Save,
    Load,
    Config,
    Title,
    StopReplay,
    Resume,
    Quit,
}

impl SelectionMenuEntry {
    fn label(self) -> &'static str {
        match self {
            Self::Save => "Save",
            Self::Load => "Load",
            Self::Config => "Config",
            Self::Title => "Return to title",
            Self::StopReplay => "Stop scene replay",
            Self::Resume => "Resume",
            Self::Quit => "Quit",
        }
    }
}

impl InteractiveApp {
    pub fn system_menu_options(&self) -> Vec<String> {
        match self.system_page {
            SystemPage::Main if self.selection_active() || self.map_active() => self
                .selection_menu_entries()
                .iter()
                .map(|entry| entry.label().into())
                .collect(),
            SystemPage::Main if self.scene_replay_running() => vec![
                "Config".into(),
                "Backlog".into(),
                format!("Auto: {}", if self.auto_mode { "ON" } else { "OFF" }),
                format!("Skip: {}", if self.skip_mode { "ON" } else { "OFF" }),
                "Voice replay".into(),
                "Hide window".into(),
                "Stop scene replay".into(),
                "Resume".into(),
            ],
            SystemPage::Main => vec![
                "Save".into(),
                "Load".into(),
                "Config".into(),
                "Backlog".into(),
                format!("Auto: {}", if self.auto_mode { "ON" } else { "OFF" }),
                format!("Skip: {}", if self.skip_mode { "ON" } else { "OFF" }),
                "Resume".into(),
                "Quit".into(),
            ],
            SystemPage::Save | SystemPage::Load => self
                .current_save_load_page_entries()
                .iter()
                .map(|entry| {
                    // A damaged slot reads as empty.
                    if let Some(meta) = &entry.metadata {
                        format!(
                            "Slot {:02}: {} | {}",
                            entry.slot,
                            one_line(meta.display_caption(), 40),
                            one_line(&meta.date, 24)
                        )
                    } else {
                        format!("Slot {:02}: [empty]", entry.slot)
                    }
                })
                .collect(),
            SystemPage::ConfirmSave => {
                let slot = self.pending_slot.unwrap_or(1);
                vec![format!("Save Slot {slot}"), "Cancel".into()]
            }
            SystemPage::ConfirmOverwrite => {
                let slot = self.pending_slot.unwrap_or(1);
                vec![format!("Overwrite Slot {slot}"), "Cancel".into()]
            }
            SystemPage::ConfirmLoad => {
                let slot = self.pending_slot.unwrap_or(1);
                vec![format!("Load Slot {slot}"), "Cancel".into()]
            }
            SystemPage::ConfirmQuickSave | SystemPage::ConfirmQuickLoad => {
                vec!["Yes".into(), "No".into()]
            }
            SystemPage::ConfirmDeleteSlot => {
                let slot = self.pending_slot.unwrap_or(1);
                vec![format!("Delete Slot {slot}"), "Cancel".into()]
            }
            SystemPage::ConfirmDeleteAll => {
                vec![
                    format!("Delete All {}", self.save_load_tab.as_str()),
                    "Cancel".into(),
                ]
            }
            SystemPage::ConfirmTitle => {
                vec!["Return to Title".into(), "Cancel".into()]
            }
            SystemPage::SaveLoadError => {
                vec!["OK".into()]
            }
            SystemPage::Config => {
                let bgm = self
                    .runtime
                    .audio_settings
                    .bgm_volume
                    .unwrap_or(40)
                    .clamp(0, 100);
                let se = self
                    .runtime
                    .audio_settings
                    .se_volume
                    .unwrap_or(70)
                    .clamp(0, 100);
                let voice = self
                    .runtime
                    .audio_settings
                    .voice_volume
                    .unwrap_or(80)
                    .clamp(0, 100);
                vec![
                    format!("Audio: {}", if self.options.audio { "ON" } else { "OFF" }),
                    format!("Master Volume: {:.0}%", self.options.volume * 100.0),
                    format!("BGM Volume: {bgm}%"),
                    format!("SE Volume: {se}%"),
                    format!("Voice Volume: {voice}%"),
                    format!("Font: {}", if self.options.font { "ON" } else { "OFF" }),
                    format!("Font Size: {}px", self.options.font_size),
                    format!(
                        "Overlay: {}",
                        if self.options.overlay { "ON" } else { "OFF" }
                    ),
                    format!("Auto Wait: {}", self.auto_wait),
                    format!("Skip Delay: {}f", self.skip_delay_frames),
                    format!("Animation FPS: {:.1} (unused)", self.animation_fps),
                    "Save Config".into(),
                    "Back".into(),
                    format!(
                        "Original Export: {}",
                        if self.save_store.original_save_export {
                            "ON"
                        } else {
                            "OFF"
                        }
                    ),
                    format!(
                        "Original Banner: {}",
                        if self.original_banner_available {
                            self.original_banner_source.as_str()
                        } else {
                            "unavailable"
                        }
                    ),
                    format!(
                        "Confirm Quick Load: {}",
                        if self.quick_load_confirmation_enabled() {
                            "ON"
                        } else {
                            "OFF"
                        }
                    ),
                    format!("Text Speed: {}", self.text_speed),
                ]
            }
            SystemPage::Backlog => {
                self.backlog.iter().map(BacklogEntry::display_label).collect()
            }
        }
    }

    /// The main page over the selection screen: nothing that needs a message
    /// window, and no auto or skip.
    fn selection_menu_entries(&self) -> &'static [SelectionMenuEntry] {
        use SelectionMenuEntry::*;
        if self.scene_replay_running() {
            &[Config, StopReplay, Resume]
        } else {
            &[Save, Load, Config, Title, Resume, Quit]
        }
    }

    fn activate_selection_menu(&mut self, selected: usize) {
        let Some(&entry) = self.selection_menu_entries().get(selected) else {
            return;
        };
        match entry {
            SelectionMenuEntry::Config => self.system_set_page(SystemPage::Config),
            SelectionMenuEntry::StopReplay => {
                self.stop_scene_replay();
            }
            SelectionMenuEntry::Resume => self.close_system_menu(),
            SelectionMenuEntry::Quit => self.quit_from_system_menu(),
            // The same path as the command strip's button.
            SelectionMenuEntry::Save | SelectionMenuEntry::Load | SelectionMenuEntry::Title => {
                let slot = match entry {
                    SelectionMenuEntry::Save => 3,
                    SelectionMenuEntry::Load => 2,
                    _ => 9,
                };
                self.close_system_menu();
                if self.map_active() {
                    self.handle_map_command(slot);
                } else {
                    self.handle_selection_command(slot);
                }
            }
        }
    }

    fn quit_from_system_menu(&mut self) {
        self.quit_requested = true;
        self.log("quit selected in system menu");
        self.finish("quit");
    }

    pub fn system_menu_title(&self) -> String {
        match self.system_page {
            SystemPage::Main => "SYSTEM".into(),
            SystemPage::Save | SystemPage::Load => {
                let prefix = if self.system_page == SystemPage::Save {
                    "SAVE"
                } else {
                    "LOAD"
                };
                if self.save_load_older() {
                    format!(
                        "{prefix} [{}] — page {:04}",
                        self.save_load_tab_label(),
                        self.save_load_display_page()
                    )
                } else if self.save_load_tab == SaveLoadTab::Normal {
                    format!(
                        "{prefix} [{}] — page {:03}/{:03}",
                        self.save_load_tab_label(),
                        self.save_load_display_page(),
                        self.save_load_page_count()
                    )
                } else {
                    format!(
                        "{prefix} [{}] — page {}/{}",
                        self.save_load_tab_label(),
                        self.save_load_display_page(),
                        self.save_load_page_count()
                    )
                }
            }
            SystemPage::Config => "CONFIG".into(),
            SystemPage::Backlog => format!("BACKLOG ({} entries)", self.backlog.len()),
            SystemPage::ConfirmSave => {
                format!("SAVE SLOT {:02}?", self.pending_slot.unwrap_or(1))
            }
            SystemPage::ConfirmOverwrite => {
                format!("OVERWRITE SLOT {:02}?", self.pending_slot.unwrap_or(1))
            }
            SystemPage::ConfirmLoad => {
                format!("LOAD SLOT {:02}?", self.pending_slot.unwrap_or(1))
            }
            SystemPage::ConfirmQuickSave => "QUICK SAVE?".into(),
            SystemPage::ConfirmQuickLoad => "LOAD QUICK SAVE?".into(),
            SystemPage::ConfirmDeleteSlot => {
                format!("DELETE SLOT {:02}?", self.pending_slot.unwrap_or(1))
            }
            SystemPage::ConfirmDeleteAll => {
                format!(
                    "DELETE ALL {} DATA?",
                    self.save_load_tab.as_str().to_uppercase()
                )
            }
            SystemPage::ConfirmTitle => "RETURN TO TITLE?".into(),
            SystemPage::SaveLoadError => {
                // The message box over this page says what happened.
                String::new()
            }
        }
    }

    pub fn system_menu_footer_hint(&self) -> &'static str {
        if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
            "Enter: select  Esc: cancel  Arrows: move  PgUp/PgDn: page  Del: delete  Tab: category  F10: close"
        } else {
            "Enter: select  Esc: back  Arrows: move/adjust  Del: delete  Tab: switch save/load tab  F10: close"
        }
    }

    pub fn open_system_menu(&mut self) {
        if self.music_gallery_active {
            self.abort_music_gallery_to_menu("system_menu");
        } else if self.music_mode_active {
            self.close_music_mode();
        }
        if self.system_active || self.controller_screen_active {
            return;
        }
        if self.pause_active {
            self.pause_active = false;
        }
        // Neither a held button nor a hovered card outlives the menu.
        if let Some(screen) = self.selection_screen.as_mut() {
            screen.set_hover(None);
            screen.clear_pressed();
        }
        if let Some(screen) = self.map_screen.as_mut() {
            screen.set_hover(None);
            screen.set_pressed(None);
        }
        self.command_strip.hover(None);
        self.command_strip.active_slot = None;
        self.invalidate_slot_entries_cache();
        self.system_active = true;
        self.system_page = SystemPage::Main;
        self.system_selected_index = 0;
        self.system_scroll = 0;
        self.system_message = None;
        self.pending_slot = None;
        self.pending_family = SlotFamily::Normal;
        self.last_system_hits.clear();
        self.last_system_options = self.system_menu_options();
        if !self.system_menu_noted {
            self.system_menu_noted = true;
            self.runtime.vm.add_diagnostic(
                "app.system_menu_note",
                "AP-2 screen geometry is exposed via ui::ui_geometry_for_version; the interactive system menu uses its own scrolling overlay layout and input",
                "info",
                Map::new(),
            );
        }
        self.write_pre_text_transition_mouse_lock("open_system_menu");
        self.log("system menu opened");
    }

    pub(super) fn reset_all_held_repeats(&mut self) {
        for repeat in &mut self.system_repeats {
            repeat.reset();
        }
        for repeat in &mut self.backlog_visual_key_repeats {
            repeat.reset();
        }
        for repeat in &mut self.backlog_visual_button_repeats {
            repeat.reset();
        }
    }

    pub fn close_system_menu(&mut self) {
        if !self.system_active {
            return;
        }
        self.reset_all_held_repeats();
        let previous_page = self.system_page;
        self.restore_backlog_modal_if_active();
        self.system_active = false;
        self.system_page = SystemPage::Main;
        if self.title_menu_active && previous_page == SystemPage::Config {
            self.runtime.title_screen.set_state(4);
            self.runtime.vm.emit(
                "title_state_action",
                Map::from_iter([
                    ("action".to_string(), json!("SettingsReturn")),
                    ("state".to_string(), json!(4)),
                    ("scene_key".to_string(), Value::Null),
                ]),
            );
        }
        if matches!(
            previous_page,
            SystemPage::ConfirmQuickLoad | SystemPage::SaveLoadError
        ) {
            self.quick_state.dialog = None;
            self.quick_state.priority_frame = false;
        }
        self.finish_save_load_modal_flags(true, "close_cancel");
        self.pending_slot = None;
        self.pending_family = SlotFamily::Normal;
        self.system_message = None;
        self.save_load_hover = None;
        self.save_load_pressed = None;
        self.save_load_popup = None;
        self.save_load_from_title = false;
        self.last_system_hits.clear();
        self.last_save_load_hits.clear();
        self.write_ui_close_mouse_lock("close_system_menu");
        if previous_page == SystemPage::Config {
            self.persist_legacy_env_if_loaded();
            self.apply_current_music();
        }
        self.log("system menu closed");
    }

    fn current_system_regions(&self) -> Vec<MenuHitRegion> {
        let options = self.system_menu_options();
        let (width, height) = if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        };
        if self.save_load_v58_modal_active() {
            let view = self.save_load_view();
            if let Some(screen) = self.save_load_screen.as_ref() {
                return screen.hit_regions(&view, width, height);
            }
            return Vec::new();
        }
        match self.system_page {
            SystemPage::Backlog => self.last_system_hits.clone(),
            page if page.is_confirm() => {
                if self.legacy_confirm_is_save_kind() {
                    save_confirm_overlay_layout(
                        width,
                        height,
                        self.runtime.game().params.version,
                        &options,
                        self.system_selected_index,
                    )
                    .1
                } else {
                    generic_confirm_hits(
                        width,
                        height,
                        self.legacy_confirm_prompt_role(),
                        &options,
                        self.system_selected_index,
                    )
                    .1
                }
            }
            _ => {
                system_overlay_layout(
                    width,
                    height,
                    &options,
                    self.system_selected_index,
                    self.system_scroll,
                )
                .1
            }
        }
    }

    pub(super) fn system_select_delta(&mut self, delta: i32) {
        let count = self.system_menu_options().len();
        if count == 0 {
            self.system_selected_index = 0;
            return;
        }
        let current = self.system_selected_index.min(count - 1) as i32;
        let next = ((current + delta) % count as i32 + count as i32) % count as i32;
        self.system_selected_index = next as usize;
    }

    pub(super) fn system_set_page(&mut self, page: SystemPage) {
        if self.system_page == SystemPage::Config && page != SystemPage::Config {
            self.apply_current_music();
        }
        if page.is_save_load_flow() {
            self.invalidate_slot_entries_cache();
        }
        if matches!(page, SystemPage::Save | SystemPage::Load) {
            let mode = if page == SystemPage::Save {
                SaveLoadMode::Save
            } else {
                SaveLoadMode::Load
            };
            let timestamp = self.save_load_timestamp_string();
            self.save_load_state = SaveLoadScreenState::new(mode);
            self.save_load_state.init(timestamp);
            self.save_load_state.tab = SaveLoadTab::Normal;
            self.save_load_tab = SaveLoadTab::Normal;
            self.save_load_page = ThreePageSelector::new();
            self.save_load_state.page_selector = ThreePageSelector::new();
            self.save_load_from_title = page == SystemPage::Load && self.title_menu_active;
            self.save_load_hover = None;
            self.save_load_pressed = None;
            self.save_load_popup = None;
            self.save_load_error_prompt = None;
            self.ensure_save_load_screen();
            self.begin_save_load_modal_flags();
            if self.save_load_older() {
                self.older_open();
            }
            self.restore_remembered_page();
            self.apply_page_limit_for_current_tab();
            self.emit_save_load_event("open", Map::new());
        } else if page.is_confirm() {
            self.save_load_hover = None;
            self.save_load_pressed = None;
        }
        self.system_page = page;
        self.system_selected_index = 0;
        self.system_scroll = 0;
        self.system_message = None;
        self.pending_slot = None;
        self.pending_save = None;
        self.pending_save_key = None;
        self.last_system_hits.clear();
        self.last_save_load_hits.clear();
    }

    pub(super) fn system_back(&mut self) {
        match self.system_page {
            SystemPage::Main => self.close_system_menu(),
            SystemPage::Save | SystemPage::Load => {
                if self.save_load_popup.is_some() {
                    self.close_save_load_popup();
                } else {
                    self.close_system_menu();
                }
            }
            SystemPage::ConfirmSave
            | SystemPage::ConfirmOverwrite
            | SystemPage::ConfirmLoad
            | SystemPage::ConfirmDeleteSlot
            | SystemPage::ConfirmDeleteAll
            | SystemPage::ConfirmTitle
            | SystemPage::SaveLoadError => {
                if self.quick_state.dialog.is_some() {
                    self.save_load_state.resolve_prompt(0);
                    self.quick_state.dialog = None;
                    self.quick_state.priority_frame = false;
                    self.close_system_menu();
                } else {
                    let slot = self.pending_slot;
                    self.return_to_save_load_page(slot);
                }
            }
            SystemPage::ConfirmQuickSave | SystemPage::ConfirmQuickLoad => {
                if self.quick_state.dialog.is_some() {
                    self.save_load_state.resolve_prompt(0);
                    self.quick_state.dialog = None;
                    self.quick_state.priority_frame = false;
                    self.close_system_menu();
                } else if self.save_load_modal_flags.is_some() {
                    let slot = self.pending_slot;
                    self.return_to_save_load_page(slot);
                } else {
                    self.close_system_menu();
                }
            }
            SystemPage::Backlog => self.close_backlog_modal(),
            _ => self.system_set_page(SystemPage::Main),
        }
    }

    fn system_adjust(&mut self, delta: i32) {
        if self.system_page != SystemPage::Config {
            return;
        }
        match self.system_selected_index {
            0 => self.set_audio_enabled(delta > 0),
            5 => self.set_font_enabled(delta > 0),
            7 => {
                self.options.overlay = delta > 0;
                self.log(format!(
                    "config: overlay={}",
                    if self.options.overlay { "ON" } else { "OFF" }
                ));
                self.persist_config();
            }
            1 => {
                self.options.volume = (self.options.volume + delta as f32 * 0.05).clamp(0.0, 1.0);
                if let Some(player) = self.audio_player.as_mut() {
                    player.set_volume(self.options.volume);
                }
                self.log(format!(
                    "config: master volume={:.0}%",
                    self.options.volume * 100.0
                ));
                self.persist_config();
            }
            2 => {
                let current = self.runtime.audio_settings.bgm_volume.unwrap_or(40);
                self.set_category_volume("bgm", current + delta * 5);
            }
            3 => {
                let current = self.runtime.audio_settings.se_volume.unwrap_or(70);
                self.set_category_volume("se", current + delta * 5);
            }
            4 => {
                let current = self.runtime.audio_settings.voice_volume.unwrap_or(80);
                self.set_category_volume("voice", current + delta * 5);
            }
            6 => {
                self.options.font_size = (self.options.font_size + delta).clamp(8, 48);
                if self.options.font {
                    self.reload_font_renderer();
                }
                self.log(format!("config: font size={}px", self.options.font_size));
                self.persist_config();
            }
            8 => {
                self.auto_wait = (self.auto_wait + delta).clamp(0, 4);
                self.config.auto_wait = Some(self.auto_wait);
                self.log(format!("config: auto wait={}", self.auto_wait));
                self.persist_config();
            }
            9 => {
                self.skip_delay_frames = (self.skip_delay_frames + delta).max(0);
                self.skip_wait_counter = self.skip_delay_frames;
                self.log(format!("config: skip delay={}f", self.skip_delay_frames));
                self.persist_config();
            }
            10 => {
                self.animation_fps = (self.animation_fps + delta as f64).clamp(1.0, 60.0);
                self.runtime.animation_fps = self.animation_fps;
                self.log(format!("config: animation fps={:.1}", self.animation_fps));
                self.persist_config();
            }
            13 => {
                let enabled = !self.save_store.original_save_export;
                self.set_original_save_export_toggle(enabled);
            }
            15 => {
                let enabled = !self.quick_load_confirmation_enabled();
                self.set_quick_load_confirmation(enabled);
                self.log(format!(
                    "config: confirm_quick_load={}",
                    if enabled { "ON" } else { "OFF" }
                ));
            }
            16 => {
                self.text_speed = (self.text_speed + delta).clamp(0, 4);
                self.config.text_speed = Some(self.text_speed);
                self.log(format!("config: text speed={}", self.text_speed));
                self.persist_config();
            }
            _ => {}
        }
    }

    pub(super) fn system_activate(&mut self) {
        let page = self.system_page;
        let options = self.system_menu_options();
        let selected = self
            .system_selected_index
            .min(options.len().saturating_sub(1));
        match page {
            SystemPage::Main => self.activate_system_main(selected),
            SystemPage::Save => self.activate_save_slot(selected),
            SystemPage::Load => self.activate_load_slot(selected),
            SystemPage::Config => self.activate_config_item(selected),
            // Its rows and buttons have their own handling.
            SystemPage::Backlog => {}
            _ => self.answer_system_confirm(page, selected == 0),
        }
    }

    fn activate_replay_menu(&mut self, selected: usize) {
        match selected {
            0 => self.system_set_page(SystemPage::Config),
            1 => self.open_backlog_from_system(),
            2 => self.toggle_auto_mode(),
            3 => self.toggle_skip_mode(),
            4 => {
                self.close_system_menu();
                self.command_strip_activate(6);
            }
            5 => {
                self.close_system_menu();
                if self.window_can_be_hidden() {
                    self.runtime.erase_message_window("replay_menu");
                    self.message_window_erased = true;
                }
            }
            6 => {
                self.stop_scene_replay();
            }
            7 => self.close_system_menu(),
            _ => {}
        }
    }

    fn activate_system_main(&mut self, selected: usize) {
        if self.selection_active() || self.map_active() {
            self.activate_selection_menu(selected);
            return;
        }
        if self.scene_replay_running() {
            self.activate_replay_menu(selected);
            return;
        }
        match selected {
            0 => self.system_set_page(SystemPage::Save),
            1 => self.system_set_page(SystemPage::Load),
            2 => self.system_set_page(SystemPage::Config),
            3 => self.open_backlog_from_system(),
            4 => self.toggle_auto_mode(),
            5 => self.toggle_skip_mode(),
            6 => self.close_system_menu(),
            7 => self.quit_from_system_menu(),
            _ => {}
        }
    }

    /// The slot and family the save or load page points at, if the family
    /// has that slot.
    fn activation_slot(&mut self, selected: usize) -> Option<(u32, SlotFamily)> {
        let slot = self
            .save_load_selected_slot()
            .unwrap_or((selected + 1) as u32);
        let family = self.current_save_load_family();
        let max_slot = if self.save_load_uses_v58() {
            crate::persistence::v58_max_slots_for_family(family)
        } else {
            crate::persistence::v57_max_slots_for_family(family)
        };
        (slot <= max_slot).then_some((slot, family))
    }

    /// Open a confirmation page about one slot.
    fn prompt_slot(&mut self, page: SystemPage, family: SlotFamily, slot: u32) {
        self.pending_slot = Some(slot);
        self.pending_family = family;
        self.system_set_page(page);
        self.pending_slot = Some(slot);
        self.pending_family = family;
        self.save_load_state.state = 2;
        self.update_save_load_prompt();
    }

    fn activate_save_slot(&mut self, selected: usize) {
        let Some((slot, family)) = self.activation_slot(selected) else {
            return;
        };
        if family == SlotFamily::Auto {
            self.system_message = Some(MessageId::AutoSlot.text().into());
            return;
        }
        let (exists, original_listed) = self
            .current_slot_entries()
            .iter()
            .find(|entry| entry.slot == slot)
            .map(|entry| (entry.exists, entry.original_present))
            .unwrap_or((false, false));
        if exists {
            let original_present = original_listed || self.original_slot_files_exist(family, slot);
                let export_will_overwrite =
                    original_present && self.save_store.original_save_export;
                let mut overwrite_warning: Option<String> = None;
                if export_will_overwrite {
                    let warning = format!(
                        "overwrite confirmation includes existing original {} slot {slot} file(s); confirming will replace the original .dat/.bmp via export",
                        family.as_str()
                    );
                    self.log(warning.clone());
                    self.runtime.vm.add_diagnostic(
                        "app.original_slot_overwrite_warning",
                        warning.clone(),
                        "warning",
                        Map::from_iter([
                            ("slot".to_string(), json!(slot)),
                            ("family".to_string(), json!(family.as_str())),
                            ("export_will_overwrite".to_string(), json!(true)),
                        ]),
                    );
                    overwrite_warning = Some(warning);
                }
            let page = if family == SlotFamily::Quick {
                SystemPage::ConfirmQuickSave
            } else {
                SystemPage::ConfirmOverwrite
            };
            self.prompt_slot(page, family, slot);
                if overwrite_warning.is_some() {
                    self.system_message = Some(MessageId::OverwriteOriginal.text().into());
                }
                let mut extra = Map::new();
                extra.insert("slot".to_string(), json!(slot));
                extra.insert(
                    "original_present".to_string(),
                    json!(original_present),
                );
                extra.insert(
                    "export_will_overwrite".to_string(),
                    json!(export_will_overwrite),
                );
                if let Some(warning) = overwrite_warning {
                    extra.insert("warning".to_string(), json!(warning));
                }
                self.emit_save_load_event("prompt_overwrite", extra);
        } else {
            self.prompt_slot(SystemPage::ConfirmSave, family, slot);
            self.emit_save_load_event(
                "prompt_save",
                Map::from_iter([("slot".to_string(), json!(slot))]),
            );
        }
    }

    fn activate_load_slot(&mut self, selected: usize) {
        let Some((slot, family)) = self.activation_slot(selected) else {
            return;
        };
        let exists = self
            .current_slot_entries()
            .iter()
            .find(|entry| entry.slot == slot)
            .map(|entry| entry.exists && (entry.error.is_none() || entry.metadata.is_some()))
            .unwrap_or(false);
        if !exists {
            self.system_message = Some(MessageId::SlotEmpty.with_number(slot));
            self.log(format!("load slot {slot}: empty"));
        } else {
            self.prompt_slot(SystemPage::ConfirmLoad, family, slot);
            self.emit_save_load_event(
                "prompt_load",
                Map::from_iter([("slot".to_string(), json!(slot))]),
            );
        }
    }

    /// Resolve the open prompt and report the answer as `confirm_<name>`, with
    /// the slot if there is one, or `cancel_<name>`.
    fn answer_prompt(&mut self, accepted: bool, name: &str, slot: Option<Value>) {
        self.save_load_state.resolve_prompt(if accepted { 1 } else { 0 });
        if accepted {
            let data = Map::from_iter(slot.map(|slot| ("slot".to_string(), slot)));
            self.emit_save_load_event(&format!("confirm_{name}"), data);
        } else {
            self.emit_save_load_event(&format!("cancel_{name}"), Map::new());
        }
    }

    fn return_unless_save_load_error(&mut self, slot: Option<u32>) {
        if self.system_page != SystemPage::SaveLoadError {
            self.return_to_save_load_page(slot);
        }
    }

    /// OK on a failed save, load or quick load.
    pub(super) fn acknowledge_save_load_error(&mut self) {
        let slot = self.pending_slot;
        self.save_load_state.resolve_prompt(0);
        self.save_load_error_prompt = None;
        self.system_message = None;
        if self.quick_state.dialog.is_some() {
            self.quick_state.dialog = None;
            self.quick_state.priority_frame = false;
            self.close_system_menu();
        } else {
            self.return_to_save_load_page(slot);
        }
    }

    fn answer_system_confirm(&mut self, page: SystemPage, accepted: bool) {
        let slot = self.pending_slot.unwrap_or(1);
        let family = self.pending_family;
        match page {
            SystemPage::ConfirmSave => {
                self.answer_prompt(accepted, "save", Some(json!(slot)));
                if accepted {
                    self.save_slot_family_now(family, slot);
                }
                self.return_unless_save_load_error(Some(slot));
            }
            SystemPage::ConfirmOverwrite => {
                self.answer_prompt(accepted, "overwrite", Some(json!(slot)));
                if accepted {
                    self.pending_original_overwrite_once = true;
                    self.save_slot_family_now(family, slot);
                    self.pending_original_overwrite_once = false;
                }
                self.return_unless_save_load_error(Some(slot));
            }
            SystemPage::ConfirmLoad => {
                self.answer_prompt(accepted, "load", Some(json!(slot)));
                if accepted {
                    self.load_slot_family_now(family, slot);
                } else {
                    self.return_to_save_load_page(Some(slot));
                }
            }
            SystemPage::ConfirmQuickSave => {
                let target = self
                    .quick_state
                    .pending_quick_save_slot
                    .or_else(|| self.quick_load_cursor);
                self.answer_prompt(accepted, "quick_save", Some(json!(slot)));
                self.close_system_menu();
                if accepted {
                    let slot_count = self.quick_slot_count_current();
                    let target = target.unwrap_or_else(|| {
                        next_quick_slot(
                            self.quick_load_cursor.map(|value| value as u32),
                            slot_count,
                        )
                        .unwrap_or(0) as usize
                    });
                    self.execute_quick_save_to(target);
                }
                self.quick_state.pending_quick_save_slot = None;
            }
            SystemPage::ConfirmQuickLoad => {
                self.answer_prompt(accepted, "quick_load", Some(json!(slot)));
                self.quick_state.dialog = None;
                self.quick_state.priority_frame = false;
                self.close_system_menu();
                if accepted {
                    self.quick_load_direct();
                }
            }
            SystemPage::ConfirmDeleteSlot => {
                self.answer_prompt(accepted, "delete_slot", Some(json!(slot)));
                if accepted {
                    self.delete_slot_family_now(family, slot);
                }
                self.return_unless_save_load_error(Some(slot));
            }
            SystemPage::ConfirmDeleteAll => {
                let selected_slot = self.pending_slot;
                self.answer_prompt(accepted, "delete_all", None);
                if accepted {
                    self.accept_delete_all_current_tab();
                }
                // Going back to a slot of a deleted page would list it again.
                let selected_slot = selected_slot.filter(|_| {
                    !(accepted
                        && self.save_load_older()
                        && self.save_load_tab == SaveLoadTab::Normal)
                });
                self.return_unless_save_load_error(selected_slot);
            }
            SystemPage::ConfirmTitle => {
                let slot = self.pending_slot;
                self.answer_prompt(accepted, "title", Some(json!(slot)));
                if accepted {
                    let was_title = self.title_menu_active;
                    self.close_system_menu();
                    if !was_title {
                        self.return_to_title_after_scene_end();
                    }
                } else {
                    self.return_to_save_load_page(slot);
                }
            }
            SystemPage::SaveLoadError => self.acknowledge_save_load_error(),
            _ => {}
        }
    }

    fn activate_config_item(&mut self, selected: usize) {
        match selected {
            0 => {
                let enabled = !self.options.audio;
                self.set_audio_enabled(enabled);
            }
            5 => {
                let enabled = !self.options.font;
                self.set_font_enabled(enabled);
            }
            7 => {
                self.options.overlay = !self.options.overlay;
                self.log(format!(
                    "config: overlay={}",
                    if self.options.overlay { "ON" } else { "OFF" }
                ));
                self.persist_config();
            }
            11 => {
                self.config_dirty = true;
                self.persist_config();
                let id = if self.config_dirty && self.config_enabled {
                    MessageId::SettingsNotSaved
                } else {
                    MessageId::SettingsSaved
                };
                self.system_message = Some(id.text().into());
            }
            12 => self.system_back(),
            13 => {
                let enabled = !self.save_store.original_save_export;
                self.set_original_save_export_toggle(enabled);
            }
            15 => {
                let enabled = !self.quick_load_confirmation_enabled();
                self.set_quick_load_confirmation(enabled);
                self.runtime.vm.emit(
                    "quick_load_confirm_option",
                    Map::from_iter([("enabled".to_string(), json!(enabled))]),
                );
                self.log(format!(
                    "config: confirm_quick_load={}",
                    if enabled { "ON" } else { "OFF" }
                ));
            }
            _ => {}
        }
    }

    pub(super) fn handle_system_event(&mut self, event: &InputEvent) {
        if self.save_load_v58_modal_active() {
            match event.kind.as_str() {
                "keydown" => {
                    self.handle_save_load_v58_key(event.key.unwrap_or(0));
                    return;
                }
                "mousemotion" => {
                    if let Some(point) = self.event_point(event) {
                        self.handle_save_load_v58_mouse_move(point.0, point.1);
                    }
                    return;
                }
                "mousebuttondown" => {
                    if let Some(point) = self.event_point(event) {
                        self.handle_save_load_v58_mouse_down(event.button, point.0, point.1);
                    }
                    return;
                }
                "mousebuttonup" => {
                    self.save_load_pressed = None;
                    return;
                }
                _ => {}
            }
        }
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                match key {
                    SDLK_ESCAPE => self.system_back(),
                    SDLK_UP => {
                        if self.system_page == SystemPage::Backlog {
                            self.backlog_scroll_step(-1);
                            self.backlog_visual_note_key_edge(0);
                        } else if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
                            self.note_system_repeat_edge(1);
                            self.save_load_grid_delta(0, -1);
                        } else {
                            self.system_select_delta(-1);
                        }
                    }
                    SDLK_DOWN => {
                        if self.system_page == SystemPage::Backlog {
                            self.backlog_scroll_step(1);
                            self.backlog_visual_note_key_edge(1);
                        } else if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
                            self.note_system_repeat_edge(2);
                            self.save_load_grid_delta(0, 1);
                        } else {
                            self.system_select_delta(1);
                        }
                    }
                    SDLK_LEFT => {
                        if self.system_page == SystemPage::Config {
                            self.system_adjust(-1);
                        } else if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
                            self.note_system_repeat_edge(3);
                            self.save_load_grid_delta(-1, 0);
                        } else if self.system_page.is_confirm() {
                            self.system_select_delta(-1);
                        }
                    }
                    SDLK_RIGHT => {
                        if self.system_page == SystemPage::Config {
                            self.system_adjust(1);
                        } else if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
                            self.note_system_repeat_edge(4);
                            self.save_load_grid_delta(1, 0);
                        } else if self.system_page.is_confirm() {
                            self.system_select_delta(1);
                        }
                    }
                    SDLK_RETURN => self.system_activate(),
                    SDLK_SPACE => {
                        self.note_space_fallback();
                        self.system_activate();
                    }
                    SDLK_PAGEUP => {
                        if self.system_page == SystemPage::Backlog {
                            self.backlog_scroll_step(-4);
                        } else {
                            if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
                                self.note_system_repeat_edge(9);
                            }
                            self.input_page_delta(-1, 9);
                        }
                    }
                    SDLK_PAGEDOWN => {
                        if self.system_page == SystemPage::Backlog {
                            self.backlog_scroll_step(4);
                        } else {
                            if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
                                self.note_system_repeat_edge(10);
                            }
                            self.input_page_delta(1, 10);
                        }
                    }
                    SDLK_DELETE => {
                        if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
                            let slot = self.save_load_selected_slot().unwrap_or(1);
                            self.request_delete_slot(slot);
                        } else if self.system_page == SystemPage::Backlog {
                            self.close_backlog_modal();
                        }
                    }
                    SDLK_BACKSPACE => {
                        if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
                            self.note_backspace_fallback();
                            let slot = self.save_load_selected_slot().unwrap_or(1);
                            self.request_delete_slot(slot);
                        } else {
                            self.system_back();
                        }
                    }
                    SDLK_TAB => {
                        if matches!(self.system_page, SystemPage::Save | SystemPage::Load) {
                            let tab = self.save_load_state.tab_edge();
                            self.save_load_tab = tab;
                            self.system_selected_index = 0;
                            self.system_scroll = 0;
                            self.set_save_load_page(0);
                            self.emit_save_load_event(
                                "tab_switch",
                                Map::from_iter([("tab".to_string(), json!(tab.as_str()))]),
                            );
                        }
                    }
                    // Only on the menu's own pages: the save/load screens,
                    // the log and prompts are not places Tab opens it from.
                    SDLK_F10
                        if matches!(self.system_page, SystemPage::Main | SystemPage::Config) =>
                    {
                        self.close_system_menu()
                    }
                    // Over the selection/map screen auto and skip stay as they are.
                    SDLK_A | SDLK_S if self.selection_active() || self.map_active() => {}
                    SDLK_A if self.system_page != SystemPage::Backlog => self.toggle_auto_mode(),
                    SDLK_S if self.system_page != SystemPage::Backlog => self.toggle_skip_mode(),
                    _ => {}
                }
            }
            "mousemotion" => {
                if let Some(point) = self.event_point(event) {
                    if self.system_page == SystemPage::Backlog {
                        self.handle_backlog_visual_mouse_move(point.0, point.1);
                        return;
                    }
                    if let Some(hit) =
                        Self::hit_test(&self.current_system_regions(), point.0, point.1)
                    {
                        if hit >= 0 {
                            self.system_selected_index = hit as usize;
                        }
                    }
                }
            }
            "mousebuttondown" => {
                if event.button == Some(SDL_BUTTON_RIGHT) {
                    self.system_back();
                    return;
                }
                if event.button == Some(SDL_BUTTON_LEFT) {
                    if self.system_page == SystemPage::Backlog {
                        if let Some(point) = self.event_point(event) {
                            self.handle_backlog_visual_mouse_down(point.0, point.1);
                        }
                        return;
                    }
                    let mut scroll_hit = None;
                    if let Some(point) = self.event_point(event) {
                        if let Some(hit) =
                            Self::hit_test(&self.current_system_regions(), point.0, point.1)
                        {
                            if hit < 0 {
                                scroll_hit = Some(hit);
                            } else {
                                self.system_selected_index = hit as usize;
                            }
                        }
                    }
                    if let Some(hit) = scroll_hit {
                        let delta = if hit == -2 { -1 } else { 1 };
                        let count = self.system_menu_options().len();
                        if count > 0 {
                            let current = self.system_selected_index.min(count - 1) as i32;
                            self.system_selected_index =
                                (current + delta).rem_euclid(count as i32) as usize;
                            self.system_scroll = self.system_selected_index;
                        }
                        return;
                    }
                    self.system_activate();
                }
            }
            "mousebuttonup" => {
                if self.system_page == SystemPage::Backlog {
                    self.handle_backlog_visual_mouse_up();
                }
            }
            _ => {}
        }
    }

    pub fn open_system_page(&mut self, page: SystemPage, selected: usize) {
        // A scene replay has no save or load.
        if self.scene_replay_running()
            && matches!(
                page,
                SystemPage::Save
                    | SystemPage::Load
                    | SystemPage::ConfirmQuickSave
                    | SystemPage::ConfirmQuickLoad
                    | SystemPage::ConfirmTitle
            )
        {
            return;
        }
        if self.music_gallery_active {
            self.abort_music_gallery_to_menu("system_page");
        }
        if self.controller_screen_active || self.music_mode_active {
            return;
        }
        if self.pause_active {
            self.pause_active = false;
        }
        if let Some(screen) = self.map_screen.as_mut() {
            screen.set_hover(None);
            screen.set_pressed(None);
        }
        self.command_strip.hover(None);
        self.command_strip.active_slot = None;
        if !self.system_active {
            self.system_active = true;
            if !self.system_menu_noted {
                self.system_menu_noted = true;
                self.runtime.vm.add_diagnostic(
                    "app.system_menu_note",
                    "the system menu uses its own layout and input bindings",
                    "info",
                    Map::new(),
                );
            }
            self.log("system menu opened");
        }
        self.system_set_page(page);
        self.system_selected_index = if matches!(page, SystemPage::Save | SystemPage::Load) {
            let count = self.current_save_load_page_entries().len();
            if count == 0 {
                0
            } else {
                selected.min(count - 1)
            }
        } else {
            selected
        };
    }
}

/// The first `limit` characters of `text` on one line, for a list row.
fn one_line(text: &str, limit: usize) -> String {
    let joined = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match joined.char_indices().nth(limit) {
        Some((end, _)) => format!("{}…", &joined[..end]),
        None => joined,
    }
}
