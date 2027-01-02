use super::*;
use crate::effects::step_for_speed;
use crate::ui::COMMAND_BUTTONS;
use crate::map_screen::{
    MAP_LIST_VISIBLE_ROWS, MapChoice, MapHit, MapMode, MapPhase, MapScreen, MapView,
};

impl InteractiveApp {
    pub fn map_active(&self) -> bool {
        self.map_screen.is_some()
    }

    pub fn map_view(&self) -> Option<MapView> {
        self.map_screen.as_ref().map(|screen| screen.view)
    }

    pub fn map_choices(&self) -> Vec<MapChoice> {
        self.map_screen
            .as_ref()
            .map(MapScreen::list_choices)
            .unwrap_or_default()
    }

    /// Stop holding the screen black after a map. The black frame must not
    /// stay behind as the starting picture of a later effect.
    pub(super) fn end_map_black_hold(&mut self) {
        if std::mem::take(&mut self.map_black_hold) {
            self.runtime.last_rendered_frame = None;
        }
    }

    fn map_frame_size(&self) -> (i32, i32) {
        if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        }
    }

    fn map_design_point(&self, event: &InputEvent) -> Option<(f32, f32)> {
        let (x, y) = self.event_point(event)?;
        let (fw, fh) = self.map_frame_size();
        if fw <= 0 || fh <= 0 {
            return None;
        }
        Some((x * 1280.0 / fw as f32, y * 720.0 / fh as f32))
    }

    fn map_values(&self) -> crate::map_screen::MapValues {
        self.map_screen
            .as_ref()
            .map(|screen| screen.values_at(&self.runtime.vm.vars))
            .unwrap_or_default()
    }

    fn map_command_slot_at_design(&self, x: f32, y: f32) -> Option<u8> {
        for (slot, button) in COMMAND_BUTTONS.iter().take(10).enumerate() {
            if button.rect.contains_point(x, y) {
                return Some(slot as u8);
            }
        }
        None
    }

    fn map_command_regions(&self, width: i32, height: i32) -> Vec<MenuHitRegion> {
        COMMAND_BUTTONS
            .iter()
            .take(10)
            .enumerate()
            .map(|(slot, button)| MenuHitRegion {
                index: slot as i32,
                label: COMMAND_STRIP_LABELS
                    .get(slot)
                    .copied()
                    .unwrap_or(button.name)
                    .to_string(),
                rect: scaled_rect(button.rect, width, height),
            })
            .collect()
    }

    fn map_call_at_position(&mut self, call_position: usize) -> bool {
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
        id == Some(2)
    }

    pub(super) fn try_start_map_screen(&mut self) -> bool {
        if self.map_screen.is_some() {
            return true;
        }
        let section = self
            .ui_pack
            .as_ref()
            .and_then(|pack| pack.map.as_deref());
        let build = {
            let script = self.runtime.vm.script.as_ref();
            let call_position = self.runtime.vm.current_position;
            let vars = &self.runtime.vm.vars;
            MapScreen::build(self.runtime.game(), section, script, call_position, vars)
        };
        let mut screen = build.screen;
        let step = step_for_speed(self.runtime.vm.scene.effect_settings.speed);
        screen.start_opening(step);
        let skip_option = self.runtime.selection_continue_skip_option() != 0;
        if !skip_option {
            self.runtime.set_skip_mode_flag(false);
        }
        self.skip_mode = self.runtime.skip_mode_flag();
        self.auto_mode = self.runtime.auto_mode_flag();
        self.runtime.map_call_active = true;
        self.map_previous_frame = self
            .last_frame
            .clone()
            .or_else(|| self.runtime.last_rendered_frame.clone());
        self.map_black_hold = false;
        let mode_name = if screen.is_locations_mode() {
            "locations"
        } else if screen.is_characters_mode() {
            "characters"
        } else {
            "choice_list"
        };
        let choices = screen.choices().len();
        let view_location = match screen.view {
            MapView::Map => None,
            MapView::Location(index) => Some(index),
        };
        let selected_character = screen
            .is_characters_mode()
            .then_some(screen.selected_character);
        self.map_screen = Some(screen);
        self.last_map_hits.clear();
        self.command_strip.hover(None);
        self.command_strip.active_slot = None;
        for (code, message) in build.warnings {
            self.log_diagnostic(code, message, "warning");
        }
        self.enter_screen_music(MusicScreenKind::Map);
        self.runtime.vm.emit(
            "map_screen_open",
            Map::from_iter([
                ("mode".to_string(), json!(mode_name)),
                ("choices".to_string(), json!(choices)),
                ("location".to_string(), json!(view_location)),
                ("character".to_string(), json!(selected_character)),
                (
                    "result_variable_index".to_string(),
                    json!(self
                        .map_screen
                        .as_ref()
                        .map(|screen| screen.result_var)
                        .unwrap_or(12)),
                ),
            ]),
        );
        true
    }

    pub(super) fn abort_map_for_reset(&mut self) {
        // A gauge popup is left the same way, without writing anything.
        self.page_popup = None;
        self.end_map_black_hold();
        let Some(screen) = self.map_screen.take() else {
            self.map_previous_frame = None;
            self.last_map_hits.clear();
            return;
        };
        self.runtime.map_call_active = false;
        self.map_previous_frame = None;
        self.last_map_hits.clear();
        self.command_strip.hover(None);
        self.command_strip.active_slot = None;
        self.runtime.vm.emit(
            "map_screen_abort",
            Map::from_iter([
                (
                    "view".to_string(),
                    json!(match screen.view {
                        MapView::Map => "map",
                        MapView::Location(_) => "location",
                    }),
                ),
                ("result_written".to_string(), json!(false)),
            ]),
        );
    }

    pub(super) fn discard_map_for_load(&mut self, source: &str) -> bool {
        self.page_popup = None;
        self.end_map_black_hold();
        let Some(screen) = self.map_screen.take() else {
            self.map_previous_frame = None;
            self.last_map_hits.clear();
            self.runtime.map_call_active = false;
            return false;
        };
        self.runtime.map_call_active = false;
        self.map_previous_frame = None;
        self.last_map_hits.clear();
        self.command_strip.hover(None);
        self.command_strip.active_slot = None;
        self.runtime.vm.emit(
            "map_screen_discard",
            Map::from_iter([
                ("source".to_string(), json!(source)),
                (
                    "view".to_string(),
                    json!(match screen.view {
                        MapView::Map => "map",
                        MapView::Location(_) => "location",
                    }),
                ),
                ("result_written".to_string(), json!(false)),
                ("exit_flags_applied".to_string(), json!(false)),
            ]),
        );
        true
    }

    pub(super) fn restore_map_from_app_state(&mut self, app_state: &Value) -> bool {
        let Some(saved) = app_state.get("map").filter(|value| value.is_object()) else {
            return false;
        };
        if saved.get("active").and_then(Value::as_bool) != Some(true) {
            return false;
        }
        let call_position = saved
            .get("call_position")
            .and_then(Value::as_u64)
            .unwrap_or(self.runtime.vm.current_position as u64) as usize;
        let call_pc = saved
            .get("call_pc")
            .and_then(Value::as_u64)
            .unwrap_or(self.runtime.vm.pc as u64) as usize;
        if !self.map_call_at_position(call_position) {
            self.runtime.vm.add_diagnostic(
                "map.pending_call_missing",
                format!(
                    "saved pending map no longer points at a program call 2 call (offset 0x{call_position:X}); reopening without a map screen and resuming the script from the saved position"
                ),
                "warning",
                Map::from_iter([
                    ("call_position".to_string(), json!(call_position)),
                    ("call_pc".to_string(), json!(call_pc)),
                ]),
            );
            self.runtime.vm.emit(
                "map_pending_restore_failed",
                Map::from_iter([
                    ("reason".to_string(), json!("call_missing")),
                    ("result_written".to_string(), json!(false)),
                ]),
            );
            return false;
        }
        let section = self
            .ui_pack
            .as_ref()
            .and_then(|pack| pack.map.as_deref());
        let build = {
            let script = self.runtime.vm.script.as_ref();
            let vars = &self.runtime.vm.vars;
            MapScreen::build(self.runtime.game(), section, script, call_position, vars)
        };
        let mut screen = build.screen;
        let step = step_for_speed(self.runtime.vm.scene.effect_settings.speed);
        screen.restore_idle(step);
        let values = screen.values_at(&self.runtime.vm.vars);
        let desired_location = saved
            .get("view")
            .filter(|view| view.get("kind").and_then(Value::as_str) == Some("location"))
            .and_then(|view| view.get("location"))
            .and_then(Value::as_u64)
            .map(|v| v as usize);
        let mut restored_location = None;
        if let Some(location) = desired_location {
            let available = screen.locations().is_some_and(|runtime| {
                runtime.location_available(location, &values)
            });
            if available {
                screen.open_location(location);
                restored_location = Some(location);
            } else {
                self.runtime.vm.add_diagnostic(
                    "map.location_restore_fallback",
                    format!(
                        "saved map location {location} could not be restored (locked or out of range); reopening on the map"
                    ),
                    "warning",
                    Map::from_iter([("location".to_string(), json!(location))]),
                );
                self.runtime.vm.emit(
                    "map_location_restore_fallback",
                    Map::from_iter([
                        ("location".to_string(), json!(location)),
                        ("reopen_map".to_string(), json!(true)),
                    ]),
                );
            }
        }
        let mut restored_character = None;
        if screen.is_characters_mode() {
            let desired_character = saved
                .get("view")
                .filter(|view| {
                    matches!(
                        view.get("kind").and_then(Value::as_str),
                        Some("characters") | Some("character")
                    )
                })
                .and_then(|view| {
                    view.get("character")
                        .or_else(|| view.get("selected_character"))
                })
                .and_then(Value::as_u64)
                .map(|v| v as usize)
                .unwrap_or(0);
            if screen.restore_selected_character(desired_character, &values) {
                restored_character = Some(desired_character);
            } else if desired_character != 0 {
                self.runtime.vm.add_diagnostic(
                    "map.character_restore_fallback",
                    format!(
                        "saved character {desired_character} could not be restored (locked or out of range); using the first available character"
                    ),
                    "warning",
                    Map::from_iter([("character".to_string(), json!(desired_character))]),
                );
            }
        }
        for (code, message) in build.warnings {
            self.log_diagnostic(code, message, "warning");
        }
        self.runtime.map_call_active = true;
        self.map_previous_frame = None;
        self.map_black_hold = false;
        self.skip_mode = self.runtime.skip_mode_flag();
        self.auto_mode = self.runtime.auto_mode_flag();
        self.map_screen = Some(screen);
        self.last_map_hits.clear();
        self.waiting_text = false;
        self.menu_waiting = false;
        self.current_text_signature = None;
        let restored_view = if restored_location.is_some() {
            "location"
        } else if restored_character.is_some() {
            "characters"
        } else {
            "map"
        };
        self.runtime.vm.emit(
            "map_screen_restored",
            Map::from_iter([
                ("view".to_string(), json!(restored_view)),
                ("location".to_string(), json!(restored_location)),
                ("character".to_string(), json!(restored_character)),
                ("result_written".to_string(), json!(false)),
                ("entry_rerun".to_string(), json!(false)),
            ]),
        );
        true
    }

    pub(super) fn restore_implicit_pending_map_from_loaded_state(&mut self) -> bool {
        if self.map_screen.is_some() || self.selection_screen.is_some() {
            return false;
        }
        let call_position = self.runtime.vm.current_position;
        if !self.map_call_at_position(call_position) {
            return false;
        }
        let synthetic = json!({
            "map": {
                "active": true,
                "view": { "kind": "map" },
                "call_position": call_position,
                "call_pc": self.runtime.vm.pc,
            }
        });
        let restored = self.restore_map_from_app_state(&synthetic);
        if restored {
            self.runtime.vm.add_diagnostic(
                "map.implicit_pending_restored",
                format!(
                    "loaded own-format save without explicit map metadata at saved program call 2 call offset 0x{call_position:X}; reopened location map screen on the map view while keeping the script waiting (no result written)"
                ),
                "info",
                Map::from_iter([
                    ("call_position".to_string(), json!(call_position)),
                    ("view".to_string(), json!("map")),
                    ("result_written".to_string(), json!(false)),
                ]),
            );
        }
        restored
    }

    fn map_title_confirm_enabled(&self) -> bool {
        self.env_settings
            .as_ref()
            .map(|settings| settings.confirm_leave)
            .unwrap_or(true)
    }

    fn begin_map_title_exit(&mut self) {
        let confirm = self.map_title_confirm_enabled();
        if confirm {
            self.open_title_return_confirm();
            self.runtime.vm.emit(
                "map_title_exit_prompt",
                Map::from_iter([
                    ("confirm_leave".to_string(), json!(true)),
                    ("result_written".to_string(), json!(false)),
                    ("map_still_open".to_string(), json!(true)),
                ]),
            );
        } else {
            self.runtime.vm.emit(
                "map_title_exit_direct",
                Map::from_iter([
                    ("confirm_leave".to_string(), json!(false)),
                    ("result_written".to_string(), json!(false)),
                ]),
            );
            self.return_to_title_after_scene_end();
        }
    }

    pub(super) fn handle_map_command(&mut self, slot: u8) {
        if self.map_screen.is_none() {
            return;
        }
        let action = match slot {
            0 => "quick_load",
            1 => "quick_save",
            2 => "load",
            3 => "save",
            4 => "auto",
            5 => "skip_noop",
            6 => "voice_noop",
            7 => "opacity_noop",
            8 => "likability",
            9 => "title",
            _ => "unknown",
        };
        self.runtime.vm.emit(
            "map_command_strip",
            Map::from_iter([
                ("slot".to_string(), json!(slot)),
                ("action".to_string(), json!(action)),
                ("result_written".to_string(), json!(false)),
            ]),
        );
        match slot {
            0 => {
                self.quick_load();
            }
            1 => {
                self.quick_save();
            }
            2 => {
                self.open_system_page(SystemPage::Load, 0);
            }
            3 => {
                self.open_system_page(SystemPage::Save, 0);
            }
            4 => {
                self.auto_mode = !self.auto_mode;
                self.runtime.set_auto_mode_flag(self.auto_mode);
                self.command_strip.refresh();
                self.runtime.vm.emit(
                    "command_strip_refresh",
                    Map::from_iter([
                        ("source".to_string(), json!("map_slot_auto")),
                        ("auto_mode".to_string(), json!(self.auto_mode)),
                    ]),
                );
            }
            5 | 6 | 7 => {
                self.runtime.vm.emit(
                    "map_command_noop",
                    Map::from_iter([
                        ("slot".to_string(), json!(slot)),
                        ("action".to_string(), json!(action)),
                    ]),
                );
            }
            8 => {
                self.open_likability_screen();
            }
            9 => {
                self.begin_map_title_exit();
            }
            _ => {}
        }
    }

    fn map_hit_activatable(&self, hit: MapHit, values: &crate::map_screen::MapValues) -> bool {
        let Some(screen) = self.map_screen.as_ref() else {
            return false;
        };
        match hit {
            MapHit::Location(index) => screen
                .locations()
                .is_some_and(|runtime| runtime.location_available(index, values)),
            MapHit::Card(slot) => {
                let MapView::Location(location) = screen.view else {
                    return false;
                };
                screen
                    .locations()
                    .is_some_and(|runtime| runtime.card_available(slot, location, values))
            }
            MapHit::Back => true,
            MapHit::CharTab(index) => screen.characters().is_some_and(|runtime| {
                index < runtime.pack.characters.len()
                    && index != screen.selected_character
                    && !runtime.is_locked(index, values)
            }),
            MapHit::CharConfirm => screen
                .characters()
                .is_some_and(|runtime| {
                    runtime.button_mode(screen.selected_character, values)
                        == crate::map_screen::CharacterButtons::Confirm
                }),
            MapHit::CharOption(index) => screen.characters().is_some_and(|runtime| {
                runtime.button_mode(screen.selected_character, values)
                    == crate::map_screen::CharacterButtons::TwoOptions
                    && index < 2
            }),
            MapHit::Command(_) => true,
            MapHit::ListRow(row) => row < screen.choices().len(),
        }
    }

    fn map_character_sound_name(&self, which: usize) -> Option<String> {
        let screen = self.map_screen.as_ref()?;
        let runtime = screen.characters()?;
        let sounds = &runtime.pack.sounds;
        match which {
            0 => sounds.hover.clone(),
            1 => sounds.select.clone(),
            2 => sounds.confirm.clone(),
            _ => None,
        }
    }

    /// Play one of the character map's one-shot sounds at effect volume.
    fn play_map_character_sound(&mut self, which: usize) {
        let Some(name) = self.map_character_sound_name(which) else {
            return;
        };
        let resolved = self.runtime.game().resolve_sound_name(&name, None);
        if !matches!(resolved.kind.as_str(), "archive" | "loose") {
            return;
        }
        let filename = resolved
            .resolved_name
            .clone()
            .unwrap_or_else(|| name.clone());
        if self.runtime.vm.se_suppressed()
            || self.runtime.vm.effects_fast_forward_suppressed()
        {
            return;
        }
        let Some(volume) = self
            .runtime
            .audio_settings
            .third_bank_evaluation(&filename, 70)
        else {
            return;
        };
        let slot = match which {
            0 => 0,
            1 => 1,
            _ => 2,
        };
        let mut data = Map::new();
        data.insert("command".into(), json!("se"));
        data.insert("action".into(), json!("play"));
        data.insert("bank".into(), json!("third"));
        data.insert("slot".into(), json!(slot));
        data.insert("one_shot".into(), json!(true));
        data.insert("looped".into(), json!(false));
        data.insert("loop_flag".into(), json!(false));
        data.insert("source".into(), json!("map_characters_screen"));
        data.insert("name".into(), json!(name));
        data.insert("resolved_name".into(), json!(filename));
        data.insert("kind".into(), json!(resolved.kind));
        data.insert("volume".into(), json!(volume));
        self.runtime.vm.emit("audio", data);
        self.process_audio_events();
    }

    fn map_back_to_map(&mut self) {
        let Some(screen) = self.map_screen.as_mut() else {
            return;
        };
        if !matches!(screen.view, MapView::Location(_)) {
            return;
        }
        screen.back_to_map();
        self.runtime.vm.emit(
            "map_location_page_close",
            Map::from_iter([
                ("reason".to_string(), json!("back")),
                ("result_written".to_string(), json!(false)),
            ]),
        );
    }

    fn map_choose(&mut self, choice: MapChoice) {
        let Some(screen) = self.map_screen.as_ref() else {
            return;
        };
        if screen.phase != MapPhase::Idle || screen.chosen.is_some() {
            return;
        }
        let result_var = screen.result_var;
        let arg_var = screen.arg_var;
        let view = screen.view;
        if let Err(exc) = self
            .runtime
            .vm
            .vars
            .set(i64::from(result_var), i64::from(choice.result))
        {
            self.runtime.vm.add_diagnostic(
                "map.result_write_failed",
                format!(
                    "could not write map result {} to variable index {result_var}: {exc}",
                    choice.result
                ),
                "error",
                Map::new(),
            );
        }
        if let (Some(arg), Some(arg_var)) = (choice.arg, arg_var) {
            if let Err(exc) = self
                .runtime
                .vm
                .vars
                .set(i64::from(arg_var), i64::from(arg))
            {
                self.runtime.vm.add_diagnostic(
                    "map.arg_write_failed",
                    format!(
                        "could not write map program argument {arg} to variable index {arg_var}: {exc}"
                    ),
                    "error",
                    Map::new(),
                );
            }
        }
        let step = step_for_speed(self.runtime.vm.scene.effect_settings.speed);
        if let Some(screen) = self.map_screen.as_mut() {
            screen.chosen = Some(crate::map_screen::MapChosen {
                result: choice.result,
                arg: choice.arg,
            });
            screen.hovered = None;
            screen.pressed = None;
            screen.focus_location = None;
            screen.focus_card = None;
            screen.start_closing(step);
        }
        self.command_strip.hover(None);
        self.command_strip.active_slot = None;
        self.runtime.vm.emit(
            "map_screen_finish",
            Map::from_iter([
                ("result".to_string(), json!(choice.result)),
                ("arg".to_string(), json!(choice.arg)),
                ("result_variable_index".to_string(), json!(result_var)),
                ("arg_variable_index".to_string(), json!(arg_var)),
                ("result_written".to_string(), json!(true)),
                (
                    "view".to_string(),
                    json!(match view {
                        MapView::Map => "map",
                        MapView::Location(_) => "location",
                    }),
                ),
            ]),
        );
        self.log(format!(
            "map choice selected: result {} written to variable index {result_var}{}",
            choice.result,
            match (choice.arg, arg_var) {
                (Some(arg), Some(index)) => format!(", argument {arg} to variable {index}"),
                (Some(arg), None) => format!(", argument {arg}"),
                (None, _) => String::new(),
            }
        ));
    }

    fn activate_map_hit(&mut self, hit: MapHit) {
        let values = self.map_values();
        match hit {
            MapHit::Command(slot) => {
                self.handle_map_command(slot);
            }
            MapHit::Back => {
                self.map_back_to_map();
            }
            MapHit::CharTab(index) => {
                let selected = self
                    .map_screen
                    .as_mut()
                    .is_some_and(|screen| screen.select_character(index, &values));
                if selected {
                    self.play_map_character_sound(1);
                }
            }
            MapHit::CharConfirm | MapHit::CharOption(_) => {
                let choice = self
                    .map_screen
                    .as_ref()
                    .and_then(|screen| screen.character_confirm_choice(hit, &values));
                if let Some(choice) = choice {
                    self.play_map_character_sound(2);
                    self.map_choose(choice);
                }
            }
            MapHit::Location(index) => {
                let available = self
                    .map_screen
                    .as_ref()
                    .and_then(|screen| screen.locations())
                    .is_some_and(|runtime| runtime.location_available(index, &values));
                if !available {
                    return;
                }
                let Some(screen) = self.map_screen.as_mut() else {
                    return;
                };
                if screen.phase != MapPhase::Idle {
                    return;
                }
                screen.open_location(index);
                self.runtime.vm.emit(
                    "map_location_page_open",
                    Map::from_iter([
                        ("location".to_string(), json!(index)),
                        ("result_written".to_string(), json!(false)),
                    ]),
                );
            }
            MapHit::Card(slot) => {
                let Some(screen) = self.map_screen.as_ref() else {
                    return;
                };
                let MapView::Location(location) = screen.view else {
                    return;
                };
                let Some(choice) = screen.activate_card_result(slot, location, &values) else {
                    return;
                };
                self.map_choose(choice);
            }
            MapHit::ListRow(row) => {
                let Some(choice) = self
                    .map_screen
                    .as_ref()
                    .and_then(|screen| screen.activate_list_row(row))
                else {
                    return;
                };
                self.map_choose(choice);
            }
        }
    }

    fn map_keyboard_activate(&mut self) {
        let values = self.map_values();
        let (view, focus_location, focus_card, list_choice) = {
            let Some(screen) = self.map_screen.as_ref() else {
                return;
            };
            if screen.phase != MapPhase::Idle {
                return;
            }
            let list_choice = if !screen.is_locations_mode() {
                screen.activate_list_row(screen.list_selected)
            } else {
                None
            };
            (
                screen.view,
                screen.focus_location,
                screen.focus_card,
                list_choice,
            )
        };
        match view {
            MapView::Map if focus_location.is_some() => {
                let index = focus_location.unwrap();
                let available = self
                    .map_screen
                    .as_ref()
                    .and_then(|screen| screen.locations())
                    .is_some_and(|runtime| runtime.location_available(index, &values));
                if available {
                    if let Some(screen) = self.map_screen.as_mut() {
                        screen.open_location(index);
                    }
                    self.runtime.vm.emit(
                        "map_location_page_open",
                        Map::from_iter([
                            ("location".to_string(), json!(index)),
                            ("result_written".to_string(), json!(false)),
                        ]),
                    );
                    return;
                }
            }
            MapView::Location(location) if focus_card.is_some() => {
                let slot = focus_card.unwrap();
                let choice = self
                    .map_screen
                    .as_ref()
                    .and_then(|screen| screen.activate_card_result(slot, location, &values));
                if let Some(choice) = choice {
                    self.map_choose(choice);
                    return;
                }
            }
            _ => {}
        }
        if let Some(choice) = list_choice {
            self.map_choose(choice);
        }
    }

    pub(super) fn handle_map_event(&mut self, event: &InputEvent) {
        let Some(screen) = self.map_screen.as_ref() else {
            return;
        };
        if screen.phase != MapPhase::Idle {
            return;
        }
        let characters_mode = screen.is_characters_mode();
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                // A function key acts once per press.
                if event.repeat
                    && matches!(key, SDLK_F5 | SDLK_F6 | SDLK_F7 | SDLK_F8 | SDLK_F9)
                {
                    return;
                }
                if characters_mode {
                    match key {
                        SDLK_F5 => self.handle_map_command(3),
                        SDLK_F6 => self.handle_map_command(2),
                        SDLK_F7 => self.handle_map_command(1),
                        SDLK_F8 => self.handle_map_command(0),
                        SDLK_F9 => self.handle_map_command(8),
                        SDLK_ESCAPE | SDLK_TAB | SDLK_F10 => {
                            self.open_system_menu();
                        }
                        // Y / y: confirm button when it is shown.
                        0x59 | 0x79 => {
                            let values = self.map_values();
                            let choice = self
                                .map_screen
                                .as_ref()
                                .and_then(|screen| {
                                    screen.character_confirm_choice(
                                        MapHit::CharConfirm,
                                        &values,
                                    )
                                });
                            if let Some(choice) = choice {
                                self.play_map_character_sound(2);
                                self.map_choose(choice);
                            }
                        }
                        // 1 (number row or keypad): first option when shown.
                        0x31 | 0x4000_0059 => {
                            let values = self.map_values();
                            let choice = self
                                .map_screen
                                .as_ref()
                                .and_then(|screen| {
                                    screen.character_confirm_choice(
                                        MapHit::CharOption(0),
                                        &values,
                                    )
                                });
                            if let Some(choice) = choice {
                                self.play_map_character_sound(2);
                                self.map_choose(choice);
                            }
                        }
                        // 2 (number row or keypad): second option when shown.
                        0x32 | 0x4000_005A => {
                            let values = self.map_values();
                            let choice = self
                                .map_screen
                                .as_ref()
                                .and_then(|screen| {
                                    screen.character_confirm_choice(
                                        MapHit::CharOption(1),
                                        &values,
                                    )
                                });
                            if let Some(choice) = choice {
                                self.play_map_character_sound(2);
                                self.map_choose(choice);
                            }
                        }
                        _ => {}
                    }
                    return;
                }
                if (0x31..=0x39).contains(&key) {
                    let key_index = (key - 0x31) as usize;
                    let values = self.map_values();
                    if let Some(screen) = self.map_screen.as_mut() {
                        if matches!(screen.view, MapView::Map)
                            && screen.is_locations_mode()
                        {
                            screen.focus_digit_key(key_index, &values);
                        }
                    }
                    return;
                }
                match key {
                    SDLK_F5 => self.handle_map_command(3),
                    SDLK_F6 => self.handle_map_command(2),
                    SDLK_F7 => self.handle_map_command(1),
                    SDLK_F8 => self.handle_map_command(0),
                    SDLK_F9 => self.handle_map_command(8),
                    SDLK_ESCAPE => {
                        let on_page = self
                            .map_screen
                            .as_ref()
                            .is_some_and(|screen| matches!(screen.view, MapView::Location(_)));
                        if on_page {
                            self.map_back_to_map();
                        } else {
                            self.open_system_menu();
                        }
                    }
                    SDLK_TAB | SDLK_F10 => {
                        self.open_system_menu();
                    }
                    SDLK_RETURN => {
                        self.map_keyboard_activate();
                    }
                    SDLK_LEFT | SDLK_RIGHT | SDLK_UP | SDLK_DOWN => {
                        let values = self.map_values();
                        let Some(screen) = self.map_screen.as_mut() else {
                            return;
                        };
                        if let MapView::Location(location) = screen.view {
                            match key {
                                SDLK_LEFT => {
                                    screen.move_card_focus_horizontal(&values, location, false)
                                }
                                SDLK_RIGHT => {
                                    screen.move_card_focus_horizontal(&values, location, true)
                                }
                                SDLK_UP => screen.move_card_focus_vertical(&values, location, true),
                                SDLK_DOWN => {
                                    screen.move_card_focus_vertical(&values, location, false)
                                }
                                _ => {}
                            }
                        } else if matches!(screen.mode, MapMode::ChoiceList { .. }) {
                            match key {
                                SDLK_UP => screen.move_list_selection(-1, true),
                                SDLK_DOWN => screen.move_list_selection(1, true),
                                _ => {}
                            }
                        }
                    }
                    SDLK_PAGEUP => {
                        if let Some(screen) = self.map_screen.as_mut() {
                            if matches!(screen.mode, MapMode::ChoiceList { .. }) {
                                screen.move_list_selection(-(MAP_LIST_VISIBLE_ROWS as i32), false);
                            }
                        }
                    }
                    SDLK_PAGEDOWN => {
                        if let Some(screen) = self.map_screen.as_mut() {
                            if matches!(screen.mode, MapMode::ChoiceList { .. }) {
                                screen.move_list_selection(MAP_LIST_VISIBLE_ROWS as i32, false);
                            }
                        }
                    }
                    _ => {}
                }
            }
            "mousemotion" => {
                let Some((dx, dy)) = self.map_design_point(event) else {
                    return;
                };
                if let Some(slot) = self.map_command_slot_at_design(dx, dy) {
                    self.command_strip.hover(Some(slot));
                    let values = self.map_values();
                    if let Some(screen) = self.map_screen.as_mut() {
                        screen.set_hover(None);
                        screen.focus_location = None;
                        screen.focus_card = None;
                        screen.update_pointer(Some((dx, dy)), &values);
                    }
                    return;
                }
                self.command_strip.hover(None);
                let values = self.map_values();
                if characters_mode {
                    let (previous_hover, hit) = {
                        let Some(screen) = self.map_screen.as_ref() else {
                            return;
                        };
                        (screen.hovered, screen.hit_at(dx, dy, &values))
                    };
                    let play_hover = hit != previous_hover
                        && self.map_screen.as_ref().is_some_and(|screen| {
                            screen.character_hover_sound_target(hit, &values)
                        });
                    if let Some(screen) = self.map_screen.as_mut() {
                        screen.focus_location = None;
                        screen.focus_card = None;
                        screen.set_hover(hit);
                        screen.update_pointer(Some((dx, dy)), &values);
                    }
                    if play_hover {
                        self.play_map_character_sound(0);
                    }
                    return;
                }
                let hit = self
                    .map_screen
                    .as_ref()
                    .and_then(|screen| screen.hit_at(dx, dy, &values));
                if let Some(screen) = self.map_screen.as_mut() {
                    screen.focus_location = None;
                    screen.focus_card = None;
                    screen.set_hover(hit);
                }
            }
            "mousebuttondown" => {
                if event.button == Some(SDL_BUTTON_RIGHT) {
                    if characters_mode {
                        return;
                    }
                    let on_page = self
                        .map_screen
                        .as_ref()
                        .is_some_and(|screen| matches!(screen.view, MapView::Location(_)));
                    if on_page {
                        self.map_back_to_map();
                    }
                    return;
                }
                if event.button != Some(SDL_BUTTON_LEFT) {
                    return;
                }
                let Some((dx, dy)) = self.map_design_point(event) else {
                    return;
                };
                if let Some(slot) = self.map_command_slot_at_design(dx, dy) {
                    self.command_strip.hover(Some(slot));
                    self.command_strip.active_slot = Some(slot);
                    if let Some(screen) = self.map_screen.as_mut() {
                        screen.set_hover(None);
                        screen.set_pressed(Some(MapHit::Command(slot)));
                    }
                    return;
                }
                self.command_strip.active_slot = None;
                let values = self.map_values();
                let hit = self
                    .map_screen
                    .as_ref()
                    .and_then(|screen| screen.hit_at(dx, dy, &values));
                let active = hit.is_some_and(|hit| self.map_hit_activatable(hit, &values));
                if let Some(screen) = self.map_screen.as_mut() {
                    screen.focus_location = None;
                    screen.focus_card = None;
                    screen.set_hover(hit);
                    screen.set_pressed(if active { hit } else { None });
                    screen.update_pointer(Some((dx, dy)), &values);
                }
            }
            "mousebuttonup" => {
                if event.button != Some(SDL_BUTTON_LEFT) {
                    return;
                }
                let pressed = self.map_screen.as_ref().and_then(|screen| screen.pressed);
                self.command_strip.active_slot = None;
                let Some((dx, dy)) = self.map_design_point(event) else {
                    if let Some(screen) = self.map_screen.as_mut() {
                        screen.set_pressed(None);
                    }
                    return;
                };
                if let Some(slot) = self.map_command_slot_at_design(dx, dy) {
                    self.command_strip.hover(Some(slot));
                    let values = self.map_values();
                    if let Some(screen) = self.map_screen.as_mut() {
                        screen.set_hover(None);
                        screen.set_pressed(None);
                        screen.update_pointer(Some((dx, dy)), &values);
                    }
                    if pressed == Some(MapHit::Command(slot)) {
                        self.handle_map_command(slot);
                    }
                    return;
                }
                self.command_strip.hover(None);
                let values = self.map_values();
                let release_hit = self
                    .map_screen
                    .as_ref()
                    .and_then(|screen| screen.hit_at(dx, dy, &values));
                if let Some(screen) = self.map_screen.as_mut() {
                    screen.set_hover(release_hit);
                    screen.set_pressed(None);
                    screen.update_pointer(Some((dx, dy)), &values);
                }
                if let (Some(pressed_hit), Some(released_hit)) = (pressed, release_hit) {
                    if pressed_hit == released_hit
                        && self.map_hit_activatable(pressed_hit, &values)
                    {
                        self.activate_map_hit(pressed_hit);
                    }
                }
            }
            "mousewheel" => {
                let step = self.wheel.step;
                if step == 0 {
                    return;
                }
                if let Some(screen) = self.map_screen.as_mut() {
                    if matches!(screen.mode, MapMode::ChoiceList { .. }) {
                        screen.move_list_selection(-step.signum(), false);
                    }
                }
            }
            _ => {}
        }
    }

    pub(super) fn tick_map_transition(&mut self) {
        let Some(screen) = self.map_screen.as_ref() else {
            return;
        };
        if screen.phase == MapPhase::Idle {
            return;
        }
        let force = self.input.held(6)
            || self.keys_down.contains(&SDLK_LCTRL)
            || self.keys_down.contains(&SDLK_RCTRL)
            || self.keys_down.contains(&SDLK_RETURN);
        let was_closing = screen.phase == MapPhase::Closing;
        let closed = self
            .map_screen
            .as_mut()
            .map(|screen| screen.advance_transition(force) && was_closing)
            .unwrap_or(false);
        if closed {
            self.finish_map_screen_close();
        }
    }

    fn finish_map_screen_close(&mut self) {
        let screen = self.map_screen.take();
        self.map_previous_frame = None;
        self.runtime.map_call_active = false;
        self.last_map_hits.clear();
        self.command_strip.hover(None);
        self.command_strip.active_slot = None;
        self.runtime.after_choice_or_map_selection();
        self.skip_mode = self.runtime.skip_mode_flag();
        self.auto_mode = self.runtime.auto_mode_flag();
        self.map_black_hold = true;
        // An effect may start before another frame is drawn.
        let (width, height) = self.map_frame_size();
        self.runtime.last_rendered_frame =
            FrameBuffer::new_with_clear(width, height, [0, 0, 0, 255]).ok();
        if let Some(screen) = screen {
            self.runtime.vm.emit(
                "map_screen_close",
                Map::from_iter([
                    (
                        "result".to_string(),
                        json!(screen.chosen.map(|chosen| chosen.result)),
                    ),
                    (
                        "arg".to_string(),
                        json!(screen.chosen.and_then(|chosen| chosen.arg)),
                    ),
                    ("result_written".to_string(), json!(screen.chosen.is_some())),
                ]),
            );
        }
    }

    pub(super) fn draw_map_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        if self.map_screen.is_none() {
            return Vec::new();
        }
        let values = self.map_values();
        let mut renderer = self.text_renderer.take();
        let mut hits = {
            let Some(screen) = self.map_screen.as_mut() else {
                self.text_renderer = renderer;
                return Vec::new();
            };
            screen.render(frame, &values, renderer.as_mut())
        };
        self.text_renderer = renderer;
        let strip_hits = self.map_command_regions(frame.width, frame.height);
        self.draw_command_strip_overlay(frame, &strip_hits);
        hits.extend(strip_hits);
        if let Some(screen) = self.map_screen.as_mut() {
            screen.apply_opening_fade(frame, self.map_previous_frame.as_ref());
        }
        self.last_map_hits = hits.clone();
        hits
    }
}
