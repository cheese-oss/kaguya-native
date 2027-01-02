use super::messages::AfterMessage;
use super::*;

impl InteractiveApp {
    pub fn set_gallery_item_count(&mut self, item_count: usize, page_size: usize) {
        self.gallery_page = GalleryPageController::new(item_count, page_size);
    }

    pub(super) fn emit_gallery_page_event(&mut self, key: &str, page: usize) {
        self.emit_input_action(
            if key == "F5" { 18 } else { 19 },
            format!("gallery page {key} -> page {page}"),
        );
        self.runtime.vm.emit(
            "gallery_page",
            Map::from_iter([
                ("key".to_string(), json!(key)),
                ("page".to_string(), json!(page)),
                (
                    "page_count".to_string(),
                    json!(self.gallery_page.page_count()),
                ),
                (
                    "item_count".to_string(),
                    json!(self.gallery_page.item_count),
                ),
                (
                    "read_state_refresh".to_string(),
                    json!("unread bookkeeping refreshed"),
                ),
            ]),
        );
    }

    /// Public hook for gallery F5/F6 held repeat updates.
    pub fn gallery_page_held_tick(&mut self, f5_held: bool, f6_held: bool) -> Option<usize> {
        let page = self.gallery_page.tick(f5_held, f6_held)?;
        self.emit_gallery_page_event(if f5_held { "F5" } else { "F6" }, page);
        Some(page)
    }

    /// Handle a window menu command. Mode commands queue scene keys; the
    /// others act on the current screen.
    pub fn handle_menu_command(&mut self, command: MenuCommand) -> Option<MenuCommand> {
        if self.replay_transition_blocks_input() || self.message_box.is_some() {
            return None;
        }
        // A replay's window menu has no gallery or return-to-title items.
        if self.scene_replay_running()
            && matches!(
                command,
                MenuCommand::CgMode
                    | MenuCommand::ReplayMode
                    | MenuCommand::MusicMode
                    | MenuCommand::Title
            )
        {
            return None;
        }
        let command = self.runtime.handle_menu_command(command)?;
        match command {
            MenuCommand::CgMode | MenuCommand::ReplayMode => {
                let kind = if command == MenuCommand::CgMode {
                    GalleryKind::Cg
                } else {
                    GalleryKind::Scene
                };
                if self.change_screen(ScreenChange::Gallery(kind)) {
                    if self.title_menu_active {
                        self.title_menu_message = None;
                        self.emit_title_action("gallery_menu_command", command.as_str());
                    }
                } else if self.title_menu_active {
                    self.title_menu_message = Some(MessageId::GalleryUnavailable.text().into());
                    self.log(format!(
                        "{} is unavailable: the title has no data for it",
                        command.scene_key().unwrap_or("gallery mode")
                    ));
                    self.emit_title_action("gallery_menu_command", command.as_str());
                }
            }
            MenuCommand::MusicMode => {
                self.change_screen(ScreenChange::Music(None));
            }
            MenuCommand::Title => {
                if self.gallery_active && self.gallery_from_title {
                    self.change_screen(ScreenChange::Close("menu_title"));
                } else {
                    self.return_to_title_after_scene_end();
                }
            }
            MenuCommand::MenuShow => self.open_system_menu(),
            MenuCommand::Next => {
                if self.title_menu_active {
                    self.title_select_delta(1);
                } else if self.system_active {
                    self.system_select_delta(1);
                } else if self.runtime.vm.current_menu.is_some() {
                    self.select_menu_delta(1);
                }
            }
            MenuCommand::Prev => {
                if self.title_menu_active {
                    self.title_select_delta(-1);
                } else if self.system_active {
                    self.system_select_delta(-1);
                } else if self.runtime.vm.current_menu.is_some() {
                    self.select_menu_delta(-1);
                }
            }
            MenuCommand::WindowErase => {
                self.runtime.erase_message_window("menu_window_erase");
                self.message_window_erased = true;
            }
            MenuCommand::Back => {
                if self.system_active {
                    self.system_back();
                } else if self.controller_screen_active {
                    self.close_controller_screen();
                } else if self.music_mode_active {
                    self.close_music_mode();
                } else if self.title_menu_active {
                    self.open_system_menu();
                } else {
                    self.open_pause();
                }
            }
        }
        Some(command)
    }

    // -- CG / Scene gallery modal screens -----------------------------------

    pub(super) fn configure_gallery_unlocks_from_config(&mut self) {
        let key = self
            .ui_pack
            .as_ref()
            .and_then(|pack| pack.gallery.as_ref())
            .map(|gallery| gallery.config.unlocks_key.clone())
            .unwrap_or_else(|| "gallery_unlocks".into());
        let raw = if self.config_enabled {
            std::fs::read_to_string(&self.config_path)
                .ok()
                .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        } else {
            None
        };
        let present = raw.as_ref().and_then(|value| value.get(&key)).is_some();
        self.gallery_unlocks_present_in_config = present;
        if key != "gallery_unlocks" {
            self.config
                .apply_gallery_unlocks_from_config_value(raw.as_ref(), &key);
        } else {
            self.config.gallery_unlocks_key = key;
        }
    }

    pub fn ensure_gallery_screen(&mut self) -> bool {
        if self.gallery_screen.is_some() {
            return false;
        }
        let mut screen = GalleryScreen::build(self.runtime.game(), self.ui_pack.as_ref());
        let diagnostics = screen.drain_diagnostics();
        for diagnostic in &diagnostics {
            if diagnostic.level == "warning" {
                self.log(format!("warning: {}", diagnostic.message));
            }
        }
        for diagnostic in &diagnostics {
            if diagnostic.code.starts_with("gallery.selector_page_")
                && self.reported_files.insert("gallery selector page buttons".into())
            {
                let mut details = Map::new();
                details.insert("code".into(), json!(diagnostic.code));
                details.insert("error".into(), json!(diagnostic.message));
                self.log_player_message(MessageId::Silent, "continues", details);
            }
        }
        self.runtime.vm.diagnostics.extend(diagnostics);
        self.gallery_screen = Some(screen);
        self.seed_gallery_unlocks_from_legacy_if_needed();
        true
    }

    fn seed_gallery_unlocks_from_legacy_if_needed(&mut self) {
        if self.gallery_unlocks_present_in_config || self.config_enabled {
            if self.gallery_unlocks_present_in_config {
                return;
            }
        }
        let Some(screen) = self.gallery_screen.as_ref() else {
            return;
        };
        let data = screen.data.clone();
        let picture_key = self.runtime.game().params.picture_key().map(<[u8]>::to_vec);
        let parsed = match self.save_store.read_legacy_secret(picture_key.as_deref()) {
            Ok(Some(secret)) => secret,
            Ok(None) => return,
            Err(exc) => {
                self.runtime.vm.add_diagnostic(
                    "gallery.secret_ini_invalid",
                    format!(
                        "Save/secret.ini could not be parsed read-only: {exc}; gallery unlock state left at native config/default"
                    ),
                    "warning",
                    Map::new(),
                );
                return;
            }
        };
        let mut diagnostics = Vec::new();
        let state = unlocks_from_secret(&data, &parsed, &mut diagnostics);
        for diagnostic in &diagnostics {
            self.runtime.vm.diagnostics.push(diagnostic.clone());
            self.log(format!("{}: {}", diagnostic.code, diagnostic.message));
        }
        if !state.is_empty() {
            self.config.gallery_unlocks = state;
            self.config_dirty = true;
        }
    }

