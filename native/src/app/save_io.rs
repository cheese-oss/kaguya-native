use super::messages::AfterMessage;
use super::*;

impl InteractiveApp {
    pub fn save_slot(&mut self, slot: u32) -> bool {
        let family = self.current_save_load_family();
        self.save_slot_family_now(family, slot)
    }

    pub fn load_slot(&mut self, slot: u32) -> bool {
        let family = self.current_save_load_family();
        self.load_slot_family_now(family, slot)
    }

    pub fn delete_slot(&mut self, slot: u32) -> bool {
        let family = self.current_save_load_family();
        let path = if self.save_load_older() {
            self.save_store.slot_path_for_v57(SlotFamily::Normal, slot)
        } else {
            self.save_store.slot_path(slot)
        };
        let existed = path.map(|p| p.is_file()).unwrap_or(false);
        self.delete_slot_family_now(family, slot);
        existed
    }

    // -- title/main menu -----------------------------------------

    pub fn title_menu_has_saves(&self) -> bool {
        self.cached_slot_entries().iter().any(|entry| entry.exists)
    }

    pub fn map_add_location(&mut self, location: crate::system::MapLocation) {
        self.runtime.map_add_location(location);
    }

    pub fn map_select_location(&mut self, id: i32) -> std::result::Result<(), String> {
        self.runtime.map_select_location(id)
    }

    pub fn map_complete_selection(&mut self) -> Option<crate::system::MapCompletion> {
        let completion = self.runtime.complete_map_scene();
        self.sync_mode_flags_to_app();
        if let Some(ref completed) = completion {
            self.map_selected_location = Some(completed.location_id);
        }
        completion
    }

    pub(super) fn emit_save_load_event(&mut self, action: &str, extra: Map<String, Value>) {
        let mut state = self.save_load_state.to_json();
        if let Some(obj) = state.as_object_mut() {
            obj.insert("action".into(), json!(action));
            obj.insert("page_index".into(), json!(self.save_load_page.page()));
            for (key, value) in extra {
                obj.insert(key, value);
            }
        }
        let mut data = state.as_object().cloned().unwrap_or_default();
        data.insert("event_action".into(), json!(action));
        self.runtime.vm.emit("save_load_state", data);
    }

    fn slot_path_for_current_mode(&self, family: SlotFamily, slot: u32) -> Option<PathBuf> {
        if self.save_load_uses_v58() {
            self.save_store.slot_path_for_v58(family, slot).ok()
        } else {
            self.save_store.slot_path_for_v57(family, slot).ok()
        }
    }

