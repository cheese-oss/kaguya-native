use super::messages::AfterMessage;
use super::*;

impl InteractiveApp {
    pub(super) fn title_is_newer(&self) -> bool {
        self.runtime.game().params.version >= (5, 8)
    }

    pub(super) fn quick_slot_count_current(&self) -> u32 {
        quick_slot_count(self.runtime.game().params.version)
    }

    /// Quick-load confirmation option (env.ini seventh option flag; default off).
    pub fn quick_load_confirmation_enabled(&self) -> bool {
        if let Some(value) = self.quick_state.confirm_override {
            return value;
        }
        if let Some(settings) = self.env_settings.as_ref() {
            return settings.confirm_quick_load;
        }
        if let Some(env) = self.legacy_env.as_ref() {
            return env.confirm_quick_load();
        }
        false
    }

    /// Change the quick-load confirmation option in memory and, when an
    /// env.ini was parsed, in its seventh option-flag byte.
    pub fn set_quick_load_confirmation(&mut self, enabled: bool) {
        self.quick_state.confirm_override = Some(enabled);
        if let Some(env) = self.legacy_env.as_mut() {
            env.tail.confirm_switches[3] = u8::from(enabled);
        }
        if let Some(settings) = self.env_settings.as_mut() {
            settings.confirm_quick_load = enabled;
        }
        self.persist_legacy_env_if_loaded();
    }

    pub fn quick_load_header(&self) -> Option<[u8; 32]> {
        self.quick_state.header
    }

    pub fn quick_load_dialog(&self) -> Option<&QuickLoadDialogState> {
        self.quick_state.dialog.as_ref()
    }

    pub(super) fn initialize_quick_save_state(&mut self) {
        let version = self.runtime.game().params.version;
        let count = quick_slot_count(version);
        let save_dir = self.save_store.save_dir.clone();
        let header = self
            .save_store
            .original_save_banner
            .or(self.quick_state.header)
            .or_else(|| discover_quick_header(&save_dir, version))
            .or_else(|| {
                self.save_store
                    .discover_original_export_banner()
                    .map(|(header, _)| header)
            });
        self.quick_state.header = header;
        if version >= (5, 8) {
            // Newer titles rebuild the cursor at startup and never read/write
            // sosf.ini.
            self.quick_load_cursor = header
                .and_then(|h| scan_latest_quick_slot(&save_dir, version, &h))
                .map(|slot| slot as usize);
            self.quick_state.legacy_sosf_state = None;
            self.quick_state.legacy_sosf_dirty = false;
            return;
        }
        // Older titles keep the cursor in sosf.ini; rebuild from save files
        // when it cannot be loaded and write it again at exit.
        match read_sosf_ini_state(&save_dir) {
            Ok(Some(mut state)) => {
                if state.quick_cursor >= 0 && state.quick_cursor as u32 >= count {
                    let rebuilt = header
                        .and_then(|h| scan_latest_quick_slot(&save_dir, version, &h));
                    state.set_quick_cursor(rebuilt);
                }
                self.quick_load_cursor = state.quick_cursor_slot().map(|slot| slot as usize);
                self.quick_state.legacy_sosf_state = Some(state);
                self.quick_state.legacy_sosf_dirty = true;
            }
            _ => {
                let rebuilt = header
                    .and_then(|h| scan_latest_quick_slot(&save_dir, version, &h));
                self.quick_load_cursor = rebuilt.map(|slot| slot as usize);
                self.quick_state.legacy_sosf_state = Some(SosfIniState::rebuilt(rebuilt));
                self.quick_state.legacy_sosf_dirty = true;
            }
        }
    }

    fn sync_legacy_sosf_cursor(&mut self) {
        let Some(state) = self.quick_state.legacy_sosf_state.as_mut() else {
            return;
        };
        state.set_quick_cursor(self.quick_load_cursor.map(|slot| slot as u32));
        self.quick_state.legacy_sosf_dirty = true;
    }