    pub(super) fn begin_gallery_modal_flags(&mut self) {
        if self.gallery_modal_flags.is_some() {
            return;
        }
        let before = self.modal_context();
        let flags = GalleryModalFlags {
            modal_flag_a: self.runtime.modal_flag_a,
            modal_flag_b: self.runtime.modal_flag_b,
            overlay_visible: self.runtime.overlay_visible,
            skip_flags: self.runtime.skip_flags,
            auto_flags: self.runtime.auto_flags,
        };
        self.gallery_modal_flags = Some(flags);
        self.runtime.modal_flag_a = 1;
        self.runtime.modal_flag_b = 1;
        self.emit_modal_enter("gallery_modal_flags", before, true);
    }

    pub(super) fn finish_gallery_modal_flags(&mut self, restore: bool, action: &str) {
        let Some(flags) = self.gallery_modal_flags.take() else {
            return;
        };
        if restore {
            self.runtime.modal_flag_a = flags.modal_flag_a;
            self.runtime.modal_flag_b = flags.modal_flag_b;
            self.runtime.overlay_visible = flags.overlay_visible;
            self.runtime.skip_flags = flags.skip_flags;
            self.runtime.auto_flags = flags.auto_flags;
        }
        self.emit_modal_leave("gallery_modal_flags", action, restore, true);
    }

    pub fn gallery_has_groups(&self, kind: GalleryKind) -> bool {
        self.gallery_screen
            .as_ref()
            .is_some_and(|screen| !screen.data.groups(kind).is_empty())
    }

    pub fn open_gallery_mode(&mut self, kind: GalleryKind, from_title: bool) -> bool {
        self.ensure_gallery_screen();
        let Some(screen) = self.gallery_screen.as_ref() else {
            return false;
        };
        let group_count = screen.data.groups(kind).len();
        let stylized = screen.stylized;
        let asset_count = screen.assets.assets.len();
        let policy = screen.unlock_update_policy().as_str();
        let unlocks_key = screen.unlocks_key().to_string();
        if group_count == 0 {
            self.runtime.vm.add_diagnostic(
                "gallery.no_groups",
                format!(
                    "gallery {} screen requested but params.dat has no {} groups; showing placeholder",
                    kind.as_str(),
                    kind.as_str()
                ),
                "info",
                Map::new(),
            );
            return false;
        }
        self.abort_music_gallery_for_transition("open_gallery");
        if self.selection_screen.is_some() {
            self.selection_screen = None;
            self.last_selection_hits.clear();
        }
        if self.system_active {
            self.system_active = false;
            self.system_system_page_reset_after_gallery();
        }
        // A gallery shown after a replay still belongs to the title.
        self.gallery_from_title = from_title
            || self.title_menu_active
            || (self.gallery_active && self.gallery_from_title);
        self.gallery_view = GalleryView::new(kind);
        self.gallery_active = true;
        self.gallery_view.status_message = None;
        self.gallery_view.scene_error = None;
        self.begin_gallery_modal_flags();
        self.last_gallery_hits.clear();
        self.runtime.vm.emit(
            "gallery_screen_open",
            Map::from_iter([
                ("kind".to_string(), json!(kind.as_str())),
                ("mode".to_string(), json!(kind.screen_key())),
                ("stylized".to_string(), json!(stylized)),
                ("group_count".to_string(), json!(group_count)),
                ("asset_count".to_string(), json!(asset_count)),
                ("from_title".to_string(), json!(self.gallery_from_title)),
                ("unlocks_key".to_string(), json!(unlocks_key)),
                ("unlock_update_policy".to_string(), json!(policy)),
                ("placeholder".to_string(), json!(!stylized)),
            ]),
        );
        self.log(format!(
            "gallery opened: kind={} groups={group_count} assets={asset_count} stylized={stylized}",
            kind.as_str()
        ));
        if self.gallery_from_title {
            self.enter_screen_music(kind.into());
        }
        true
    }

    pub(super) fn system_system_page_reset_after_gallery(&mut self) {
        self.system_page = SystemPage::Main;
        self.system_selected_index = 0;
        self.system_scroll = 0;
        self.system_message = None;
        self.last_system_hits.clear();
    }

    pub fn close_gallery_mode(&mut self, reason: &str) {
        if !self.gallery_active {
            return;
        }
        self.leave_gallery_mode(reason);
        if self.title_menu_active {
            self.enter_screen_music(MusicScreenKind::Title);
        }
    }

    /// Close the gallery, leaving the music to the screen that follows.
    pub(super) fn leave_gallery_mode(&mut self, reason: &str) {
        if !self.gallery_active {
            return;
        }
        let kind = self.gallery_view.kind;
        let group = self.gallery_view.selected_group;
        let page = self.gallery_view.cell_page;
        self.gallery_active = false;
        self.gallery_view.hover = None;
        self.gallery_view.pressed = None;
        self.gallery_view.detail = None;
        self.gallery_replay_flag = 0;
        self.finish_gallery_modal_flags(true, "close_gallery");
        self.last_gallery_hits.clear();
        self.write_ui_close_mouse_lock("close_gallery_mode");
        let should_title = self.gallery_from_title || self.title_menu_active;
        self.gallery_from_title = false;
        if should_title {
            if !self.title_menu_active {
                self.show_title_menu();
            }
        }
        self.runtime.vm.emit(
            "gallery_close",
            Map::from_iter([
                ("reason".to_string(), json!(reason)),
                ("kind".to_string(), json!(kind.as_str())),
                ("group".to_string(), json!(group)),
                ("page".to_string(), json!(page)),
                ("returned_to_title".to_string(), json!(should_title)),
            ]),
        );
        self.log(format!("gallery closed: reason={reason}"));
    }

    pub fn switch_gallery_mode(&mut self, target: GallerySwitchTarget) {
        let from = self.gallery_view.kind;
        self.runtime.vm.emit(
            "gallery_mode_switch",
            Map::from_iter([
                ("from".to_string(), json!(from.as_str())),
                ("to".to_string(), json!(target.as_str())),
            ]),
        );
        match target {
            GallerySwitchTarget::Cg | GallerySwitchTarget::Scene => {
                let kind = if target == GallerySwitchTarget::Cg {
                    GalleryKind::Cg
                } else {
                    GalleryKind::Scene
                };
                let available = self
                    .gallery_screen
                    .as_ref()
                    .is_some_and(|screen| !screen.data.groups(kind).is_empty());
                if !available {
                    self.runtime.vm.add_diagnostic(
                        "gallery.mode_switch_unavailable",
                        format!(
                            "gallery switch target {} has no params groups; staying on {}",
                            kind.as_str(),
                            from.as_str()
                        ),
                        "info",
                        Map::new(),
                    );
                    return;
                }
                self.gallery_view = GalleryView::new(kind);
                self.last_gallery_hits.clear();
                self.log(format!(
                    "gallery mode switched: {} -> {}",
                    from.as_str(),
                    kind.as_str()
                ));
                if self.gallery_from_title {
                    self.enter_screen_music(kind.into());
                }
            }
            GallerySwitchTarget::Music => {
                self.leave_gallery_mode("switch_music");
                self.open_music_gallery();
                self.log("gallery switched to music gallery");
            }
            GallerySwitchTarget::Title => {
                self.close_gallery_mode("switch_title");
                if !self.title_menu_active {
                    self.open_title_menu();
                }
                self.log("gallery switched to title");
            }
        }
    }