    pub(super) fn save_slot_family_now(&mut self, family: SlotFamily, slot: u32) -> bool {
        self.absorb_persistence_diagnostics();
        let v58 = self.save_load_uses_v58();
        let existed = self
            .slot_path_for_current_mode(family, slot)
            .map(|path| path.is_file())
            .unwrap_or(false);
        let new_flag_key = self.save_load_config_pack().new_flag_key;
        let previous_is_new = if v58 && existed {
            self.save_store
                .slot_metadata_flag_v58(family, slot, &new_flag_key)
                .unwrap_or(false)
        } else {
            false
        };
        let pending = if self.pending_save_key == Some((slot, family)) {
            self.pending_save.clone()
        } else {
            None
        };
        let save_thumbnails = self
            .env_settings
            .as_ref()
            .map(|settings| settings.save_thumbnails)
            .unwrap_or(true);
        let frame = if !save_thumbnails {
            None
        } else if let Some(pending) = &pending {
            pending.preview.as_ref().and_then(|image| {
                if image.width == 0 || image.height == 0 {
                    return None;
                }
                let mut frame = FrameBuffer::new(image.width as i32, image.height as i32).ok()?;
                if image.rgba.len() == frame.rgba.len() {
                    frame.rgba = image.rgba.clone();
                    Some(frame)
                } else {
                    None
                }
            })
        } else if let Some(frame) = self.whole_line_frame() {
            Some(frame)
        } else {
            if let Some(frame) = self
                .uncovered_frame()
                .or(self.runtime.last_rendered_frame.as_ref())
            {
                Some(frame.clone())
            } else {
                let overlay = self.options.overlay;
                self.runtime
                    .render_frame_with_renderer(overlay, None, self.text_renderer.as_mut())
                    .ok()
                    .map(|(frame, _)| frame)
            }
        };
        let mut metadata = crate::persistence::metadata_from_runtime_with_epoch(
            &mut self.runtime,
            slot,
            self.wall_clock_epoch,
        );
        if let Some(pending) = &pending {
            // Commit the exact title/comment/timestamp captured when the
            // confirmation dialog opened; never recompute at accept time.
            metadata.title = pending.title.clone();
            metadata.date = pending.date.clone();
            metadata.comment = Some(pending.comment.clone()).filter(|c| !c.is_empty());
        }
        crate::persistence::apply_generated_title(&mut metadata, family, slot);
        let mut app_state = self.app_saved_state_json();
        if v58 && !self.save_load_config_pack().ui_state_in_slot_app {
            if let Some(obj) = app_state.as_object_mut() {
                obj.remove("save_load_tab");
                obj.remove("save_load_page");
            }
        }
        let previous_original_overwrite = self.save_store.original_save_overwrite;
        if self.pending_original_overwrite_once {
            self.save_store.original_save_overwrite = true;
        }
        self.pending_original_overwrite_once = false;
        let save_result = if v58 {
            self.save_store.save_runtime_slot_family_v58_with_metadata(
                family,
                &mut self.runtime,
                slot,
                metadata,
                frame.as_ref(),
                Some(&app_state),
            )
        } else {
            self.save_store.save_runtime_slot_family_v57_with_metadata(
                family,
                &mut self.runtime,
                slot,
                metadata,
                frame.as_ref(),
                Some(&app_state),
            )
        };
        self.save_store.original_save_overwrite = previous_original_overwrite;
        let result = match save_result {
            Ok(metadata) => {
                self.write_unread_ini();
                if v58 {
                    let is_new = if existed { previous_is_new } else { true };
                    if let Err(exc) = self.save_store.set_slot_metadata_flag_v58(
                        family,
                        slot,
                        &new_flag_key,
                        is_new,
                    ) {
                        self.log(format!(
                            "warning: could not persist NEW marker for {} slot {slot}: {exc}",
                            family.as_str()
                        ));
                    }
                    self.runtime.vm.emit(
                        "save_new_flag",
                        Map::from_iter([
                            ("slot".to_string(), json!(slot)),
                            ("family".to_string(), json!(family.as_str())),
                            ("key".to_string(), json!(new_flag_key)),
                            ("is_new".to_string(), json!(is_new)),
                        ]),
                    );
                }
                let message = if family == SlotFamily::Normal {
                    format!("saved slot {slot}: {} ({})", metadata.title, metadata.date)
                } else {
                    format!(
                        "saved {} slot {slot}: {} ({})",
                        family.as_str(),
                        metadata.title,
                        metadata.date
                    )
                };
                self.system_message = Some(MessageId::Saved.with_number(slot));
                self.log_diagnostic("app.slot_saved", message, "info");
                self.runtime.vm.emit("save_slot", {
                    let mut data = Map::new();
                    data.insert("slot".into(), json!(slot));
                    data.insert("family".into(), json!(family.as_str()));
                    data.insert("title".into(), json!(metadata.title));
                    data.insert(
                        "comment".into(),
                        json!(metadata.comment.clone().unwrap_or_default()),
                    );
                    data.insert("date".into(), json!(metadata.date));
                    data.insert("thumbnail".into(), json!(metadata.thumbnail));
                    data
                });
                self.save_load_state.prompt = Some(SaveLoadPrompt::SaveConfirm { slot });
                self.emit_save_load_event(
                    "saved",
                    Map::from_iter([
                        ("slot".to_string(), json!(slot)),
                        ("family".to_string(), json!(family.as_str())),
                    ]),
                );
                true
            }
            Err(exc) => {
                let message = format!("failed to save {} slot {slot}: {exc}", family.as_str());
                self.report_slot_failure("save", "app.slot_save_failed", family, slot, message);
                false
            }
        };
        self.invalidate_slot_entries_cache();
        result
    }