    pub(super) fn write_legacy_sosf_if_needed(&mut self) {
        if self.runtime.game().params.version >= (5, 8) {
            return;
        }
        if !self.quick_state.legacy_sosf_dirty {
            return;
        }
        let Some(mut state) = self.quick_state.legacy_sosf_state.clone() else {
            return;
        };
        state.set_quick_cursor(self.quick_load_cursor.map(|slot| slot as u32));
        let path = self.save_store.save_dir.join("sosf.ini");
        match write_sosf_ini_atomic(&path, &state) {
            Ok(()) => {
                self.quick_state.legacy_sosf_dirty = false;
                if let Some(current) = self.quick_state.legacy_sosf_state.as_mut() {
                    current.quick_cursor = state.quick_cursor;
                }
            }
            Err(exc) => {
                self.log(format!("sosf.ini write failed: {exc}"));
            }
        }
    }

    fn quick_header_for_write(&mut self) -> [u8; 32] {
        if let Some(header) = self
            .quick_state
            .header
            .or(self.save_store.original_save_banner)
        {
            self.quick_state.header = Some(header);
            return header;
        }
        let version = self.runtime.game().params.version;
        if let Some(header) = discover_quick_header(&self.save_store.save_dir, version)
            .or_else(|| {
                self.save_store
                    .discover_original_export_banner()
                    .map(|(header, _)| header)
            })
        {
            self.quick_state.header = Some(header);
            return header;
        }
        let header = default_quick_save_header();
        self.quick_state.header = Some(header);
        header
    }

    pub(super) fn current_read_command_ids(&self) -> Vec<u32> {
        let mut out = Vec::new();
        let mut seen = BTreeSet::new();
        for id in &self.read_command_ids_order {
            if seen.insert(*id) {
                out.push(*id);
            }
        }
        out.extend(self.read_rows().into_iter().filter(|id| seen.insert(*id)));
        if out.is_empty() {
            for id in &self.runtime.original_read_command_ids {
                if seen.insert(*id) {
                    out.push(*id);
                }
            }
        }
        out
    }

    fn build_quick_save_dat(&mut self, slot_zero: usize) -> Result<OriginalSaveDat, String> {
        let header = self.quick_header_for_write();
        let script_index_i32 = self
            .runtime
            .vm
            .script_index
            .ok_or_else(|| "runtime has no active script_index".to_string())?;
        let script_index = u32::try_from(script_index_i32)
            .map_err(|_| format!("negative script_index {script_index_i32}"))?;
        let file_count = self
            .runtime
            .game()
            .params
            .file_table.len();
        if script_index as usize >= file_count {
            return Err(format!(
                "script_index {script_index} outside Files table length {file_count}"
            ));
        }
        let mut script_diags = Vec::new();
        let script = self
            .runtime
            .game()
            .load_script_by_files_index(script_index_i32, Some(&mut script_diags))
            .map_err(|exc| format!("could not load Files[{script_index}]: {exc}"))?;
        self.runtime.vm.diagnostics.extend(script_diags);
        let offsets = script
            .segment("[SAVE]")
            .map(|segment| segment.offsets.clone())
            .unwrap_or_default();
        let restart_index = ScriptVariable::ResumePosition.index(&self.runtime.vm.vars.layout) as i32;
        let resume_position = if restart_index >= 0 {
            self.runtime.vm.vars.get(i64::from(restart_index)).ok()
        } else if self.runtime.vm.vars.layout.name == "new_cd" {
            self.runtime.vm.vars.get(54).ok()
        } else {
            None
        };
        let mut effective_restart = resume_position;
        let mut effective_position = self.runtime.vm.current_position;
        if self.runtime.selection_menu.entered || self.runtime.map_call_active {
            if let Some(pos) = resolve_modal_export_save_point_offset(
                &offsets,
                self.runtime.vm.last_save_point_position,
                self.runtime.vm.current_position,
            ) {
                effective_restart = Some(pos as i32);
                effective_position = pos as usize;
            }
        }
        // A choice is saved as itself, not as the text line before it.
        let mut export_family = SlotFamily::Quick;
        if let Some(pos) = self.runtime
            .vm
            .shown_choice_offset()
            .filter(|&pos| offsets.contains(&(pos as u32)))
        {
            effective_restart = Some(pos as i32);
            effective_position = pos;
            export_family = SlotFamily::Normal;
        }
        let resolution = resolve_original_export_save_point(
            &offsets,
            effective_restart,
            effective_position,
            export_family,
        )
        .map_err(|exc| exc.to_string())?;
        let snapshot = self.runtime.vm.vars.snapshot();
        let mut variables = [0i32; crate::quick_save::QUICK_SAVE_VARIABLE_COUNT];
        let copied = snapshot
            .len()
            .min(crate::quick_save::QUICK_SAVE_VARIABLE_COUNT);
        variables[..copied].copy_from_slice(&snapshot[..copied]);
        let slot_one = u32::try_from(slot_zero + 1).unwrap_or(1);
        let metadata = self.quick_save_metadata(slot_one);
        let title = metadata.title.clone();
        let comment = metadata.comment.clone().unwrap_or_default();
        let command_ids = self.current_read_command_ids();
        let seed = self
            .save_store
            .original_save_seed
            .unwrap_or_else(|| (0x1234u32.wrapping_add(slot_one)) & 0x7FFF);
        OriginalSaveDat::from_text(
            header,
            seed,
            &title,
            &comment,
            script_index,
            resolution.save_point_index,
            &variables,
            command_ids,
        )
        .map_err(|exc| exc.to_string())
    }