    pub(super) fn gallery_frame_size(&self) -> (i32, i32) {
        if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        }
    }

    fn gallery_unlock_policy(&self) -> crate::ui_pack::UnlockUpdatePolicy {
        self.gallery_screen
            .as_ref()
            .map(|screen| screen.unlock_update_policy())
            .or_else(|| {
                self.ui_pack
                    .as_ref()
                    .and_then(|pack| pack.gallery.as_ref())
                    .map(|gallery| gallery.config.unlock_update_policy)
            })
            .unwrap_or(crate::ui_pack::UnlockUpdatePolicy::OnDisplay)
    }

    fn gallery_policy_allows_unlock(&self, kind: GalleryKind) -> bool {
        match self.gallery_unlock_policy() {
            crate::ui_pack::UnlockUpdatePolicy::OnDisplay => true,
            crate::ui_pack::UnlockUpdatePolicy::OnReplay => kind == GalleryKind::Scene,
            crate::ui_pack::UnlockUpdatePolicy::Explicit => false,
        }
    }

    fn gallery_unlock_key(
        &mut self,
        kind: GalleryKind,
        group: &str,
        item: &str,
        reason: &str,
        source: &str,
        extra: Map<String, Value>,
    ) -> bool {
        if !self.gallery_policy_allows_unlock(kind) {
            return false;
        }
        let changed = self
            .config
            .gallery_unlocks
            .set_unlocked(kind, group, item, true);
        if !changed {
            return false;
        }
        self.gallery_unlocks_present_in_config = true;
        if self.config_enabled {
            self.persist_config();
        }
        let mut data = extra;
        data.insert("kind".into(), json!(kind.as_str()));
        data.insert("group".into(), json!(group));
        data.insert("item".into(), json!(item));
        data.insert("reason".into(), json!(reason));
        data.insert("source".into(), json!(source));
        data.insert("persisted".into(), json!(self.config_enabled));
        self.runtime.vm.emit("gallery_unlock", data);
        self.log(format!(
            "gallery unlock: kind={} group={group:?} item={item:?} reason={reason} source={source}",
            kind.as_str()
        ));
        true
    }

    fn gallery_unlock_cg_displayed(&mut self, reason: &str) -> bool {
        let Some(detail) = self.gallery_view.detail.clone() else {
            return false;
        };
        let Some(cell) = self.gallery_screen.as_ref().and_then(|screen| {
            screen
                .data
                .cell_for_group(GalleryKind::Cg, detail.group_index, detail.cell_index)
                .cloned()
        }) else {
            return false;
        };
        let variation = detail
            .variation_index
            .min(cell.variation_total().saturating_sub(1));
        let Some(group) = cell.cg_group_name.clone() else {
            return false;
        };
        let Some(key) = cell.variation_key(variation).map(str::to_string) else {
            return false;
        };
        self.gallery_unlock_key(
            GalleryKind::Cg,
            &group,
            &key,
            reason,
            "gallery",
            Map::new(),
        )
    }

    fn gallery_unlock_scene_cell(
        &mut self,
        group_name: &str,
        cell: &GalleryCellData,
        reason: &str,
    ) -> bool {
        self.gallery_unlock_key(
            GalleryKind::Scene,
            group_name,
            &cell.item_name,
            reason,
            "gallery",
            Map::new(),
        )
    }

    fn gallery_gameplay_emit_diag(
        &mut self,
        code: &str,
        message: String,
        level: &str,
        extra: Map<String, Value>,
    ) {
        let prefix = if level == "warning" { "warning" } else { "info" };
        self.log(format!("{prefix}: {message}"));
        self.runtime
            .vm
            .add_diagnostic(code, message, level, extra);
    }

    fn gallery_gameplay_emit_diag_once(
        &mut self,
        key: impl Into<String>,
        code: &str,
        message: String,
        level: &str,
        extra: Map<String, Value>,
    ) {
        if !self.gallery_gameplay_diag_seen.insert(key.into()) {
            return;
        }
        self.gallery_gameplay_emit_diag(code, message, level, extra);
    }

    fn gallery_event_context(event: &crate::vm::Event) -> Map<String, Value> {
        let mut extra = Map::new();
        extra.insert(
            "script_index".into(),
            event.script_index.map(|v| json!(v)).unwrap_or(Value::Null),
        );
        extra.insert(
            "pc".into(),
            event.pc.map(|v| json!(v)).unwrap_or(Value::Null),
        );
        extra.insert("tick".into(), json!(event.tick));
        extra
    }

    fn gallery_gameplay_no_registry(&mut self) -> bool {
        let absent = self
            .gallery_gameplay_index
            .as_ref()
            .map(|index| !index.has_any_gallery_data() || !index.has_any_mapping())
            .unwrap_or(true);
        if absent {
            self.gallery_gameplay_emit_diag_once(
                "no_registry",
                "gallery.gameplay_no_registry",
                "params.dat has no usable thumbnail records/Cg/scene gallery/named position gallery registry; gameplay gallery unlock hooks are no-ops".into(),
                "info",
                Map::new(),
            );
        }
        absent
    }

    /// Consume newly emitted VM events for gameplay gallery unlocks (layer-0
    /// `layer group` CG unlock, `scene register instruction` scene register, `program call` 4/5
    /// all-flags) using a monotonic event cursor.
    pub fn process_gallery_events(&mut self) {
        let len = self.runtime.vm.events.len();
        if self.gallery_event_cursor > len {
            self.gallery_event_cursor = 0;
        }
        let start = self.gallery_event_cursor;
        if start >= len {
            self.gallery_event_cursor = len;
            return;
        }
        let pending: Vec<crate::vm::Event> = self.runtime.vm.events[start..len].to_vec();
        self.gallery_event_cursor = len;
        if !pending
            .iter()
            .any(|event| matches!(event.kind.as_str(), "layer" | "scene" | "program"))
        {
            return;
        }
        if self.gallery_gameplay_index.is_none() {
            let index = GalleryGameplayIndex::from_game(self.runtime.game());
            for diagnostic in &index.diagnostics {
                let message = diagnostic.message.clone();
                let code = diagnostic.code.clone();
                let level = diagnostic.level.clone();
                self.gallery_gameplay_emit_diag(&code, message, &level, Map::new());
            }
            self.gallery_gameplay_index = Some(index);
        }
        for event in &pending {
            match event.kind.as_str() {
                "layer" => self.handle_gallery_layer_event(event),
                "scene" => self.handle_gallery_scene_event(event),
                "program" => self.handle_gallery_program_event(event),
                _ => {}
            }
        }
    }

    fn handle_gallery_layer_event(&mut self, event: &crate::vm::Event) {
        if self.gallery_gameplay_no_registry() {
            return;
        }
        let event_source = event.data.get("source").cloned().unwrap_or(Value::Null);
        let Some(records) = event.data.get("records").and_then(Value::as_array) else {
            self.gallery_gameplay_emit_diag_once(
                "layer_records_missing",
                "gallery.gameplay_layer_record_invalid",
                "layer event has no records array; ignoring malformed layer event".into(),
                "warning",
                Self::gallery_event_context(event),
            );
            return;
        };
        let mut layer0_records: Vec<&Value> = Vec::new();
        let mut malformed = false;
        for record in records {
            let Some(obj) = record.as_object() else {
                malformed = true;
                continue;
            };
            match obj.get("layer").and_then(Value::as_i64) {
                Some(0) => layer0_records.push(record),
                Some(_) => {}
                None => malformed = true,
            }
        }
        if malformed {
            self.gallery_gameplay_emit_diag_once(
                "layer_record_invalid",
                "gallery.gameplay_layer_record_invalid",
                "layer event contains malformed record(s) without integer layer; skipped".into(),
                "warning",
                Self::gallery_event_context(event),
            );
        }
        if layer0_records.is_empty() {
            return;
        }
        if layer0_records.len() > 1 {
            let mut extra = Self::gallery_event_context(event);
            extra.insert("event_source".into(), event_source.clone());
            extra.insert("layer0_count".into(), json!(layer0_records.len()));
            self.gallery_gameplay_emit_diag(
                "gallery.gameplay_duplicate_layer0",
                format!(
                    "layer event has {} slot-0 records; using the first in group order",
                    layer0_records.len()
                ),
                "warning",
                extra,
            );
        }
        let first = layer0_records[0]
            .as_object()
            .expect("layer0 record is an object");
        let Some(layer_group_i64) = first.get("layer_group").and_then(Value::as_i64) else {
            let mut extra = Self::gallery_event_context(event);
            extra.insert("event_source".into(), event_source);
            self.gallery_gameplay_emit_diag_once(
                "layer_record_invalid",
                "gallery.gameplay_layer_record_invalid",
                "slot-0 layer record has no integer layer_group; ignoring".into(),
                "warning",
                extra,
            );
            return;
        };
        let Ok(layer_group) = i32::try_from(layer_group_i64) else {
            let mut extra = Self::gallery_event_context(event);
            extra.insert("event_source".into(), event_source);
            extra.insert("layer_group".into(), json!(layer_group_i64));
            self.gallery_gameplay_emit_diag_once(
                format!("layer_layer_group_out_of_i32:{layer_group_i64}"),
                "gallery.gameplay_layer_record_invalid",
                format!("slot-0 layer layer_group {layer_group_i64} is outside i32 range; ignoring"),
                "warning",
                extra,
            );
            return;
        };
        if layer_group < 0 {
            let mut extra = Self::gallery_event_context(event);
            extra.insert("event_source".into(), event_source);
            extra.insert("layer_group".into(), json!(layer_group));
            self.gallery_gameplay_emit_diag_once(
                format!("layer_layer_group_negative:{layer_group}"),
                "gallery.gameplay_layer_record_invalid",
                format!("slot-0 layer layer_group {layer_group} is negative; ignoring"),
                "warning",
                extra,
            );
            return;
        }
        let (targets, invalid_mapping, layer_group_count) = {
            let index = self
                .gallery_gameplay_index
                .as_ref()
                .expect("gameplay index built");
            (
                index.cg_variation_targets(layer_group).to_vec(),
                index.invalid_cg_layer_groups.contains(&layer_group),
                index.layer_group_count,
            )
        };
        if invalid_mapping {
            return;
        }
        if layer_group as usize >= layer_group_count {
            let mut extra = Self::gallery_event_context(event);
            extra.insert("event_source".into(), event_source);
            extra.insert("layer_group".into(), json!(layer_group));
            extra.insert("layer_group_count".into(), json!(layer_group_count));
            self.gallery_gameplay_emit_diag_once(
                format!("layer_layer_group_oob:{layer_group}"),
                "gallery.gameplay_layer_group_out_of_range",
                format!(
                    "slot-0 layer layer_group {layer_group} is outside params layer group table (count {layer_group_count}); ignored"
                ),
                "warning",
                extra,
            );
            return;
        }
        if targets.is_empty() {
            let mut extra = Self::gallery_event_context(event);
            extra.insert("event_source".into(), event_source);
            extra.insert("layer_group".into(), json!(layer_group));
            self.gallery_gameplay_emit_diag_once(
                format!("layer_layer_group_unmapped:{layer_group}"),
                "gallery.gameplay_layer_group_unmapped",
                format!(
                    "slot-0 layer layer_group {layer_group} is not referenced by any Cg variation; no CG unlock"
                ),
                "info",
                extra,
            );
            return;
        }
        for target in targets {
            let mut extra = Self::gallery_event_context(event);
            extra.insert("layer_group".into(), json!(layer_group));
            extra.insert("event_source".into(), event_source.clone());
            extra.insert("layer_source".into(), event_source.clone());
            if let Some(group_index) = event.data.get("group_index") {
                extra.insert("group_index".into(), group_index.clone());
            }
            self.gallery_unlock_key(
                GalleryKind::Cg,
                &target.group,
                &target.item,
                "gameplay_layer",
                "gameplay",
                extra,
            );
        }
    }

    fn handle_gallery_scene_event(&mut self, event: &crate::vm::Event) {
        if event.data.get("action").and_then(Value::as_str) != Some("register") {
            return;
        }
        if self.gallery_gameplay_no_registry() {
            return;
        }
        let scene_id_value = event.data.get("scene_id").cloned().unwrap_or(Value::Null);
        let scene_id = scene_id_value.as_i64();
        let (resolved_label, label_count) = {
            let index = self
                .gallery_gameplay_index
                .as_ref()
                .expect("gameplay index built");
            let label = scene_id
                .filter(|id| *id >= 0)
                .and_then(|id| index.named_position_names.get(id as usize).cloned());
            (label, index.named_position_names.len())
        };
        let Some(label) = resolved_label else {
            let mut extra = Self::gallery_event_context(event);
            extra.insert("scene_id".into(), scene_id_value.clone());
            extra.insert("action".into(), json!("register"));
            self.gallery_gameplay_emit_diag_once(
                format!("named_position_invalid:{scene_id_value}"),
                "gallery.gameplay_named_position_invalid",
                format!(
                    "scene register instruction scene_id {scene_id_value} is outside named position registry (count {label_count}); no scene unlock"
                ),
                "warning",
                extra,
            );
            return;
        };
        let targets = self
            .gallery_gameplay_index
            .as_ref()
            .expect("gameplay index built")
            .scene_targets(&label)
            .to_vec();
        if targets.is_empty() {
            let mut extra = Self::gallery_event_context(event);
            extra.insert("scene_id".into(), scene_id_value);
            extra.insert("label".into(), json!(label));
            self.gallery_gameplay_emit_diag_once(
                format!("named_position_unmapped:{label}"),
                "gallery.gameplay_named_position_unmapped",
                format!("NamedPosition {label:?} does not match any scene gallery File/scene cell; no scene unlock"),
                "info",
                extra,
            );
            return;
        }
        if targets.len() > 1 {
            let mut extra = Self::gallery_event_context(event);
            extra.insert("scene_id".into(), scene_id_value.clone());
            extra.insert("label".into(), json!(label));
            extra.insert("matches".into(), json!(targets.len()));
            self.gallery_gameplay_emit_diag_once(
                format!("named_position_ambiguous:{label}"),
                "gallery.gameplay_named_position_ambiguous",
                format!(
                    "NamedPosition {:?} matches {} scene cells in scene gallery; unlocking first in flattened order",
                    label,
                    targets.len()
                ),
                "warning",
                extra,
            );
        }
        let target = &targets[0];
        let mut extra = Self::gallery_event_context(event);
        extra.insert("scene_id".into(), scene_id_value);
        extra.insert("label".into(), json!(label));
        extra.insert("action".into(), json!("register"));
        self.gallery_unlock_key(
            GalleryKind::Scene,
            &target.group,
            &target.item,
            "gameplay_scene_register",
            "gameplay",
            extra,
        );
    }

    fn handle_gallery_program_event(&mut self, event: &crate::vm::Event) {
        let Some(program_id) = event.data.get("program_id").and_then(Value::as_i64) else {
            return;
        };
        if program_id != 4 && program_id != 5 {
            return;
        }
        if self.gallery_gameplay_no_registry() {
            return;
        }
        let allow_cg = matches!(
            self.gallery_unlock_policy(),
            crate::ui_pack::UnlockUpdatePolicy::OnDisplay
        );
        let allow_scene = matches!(
            self.gallery_unlock_policy(),
            crate::ui_pack::UnlockUpdatePolicy::OnDisplay
                | crate::ui_pack::UnlockUpdatePolicy::OnReplay
        );
        if !allow_cg && !allow_scene {
            return;
        }
        let (cg_targets, scene_targets) = {
            let index = self
                .gallery_gameplay_index
                .as_ref()
                .expect("gameplay index built");
            (index.cg_variations.clone(), index.scene_cells.clone())
        };
        let set = program_id == 4;
        let mut cg_changed = 0usize;
        let mut scene_changed = 0usize;
        if allow_cg {
            for target in cg_targets {
                if self
                    .config
                    .gallery_unlocks
                    .set_unlocked(GalleryKind::Cg, &target.group, &target.item, set)
                {
                    cg_changed += 1;
                }
            }
        }
        if allow_scene {
            for target in scene_targets {
                if self
                    .config
                    .gallery_unlocks
                    .set_unlocked(GalleryKind::Scene, &target.group, &target.item, set)
                {
                    scene_changed += 1;
                }
            }
        }
        let total_changed = cg_changed + scene_changed;
        if total_changed == 0 {
            return;
        }
        self.gallery_unlocks_present_in_config = true;
        if self.config_enabled {
            self.persist_config();
        }
        let mut kinds: Vec<&str> = Vec::new();
        if allow_cg {
            kinds.push("cg");
        }
        if allow_scene {
            kinds.push("scene");
        }
        let mut data = Self::gallery_event_context(event);
        data.insert("program_id".into(), json!(program_id));
        data.insert(
            "action".into(),
            json!(if set { "set_all" } else { "clear_all" }),
        );
        data.insert("reason".into(), json!(format!("program_{program_id}")));
        data.insert("source".into(), json!("gameplay"));
        data.insert("persisted".into(), json!(self.config_enabled));
        data.insert("kinds".into(), json!(kinds));
        data.insert("cg_changed".into(), json!(cg_changed));
        data.insert("scene_changed".into(), json!(scene_changed));
        data.insert("changed".into(), json!(total_changed));
        data.insert("updated".into(), json!(total_changed));
        let event_kind = if set {
            "gallery_unlock_all"
        } else {
            "gallery_clear_all"
        };
        self.runtime.vm.emit(event_kind, data);
        self.log(format!(
            "gallery all-flags: program_id={program_id} changed={total_changed} (cg={cg_changed}, scene={scene_changed}) persisted={}",
            self.config_enabled
        ));
    }

    fn activate_gallery_cg_cell(&mut self, slot: usize) {
        let opened = self.gallery_screen.as_ref().and_then(|screen| {
            screen.open_detail(&mut self.gallery_view, slot, &self.config.gallery_unlocks)
        });
        match opened {
            Some((group_index, cell_index, variation)) => {
                self.gallery_unlock_cg_displayed("detail_open");
                self.runtime.vm.emit(
                    "gallery_detail_open",
                    Map::from_iter([
                        ("group_index".to_string(), json!(group_index)),
                        ("cell_index".to_string(), json!(cell_index)),
                        ("variation_index".to_string(), json!(variation)),
                    ]),
                );
                self.log(format!(
                    "gallery detail opened: group={group_index} cell={cell_index} variation={variation}"
                ));
            }
            None => {
                self.runtime.vm.emit(
                    "gallery_cell_locked",
                    Map::from_iter([
                        ("slot".to_string(), json!(slot)),
                        ("action".to_string(), json!("noop")),
                    ]),
                );
            }
        }
    }

    fn activate_gallery_scene_cell(&mut self, slot: usize) {
        let target = match self
            .gallery_screen
            .as_ref()
            .map(|screen| screen.scene_replay_target(&self.gallery_view, slot))
        {
            Some(Ok(target)) => target,
            Some(Err(error)) => {
                self.fail_gallery_scene_replay(
                    &error.message,
                    &error.reason,
                    error.label_name.as_deref(),
                    slot,
                );
                return;
            }
            None => {
                self.fail_gallery_scene_replay(
                    SCENE_REPLAY_FAILED_MESSAGE,
                    "gallery screen unavailable",
                    None,
                    slot,
                );
                return;
            }
        };
        let cell = self
            .gallery_screen
            .as_ref()
            .and_then(|screen| {
                screen
                    .data
                    .cell_for_group(
                        GalleryKind::Scene,
                        self.gallery_view.selected_group,
                        target.cell_index,
                    )
                    .cloned()
            })
            .unwrap_or_default();
        // Validate script load and instruction-aligned offset before mutating
        // runtime state so failures leave no partial replay state.
        let mut precheck_diags = Vec::new();
        let script_result = self
            .runtime
            .game()
            .load_script_by_files_index(target.script_index, Some(&mut precheck_diags));
        self.runtime.vm.diagnostics.extend(precheck_diags);
        match script_result {
            Ok(script) => {
                let offset_ok = script
                    .instructions
                    .iter()
                    .any(|instruction| instruction.file_offset as i32 == target.byte_offset);
                if !offset_ok {
                    self.fail_gallery_scene_replay(
                        crate::gallery::SCENE_REPLAY_INVALID_MESSAGE,
                        &format!(
                            "NamedPosition {:?} byte offset {} is not an instruction start in Files[{}]",
                            target.label_name, target.byte_offset, target.script_index
                        ),
                        Some(&target.label_name),
                        slot,
                    );
                    return;
                }
            }
            Err(exc) => {
                self.fail_gallery_scene_replay(
                    SCENE_REPLAY_FAILED_MESSAGE,
                    &format!(
                        "could not open replay script Files[{}] for NamedPosition {:?}: {exc}",
                        target.script_index, target.label_name
                    ),
                    Some(&target.label_name),
                    slot,
                );
                return;
            }
        }
        self.begin_replay_launch(PendingReplay { slot, target, cell });
    }

    /// The gallery has faded out: stop its sounds and start the scene.
    pub(super) fn launch_gallery_scene_replay(&mut self, pending: PendingReplay) {
        let PendingReplay { slot, target, cell } = pending;
        let from_title = self.gallery_from_title;
        let saved_view = self.gallery_view.clone();
        self.stop_audio_and_reset_runtime_audio();
        self.switch_auto_and_skip_off();
        match self
            .runtime
            .start_load_replay(target.script_index, target.byte_offset)
        {
            Ok(()) => {
                self.replay_starting = true;
                let _ = self.runtime.vm.set_variable(ScriptVariable::Replay, 1);
                self.runtime.modal_flag_a = 0;
                self.runtime.modal_flag_b = 1;
                self.gallery_replay_flag = 1;
                self.runtime
                    .queue_scene_key("story", "gallery_scene_replay");
                self.runtime.ended = false;
                self.runtime.last_error = None;
                self.runtime.last_reason = None;
                self.waiting_text = false;
                self.menu_waiting = false;
                self.current_text_signature = None;
                let unlocked = self.gallery_unlock_scene_cell(
                    &target.group_name,
                    &cell,
                    "scene_replay_launch",
                );
                self.gallery_replay_return = Some(GalleryReplayReturn {
                    view: saved_view,
                    from_title,
                    label_name: target.label_name.clone(),
                });
                self.finish_gallery_modal_flags(false, "replay_handoff");
                self.gallery_active = false;
                self.title_menu_active = false;
                self.name_dialog = None;
                self.last_title_hits.clear();
                self.last_gallery_hits.clear();
                self.begin_replay_scene_fade_in();
                self.runtime.vm.emit(
                    "gallery_scene_replay_launch",
                    Map::from_iter([
                        ("group".to_string(), json!(target.group_name)),
                        ("cell_index".to_string(), json!(target.cell_index)),
                        ("item".to_string(), json!(target.item_name)),
                        ("label".to_string(), json!(target.label_name)),
                        ("script_index".to_string(), json!(target.script_index)),
                        ("byte_offset".to_string(), json!(target.byte_offset)),
                        ("replay".to_string(), json!(1)),
                        ("replay_script".to_string(), json!(target.script_index)),
                        ("replay_offset".to_string(), json!(target.byte_offset)),
                        ("queued_screen".to_string(), json!("story")),
                        (
                            "modal_flag_a".to_string(),
                            json!(self.runtime.modal_flag_a),
                        ),
                        (
                            "modal_flag_b".to_string(),
                            json!(self.runtime.modal_flag_b),
                        ),
                        (
                            "scene_replay_flag".to_string(),
                            json!(self.gallery_replay_flag),
                        ),
                        ("unlocked".to_string(), json!(unlocked)),
                        ("from_title".to_string(), json!(from_title)),
                    ]),
                );
                self.log(format!(
                    "gallery scene replay: label={:?} Files[{}] offset=0x{:X}",
                    target.label_name, target.script_index, target.byte_offset
                ));
            }
            Err(exc) => {
                self.enter_screen_music(MusicScreenKind::SceneGallery);
                self.fail_gallery_scene_replay(
                    SCENE_REPLAY_FAILED_MESSAGE,
                    &format!(
                        "start_load_replay failed for NamedPosition {:?} Files[{}] offset {}: {exc}",
                        target.label_name, target.script_index, target.byte_offset
                    ),
                    Some(&target.label_name),
                    slot,
                );
            }
        }
    }

    pub(super) fn note_replay_failure(&mut self, reason: &str, label_name: Option<&str>) {
        self.runtime.vm.add_diagnostic(
            "gallery.scene_replay_failed",
            format!("scene replay failed: {reason}"),
            "warning",
            Map::from_iter([("label".to_string(), json!(label_name))]),
        );
    }

    fn fail_gallery_scene_replay(
        &mut self,
        message: &str,
        reason: &str,
        label_name: Option<&str>,
        slot: usize,
    ) {
        self.gallery_replay_return = None;
        let mut details = Map::new();
        details.insert("item".into(), json!(slot));
        details.insert("label".into(), json!(label_name));
        details.insert("tab".into(), json!(self.gallery_view.selected_group));
        details.insert("reason".into(), json!(reason));
        self.note_replay_failure(&format!("slot {slot}: {reason}"), label_name);
        self.show_message(
            MessageId::ReplayStart,
            MessageId::ReplayStart.text().into(),
            AfterMessage::Stay,
            details,
        );
        self.runtime.vm.emit(
            "gallery_scene_replay_error",
            Map::from_iter([
                ("message".to_string(), json!(message)),
                ("reason".to_string(), json!(reason)),
                ("label".to_string(), json!(label_name)),
                ("slot".to_string(), json!(slot)),
                ("stayed_in_gallery".to_string(), json!(true)),
            ]),
        );
        self.log(format!("gallery scene replay error: {message} ({reason})"));
    }

    fn activate_gallery_hit(&mut self, hit: i32) {
        if self.gallery_view.detail.is_some() {
            match hit {
                GALLERY_HIT_DETAIL_BACK => {
                    self.gallery_view.detail = None;
                    self.runtime.vm.emit(
                        "gallery_detail_close",
                        Map::from_iter([("reason".to_string(), json!("back"))]),
                    );
                }
                GALLERY_HIT_DETAIL_DIFF_PREV | GALLERY_HIT_DETAIL_DIFF_NEXT => {
                    let delta = if hit == GALLERY_HIT_DETAIL_DIFF_PREV {
                        -1
                    } else {
                        1
                    };
                    let moved = self.gallery_screen.as_ref().and_then(|screen| {
                        screen.detail_step_variation(&mut self.gallery_view, delta)
                    });
                    if let Some(variation) = moved {
                        self.gallery_unlock_cg_displayed("detail_navigation");
                        self.runtime.vm.emit(
                            "gallery_detail_navigation",
                            Map::from_iter([
                                ("action".to_string(), json!("variation")),
                                ("variation_index".to_string(), json!(variation)),
                            ]),
                        );
                    }
                }
                GALLERY_HIT_DETAIL_PAGE_PREV | GALLERY_HIT_DETAIL_PAGE_NEXT => {
                    let delta = if hit == GALLERY_HIT_DETAIL_PAGE_PREV {
                        -1
                    } else {
                        1
                    };
                    let moved = self.gallery_screen.as_ref().is_some_and(|screen| {
                        screen.detail_step_page(&mut self.gallery_view, delta)
                    });
                    if moved {
                        self.gallery_unlock_cg_displayed("detail_page");
                        let details = self.gallery_view.detail.clone();
                        self.runtime.vm.emit(
                            "gallery_detail_navigation",
                            Map::from_iter([
                                ("action".to_string(), json!("page")),
                                (
                                    "variation_page".to_string(),
                                    json!(details.as_ref().map(|d| d.variation_page).unwrap_or(0)),
                                ),
                                (
                                    "variation_index".to_string(),
                                    json!(details.as_ref().map(|d| d.variation_index).unwrap_or(0)),
                                ),
                            ]),
                        );
                    }
                }
                GALLERY_HIT_DETAIL_FRAME_TOGGLE => {
                    if let Some(screen) = self.gallery_screen.as_ref() {
                        let visible = screen.detail_toggle_frame(&mut self.gallery_view);
                        self.runtime.vm.emit(
                            "gallery_detail_frame_toggle",
                            Map::from_iter([("frame_overlay".to_string(), json!(visible))]),
                        );
                    }
                }
                GALLERY_HIT_DETAIL_HIDE_UI => {
                    if let Some(screen) = self.gallery_screen.as_ref() {
                        let hidden = screen.detail_toggle_hide_ui(&mut self.gallery_view);
                        self.runtime.vm.emit(
                            "gallery_detail_hide_ui",
                            Map::from_iter([("hide_ui".to_string(), json!(hidden))]),
                        );
                    }
                }
                GALLERY_HIT_DETAIL_VALUE_BUTTON => {
                    let changed = self
                        .gallery_screen
                        .as_ref()
                        .and_then(|screen| screen.detail_cycle_value(&mut self.gallery_view));
                    if let Some(variation) = changed {
                        self.gallery_unlock_cg_displayed("detail_value");
                        self.runtime.vm.emit(
                            "gallery_detail_value",
                            Map::from_iter([("variation_index".to_string(), json!(variation))]),
                        );
                    }
                }
                _ => {}
            }
            return;
        }
        if (GALLERY_HIT_CELL_BASE..GALLERY_HIT_CELL_BASE + 9).contains(&hit) {
            let slot = (hit - GALLERY_HIT_CELL_BASE) as usize;
            let kind = self.gallery_view.kind;
            let has_cell = self.gallery_screen.as_ref().is_some_and(|screen| {
                screen
                    .visible_cell_index(&self.gallery_view, slot)
                    .is_some()
            });
            if has_cell {
                if kind == GalleryKind::Cg {
                    self.activate_gallery_cg_cell(slot);
                } else {
                    self.activate_gallery_scene_cell(slot);
                }
            }
            return;
        }
        let selector_slot_limit = self
            .gallery_screen
            .as_ref()
            .map(|screen| screen.layout().selector_positions.len().min(10) as i32)
            .unwrap_or(5);
        if (GALLERY_HIT_SELECTOR_BASE..GALLERY_HIT_SELECTOR_BASE + selector_slot_limit)
            .contains(&hit)
        {
            let slot = (hit - GALLERY_HIT_SELECTOR_BASE) as usize;
            let group_index = self
                .gallery_screen
                .as_ref()
                .and_then(|screen| screen.visible_selector_group(&self.gallery_view, slot));
            if let Some(group_index) = group_index {
                if let Some(screen) = self.gallery_screen.as_ref() {
                    let changed = screen.select_group(&mut self.gallery_view, group_index);
                    self.runtime.vm.emit(
                        "gallery_group_select",
                        Map::from_iter([
                            ("group_index".to_string(), json!(group_index)),
                            ("changed".to_string(), json!(changed)),
                            ("page_reset".to_string(), json!(changed)),
                        ]),
                    );
                }
            }
            return;
        }
        match hit {
            GALLERY_HIT_CELL_PAGE_PREV | GALLERY_HIT_CELL_PAGE_NEXT => {
                let delta = if hit == GALLERY_HIT_CELL_PAGE_PREV {
                    -1
                } else {
                    1
                };
                let changed = self
                    .gallery_screen
                    .as_ref()
                    .is_some_and(|screen| screen.step_cell_page(&mut self.gallery_view, delta));
                if changed {
                    self.runtime.vm.emit(
                        "gallery_cell_page",
                        Map::from_iter([
                            ("page".to_string(), json!(self.gallery_view.cell_page)),
                            ("delta".to_string(), json!(delta)),
                        ]),
                    );
                }
            }
            GALLERY_HIT_SELECTOR_PAGE_PREV | GALLERY_HIT_SELECTOR_PAGE_NEXT => {
                let delta = if hit == GALLERY_HIT_SELECTOR_PAGE_PREV {
                    -1
                } else {
                    1
                };
                let changed = self
                    .gallery_screen
                    .as_ref()
                    .is_some_and(|screen| screen.step_selector_page(&mut self.gallery_view, delta));
                if changed {
                    self.runtime.vm.emit(
                        "gallery_selector_page",
                        Map::from_iter([
                            ("page".to_string(), json!(self.gallery_view.selector_page)),
                            ("delta".to_string(), json!(delta)),
                        ]),
                    );
                }
            }
            GALLERY_HIT_SWITCH_CG => {
                self.change_screen(ScreenChange::Switch(GallerySwitchTarget::Cg));
            }
            GALLERY_HIT_SWITCH_SCENE => {
                self.change_screen(ScreenChange::Switch(GallerySwitchTarget::Scene));
            }
            GALLERY_HIT_SWITCH_MUSIC => {
                self.change_screen(ScreenChange::Switch(GallerySwitchTarget::Music));
            }
            GALLERY_HIT_SWITCH_TITLE => {
                self.change_screen(ScreenChange::Switch(GallerySwitchTarget::Title));
            }
            _ => {}
        }
    }

    pub(super) fn handle_gallery_event(&mut self, event: &InputEvent) {
        match event.kind.as_str() {
            "keydown" => {
                let key = event.key.unwrap_or(0);
                if self.gallery_view.detail.is_some() {
                    match key {
                        SDLK_ESCAPE | SDLK_BACKSPACE => {
                            self.gallery_view.detail = None;
                            self.runtime.vm.emit(
                                "gallery_detail_close",
                                Map::from_iter([("reason".to_string(), json!("escape"))]),
                            );
                        }
                        SDLK_LEFT | SDLK_UP => {
                            self.activate_gallery_hit(GALLERY_HIT_DETAIL_DIFF_PREV)
                        }
                        SDLK_RIGHT | SDLK_DOWN => {
                            self.activate_gallery_hit(GALLERY_HIT_DETAIL_DIFF_NEXT)
                        }
                        SDLK_PAGEUP => self.activate_gallery_hit(GALLERY_HIT_DETAIL_PAGE_PREV),
                        SDLK_PAGEDOWN => self.activate_gallery_hit(GALLERY_HIT_DETAIL_PAGE_NEXT),
                        SDLK_F5 => self.activate_gallery_hit(GALLERY_HIT_DETAIL_FRAME_TOGGLE),
                        0x66 => self.activate_gallery_hit(GALLERY_HIT_DETAIL_FRAME_TOGGLE),
                        0x68 => self.activate_gallery_hit(GALLERY_HIT_DETAIL_HIDE_UI),
                        _ => {}
                    }
                } else {
                    match key {
                        SDLK_ESCAPE => {
                            self.change_screen(ScreenChange::Close("escape"));
                        }
                        SDLK_F5 | SDLK_PAGEUP => {
                            if let Some(screen) = self.gallery_screen.as_ref() {
                                if screen.step_cell_page(&mut self.gallery_view, -1) {
                                    self.runtime.vm.emit(
                                        "gallery_cell_page",
                                        Map::from_iter([
                                            (
                                                "page".to_string(),
                                                json!(self.gallery_view.cell_page),
                                            ),
                                            ("delta".to_string(), json!(-1)),
                                        ]),
                                    );
                                }
                            }
                        }
                        SDLK_F6 | SDLK_PAGEDOWN => {
                            if let Some(screen) = self.gallery_screen.as_ref() {
                                if screen.step_cell_page(&mut self.gallery_view, 1) {
                                    self.runtime.vm.emit(
                                        "gallery_cell_page",
                                        Map::from_iter([
                                            (
                                                "page".to_string(),
                                                json!(self.gallery_view.cell_page),
                                            ),
                                            ("delta".to_string(), json!(1)),
                                        ]),
                                    );
                                }
                            }
                        }
                        SDLK_LEFT => self.cycle_gallery_group(-1),
                        SDLK_RIGHT | SDLK_TAB => self.cycle_gallery_group(1),
                        _ => {}
                    }
                }
            }
            "mousemotion" => {
                if let Some((x, y)) = self.event_point(event) {
                    let (w, h) = self.gallery_frame_size();
                    let hit = self
                        .gallery_screen
                        .as_ref()
                        .and_then(|screen| screen.hit_at(&self.gallery_view, x, y, w, h));
                    self.gallery_view.hover = hit.filter(|id| *id >= 0);
                }
            }
            "mousebuttondown" => {
                if event.button == Some(SDL_BUTTON_RIGHT) || event.button == Some(SDL_BUTTON_MIDDLE)
                {
                    if self.gallery_view.detail.take().is_some() {
                        self.runtime.vm.emit(
                            "gallery_detail_close",
                            Map::from_iter([("reason".to_string(), json!("right_click"))]),
                        );
                    } else {
                        self.change_screen(ScreenChange::Close("right_click"));
                    }
                    return;
                }
                if event.button != Some(SDL_BUTTON_LEFT) {
                    return;
                }
                let hit = self.event_point(event)
                    .and_then(|(x, y)| {
                        let (w, h) = self.gallery_frame_size();
                        self.gallery_screen
                            .as_ref()
                            .and_then(|screen| screen.hit_at(&self.gallery_view, x, y, w, h))
                    });
                self.gallery_view.pressed = hit;
                if self
                    .gallery_view
                    .detail
                    .as_ref()
                    .is_some_and(|detail| detail.hide_ui)
                {
                    if let Some(screen) = self.gallery_screen.as_ref() {
                        screen.detail_toggle_hide_ui(&mut self.gallery_view);
                    }
                    return;
                }
                if let Some(hit) = hit {
                    self.activate_gallery_hit(hit);
                }
            }
            "mousebuttonup" => {
                self.gallery_view.pressed = None;
            }
            "mousewheel" => self.handle_gallery_wheel(),
            _ => {}
        }
    }

    /// The wheel turns thumbnail pages and scrolls an opened picture, by one
    /// step per frame however far it is turned.
    fn handle_gallery_wheel(&mut self) {
        // Up is towards the previous page, the top and the left.
        let direction = -self.wheel.step;
        if direction == 0 || self.wheel.gallery_stepped {
            return;
        }
        self.wheel.gallery_stepped = true;
        if self.gallery_view.detail.is_some() {
            if let Some(screen) = self.gallery_screen.as_ref() {
                screen.detail_scroll(
                    self.runtime.game(),
                    &mut self.gallery_view,
                    &self.config.gallery_unlocks,
                    direction,
                );
            }
        } else if let Some(screen) = self.gallery_screen.as_ref() {
            if screen.step_cell_page(&mut self.gallery_view, direction) {
                self.runtime.vm.emit(
                    "gallery_cell_page",
                    Map::from_iter([
                        ("page".to_string(), json!(self.gallery_view.cell_page)),
                        ("delta".to_string(), json!(direction)),
                    ]),
                );
            }
        }
    }

    fn cycle_gallery_group(&mut self, delta: i32) {
        let Some(screen) = self.gallery_screen.as_ref() else {
            return;
        };
        let count = screen.group_count(self.gallery_view.kind);
        if count == 0 {
            return;
        }
        let current = self.gallery_view.selected_group as i32;
        let next = ((current + delta).rem_euclid(count as i32)) as usize;
        let changed = screen.select_group(&mut self.gallery_view, next);
        self.runtime.vm.emit(
            "gallery_group_select",
            Map::from_iter([
                ("group_index".to_string(), json!(next)),
                ("changed".to_string(), json!(changed)),
                ("page_reset".to_string(), json!(changed)),
            ]),
        );
    }

    pub(super) fn draw_gallery_overlay(&mut self, frame: &mut FrameBuffer) -> Vec<MenuHitRegion> {
        let view = self.gallery_view.clone();
        let unlocks = self.config.gallery_unlocks.clone();
        let overlay = self.ui_label_overlay.clone();
        let (hits, diagnostics) = {
            let game = self.runtime.game();
            let renderer = self.text_renderer.as_mut();
            let Some(screen) = self.gallery_screen.as_mut() else {
                return Vec::new();
            };
            screen.set_ui_label_overlay(overlay);
            let hits = screen.render(game, frame, renderer, &view, &unlocks);
            let diagnostics = screen.drain_diagnostics();
            (hits, diagnostics)
        };
        for diagnostic in diagnostics {
            if diagnostic.level == "warning" {
                self.log(format!("warning: {}", diagnostic.message));
            }
            self.runtime.vm.diagnostics.push(diagnostic);
        }
        hits
    }

    pub(super) fn return_to_gallery_after_replay(&mut self, marker: GalleryReplayReturn) {
        self.abort_selection_for_reset();
        self.enter_screen_music(MusicScreenKind::SceneGallery);
        self.reset_scene_state();
        self.abort_music_gallery_for_transition("return_to_gallery");
        self.clear_replay_state();
        self.ending_sequence_clear_after_replay();
        self.runtime.ended = false;
        self.runtime.last_reason = None;
        self.runtime.last_error = None;
        self.runtime.vm.load_replay_state = false;
        self.gallery_replay_flag = 0;
        self.ensure_gallery_screen();
        self.gallery_view = marker.view.clone();
        self.gallery_view.kind = GalleryKind::Scene;
        self.gallery_view.detail = None;
        self.gallery_view.hover = None;
        self.gallery_view.pressed = None;
        self.gallery_view.scene_error = None;
        self.gallery_view.status_message = None;
        self.gallery_from_title = true;
        self.gallery_active = true;
        self.title_menu_active = false;
        self.name_dialog = None;
        self.last_title_hits.clear();
        self.last_gallery_hits.clear();
        self.begin_gallery_modal_flags();
        self.runtime.vm.emit(
            "gallery_replay_return",
            Map::from_iter([
                ("label".to_string(), json!(marker.label_name)),
                ("group".to_string(), json!(self.gallery_view.selected_group)),
                ("page".to_string(), json!(self.gallery_view.cell_page)),
                ("error".to_string(), Value::Null),
                ("restored".to_string(), json!(true)),
            ]),
        );
        self.log("gallery scene replay returned to Scene gallery");
    }

    fn ending_sequence_clear_after_replay(&mut self) {
        self.runtime.ending_sequence = None;
    }
}