    /// Whether either original save file of the slot is present.
    pub(super) fn original_slot_files_exist(&self, family: SlotFamily, slot: u32) -> bool {
        let store = &self.save_store;
        store.original_dat_path_for(family, slot).is_ok_and(|path| path.is_file())
            || store.original_bmp_path_for(family, slot).is_ok_and(|path| path.is_file())
    }

    /// One box for a failed save, load or deletion; `detail` goes to the log.
    pub(super) fn report_slot_failure(
        &mut self,
        operation: &str,
        code: &str,
        family: SlotFamily,
        slot: u32,
        detail: String,
    ) {
        let id = match operation {
            "save" => MessageId::Save,
            "load" => MessageId::Load,
            _ => MessageId::Delete,
        };
        let text = id.text().to_string();
        self.system_message = Some(text.clone());
        self.save_load_error_prompt = Some(text.clone());
        self.save_load_state.request_error(text.clone());
        self.enter_v58_error_prompt();
        self.log_diagnostic(code, detail.clone(), "warning");
        self.runtime.vm.emit(
            "save_load_error",
            Map::from_iter([
                ("operation".to_string(), json!(operation)),
                ("slot".to_string(), json!(slot)),
                ("family".to_string(), json!(family.as_str())),
                ("message".to_string(), json!(detail)),
            ]),
        );
        let mut details = Map::new();
        details.insert("kind".into(), json!(family.as_str()));
        details.insert("slot".into(), json!(slot));
        details.insert(
            "path".into(),
            json!(self
                .slot_path_for_current_mode(family, slot)
                .map(|path| path.to_string_lossy().into_owned())),
        );
        details.insert("error".into(), json!(detail));
        self.show_message(id, text, AfterMessage::SaveLoad, details);
    }

    pub(super) fn report_original_delete_blocked(&mut self, family: SlotFamily, slot: u32) {
        let message = format!(
            "original {} slot {slot} is read-only; deletion blocked (enable original_save_delete/--original-delete for explicit removal)",
            family.as_str()
        );
        self.system_message = Some(MessageId::OriginalKept.text().into());
        self.log(message.clone());
        self.runtime.vm.add_diagnostic(
            "app.original_slot_delete_blocked",
            message.clone(),
            "warning",
            Map::from_iter([
                ("slot".to_string(), json!(slot)),
                ("family".to_string(), json!(family.as_str())),
                ("reason".to_string(), json!("read_only_default")),
            ]),
        );
        self.runtime.vm.add_diagnostic(
            "original_save.delete_blocked_read_only",
            format!(
                "refusing to delete original build-D {} slot {slot} files under default read-only policy",
                family.as_str()
            ),
            "warning",
            Map::new(),
        );
        self.runtime.vm.emit(
            "original_save_deleted",
            Map::from_iter([
                ("slot".to_string(), json!(slot)),
                ("family".to_string(), json!(family.as_str())),
                ("deleted".to_string(), json!(false)),
                ("blocked_read_only".to_string(), json!(true)),
                ("removed_files".to_string(), json!(Vec::<String>::new())),
            ]),
        );
    }

    /// Bring app state into line with a slot that has just been loaded.
    fn settle_loaded_state(&mut self, source: &str) {
        self.runtime.menu_selected_index = Self::clamp_index(
            self.runtime.menu_selected_index,
            self.current_menu_option_count(),
        );
        self.discard_selection_for_load(source);
        self.discard_map_for_load(source);
        self.reset_transient_app_state_for_play_split();
        self.sync_mode_flags_to_app();
    }