    /// Metadata of a quick save to the 1-based `slot`, for both of its files.
    fn quick_save_metadata(&mut self, slot: u32) -> crate::persistence::SlotMetadata {
        let mut metadata = crate::persistence::metadata_from_runtime_with_epoch(
            &mut self.runtime,
            slot,
            self.wall_clock_epoch,
        );
        crate::persistence::apply_generated_title(&mut metadata, SlotFamily::Quick, slot);
        metadata
    }

    fn write_native_quick_sidecar(&mut self, slot_zero: usize) {
        let slot_one = (slot_zero + 1) as u32;
        let metadata = self.quick_save_metadata(slot_one);
        let state = self.runtime.snapshot();
        let app_state = self.app_saved_state_json();
        let result = if self.runtime.game().params.version >= (5, 8) {
            self.save_store.save_slot_family_v58(
                SlotFamily::Quick,
                slot_one,
                &state,
                metadata,
                Some(&app_state),
                None,
            )
        } else {
            self.save_store.save_slot_family(
                SlotFamily::Quick,
                slot_one,
                &state,
                metadata,
                Some(&app_state),
                None,
            )
        };
        if let Err(exc) = result {
            self.log(format!(
                "warning: native quick-save sidecar slot {slot_one} could not be written: {exc}"
            ));
        }
    }

