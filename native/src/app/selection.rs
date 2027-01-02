use super::messages::AfterMessage;
use super::*;

impl InteractiveApp {
    pub fn selection_active(&self) -> bool {
        self.selection_screen.is_some()
    }

    fn selection_values(&self) -> Option<SelectionValues> {
        let screen = self.selection_screen.as_ref()?;
        Some(screen.values_at(&self.runtime.vm.vars))
    }

    fn selection_frame_size(&self) -> (i32, i32) {
        if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        }
    }

    fn emit_selection_diagnostics_now(&mut self) {
        let diagnostics = match self.selection_screen.as_mut() {
            Some(screen) => std::mem::take(&mut screen.diagnostics),
            None => Vec::new(),
        };
        if !diagnostics.is_empty() {
            self.runtime.vm.diagnostics.extend(diagnostics);
        }
    }

    /// Try to build and open the interactive status-13 selection modal from
    /// the optional title pack plus deterministic runtime asset discovery.
    /// When no pack (or an empty pack) is configured a default pack still runs
    /// generic discovery and permissive missing-variable fallback. A script's
    /// call is never passed over: it gets a screen or, when the layout is not
    /// recognised, the message saying so. Returns false only for a debug
    /// preview without usable assets, which falls back to a placeholder.
    pub(super) fn try_start_selection_screen(&mut self, preview: bool) -> bool {
        if self.selection_screen.is_some() {
            return true;
        }
        let pack = self.selection_pack.as_deref().cloned().unwrap_or_default();
        let mut build = SelectionScreen::build(self.runtime.game(), pack);
        if !preview && build.layout_recognised && build.screen.is_none() {
            build = SelectionScreen::build_with_plain_fallback(self.runtime.game(), build.pack);
        }
        let advisory_json = build.advisory.to_json();
        self.runtime.selection_advisory = Some(advisory_json.clone());
        self.runtime
            .vm
            .diagnostics
            .extend(build.diagnostics.clone());
        if !preview && !build.layout_recognised {
            self.show_selection_unshown("neither the data nor the pictures show the layout");
            return true;
        }
        let generic_no_pack = build.pack.is_empty();
        let visibility_roles_complete = build.roles.visibility_roles_complete();
        let missing_roles = build.roles.missing_roles.clone();
        let Some(mut screen) = build.screen else {
            let reason = build
                .unavailability_reason
                .clone()
                .unwrap_or_else(|| "selection assets unavailable".into());
            let mut extra = Map::new();
            extra.insert("reason".into(), json!(reason));
            extra.insert(
                "diagnostic_codes".into(),
                json!(
                    build
                        .diagnostics
                        .iter()
                        .map(|d| d.code.clone())
                        .collect::<Vec<_>>()
                ),
            );
            // Only a preview gets here: a call always has a screen by now.
            self.runtime.vm.add_diagnostic(
                "app.selection_preview_fallback",
                format!(
                    "controller status 13 selection screen unavailable: {reason}; falling back to placeholder preview"
                ),
                "warning",
                extra,
            );
            self.runtime.vm.emit(
                "selection_screen_unavailable",
                Map::from_iter([
                    ("preview".to_string(), json!(preview)),
                    ("reason".to_string(), json!(reason)),
                    ("family_prefix".to_string(), json!(build.family_prefix)),
                    ("advisory".to_string(), advisory_json),
                ]),
            );
            return false;
        };
        screen.preview = preview;
        screen.diagnostics.clear();
        screen.share_overlay_cache(self.overlay_state.command_strip_overlay_cache.clone());
        screen.set_ui_label_overlay(self.selection_label_overlay.clone());
        self.selection_preview = preview;
        self.selection_screen = Some(screen);
        self.last_selection_hits.clear();
        if !preview {
            self.enter_screen_music(MusicScreenKind::Selection);
        }
        let mut open_event = Map::new();
        open_event.insert("preview".into(), json!(preview));
        open_event.insert("generic_no_pack".into(), json!(generic_no_pack));
        open_event.insert(
            "variable_fallback".into(),
            json!(if generic_no_pack {
                "generic_discovery_no_pack"
            } else if !visibility_roles_complete {
                "partial_pack_permissive_missing_roles"
            } else {
                "exact_title_pack_roles"
            }),
        );
        open_event.insert("missing_roles".into(), json!(missing_roles));
        open_event.insert("advisory".into(), advisory_json.clone());
        open_event.insert(
            "advisory_candidate_variable_indices".into(),
            json!(
                self.selection_screen
                    .as_ref()
                    .map(|screen| screen.advisory.candidate_variable_indices.clone())
                    .unwrap_or_default()
            ),
        );
        open_event.insert(
            "advisory_role_binding_applied".into(),
            json!(
                self.selection_screen
                    .as_ref()
                    .is_some_and(|screen| screen.advisory.role_binding_applied)
            ),
        );
        if !preview {
            let enter = self.runtime.enter_selection_menu();
            open_event.insert("selection_menu".into(), enter);
            self.skip_mode = self.runtime.skip_mode_flag();
            self.auto_mode = self.runtime.auto_mode_flag();
            if let Some(screen) = self.selection_screen.as_mut() {
                screen.sync_auto_state(self.runtime.auto_flags);
            }
        } else if let Some(screen) = self.selection_screen.as_mut() {
            screen.sync_auto_state(self.runtime.auto_flags);
        }
        if let Some(screen) = self.selection_screen.as_ref() {
            open_event.insert("family_prefix".into(), json!(screen.family_prefix));
            open_event.insert(
                "base_asset".into(),
                json!(screen.assets.base.as_ref().map(|a| a.label().to_string())),
            );
            open_event.insert("cards_resolved".into(), json!(screen.assets.cards.len()));
            open_event.insert(
                "branch_backgrounds_resolved".into(),
                json!(
                    screen
                        .assets
                        .branch_backgrounds
                        .iter()
                        .filter(|b| b.is_some())
                        .count()
                ),
            );
            open_event.insert(
                "command_buttons_resolved".into(),
                json!(
                    screen
                        .assets
                        .command_strip
                        .buttons
                        .values()
                        .filter(|b| b.on.is_some() || b.off.is_some() || b.target.is_some())
                        .count()
                ),
            );
        }
        self.runtime.vm.emit("selection_screen_open", open_event);
        let source_description = if generic_no_pack {
            format!(
                "using generic vrm.arc discovery without a title pack (permissive missing-variable fallback; title-specific locks/icons unknown{})",
                if preview {
                    ""
                } else {
                    "; selection flags active"
                }
            )
        } else if !visibility_roles_complete {
            format!(
                "using a partial title pack with permissive fallback for omitted visibility variable roles (title-specific locks/icons unknown{})",
                if preview {
                    ""
                } else {
                    "; selection flags active"
                }
            )
        } else {
            format!(
                "using a title pack with exact variable mappings{}",
                if preview {
                    ""
                } else {
                    " and selection flags active"
                }
            )
        };
        self.runtime.vm.add_diagnostic(
            "selection.screen_ready",
            format!(
                "status-13 selection screen opened ({}) {source_description}; modal pauses the script VM until a selection result finishes or an external action returns",
                if preview { "preview" } else { "interactive play" }
            ),
            "info",
            Map::new(),
        );
        if !preview {
            self.log("controller status 13: interactive selection screen opened (VM paused)");
            self.note_plain_selection_controls();
        }
        true
    }

    /// One log file entry each time a screen with the plain controls opens.
    fn note_plain_selection_controls(&mut self) {
        let plain = self
            .selection_screen
            .as_ref()
            .and_then(|screen| screen.five_card.as_ref())
            .is_some_and(|five| five.plain);
        if !plain {
            return;
        }
        let mut details = self.script_details();
        details.remove("operands");
        details.insert(
            "reason".into(),
            json!("plain selection controls are used and the title's locks are not applied"),
        );
        self.log_player_message(MessageId::Silent, "stays", details);
    }

    /// Say that the selection cannot be shown; the script goes on waiting.
    fn show_selection_unshown(&mut self, reason: &str) {
        self.switch_auto_and_skip_off();
        self.waiting_text = false;
        self.menu_waiting = false;
        self.selection_unshown = true;
        self.selection_unshown_choice = 0;
        let mut details = self.script_details();
        details.insert("reason".into(), json!(reason));
        self.show_message(
            MessageId::SelectionUnshown,
            MessageId::SelectionUnshown.text().into(),
            AfterMessage::SelectionUnshown,
            details,
        );
    }

    /// Bring the box back once the load screen it led to is closed.
    pub(super) fn reopen_selection_unshown(&mut self) {
        if !self.selection_unshown
            || self.message_box.is_some()
            || self.system_active
            || self.pause_active
            || self.title_menu_active
            || self.likability_active
            || self.title_return_confirm_active
        {
            return;
        }
        self.message_box = Some(messages::PlayerBox {
            id: MessageId::SelectionUnshown,
            text: MessageId::SelectionUnshown.text().into(),
            then: AfterMessage::SelectionUnshown,
            file: None,
        });
    }

    fn forget_selection_unshown(&mut self) {
        if std::mem::take(&mut self.selection_unshown)
            && self
                .message_box
                .as_ref()
                .is_some_and(|open| open.id == MessageId::SelectionUnshown)
        {
            self.message_box = None;
        }
    }

    pub(super) fn abort_selection_for_reset(&mut self) {
        self.forget_selection_unshown();
        let Some(screen) = self.selection_screen.take() else {
            self.last_selection_hits.clear();
            self.selection_preview = false;
            return;
        };
        if !screen.preview && self.runtime.selection_menu.entered {
            let _ = self.runtime.abort_selection_interactive();
        }
        self.selection_preview = false;
        self.last_selection_hits.clear();
        self.runtime.vm.emit(
            "selection_screen_abort",
            Map::from_iter([
                ("preview".to_string(), json!(screen.preview)),
                ("result_written".to_string(), json!(false)),
            ]),
        );
    }

    /// Discard the open modal for a confirmed load. Unlike a title-return
    /// abort this never applies the old modal's exit-time flag changes and
    /// never writes a result; the caller has already installed the loaded
    /// runtime state (or is about to resume from a save point).
    pub(super) fn discard_selection_for_load(&mut self, source: &str) -> bool {
        self.forget_selection_unshown();
        let Some(screen) = self.selection_screen.take() else {
            self.last_selection_hits.clear();
            self.selection_preview = false;
            return false;
        };
        let view = match screen.view {
            crate::selection::SelectionView::Main => "main",
            crate::selection::SelectionView::Branch { .. } => "branch",
        };
        self.selection_preview = false;
        self.last_selection_hits.clear();
        self.runtime.vm.emit(
            "selection_screen_discard",
            Map::from_iter([
                ("source".to_string(), json!(source)),
                ("preview".to_string(), json!(screen.preview)),
                ("view".to_string(), json!(view)),
                ("result_written".to_string(), json!(false)),
                ("exit_flags_applied".to_string(), json!(false)),
            ]),
        );
        true
    }

    fn selection_call_at_position(&mut self, call_position: usize) -> bool {
        let Some(script) = self.runtime.vm.script.as_ref() else {
            return false;
        };
        let Some(inst) = script
            .instructions
            .iter()
            .find(|inst| inst.file_offset == call_position)
        else {
            return false;
        };
        if inst.opcode != 0x14 {
            return false;
        }
        let flags = inst
            .decoded
            .get("flags")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let field = inst
            .decoded
            .get("program_id")
            .and_then(Value::as_i64)
            .unwrap_or(0);
        let id = if flags & 0x02 != 0 {
            self.runtime
                .vm
                .vars
                .get(field)
                .ok()
                .map(i64::from)
        } else if flags & 0x01 != 0 {
            Some(field)
        } else {
            None
        };
        id == Some(14)
    }

    /// Restore a pending selection modal from a program's own-format slot.
    /// Rebuilds the screen from the current title data, keeps the saved view
    /// when valid, and never rewrites flags or writes a script variable.
    pub(super) fn restore_selection_from_app_state(&mut self, app_state: &Value) -> bool {
        let Some(sel) = app_state
            .get("selection")
            .filter(|value| value.is_object())
        else {
            return false;
        };
        if sel.get("active").and_then(Value::as_bool) != Some(true) {
            return false;
        }
        let call_position = sel
            .get("call_position")
            .and_then(Value::as_u64)
            .unwrap_or(self.runtime.vm.current_position as u64) as usize;
        let call_pc = sel
            .get("call_pc")
            .and_then(Value::as_u64)
            .unwrap_or(self.runtime.vm.pc as u64) as usize;
        if !self.selection_call_at_position(call_position) {
            self.runtime.vm.add_diagnostic(
                "selection.pending_call_missing",
                format!(
                    "saved pending selection no longer points at a program call 14 call (offset 0x{call_position:X}); reopening without a modal and resuming the script from the saved position"
                ),
                "warning",
                Map::from_iter([
                    ("call_position".to_string(), json!(call_position)),
                    ("call_pc".to_string(), json!(call_pc)),
                ]),
            );
            self.runtime.vm.emit(
                "selection_pending_restore_failed",
                Map::from_iter([
                    ("reason".to_string(), json!("call_missing")),
                    ("result_written".to_string(), json!(false)),
                ]),
            );
            return false;
        }
        let pack = self.selection_pack.as_deref().cloned().unwrap_or_default();
        let build = SelectionScreen::build_with_plain_fallback(self.runtime.game(), pack);
        let advisory_json = build.advisory.to_json();
        if !build.layout_recognised {
            self.runtime.vm.diagnostics.extend(build.diagnostics);
            self.show_selection_unshown("the loaded save waits at a selection of unknown layout");
            return true;
        }
        self.runtime.selection_advisory = Some(advisory_json.clone());
        self.runtime
            .vm
            .diagnostics
            .extend(build.diagnostics.clone());
        let Some(mut screen) = build.screen else {
            let reason = build
                .unavailability_reason
                .clone()
                .unwrap_or_else(|| "selection assets unavailable".into());
            self.runtime.vm.add_diagnostic(
                "selection.pending_restore_unavailable",
                format!(
                    "saved pending selection could not rebuild the modal: {reason}; no result written"
                ),
                "warning",
                Map::from_iter([("reason".to_string(), json!(reason))]),
            );
            self.runtime.vm.emit(
                "selection_pending_restore_failed",
                Map::from_iter([
                    ("reason".to_string(), json!(reason)),
                    ("result_written".to_string(), json!(false)),
                ]),
            );
            return false;
        };
        screen.preview = sel.get("preview").and_then(Value::as_bool).unwrap_or(false);
        screen.diagnostics.clear();
        screen.share_overlay_cache(self.overlay_state.command_strip_overlay_cache.clone());
        screen.set_ui_label_overlay(self.selection_label_overlay.clone());
        screen.sync_auto_state(self.runtime.auto_flags);
        // Restore the pending-select bookkeeping without re-running entry or
        // touching record flags when the snapshot already contains it.
        if !self.runtime.selection_menu.entered {
            self.runtime.selection_menu.entered = true;
            self.runtime.selection_menu.state = 12;
            self.runtime.selection_menu.saved_skip_flags = sel
                .get("skip_before_entry")
                .and_then(Value::as_i64)
                .map(|v| v as i32)
                .unwrap_or(self.runtime.skip_flags);
        }
        let desired_page = sel
            .get("view")
            .filter(|view| view.get("kind").and_then(Value::as_str) == Some("branch"))
            .and_then(|view| view.get("page"))
            .and_then(Value::as_u64)
            .map(|page| page as usize);
        let values = screen.values_at(&self.runtime.vm.vars);
        let visibility = crate::selection::SelectionVisibility::compute(&values, None);
        let mut invalid_page_report = None;
        let restore_page = match desired_page {
            None => None,
            Some(page) if page < 4 => {
                if visibility.branch_card_enabled[page] {
                    Some(page)
                } else {
                    invalid_page_report = Some((page, "card_disabled"));
                    None
                }
            }
            Some(page) => {
                invalid_page_report = Some((page, "page_out_of_range"));
                None
            }
        };
        if let Some((page, reason)) = invalid_page_report {
            self.runtime.vm.add_diagnostic(
                "selection.branch_restore_fallback",
                format!(
                    "saved selection branch page {page} could not be restored ({reason}); reopening on the main screen"
                ),
                "warning",
                Map::from_iter([
                    ("page".to_string(), json!(page)),
                    ("reason".to_string(), json!(reason)),
                ]),
            );
            self.runtime.vm.emit(
                "selection_branch_restore_fallback",
                Map::from_iter([
                    ("page".to_string(), json!(page)),
                    ("reason".to_string(), json!(reason)),
                    ("reopen_main".to_string(), json!(true)),
                ]),
            );
        }
        screen.restore_view(restore_page);
        self.selection_preview = screen.preview;
        self.selection_screen = Some(screen);
        self.last_selection_hits.clear();
        // The modal pauses the script for a selection; any narrative line
        // stored as the previous current_text must not remain an active text
        // wait underneath the restored modal.
        self.waiting_text = false;
        self.menu_waiting = false;
        self.current_text_signature = None;
        self.note_plain_selection_controls();
        self.runtime.vm.emit(
            "selection_screen_restored",
            Map::from_iter([
                (
                    "view".to_string(),
                    json!(if restore_page.is_some() { "branch" } else { "main" }),
                ),
                ("branch_page".to_string(), json!(restore_page)),
                ("result_written".to_string(), json!(false)),
                ("entry_rerun".to_string(), json!(false)),
            ]),
        );
        true
    }

    /// Recover an older own-format save made while the selection modal was
    /// open when the record has no explicit `app.selection` metadata. The
    /// saved script position must still point at a program-id 14 call; a
    /// completed selection has already exited selection_menu (state 2) and is
    /// never reopened. Recovery restores only the main screen and never writes
    /// a result or reruns the modal entry flag changes.
    pub(super) fn restore_implicit_pending_selection_from_loaded_state(&mut self) -> bool {
        let call_position = self.runtime.vm.current_position;
        if !self.selection_call_at_position(call_position) {
            return false;
        }
        if !self.runtime.selection_menu.entered && self.runtime.selection_menu.state == 2 {
            return false;
        }
        let synthetic = json!({
            "selection": {
                "active": true,
                "preview": false,
                "view": { "kind": "main" },
                "call_position": call_position,
                "call_pc": self.runtime.vm.pc,
            }
        });
        let restored = self.restore_selection_from_app_state(&synthetic);
        if restored {
            self.runtime.vm.add_diagnostic(
                "selection.implicit_pending_restored",
                format!(
                    "loaded own-format save without explicit selection metadata at saved program call 14 call offset 0x{call_position:X}; reopened selection modal on the main screen while keeping the script waiting (no result written)"
                ),
                "info",
                Map::from_iter([
                    ("call_position".to_string(), json!(call_position)),
                    ("view".to_string(), json!("main")),
                    ("result_written".to_string(), json!(false)),
                ]),
            );
        }
        restored
    }

    pub fn close_preview_selection(&mut self) {
        if let Some(screen) = self.selection_screen.take() {
            self.selection_preview = false;
            self.last_selection_hits.clear();
            self.runtime.vm.emit(
                "selection_preview_close",
                Map::from_iter([
                    ("result_written".to_string(), json!(false)),
                    (
                        "view".to_string(),
                        json!(match screen.view {
                            crate::selection::SelectionView::Main => "main",
                            crate::selection::SelectionView::Branch { .. } => "branch",
                        }),
                    ),
                ]),
            );
            self.log("selection preview closed");
        }
    }

    fn complete_selection_result(&mut self, result: i32) {
        let Some(screen) = self.selection_screen.take() else {
            return;
        };
        let result_index = screen.roles.result;
        let write = self
            .runtime
            .complete_selection_menu(result, result_index);
        if let Err(exc) = &write {
            self.runtime.vm.add_diagnostic(
                "selection.result_write_failed",
                format!("could not write selection result {result} to variable index {result_index}: {exc}"),
                "error",
                Map::new(),
            );
        }
        self.selection_preview = false;
        self.last_selection_hits.clear();
        self.skip_mode = self.runtime.skip_mode_flag();
        self.auto_mode = self.runtime.auto_mode_flag();
        self.runtime.vm.emit(
            "selection_finish",
            Map::from_iter([
                ("result".to_string(), json!(result)),
                ("result_variable_index".to_string(), json!(result_index)),
                ("result_written".to_string(), json!(write.is_ok())),
                ("other_variables_written".to_string(), json!(false)),
                ("modal_closed".to_string(), json!(true)),
            ]),
        );
        self.runtime.vm.emit(
            "selection_screen_close",
            Map::from_iter([
                ("result".to_string(), json!(result)),
                ("resume_vm".to_string(), json!(true)),
            ]),
        );
        self.log(format!(
            "selection finished: result {result} written to variable index {result_index}; resuming VM"
        ));
    }

    fn close_selection_branch(&mut self) {
        let Some(screen) = self.selection_screen.as_mut() else {
            return;
        };
        let Some(page) = screen.branch_page() else {
            return;
        };
        screen.close_branch();
        self.runtime.vm.emit(
            "selection_branch_close",
            Map::from_iter([
                ("page".to_string(), json!(page)),
                ("result".to_string(), Value::Null),
                ("result_written".to_string(), json!(false)),
                ("modal_still_open".to_string(), json!(true)),
            ]),
        );
    }

    /// Title/stop confirmation follows the stored settings `confirm_leave`
    /// option when env.ini was loaded; without env.ini the default is ON.
    /// Only an explicit stored `confirm_leave == 0` suppresses the prompt, so
    /// a loaded save's transient confirm setting must not turn it off.
    fn selection_title_confirm_enabled(&self) -> bool {
        self.env_settings
            .as_ref()
            .map(|settings| settings.confirm_leave)
            .unwrap_or(true)
    }

    fn begin_selection_title_exit(&mut self) {
        if let Some(key) = self.runtime.selection_menu.handle_action("return to title") {
            self.runtime
                .queue_scene_key(&key, "selection_command_strip");
        }
        let confirm = self.selection_title_confirm_enabled();
        let prompt = self
            .runtime
            .selection_menu
            .begin_exit_prompt(i32::from(confirm));
        if prompt.is_some() {
            self.open_title_return_confirm();
            self.runtime.vm.emit(
                "selection_title_exit_prompt",
                Map::from_iter([
                    (
                        "confirm_leave_setting".to_string(),
                        json!(i32::from(confirm)),
                    ),
                    ("result_written".to_string(), json!(false)),
                    ("modal_still_open".to_string(), json!(true)),
                ]),
            );
        } else {
            let command = crate::system::HostCommand::ReturnToTitle;
            self.runtime.request_host_command(command);
            self.runtime.vm.emit(
                "selection_title_exit_direct",
                Map::from_iter([
                    (
                        "confirm_leave_setting".to_string(),
                        json!(i32::from(confirm)),
                    ),
                    ("result_written".to_string(), json!(false)),
                    ("modal_still_open".to_string(), json!(false)),
                ]),
            );
            self.return_to_title_after_scene_end();
        }
    }

    /// F5 to F9 on the main view do what the strip buttons do (F5 Save,
    /// F6 Load, F7 Quick save, F8 Quick load, F9 Likability).
    pub(super) fn handle_selection_function_key(&mut self, key: u32) {
        let Some(screen) = self.selection_screen.as_ref() else {
            return;
        };
        if screen.preview || screen.is_branch_open() || self.scene_replay_running() {
            return;
        }
        let slot = match key {
            SDLK_F5 => 3,
            SDLK_F6 => 2,
            SDLK_F7 => 1,
            SDLK_F8 => 0,
            SDLK_F9 if self.likability_screen_available() => 8,
            _ => return,
        };
        self.handle_selection_command(slot);
    }

    pub(super) fn handle_selection_command(&mut self, slot: u8) {
        let action = {
            let Some(screen) = self.selection_screen.as_mut() else {
                return;
            };
            screen.sync_auto_state(self.runtime.auto_flags);
            let mut auto_flags = self.runtime.auto_flags;
            let action = screen.activate_command(slot, &mut auto_flags);
            self.runtime.auto_flags = auto_flags;
            action
        };
        self.auto_mode = self.runtime.auto_mode_flag();
        self.command_strip.refresh();
        let scene_key = action.scene_key();
        self.runtime.vm.emit(
            "selection_command_strip",
            Map::from_iter([
                ("slot".to_string(), json!(slot)),
                (
                    "role".to_string(),
                    json!(
                        crate::selection::SELECTION_COMMAND_SLOT_ROLES
                            .get(slot as usize)
                            .copied()
                            .unwrap_or("unknown")
                    ),
                ),
                ("action".to_string(), json!(action.as_str())),
                ("scene_key".to_string(), json!(scene_key)),
                (
                    "auto_flags".to_string(),
                    json!(self.runtime.auto_flags),
                ),
                ("auto_mode".to_string(), json!(self.auto_mode)),
                (
                    "auto_button_state".to_string(),
                    json!(
                        self.selection_screen
                            .as_ref()
                            .map(|s| s.auto_button_state)
                            .unwrap_or(0)
                    ),
                ),
                ("result_written".to_string(), json!(false)),
                ("modal_closed".to_string(), json!(false)),
            ]),
        );
        match action {
            SelectionCommandAction::QuickSave => {
                if let Some(key) = self.runtime.selection_menu.handle_action("quick save")
                {
                    self.runtime
                        .queue_scene_key(&key, "selection_command_strip");
                }
                self.quick_save();
            }
            SelectionCommandAction::QuickLoad => {
                if let Some(key) = self.runtime.selection_menu.handle_action("quick load")
                {
                    self.runtime
                        .queue_scene_key(&key, "selection_command_strip");
                }
                self.quick_load();
            }
            SelectionCommandAction::Load => {
                if let Some(key) = self.runtime.selection_menu.handle_action("load screen") {
                    self.runtime
                        .queue_scene_key(&key, "selection_command_strip");
                }
                self.open_system_page(SystemPage::Load, 0);
            }
            SelectionCommandAction::Save => {
                if let Some(key) = self.runtime.selection_menu.handle_action("save screen") {
                    self.runtime
                        .queue_scene_key(&key, "selection_command_strip");
                }
                self.open_system_page(SystemPage::Save, 0);
            }
            SelectionCommandAction::Auto => {
                self.runtime.vm.emit(
                    "command_strip_refresh",
                    Map::from_iter([
                        ("source".to_string(), json!("selection_slot_auto")),
                        ("auto_mode".to_string(), json!(self.auto_mode)),
                    ]),
                );
            }
            SelectionCommandAction::SkipNoop
            | SelectionCommandAction::VoiceNoop
            | SelectionCommandAction::OpacityNoop => {
                self.runtime.vm.emit(
                    "selection_command_noop",
                    Map::from_iter([
                        ("slot".to_string(), json!(slot)),
                        ("action".to_string(), json!(action.as_str())),
                    ]),
                );
            }
            SelectionCommandAction::Likability => {
                if let Some(key) = self.runtime.selection_menu.handle_action("likability screen") {
                    self.runtime
                        .queue_scene_key(&key, "selection_command_strip");
                }
                self.open_likability_screen();
            }
            SelectionCommandAction::TitleStop if self.scene_replay_running() => {
                self.stop_scene_replay();
            }
            SelectionCommandAction::TitleStop => {
                self.begin_selection_title_exit();
            }
        }
    }

    pub(super) fn handle_selection_event(&mut self, event: &InputEvent) {
        let Some(screen) = self.selection_screen.as_ref() else {
            return;
        };
        let preview = screen.preview;
        let branch_open = screen.is_branch_open();
        let hovered = screen.hovered;
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                if key == SDLK_ESCAPE || key == SDLK_BACKSPACE {
                    if branch_open {
                        self.close_selection_branch();
                    } else if preview {
                        self.close_preview_selection();
                    } else if key == SDLK_ESCAPE {
                        self.open_system_menu();
                    }
                    return;
                }
                if matches!(key, SDLK_TAB | SDLK_F10) && !branch_open && !preview {
                    self.open_system_menu();
                    return;
                }
                if matches!(key, SDLK_RETURN | SDLK_SPACE) {
                    if let Some(hit) = hovered {
                        self.activate_selection_hit(hit);
                    }
                }
            }
            "mousemotion" => {
                let point = self.event_point(event);
                let hit = point.and_then(|(x, y)| {
                    self.selection_values().and_then(|values| {
                        let (width, height) = self.selection_frame_size();
                        self.selection_screen
                            .as_ref()
                            .and_then(|s| s.hit_at(x, y, width, height, &values))
                    })
                });
                if let Some(screen) = self.selection_screen.as_mut() {
                    screen.set_hover(hit);
                }
            }
            "mousebuttondown" => {
                if event.button == Some(SDL_BUTTON_RIGHT) {
                    if branch_open {
                        self.close_selection_branch();
                    } else if preview {
                        self.close_preview_selection();
                    }
                    return;
                }
                if event.button == Some(SDL_BUTTON_LEFT) {
                    let hit = self.event_point(event)
                        .and_then(|(x, y)| {
                            self.selection_values().and_then(|values| {
                                let (width, height) = self.selection_frame_size();
                                self.selection_screen
                                    .as_ref()
                                    .and_then(|s| s.hit_at(x, y, width, height, &values))
                            })
                        });
                    if let Some(screen) = self.selection_screen.as_mut() {
                        screen.set_hover(hit);
                        screen.set_pressed(hit);
                    }
                }
            }
            "mousebuttonup" => {
                if event.button != Some(SDL_BUTTON_LEFT) {
                    return;
                }
                let release_hit = self.event_point(event)
                    .and_then(|(x, y)| {
                        self.selection_values().and_then(|values| {
                            let (width, height) = self.selection_frame_size();
                            self.selection_screen
                                .as_ref()
                                .and_then(|s| s.hit_at(x, y, width, height, &values))
                        })
                    });
                let pressed = self
                    .selection_screen
                    .as_ref()
                    .and_then(|screen| screen.pressed);
                if let Some(screen) = self.selection_screen.as_mut() {
                    screen.set_hover(release_hit);
                    screen.clear_pressed();
                }
                if let (Some(pressed_hit), Some(released_hit)) = (pressed, release_hit) {
                    if pressed_hit == released_hit {
                        self.activate_selection_hit(pressed_hit);
                    }
                }
            }
            _ => {}
        }
    }

    fn activate_selection_hit(&mut self, hit: i32) {
        let Some(values) = self.selection_values() else {
            return;
        };
        let action = match self.selection_screen.as_mut() {
            Some(screen) => screen.activate_hit(hit, &values),
            None => return,
        };
        match action {
            SelectionAction::None => {}
            SelectionAction::Disabled => {
                self.runtime.vm.emit(
                    "selection_click_disabled",
                    Map::from_iter([
                        ("hit".to_string(), json!(hit)),
                        ("result_written".to_string(), json!(false)),
                    ]),
                );
            }
            SelectionAction::BranchOpened { page } => {
                self.runtime.vm.emit(
                    "selection_branch_open",
                    Map::from_iter([
                        ("page".to_string(), json!(page)),
                    ]),
                );
            }
            SelectionAction::BranchClosed => {
                self.runtime.vm.emit(
                    "selection_branch_close",
                    Map::from_iter([
                        ("result".to_string(), Value::Null),
                        ("result_written".to_string(), json!(false)),
                        ("modal_still_open".to_string(), json!(true)),
                    ]),
                );
            }
            SelectionAction::Finish { result } => self.finish_selection(i32::from(result)),
            SelectionAction::Skip { result } => self.finish_selection(result),
            SelectionAction::Command { slot } => {
                self.handle_selection_command(slot);
            }
        }
    }

    fn finish_selection(&mut self, result: i32) {
        if self.selection_preview {
            if let Some(screen) = self.selection_screen.take() {
                self.selection_preview = false;
                self.last_selection_hits.clear();
                self.runtime.vm.emit(
                    "selection_preview_finish",
                    Map::from_iter([
                        ("result".to_string(), json!(result)),
                        ("result_written".to_string(), json!(false)),
                        (
                            "view".to_string(),
                            json!(match screen.view {
                                crate::selection::SelectionView::Main => "main",
                                crate::selection::SelectionView::Branch { .. } => "branch",
                            }),
                        ),
                    ]),
                );
            }
        } else {
            self.complete_selection_result(result);
        }
    }

    pub(super) fn draw_selection_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        let Some(screen) = self.selection_screen.as_ref() else {
            return Vec::new();
        };
        let values = screen.values_at(&self.runtime.vm.vars);
        let auto_flags = self.runtime.auto_flags;
        let overlay = self.selection_label_overlay.clone();
        let mut renderer = self.text_renderer.take();
        let hits = match self.selection_screen.as_mut() {
            Some(screen) => {
                screen.sync_auto_state(auto_flags);
                screen.set_ui_label_overlay(overlay);
                let hits = screen.render_with_renderer(
                    &self.runtime.vm.game,
                    frame,
                    &values,
                    renderer.as_mut(),
                );
                hits
            }
            None => Vec::new(),
        };
        self.text_renderer = renderer;
        self.emit_selection_diagnostics_now();
        hits
    }
}