    /// Load an original-format save read-only; used when the slot has no
    /// native save.
    fn load_original_slot(&mut self, family: SlotFamily, slot: u32) -> bool {
        let expected_banner = self.save_store.original_save_banner;
        let source_path = self
            .save_store
            .original_dat_path_for(family, slot)
            .ok();
        match self.save_store.load_original_save_into_runtime(
            family,
            slot,
            expected_banner.as_ref().map(|banner| banner.as_slice()),
            &mut self.runtime,
        ) {
            Ok((entry, info)) => {
                self.stop_audio_for_load();
                self.backlog.clear();
                self.backlog_voices.clear();
                let tab = match family {
                    SlotFamily::Normal => SaveLoadTab::Normal,
                    SlotFamily::Quick => SaveLoadTab::Quick,
                    SlotFamily::Auto => SaveLoadTab::Auto,
                };
                self.save_load_tab = tab;
                self.save_load_state.tab = tab;
                let pages = if family == SlotFamily::Normal {
                    self.save_load_layout_pack().page_count.max(1)
                } else {
                    1
                };
                self.set_save_load_page_limit(pages);
                let page = if family == SlotFamily::Normal {
                    ((slot.max(1) as usize - 1) / SAVE_LOAD_GRID_SLOTS).min(pages - 1)
                } else {
                    0
                };
                self.set_save_load_page(page as u8);
                self.finish_save_load_modal_flags(false, "load_committed");
                self.add_read_ids(info.command_ids.iter().copied());
                self.settle_loaded_state("load_slot_original");
                self.animation_fps = self.runtime.animation_fps;
                let mut load_extra = Map::new();
                load_extra.insert("slot".into(), json!(slot));
                load_extra.insert("family".into(), json!(family.as_str()));
                load_extra.insert("origin".into(), json!("original"));
                load_extra.insert("read_only".into(), json!(true));
                load_extra.insert("source_filename".into(), json!(entry.filename));
                load_extra.insert(
                    "source_path".into(),
                    json!(source_path
                        .as_ref()
                        .map(|p| p.to_string_lossy().to_string())),
                );
                load_extra.insert("script_index".into(), json!(info.script_index));
                load_extra.insert("script_name".into(), json!(info.script_name));
                load_extra.insert(
                    "save_point_index".into(),
                    json!(info.save_point_index),
                );
                load_extra.insert(
                    "save_table_index".into(),
                    json!(info.save_table_index),
                );
                load_extra.insert("resume_offset".into(), json!(info.resume_offset));
                load_extra.insert("variables_restored".into(), json!(info.variables_restored));
                load_extra.insert("command_ids_count".into(), json!(info.command_ids.len()));
                load_extra.insert(
                    "legacy_auto_fallback".into(),
                    json!(info.legacy_auto_fallback),
                );
                self.runtime.vm.add_diagnostic(
                    "app.original_slot_loaded",
                    format!(
                        "loaded original build-D save {} for {} slot {slot} read-only (script_index={}, save_point_index={}, resume_offset=0x{:X}, opcode policy direct={}, legacy_auto_fallback={}, variables={}, command_ids={})",
                        entry.filename,
                        family.as_str(),
                        info.script_index,
                        info.save_point_index,
                        info.resume_offset,
                        !info.legacy_auto_fallback,
                        info.legacy_auto_fallback,
                        info.variables_restored,
                        info.command_ids.len()
                    ),
                    "info",
                    load_extra.clone(),
                );
                self.runtime.vm.emit("original_save_slot_loaded", load_extra.clone());
                let message = format!(
                    "loaded {} slot {slot}: {} ({}) [original read-only]",
                    family.as_str(),
                    entry.dat.title,
                    entry.timestamp
                );
                self.log_diagnostic("app.slot_loaded", message, "info");
                let mut load_event = Map::new();
                load_event.insert("slot".into(), json!(slot));
                load_event.insert("family".into(), json!(family.as_str()));
                load_event.insert("origin".into(), json!("original"));
                load_event.insert("read_only".into(), json!(true));
                load_event.insert("source_filename".into(), json!(entry.filename));
                self.runtime.vm.emit("load_slot", load_event);
                self.save_load_state.queue_post_load();
                self.emit_save_load_event(
                    "load_queued_after",
                    Map::from_iter([
                        ("slot".to_string(), json!(slot)),
                        ("family".to_string(), json!(family.as_str())),
                        ("origin".to_string(), json!("original")),
                        ("read_only".to_string(), json!(true)),
                        ("queued_scene".to_string(), json!("after load")),
                    ]),
                );
                let timestamp = entry.timestamp.clone();
                let cleanup = self.runtime.complete_post_load(timestamp);
                self.log(format!(
                    "load-after state={} progress={}/{} cleanup={} (original source)",
                    cleanup.state, cleanup.progress, cleanup.target, cleanup.cleanup_runs
                ));
                self.error = None;
                self.runtime.last_error = None;
                if self.title_menu_active {
                    self.title_menu_active = false;
                    self.title_menu_message = None;
                    self.last_title_hits.clear();
                    self.log("title: continue loaded original save slot; starting game");
                }
                self.finish_save_load_modal_flags(false, "load_committed");
                self.close_system_menu();
                true
            }
            Err(exc) => {
                let message = format!(
                    "failed to load original {} slot {slot}: {exc}",
                    family.as_str()
                );
                let mut extra = Map::new();
                extra.insert("slot".into(), json!(slot));
                extra.insert("family".into(), json!(family.as_str()));
                extra.insert("origin".into(), json!("original"));
                extra.insert(
                    "source_filename".into(),
                    json!(source_path
                        .as_ref()
                        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))),
                );
                extra.insert("reason".into(), json!(exc.to_string()));
                self.runtime.vm.add_diagnostic(
                    "app.original_slot_load_failed",
                    message.clone(),
                    "warning",
                    extra,
                );
                let mut details = Map::new();
                details.insert("kind".into(), json!(family.as_str()));
                details.insert("slot".into(), json!(slot));
                details.insert(
                    "path".into(),
                    json!(source_path.as_ref().map(|p| p.to_string_lossy().into_owned())),
                );
                details.insert("error".into(), json!(message));
                let text = MessageId::Load.text().to_string();
                self.system_message = Some(text.clone());
                self.save_load_error_prompt = Some(text.clone());
                self.save_load_state.request_error(text.clone());
                self.enter_v58_error_prompt();
                self.log(message.clone());
                self.runtime.vm.emit(
                    "save_load_error",
                    Map::from_iter([
                        ("operation".to_string(), json!("load")),
                        ("slot".to_string(), json!(slot)),
                        ("family".to_string(), json!(family.as_str())),
                        ("origin".to_string(), json!("original")),
                        ("message".to_string(), json!(message)),
                    ]),
                );
                self.show_message(MessageId::Load, text, AfterMessage::SaveLoad, details);
                false
            }
        }
    }

    pub(super) fn load_slot_family_now(&mut self, family: SlotFamily, slot: u32) -> bool {
        self.absorb_persistence_diagnostics();
        self.invalidate_slot_entries_cache();
        // Sound what is pending, so that the load's own events stand apart.
        self.process_audio_events();
        let audio_before = self.runtime.vm.audio_state.clone();
        let v58 = self.save_load_uses_v58();
        let native_exists = if v58 {
            self.save_store
                .slot_path_for_v58(family, slot)
                .map(|path| path.is_file())
                .unwrap_or(false)
        } else {
            self.save_store
                .slot_path_for_v57(family, slot)
                .map(|path| path.is_file())
                .unwrap_or(false)
        };
        let original_exists = v58
            && self
                .save_store
                .original_dat_path_for(family, slot)
                .map(|path| path.is_file())
                .unwrap_or(false);
        if v58 && !native_exists && original_exists {
            let loaded = self.load_original_slot(family, slot);
            if !loaded {
                self.keep_audio_after_failed_load(audio_before);
            }
            return loaded;
        }
        let load_result = if v58 {
            self.save_store
                .load_runtime_slot_family_v58(family, &mut self.runtime, slot)
        } else {
            self.save_store
                .load_runtime_slot_family_v57(family, &mut self.runtime, slot)
        };
        match load_result {
            Ok(loaded) => {
                self.backlog.clear();
                self.backlog_voices.clear();
                let saved_app_state = loaded.app_state.clone();
                let had_app_state = saved_app_state.is_some();
                if let Some(app) = saved_app_state.as_ref() {
                    let history = app.get("backlog").and_then(Value::as_array);
                    if let Some(items) = history.filter(|_| self.saves_history()) {
                        self.backlog = items.iter().filter_map(BacklogEntry::from_json).collect();
                        self.backlog_voices = vec![Vec::new(); self.backlog.len()];
                    }
                    if let Some(tab) = app.get("save_load_tab").and_then(Value::as_str) {
                        self.save_load_tab = match tab {
                            "quick" => SaveLoadTab::Quick,
                            "auto" => SaveLoadTab::Auto,
                            _ => SaveLoadTab::Normal,
                        };
                        self.save_load_state.tab = self.save_load_tab;
                    }
                    if let Some(page) = app.get("save_load_page").and_then(Value::as_u64) {
                        self.save_load_page.set_page(page as u8);
                    }
                    if let Some(items) = app.get("read_command_ids").and_then(Value::as_array) {
                        self.add_read_ids(
                            items
                                .iter()
                                .filter_map(Value::as_u64)
                                .filter_map(|v| u32::try_from(v).ok()),
                        );
                    }
                }
                if v58 {
                    // Clamp restored page/tab consistently with the v5.8
                    // 50-page model; quick/auto always use page 0.
                    if !had_app_state {
                        self.save_load_tab = SaveLoadTab::Normal;
                        self.save_load_state.tab = SaveLoadTab::Normal;
                    }
                    let pages = if self.save_load_tab == SaveLoadTab::Normal {
                        let layout = self.save_load_layout_pack();
                        layout.page_count.max(1)
                    } else {
                        self.save_load_page.set_page(0);
                        1
                    };
                    self.set_save_load_page_limit(pages);
                    if self.save_load_tab == SaveLoadTab::Normal {
                        let page = (self.save_load_page.page() as usize).min(pages - 1) as u8;
                        self.save_load_page.set_page(page);
                    }
                    let key = self.save_load_config_pack().new_flag_key;
                    if self.save_load_config_pack().reset_new_on
                        != crate::ui_pack::NewFlagResetPolicy::Never
                    {
                        if let Err(exc) = self
                            .save_store
                            .set_slot_metadata_flag_v58(family, slot, &key, false)
                        {
                            self.log(format!(
                                "warning: could not clear NEW flag for {} slot {slot}: {exc}",
                                family.as_str()
                            ));
                        } else {
                            self.runtime.vm.emit(
                                "save_new_flag",
                                Map::from_iter([
                                    ("slot".to_string(), json!(slot)),
                                    ("family".to_string(), json!(family.as_str())),
                                    ("key".to_string(), json!(key)),
                                    ("is_new".to_string(), json!(false)),
                                ]),
                            );
                        }
                    }
                } else {
                    self.save_load_tab = SaveLoadTab::Normal;
                    self.save_load_state.tab = SaveLoadTab::Normal;
                }
                self.finish_save_load_modal_flags(false, "load_committed");
                self.settle_loaded_state("load_slot");
                let restored_explicit_selection = if let Some(app) = saved_app_state.as_ref() {
                    self.restore_selection_from_app_state(app)
                } else {
                    false
                };
                let has_explicit_selection_metadata = saved_app_state
                    .as_ref()
                    .and_then(|app| app.get("selection"))
                    .is_some_and(|value| !value.is_null());
                let restored_explicit_map = if let Some(app) = saved_app_state.as_ref() {
                    self.restore_map_from_app_state(app)
                } else {
                    false
                };
                let has_explicit_map_metadata = saved_app_state
                    .as_ref()
                    .and_then(|app| app.get("map"))
                    .is_some_and(|value| !value.is_null());
                if !restored_explicit_selection
                    && !restored_explicit_map
                    && !has_explicit_selection_metadata
                    && !has_explicit_map_metadata
                {
                    // Older own-format saves captured while a screen was open
                    // predate explicit app_state metadata. Recover them from
                    // the saved script position when it is still at the call.
                    if !self.restore_implicit_pending_selection_from_loaded_state() {
                        self.restore_implicit_pending_map_from_loaded_state();
                    }
                }
                self.animation_fps = self.runtime.animation_fps;
                let message = if family == SlotFamily::Normal {
                    format!(
                        "loaded slot {slot}: {} ({})",
                        loaded.metadata.title, loaded.metadata.date
                    )
                } else {
                    format!(
                        "loaded {} slot {slot}: {} ({})",
                        family.as_str(),
                        loaded.metadata.title,
                        loaded.metadata.date
                    )
                };
                self.log_diagnostic("app.slot_loaded", message, "info");
                self.runtime.vm.emit(
                    "load_slot",
                    Map::from_iter([
                        ("slot".to_string(), json!(slot)),
                        ("family".to_string(), json!(family.as_str())),
                    ]),
                );
                self.save_load_state.queue_post_load();
                self.emit_save_load_event(
                    "load_queued_after",
                    Map::from_iter([
                        ("slot".to_string(), json!(slot)),
                        ("family".to_string(), json!(family.as_str())),
                        ("queued_scene".to_string(), json!("after load")),
                    ]),
                );
                let timestamp = loaded.metadata.date.clone();
                let restored_audio = self.runtime.vm.audio_state.clone();
                let cleanup = self.runtime.complete_post_load(timestamp);
                self.log(format!(
                    "load-after state={} progress={}/{} cleanup={}",
                    cleanup.state, cleanup.progress, cleanup.target, cleanup.cleanup_runs
                ));
                self.stop_audio_for_load();
                self.reestablish_loaded_looping_audio(restored_audio);
                // A reopened selection screen starts its own track, also for
                // saves that do not hold it.
                if self.selection_screen.is_some() {
                    self.enter_screen_music(MusicScreenKind::Selection);
                }
                if self.map_screen.is_some() {
                    self.enter_screen_music(MusicScreenKind::Map);
                }
                self.error = None;
                self.runtime.last_error = None;
                if self.title_menu_active {
                    self.title_menu_active = false;
                    self.title_menu_message = None;
                    self.last_title_hits.clear();
                    self.log("title: continue loaded save slot; starting game");
                }
                self.close_system_menu();
                true
            }
            Err(exc) => {
                self.keep_audio_after_failed_load(audio_before);
                let message = format!("failed to load {} slot {slot}: {exc}", family.as_str());
                self.report_slot_failure("load", "app.slot_load_failed", family, slot, message);
                false
            }
        }
    }

    pub(super) fn delete_slot_family_now(&mut self, family: SlotFamily, slot: u32) {
        self.absorb_persistence_diagnostics();
        self.invalidate_slot_entries_cache();
        let v58 = self.save_load_uses_v58();
        let native_path = self.slot_path_for_current_mode(family, slot);
        let native_existed = native_path
            .as_ref()
            .map(|path| path.is_file())
            .unwrap_or(false);
        let original_files_exist = v58 && self.original_slot_files_exist(family, slot);
        if v58 && !native_existed && original_files_exist {
            if !self.save_store.original_save_delete {
                self.report_original_delete_blocked(family, slot);
                self.emit_save_load_event(
                    "original_delete_blocked",
                    Map::from_iter([
                        ("slot".to_string(), json!(slot)),
                        ("family".to_string(), json!(family.as_str())),
                    ]),
                );
                self.invalidate_slot_entries_cache();
                return;
            }
            match self.save_store.delete_original_slot_files(family, slot) {
                Ok(result) => {
                    let message = if result.deleted {
                        format!(
                            "deleted original {} slot {slot} file(s): {}",
                            family.as_str(),
                            result.removed_files.join(", ")
                        )
                    } else {
                        format!("original {} slot {slot} had no files to delete", family.as_str())
                    };
                    self.system_message = Some(if result.deleted {
                        MessageId::Deleted.with_number(slot)
                    } else {
                        MessageId::SlotEmpty.with_number(slot)
                    });
                    self.log(message.clone());
                    self.runtime.vm.add_diagnostic(
                        if result.deleted {
                            "app.original_slot_deleted"
                        } else {
                            "app.slot_delete_noop"
                        },
                        message,
                        "info",
                        Map::from_iter([
                            ("slot".to_string(), json!(slot)),
                            ("family".to_string(), json!(family.as_str())),
                            ("removed_files".to_string(), json!(result.removed_files)),
                        ]),
                    );
                    self.runtime.vm.emit(
                        "original_save_deleted",
                        Map::from_iter([
                            ("slot".to_string(), json!(slot)),
                            ("family".to_string(), json!(family.as_str())),
                            ("deleted".to_string(), json!(result.deleted)),
                            ("blocked_read_only".to_string(), json!(false)),
                            ("removed_files".to_string(), json!(result.removed_files)),
                        ]),
                    );
                    self.runtime.vm.emit(
                        "delete_slot",
                        Map::from_iter([
                            ("slot".to_string(), json!(slot)),
                            ("family".to_string(), json!(family.as_str())),
                            ("existed".to_string(), json!(result.deleted)),
                            ("origin".to_string(), json!("original")),
                        ]),
                    );
                }
                Err(exc) => {
                    let message =
                        format!("failed to delete original {} slot {slot}: {exc}", family.as_str());
                    self.report_slot_failure(
                        "delete",
                        "app.slot_delete_failed",
                        family,
                        slot,
                        message,
                    );
                }
            }
            self.invalidate_slot_entries_cache();
            return;
        }
        let delete_result = if v58 {
            self.save_store.delete_slot_family_v58(family, slot)
        } else {
            // The page stays listed when its last save goes.
            if family == SlotFamily::Normal {
                self.older_keep_current_page();
            }
            self.save_store.delete_slot_family_v57(family, slot)
        };
        match delete_result {
            Ok(existed) => {
                let message = match (existed, family == SlotFamily::Normal) {
                    (true, true) => format!("deleted slot {slot}"),
                    (false, true) => format!("slot {slot} was empty"),
                    (true, false) => format!("deleted {} slot {slot}", family.as_str()),
                    (false, false) => format!("{} slot {slot} was empty", family.as_str()),
                };
                self.system_message = Some(if existed {
                    MessageId::Deleted.with_number(slot)
                } else {
                    MessageId::SlotEmpty.with_number(slot)
                });
                self.log(message.clone());
                self.runtime.vm.add_diagnostic(
                    if existed {
                        "app.slot_deleted"
                    } else {
                        "app.slot_delete_noop"
                    },
                    message,
                    "info",
                    Map::new(),
                );
                self.runtime.vm.emit(
                    "delete_slot",
                    Map::from_iter([
                        ("slot".to_string(), json!(slot)),
                        ("family".to_string(), json!(family.as_str())),
                        ("existed".to_string(), json!(existed)),
                        ("origin".to_string(), json!("native")),
                    ]),
                );
                if v58 && existed && original_files_exist {
                    self.runtime.vm.add_diagnostic(
                        "app.original_slot_preserved_after_native_delete",
                        format!(
                            "deleted native {} slot {slot} JSON/PNG only; original build-D files remain untouched and surface as an original-only read-only slot",
                            family.as_str()
                        ),
                        "info",
                        Map::new(),
                    );
                }
                let count = self.system_menu_options().len();
                if count > 0 {
                    self.system_selected_index = self.system_selected_index.min(count - 1);
                }
            }
            Err(exc) => {
                let message = format!("failed to delete {} slot {slot}: {exc}", family.as_str());
                self.report_slot_failure("delete", "app.slot_delete_failed", family, slot, message);
            }
        }
        self.invalidate_slot_entries_cache();
    }
}
