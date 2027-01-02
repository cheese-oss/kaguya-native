use super::messages::AfterMessage;
use super::*;

impl InteractiveApp {
    pub(super) fn open_name_dialog(&mut self) {
        let pack = self.title_pack.clone().unwrap_or_default();
        let build = NameDialog::build_with_overlay(
            self.runtime.game(),
            &pack,
            &self.player_profile,
            self.title_label_overlay.clone(),
        );
        self.runtime
            .vm
            .diagnostics
            .extend(build.diagnostics.clone());
        let Some(mut dialog) = build.dialog else {
            return;
        };
        let event = json!({
            "mask": build.mask,
            "family_enabled": dialog.family_enabled,
            "given_enabled": dialog.given_enabled,
            "active_field": dialog.active_field,
            "family_limit": dialog.limits[0],
            "given_limit": dialog.limits[1],
            "family_rect": [dialog.rects[0].x, dialog.rects[0].y, dialog.rects[0].width, dialog.rects[0].height],
            "given_rect": [dialog.rects[1].x, dialog.rects[1].y, dialog.rects[1].width, dialog.rects[1].height],
            "family_text": dialog.family_text,
            "given_text": dialog.given_text,
            "context_flag": dialog.context_flag,
        });
        self.emit_json("name_dialog_open", event);
        dialog.diagnostics.clear();
        // The title buttons keep the look they had at the click.
        if let Some(screen) = self.title_screen.as_mut() {
            screen.clear_pressed();
        }
        self.name_dialog = Some(dialog);
        self.last_name_dialog_hits.clear();
        self.log("title: name registration dialog opened");
    }

    fn finish_name_dialog(&mut self, accepted: bool) {
        let Some(mut dialog) = self.name_dialog.take() else {
            return;
        };
        let outcome = dialog.finalize(&mut self.player_profile);
        let commit_event = json!({
            "accepted": accepted,
            "result": outcome.result,
            "names_written": outcome.names_written,
            "skip_written": outcome.skip_written,
            "controls_destroyed": outcome.controls_destroyed,
            "context_flag_cleared": outcome.context_flag_cleared,
            "profile": {
                "given_name": self.player_profile.given_name,
                "family_name": self.player_profile.family_name,
                "name_registration_skip": self.player_profile.name_registration_skip,
            }
        });
        self.emit_json("name_dialog_finalize", commit_event);
        self.last_name_dialog_hits.clear();
        if accepted {
            self.sync_profile_to_runtime();
            self.config_dirty = true;
            if self.config_enabled {
                self.persist_config();
            }
            let pending = self
                .title_screen
                .as_mut()
                .and_then(|screen| screen.complete_name_dialog(true));
            self.emit_title_menu_action("name_dialog_accept", pending);
            self.emit_json("name_dialog_close", json!({"result": 6, "accepted": true}));
            let start_script = self
                .title_screen
                .as_ref()
                .and_then(|screen| screen.assets.start_script.clone());
            self.begin_title_start(start_script);
        } else {
            if let Some(screen) = self.title_screen.as_mut() {
                screen.complete_name_dialog(false);
                // Normal look until the pointer moves over a button.
                screen.set_hover(None);
                screen.clear_pressed();
            }
            self.emit_json(
                "name_dialog_close",
                json!({"result": outcome.result, "accepted": false}),
            );
            self.title_menu_message = None;
            self.log("title: name registration dialog closed without starting");
        }
    }

    fn dispatch_name_dialog_control(&mut self, id: u32) {
        let action = match self.name_dialog.as_mut() {
            Some(dialog) => dialog.activate_hit(id),
            None => return,
        };
        let (radio_value, selected_skip) = match self.name_dialog.as_ref() {
            Some(dialog) => (dialog.radio_value(), dialog.selected_skip_value()),
            None => (-1, None),
        };
        let action_name = match action {
            NameDialogAction::None => "none",
            NameDialogAction::Reset => "reset",
            NameDialogAction::RadioChanged => "radio_changed",
            NameDialogAction::CheckboxToggled => "checkbox_toggled",
            NameDialogAction::ConfirmAccepted => "confirm_accepted",
            NameDialogAction::ConfirmRejected => "confirm_rejected",
            NameDialogAction::Closed => "closed",
        };
        self.runtime.vm.emit(
            "name_dialog_control",
            Map::from_iter([
                ("id".to_string(), json!(id)),
                ("action".to_string(), json!(action_name)),
                ("radio_value".to_string(), json!(radio_value)),
                ("selected_skip_value".to_string(), json!(selected_skip)),
                (
                    "result".to_string(),
                    json!(self.name_dialog.as_ref().and_then(|d| d.result)),
                ),
            ]),
        );
        match action {
            NameDialogAction::None => {}
            NameDialogAction::Reset => {
                self.emit_json("name_dialog_reset", json!({}));
            }
            NameDialogAction::RadioChanged => {
                let value = json!({
                    "yes": self.name_dialog.as_ref().map(|d| d.radio_yes).unwrap_or(false),
                    "no": self.name_dialog.as_ref().map(|d| d.radio_no).unwrap_or(false),
                    "radio_value": radio_value,
                    "selected_skip_value": selected_skip,
                });
                self.emit_json("name_dialog_radio", value);
            }
            NameDialogAction::CheckboxToggled => {
                let value = json!({
                    "skip_checked": self.name_dialog.as_ref().map(|d| d.skip_checked).unwrap_or(false),
                });
                self.emit_json("name_dialog_checkbox", value);
            }
            NameDialogAction::ConfirmRejected => {
                let (family_empty, given_empty) = match self.name_dialog.as_ref() {
                    Some(dialog) => (dialog.family_text.is_empty(), dialog.given_text.is_empty()),
                    None => (false, false),
                };
                let family_missing = family_empty
                    && self.name_dialog.as_ref().is_some_and(|d| d.family_enabled);
                let id = if family_missing {
                    MessageId::NameFamily
                } else {
                    MessageId::NameFirst
                };
                self.show_message(id, id.text().into(), AfterMessage::Stay, Map::new());
                self.emit_json(
                    "name_dialog_validation_failed",
                    json!({
                        "family_empty": family_empty,
                        "given_empty": given_empty,
                        "result": Value::Null,
                        "modal_still_open": true,
                    }),
                );
            }
            NameDialogAction::ConfirmAccepted => {
                self.finish_name_dialog(true);
            }
            NameDialogAction::Closed => {
                self.finish_name_dialog(false);
            }
        }
    }