    pub(super) fn execute_quick_save_to(&mut self, slot_zero: usize) -> bool {
        let previous = self.quick_load_cursor;
        self.quick_load_cursor = Some(slot_zero);
        self.sync_legacy_sosf_cursor();
        let version = self.runtime.game().params.version;
        let save_thumbnails = self
            .env_settings
            .as_ref()
            .map(|settings| settings.save_thumbnails)
            .unwrap_or(true);
        let thumbnail_frame = if save_thumbnails {
            self.whole_line_frame()
                .or_else(|| self.uncovered_frame().cloned())
                .or_else(|| self.runtime.last_rendered_frame.clone())
        } else {
            None
        };
        let result: Result<(), String> = (|| {
            let dat = self.build_quick_save_dat(slot_zero)?;
            let filename = quick_slot_filename(slot_zero as u32, version)
                .map_err(|exc| exc.to_string())?;
            let path = self.save_store.save_dir.join(filename);
            write_quick_save_dat_atomic(&path, &dat).map_err(|exc| exc.to_string())?;
            if let Some(frame) = thumbnail_frame.as_ref() {
                let bytes = encode_original_bmp_frame(frame).map_err(|exc| exc.to_string())?;
                let bmp_path = path.with_extension("bmp");
                let tmp = bmp_path.with_file_name(format!(
                    ".{}.{}.tmp",
                    bmp_path
                        .file_name()
                        .and_then(|name| name.to_str())
                        .unwrap_or("qsave.bmp"),
                    std::process::id()
                ));
                if let Err(exc) = std::fs::write(&tmp, &bytes) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(exc.to_string());
                }
                if let Err(exc) = std::fs::rename(&tmp, &bmp_path) {
                    let _ = std::fs::remove_file(&tmp);
                    return Err(exc.to_string());
                }
            }
            Ok(())
        })();
        let slot_one = slot_zero + 1;
        match result {
            Ok(()) => {
                self.sync_legacy_sosf_cursor();
                self.write_native_quick_sidecar(slot_zero);
                self.write_unread_ini();
                self.invalidate_slot_entries_cache();
                let message = format!(
                    "saved quick slot {slot_one} (qsave{slot_one:02}.dat)"
                );
                // A successful quick save is silent: no message, pop-up,
                // icon or picture change anywhere.
                self.log_diagnostic("app.quick_save_saved", message, "info");
                self.runtime.vm.emit(
                    "quick_save",
                    Map::from_iter([
                        ("action".to_string(), json!("saved")),
                        ("slot".to_string(), json!(slot_one)),
                        ("cursor".to_string(), json!(slot_zero)),
                    ]),
                );
                self.emit_save_load_event(
                    "saved",
                    Map::from_iter([
                        ("slot".to_string(), json!(slot_one)),
                        ("family".to_string(), json!("quick")),
                    ]),
                );
                true
            }
            Err(exc) => {
                self.quick_load_cursor = previous;
                self.sync_legacy_sosf_cursor();
                let message = format!("quick save failed: {exc}");
                let text = MessageId::QuickSave.text().to_string();
                self.system_message = Some(text.clone());
                self.log_diagnostic("app.quick_save_failed", message.clone(), "warning");
                let mut details = Map::new();
                details.insert("kind".into(), json!("quick"));
                details.insert("slot".into(), json!(slot_one));
                details.insert(
                    "path".into(),
                    json!(quick_slot_filename(slot_zero as u32, version)
                        .ok()
                        .map(|name| self.save_store.save_dir.join(name))),
                );
                details.insert("error".into(), json!(exc));
                self.runtime.vm.emit(
                    "quick_save",
                    Map::from_iter([
                        ("action".to_string(), json!("failed")),
                        ("slot".to_string(), json!(slot_one)),
                        ("cursor".to_string(), json!(slot_zero)),
                        ("message".to_string(), json!(exc)),
                    ]),
                );
                self.show_message(MessageId::QuickSave, text, AfterMessage::Stay, details);
                false
            }
        }
    }

    pub fn quick_save(&mut self) -> bool {
        if self.scene_replay_running() {
            return false;
        }
        let family = SlotFamily::Quick;
        let slot_count = self.quick_slot_count_current();
        let target = next_quick_slot(
            self.quick_load_cursor.map(|slot| slot as u32),
            slot_count,
        )
        .unwrap_or(0);
        let confirm_quick_save = self
            .env_settings
            .as_ref()
            .map(|settings| settings.confirm_quick_save)
            .unwrap_or(false);
        if confirm_quick_save {
            self.pending_family = family;
            self.pending_slot = Some(target + 1);
            self.quick_state.pending_quick_save_slot = Some(target as usize);
            self.save_load_state
                .request_quick_save_overwrite_confirm(target + 1);
            self.open_system_page(SystemPage::ConfirmQuickSave, 0);
            self.pending_family = family;
            self.pending_slot = Some(target + 1);
            self.quick_state.pending_quick_save_slot = Some(target as usize);
            self.pending_save = None;
            self.pending_save_key = None;
            self.runtime.vm.emit(
                "quick_save",
                Map::from_iter([
                    ("action".to_string(), json!("confirm_overwrite")),
                    ("slot".to_string(), json!(target + 1)),
                ]),
            );
            self.log("quick save: confirmation opened");
            false
        } else {
            self.execute_quick_save_to(target as usize)
        }
    }

    fn validate_quick_save_dat(&self, dat: &OriginalSaveDat) -> Result<(), String> {
        let script_index_i32 = i32::try_from(dat.script_index)
            .map_err(|_| format!("script_index {} exceeds i32 range", dat.script_index))?;
        let file_count = self
            .runtime
            .game()
            .params
            .file_table.len();
        if script_index_i32 < 0 || script_index_i32 as usize >= file_count {
            return Err(format!(
                "script_index {} outside Files table length {file_count}",
                dat.script_index
            ));
        }
        let mut script_diags = Vec::new();
        let script = self
            .runtime
            .game()
            .load_script_by_files_index(script_index_i32, Some(&mut script_diags))
            .map_err(|exc| format!("could not load script: {exc}"))?;
        let offsets = script
            .segment("[SAVE]")
            .map(|segment| segment.offsets.clone())
            .unwrap_or_default();
        let restart_index = ScriptVariable::ResumePosition.index(&self.runtime.vm.vars.layout) as i32;
        let resume_position = if restart_index >= 0 {
            dat.variables.get(restart_index as usize).copied()
        } else if self.runtime.vm.vars.layout.name == "new_cd" {
            dat.variables.get(54).copied()
        } else {
            None
        };
        let opcode_by_offset: std::collections::HashMap<u32, u16> = script
            .instructions
            .iter()
            .filter_map(|instruction| {
                u32::try_from(instruction.file_offset)
                    .ok()
                    .map(|offset| (offset, instruction.opcode))
            })
            .collect();
        resolve_original_import_save_point_with_script(
            &offsets,
            dat.save_point_index,
            resume_position,
            SlotFamily::Quick,
            |offset| opcode_by_offset.get(&offset).copied(),
        )
        .map_err(|exc| exc.to_string())?;
        Ok(())
    }

    fn show_quick_load_error(&mut self, error: QuickLoadError) {
        let message = error.message().to_string();
        let detail = error.detail().unwrap_or("").to_string();
        let error_kind = error.code().to_string();
        let action = match error {
            QuickLoadError::NoQuickSave => "missing",
            QuickLoadError::QuickLoadFailed(_) => "failed",
        };
        let cursor = self.quick_load_cursor;
        self.last_quick_load_error = Some(error.clone());
        self.quick_state.dialog = Some(QuickLoadDialogState::Error(error));
        self.quick_state.pending_title_load = None;
        self.title_closing_transition_remaining = 0;
        self.pending_family = SlotFamily::Quick;
        self.pending_slot = cursor.map(|slot| (slot + 1) as u32);
        self.open_system_page(SystemPage::SaveLoadError, 0);
        self.pending_family = SlotFamily::Quick;
        self.pending_slot = cursor.map(|slot| (slot + 1) as u32);
        self.system_message = Some(message.clone());
        self.log(if detail.is_empty() {
            format!("quick load: {message}")
        } else {
            format!("quick load: {message}: {detail}")
        });
        self.runtime.vm.emit(
            "quick_load",
            Map::from_iter([
                ("action".to_string(), json!(action)),
                ("slot".to_string(), json!(cursor.map(|s| s + 1))),
                ("message".to_string(), json!(message)),
                ("error_kind".to_string(), json!(error_kind)),
                ("detail".to_string(), json!(detail)),
            ]),
        );
        self.runtime.vm.add_diagnostic(
            if action == "missing" {
                "app.quick_load_missing"
            } else {
                "app.quick_load_failed"
            },
            if detail.is_empty() {
                message
            } else {
                format!("{message}: {detail}")
            },
            "warning",
            Map::new(),
        );
        let mut details = Map::new();
        details.insert("kind".into(), json!("quick"));
        details.insert("slot".into(), json!(cursor.map(|slot| slot + 1)));
        let version = self.runtime.game().params.version;
        details.insert(
            "path".into(),
            json!(cursor
                .and_then(|slot| quick_slot_filename(slot as u32, version).ok())
                .map(|name| self.save_store.save_dir.join(name))),
        );
        details.insert("error".into(), json!(detail));
        let id = if action == "missing" {
            MessageId::QuickNone
        } else {
            MessageId::QuickLoad
        };
        self.show_message(id, id.text().into(), AfterMessage::SaveLoad, details);
    }

    fn apply_quick_save_loaded(&mut self, dat: &OriginalSaveDat, slot_zero: usize) -> bool {
        self.process_audio_events();
        let audio_before = self.runtime.vm.audio_state.clone();
        let timestamp = self.save_load_timestamp_string();
        let load_result = self.runtime.load_original_save_dat(dat, SlotFamily::Quick);
        let info = match load_result {
            Ok(info) => info,
            Err(exc) => {
                self.keep_audio_after_failed_load(audio_before);
                self.show_quick_load_error(QuickLoadError::QuickLoadFailed(exc.to_string()));
                return false;
            }
        };
        self.runtime.original_read_command_ids = dat.command_ids.clone();
        self.add_read_ids(dat.command_ids.iter().copied());
        self.backlog.clear();
        self.backlog_voices.clear();
        self.current_text_signature = None;
        self.stop_audio_and_reset_runtime_audio();
        let cleanup = self.runtime.complete_post_load(timestamp.clone());
        self.stop_audio_and_reset_runtime_audio();
        self.runtime.take_queued_scenes();
        self.log(format!(
            "load-after state={} progress={}/{} cleanup={}",
            cleanup.state, cleanup.progress, cleanup.target, cleanup.cleanup_runs
        ));
        if self.system_active {
            self.close_system_menu();
        }
        self.title_menu_active = false;
        self.title_menu_message = None;
        self.title_closing_transition_remaining = 0;
        self.title_start_pending = None;
        self.quick_state.pending_title_load = None;
        self.quick_state.dialog = None;
        self.name_dialog = None;
        self.last_name_dialog_hits.clear();
        self.last_title_hits.clear();
        self.error = None;
        self.runtime.last_error = None;
        self.runtime.ended = false;
        self.save_load_state.queued_scene = None;
        self.save_load_state.prompt = None;
        self.save_load_error_prompt = None;
        self.pending_save = None;
        self.pending_save_key = None;
        self.discard_selection_for_load("quick_load");
        self.discard_map_for_load("quick_load");
        self.reset_transient_app_state_for_play_split();
        self.sync_mode_flags_to_app();
        self.animation_fps = self.runtime.animation_fps;
        let slot_one = slot_zero + 1;
        let message = format!(
            "loaded quick slot {slot_one}: {} (script={}, save_point={})",
            dat.title, dat.script_index, dat.save_point_index
        );
        self.log_diagnostic("app.slot_loaded", message, "info");
        self.runtime.vm.add_diagnostic(
            "app.quick_save_loaded",
            format!(
                "loaded quick save qsave{:02}.dat (script_index={}, save_point_index={}, variables={}, command_ids={}, resume_offset=0x{:X})",
                slot_one,
                info.script_index,
                info.save_point_index,
                crate::quick_save::QUICK_SAVE_VARIABLE_COUNT,
                dat.command_ids.len(),
                info.resume_offset
            ),
            "info",
            Map::new(),
        );
        self.runtime.vm.emit(
            "load_slot",
            Map::from_iter([
                ("slot".to_string(), json!(slot_one)),
                ("family".to_string(), json!("quick")),
                ("origin".to_string(), json!("quick_save")),
            ]),
        );
        self.runtime.vm.emit(
            "quick_load",
            Map::from_iter([
                ("action".to_string(), json!("loaded")),
                ("slot".to_string(), json!(slot_one)),
                ("cursor".to_string(), json!(slot_zero)),
            ]),
        );
        true
    }

    pub(super) fn quick_load_direct(&mut self) -> bool {
        let version = self.runtime.game().params.version;
        let Some(slot) = self.quick_load_cursor else {
            self.show_quick_load_error(QuickLoadError::NoQuickSave);
            return false;
        };
        let filename = match quick_slot_filename(slot as u32, version) {
            Ok(name) => name,
            Err(exc) => {
                self.show_quick_load_error(QuickLoadError::QuickLoadFailed(exc.to_string()));
                return false;
            }
        };
        let Some(header) = self
            .quick_state
            .header
            .or(self.save_store.original_save_banner)
        else {
            self.show_quick_load_error(QuickLoadError::QuickLoadFailed(
                "no compatible 32-byte quick-save header is available".into(),
            ));
            return false;
        };
        self.quick_state.header = Some(header);
        let path = self.save_store.save_dir.join(&filename);
        let dat = match read_quick_save_dat(&path, &header) {
            Ok(dat) => dat,
            Err(exc) => {
                self.show_quick_load_error(QuickLoadError::QuickLoadFailed(format!(
                    "{filename}: {exc}"
                )));
                return false;
            }
        };
        if let Err(exc) = self.validate_quick_save_dat(&dat) {
            self.show_quick_load_error(QuickLoadError::QuickLoadFailed(format!(
                "{filename}: {exc}"
            )));
            return false;
        }
        if self.title_menu_active {
            self.quick_state.dialog = None;
            self.quick_state.pending_title_load = Some(Box::new((dat, slot)));
            self.title_closing_transition_remaining = TITLE_TRANSITION_FRAMES;
                self.quick_state.priority_frame = true;
            self.runtime.vm.emit(
                "quick_load",
                Map::from_iter([
                    ("action".to_string(), json!("closing")),
                    ("slot".to_string(), json!(slot + 1)),
                    ("cursor".to_string(), json!(slot)),
                ]),
            );
            self.log(format!(
                "title: quick load accepted qsave{:02}.dat; closing title over {} frame(s)",
                slot + 1,
                TITLE_TRANSITION_FRAMES
            ));
            return true;
        }
        self.apply_quick_save_loaded(&dat, slot)
    }

    pub fn quick_load(&mut self) -> bool {
        if self.scene_replay_running() {
            return false;
        }
        let family = SlotFamily::Quick;
        if self.quick_load_confirmation_enabled() {
            let cursor = self.quick_load_cursor;
            self.pending_family = family;
            self.pending_slot = cursor.map(|slot| (slot + 1) as u32);
            if let Some(slot) = cursor {
                self.save_load_state
                    .request_quick_load_confirm((slot + 1) as u32);
            }
            self.quick_state.dialog = Some(QuickLoadDialogState::Confirm);
            self.open_system_page(SystemPage::ConfirmQuickLoad, 0);
            self.pending_family = family;
            self.pending_slot = cursor.map(|slot| (slot + 1) as u32);
            self.runtime.vm.emit(
                "quick_load",
                Map::from_iter([
                    ("action".to_string(), json!("confirm")),
                    ("slot".to_string(), json!(cursor.map(|s| s + 1))),
                ]),
            );
            self.log("quick load: load confirmation opened");
            return false;
        }
        self.quick_load_direct()
    }

    pub fn quick_load_now(&mut self) -> bool {
        self.quick_load_direct()
    }

    pub(super) fn finish_title_quick_load(&mut self) {
        self.title_closing_transition_remaining = 0;
        if let Some(pending) = self.quick_state.pending_title_load.take() {
            let (dat, slot) = *pending;
            self.apply_quick_save_loaded(&dat, slot);
        }
    }

    /// Delete all quick-save `.dat`/`.bmp` files and reset the cursor to none.
    pub fn delete_all_quick_saves(&mut self) -> usize {
        let version = self.runtime.game().params.version;
        let count = quick_slot_count(version);
        let mut deleted = 0usize;
        for slot in 0..count {
            if let Ok(filename) = quick_slot_filename(slot, version) {
                let path = self.save_store.save_dir.join(filename);
                if path.is_file() && std::fs::remove_file(&path).is_ok() {
                    deleted += 1;
                }
            }
            if let Ok(filename) = quick_slot_thumbnail_filename(slot, version) {
                let path = self.save_store.save_dir.join(filename);
                if path.is_file() && std::fs::remove_file(&path).is_ok() {
                    deleted += 1;
                }
            }
        }
        // Also remove the clean-room native quick sidecar for these slots so
        // no quick-family UI entry survives a delete-all.
        for slot_zero in 0..count {
            let slot_one = slot_zero + 1;
            let family = SlotFamily::Quick;
            if let Ok(path) = self.save_store.slot_path_for(family, slot_one) {
                let _ = std::fs::remove_file(path);
            }
            if let Ok(path) = self.save_store.slot_thumbnail_path_for(family, slot_one) {
                let _ = std::fs::remove_file(path);
            }
            if self.runtime.game().params.version >= (5, 8) {
                if let Ok(path) = self.save_store.slot_path_for_v58(family, slot_one) {
                    let _ = std::fs::remove_file(path);
                }
                if let Ok(path) = self
                    .save_store
                    .slot_thumbnail_path_for_v58(family, slot_one)
                {
                    let _ = std::fs::remove_file(path);
                }
            }
        }
        self.quick_load_cursor = None;
        self.sync_legacy_sosf_cursor();
        self.invalidate_slot_entries_cache();
        deleted
    }
}