    pub(super) fn handle_name_dialog_event(&mut self, event: &InputEvent) {
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                let mut changed = false;
                if key == SDLK_TAB {
                    if let Some(dialog) = self.name_dialog.as_mut() {
                        dialog.latch_key(3);
                        dialog.consume_key_latch();
                    }
                    let value = json!({
                        "source": "tab",
                        "active_field": self.name_dialog.as_ref().and_then(|d| d.active_field),
                        "latched_key": self.name_dialog.as_ref().and_then(|d| d.latched_key),
                    });
                    self.emit_json("name_dialog_focus", value);
                } else if key == SDLK_RETURN {
                    if let Some(dialog) = self.name_dialog.as_mut() {
                        dialog.latch_key(1);
                    }
                } else if key == SDLK_ESCAPE {
                    if let Some(dialog) = self.name_dialog.as_mut() {
                        dialog.latch_key(2);
                    }
                } else if key == SDLK_LEFT {
                    if let Some(dialog) = self.name_dialog.as_mut() {
                        dialog.press_arrow_focus(-1);
                    }
                } else if key == SDLK_RIGHT {
                    if let Some(dialog) = self.name_dialog.as_mut() {
                        dialog.press_arrow_focus(1);
                    }
                } else if key == SDLK_BACKSPACE {
                    if let Some(dialog) = self.name_dialog.as_mut() {
                        changed = dialog.backspace();
                    }
                } else if key == SDLK_DELETE {
                    if let Some(dialog) = self.name_dialog.as_mut() {
                        changed = dialog.delete();
                    }
                } else if (0x20..=0x7E).contains(&key) {
                    if let Some(ch) = char::from_u32(key) {
                        if let Some(dialog) = self.name_dialog.as_mut() {
                            changed = dialog.insert_text(&ch.to_string());
                        }
                    }
                }
                if changed {
                    self.emit_name_dialog_state("keydown");
                }
            }
            "textinput" => {
                if let Some(text) = event.text.as_deref() {
                    let changed = self
                        .name_dialog
                        .as_mut()
                        .map(|dialog| dialog.insert_text(text))
                        .unwrap_or(false);
                    if changed {
                        self.emit_name_dialog_state("textinput");
                    }
                }
            }
            "mousemotion" => {
                if let Some((x, y)) = self.event_point(event) {
                    let (fw, fh) = self.title_frame_size();
                    if let Some(dialog) = self.name_dialog.as_mut() {
                        let hit = dialog.hit_at(x, y, fw, fh);
                        dialog.set_hover(hit);
                        dialog.hovered_field = dialog.field_at(x, y, fw, fh);
                    }
                }
            }
            "mousebuttondown" => {
                if event.button == Some(SDL_BUTTON_LEFT) {
                    if let Some((x, y)) = self.event_point(event) {
                        let (fw, fh) = self.title_frame_size();
                        let field = self
                            .name_dialog
                            .as_ref()
                            .and_then(|dialog| dialog.field_at(x, y, fw, fh));
                        if let Some(field) = field {
                            let focused = self
                                .name_dialog
                                .as_mut()
                                .map(|dialog| dialog.focus_field(field))
                                .unwrap_or(false);
                            let value = json!({
                                "source": "click",
                                "field": field,
                                "focused": focused,
                                "active_field": self.name_dialog.as_ref().and_then(|d| d.active_field),
                            });
                            self.emit_json("name_dialog_focus", value);
                            return;
                        }
                        let hit = self
                            .name_dialog
                            .as_ref()
                            .and_then(|dialog| dialog.hit_at(x, y, fw, fh));
                        if let Some(hit) = hit {
                            if let Some(dialog) = self.name_dialog.as_mut() {
                                dialog.set_hover(Some(hit));
                                dialog.set_pressed(Some(hit));
                            }
                            self.dispatch_name_dialog_control(hit);
                        }
                    }
                }
            }
            "mousebuttonup" => {
                if let Some(dialog) = self.name_dialog.as_mut() {
                    dialog.clear_pressed();
                }
            }
            _ => {}
        }
    }

    fn emit_name_dialog_state(&mut self, source: &str) {
        let Some(dialog) = self.name_dialog.as_ref() else {
            return;
        };
        let value = json!({
            "source": source,
            "family_text": dialog.family_text,
            "given_text": dialog.given_text,
            "active_field": dialog.active_field,
            "radio_value": dialog.radio_value(),
            "skip_checked": dialog.skip_checked,
            "result": dialog.result,
            "latched_key": dialog.latched_key,
        });
        self.emit_json("name_dialog_state", value);
    }
}
