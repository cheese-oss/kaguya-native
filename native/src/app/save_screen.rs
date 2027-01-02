use super::*;

impl InteractiveApp {
    // -- system menu / backlog / auto-skip / controller placeholders ----------

    pub(super) fn cached_slot_entries(&self) -> Rc<Vec<SlotEntry>> {
        if let Some(entries) = self.slot_entries_cache.borrow().as_ref() {
            return Rc::clone(entries);
        }
        if self.save_load_older() {
            return self.older_slot_entries(SlotFamily::Normal);
        }
        let entries = Rc::new(if self.save_load_uses_v58() {
            let key = self.save_load_config_pack().new_flag_key;
            let normalized = if key.trim().is_empty() {
                "is_new".to_string()
            } else {
                key
            };
            self.save_store
                .list_slots_for_family_v58_with_new_key(SlotFamily::Normal, &normalized)
        } else {
            self.save_store.list_slots()
        });
        self.slot_entries_scan_count
            .set(self.slot_entries_scan_count.get() + 1);
        *self.slot_entries_cache.borrow_mut() = Some(Rc::clone(&entries));
        entries
    }

    /// The older generation's saves of one family: only the files there
    /// are, in slot order.
    fn older_slot_entries(&self, family: SlotFamily) -> Rc<Vec<SlotEntry>> {
        let cache_key = (family, String::new());
        if let Some(entries) = self.slot_entries_cache_v58.borrow().get(&cache_key) {
            return Rc::clone(entries);
        }
        let entries = Rc::new(self.save_store.list_slots_for_family_v57(family));
        self.slot_entries_scan_count
            .set(self.slot_entries_scan_count.get() + 1);
        self.slot_entries_cache_v58
            .borrow_mut()
            .insert(cache_key, Rc::clone(&entries));
        entries
    }

    fn cached_v58_slot_entries(&self, family: SlotFamily) -> Rc<Vec<SlotEntry>> {
        let new_key = self.save_load_config_pack().new_flag_key;
        let normalized_key = if new_key.trim().is_empty() {
            "is_new".to_string()
        } else {
            new_key
        };
        let cache_key = (family, normalized_key);
        if let Some(entries) = self.slot_entries_cache_v58.borrow().get(&cache_key) {
            return Rc::clone(entries);
        }
        let entries = Rc::new(
            self.save_store
                .list_slots_for_family_v58_with_new_key(family, &cache_key.1),
        );
        self.slot_entries_scan_count
            .set(self.slot_entries_scan_count.get() + 1);
        self.slot_entries_cache_v58
            .borrow_mut()
            .insert(cache_key, Rc::clone(&entries));
        entries
    }

    /// Number of save-slot metadata scans performed so far. Exposed for
    /// regression tests that assert per-frame paths reuse cached metadata.
    pub fn slot_entries_scan_count(&self) -> u64 {
        self.slot_entries_scan_count.get()
    }

    /// Invalidate cached save-slot metadata; next option/title query re-reads
    /// slot files once (not per frame/event).
    pub fn invalidate_slot_entries_cache(&mut self) {
        *self.slot_entries_cache.borrow_mut() = None;
        self.slot_entries_cache_v58.borrow_mut().clear();
        if let Some(screen) = self.save_load_screen.as_mut() {
            screen.invalidate_thumbnail_cache();
        }
    }

    /// Force an immediate refresh of cached save-slot metadata.
    pub fn refresh_slot_entries_cache(&mut self) {
        if self.save_load_older() {
            self.invalidate_slot_entries_cache();
            let _ = self.older_slot_entries(SlotFamily::Normal);
            return;
        }
        let entries = Rc::new(self.save_store.list_slots());
        self.slot_entries_scan_count
            .set(self.slot_entries_scan_count.get() + 1);
        *self.slot_entries_cache.borrow_mut() = Some(entries);
        self.slot_entries_cache_v58.borrow_mut().clear();
        if let Some(screen) = self.save_load_screen.as_mut() {
            screen.invalidate_thumbnail_cache();
        }
    }

    /// Whether the save and load pages are the graphical screen. Both engine
    /// generations have one.
    pub fn save_load_stylized(&self) -> bool {
        true
    }

    /// The game is of the newer generation, with 8 cards to a page. A UI
    /// pack has no say in this.
    pub fn save_load_uses_v58(&self) -> bool {
        crate::save_load::save_load_generation(self.runtime.game())
            == crate::ui_pack::SaveLoadGeneration::Newer
    }

    pub(super) fn save_load_older(&self) -> bool {
        !self.save_load_uses_v58()
    }

    pub fn save_load_config_pack(&self) -> crate::ui_pack::SaveLoadConfigPack {
        self.save_load_screen
            .as_ref()
            .map(|screen| screen.config.clone())
            .unwrap_or_default()
    }

    pub fn save_load_layout_pack(&self) -> crate::ui_pack::SaveLoadLayout {
        self.save_load_screen
            .as_ref()
            .map(|screen| screen.pack.layout.clone())
            .unwrap_or_default()
    }

    pub(super) fn ensure_save_load_screen(&mut self) {
        if self.save_load_screen.is_none() {
            let mut screen = SaveLoadScreen::build_with_overlay(
                self.runtime.game(),
                self.ui_pack.as_ref(),
                self.ui_label_overlay.clone(),
            );
            let diagnostics = std::mem::take(&mut screen.diagnostics);
            for diagnostic in &diagnostics {
                self.log(format!(
                    "save/load {}: {}",
                    diagnostic.level, diagnostic.message
                ));
            }
            self.runtime.vm.diagnostics.extend(diagnostics);
            self.save_load_screen = Some(screen);
        }
    }

    pub(super) fn current_save_load_family(&self) -> SlotFamily {
        match self.save_load_tab {
            SaveLoadTab::Normal => SlotFamily::Normal,
            SaveLoadTab::Quick => SlotFamily::Quick,
            SaveLoadTab::Auto => SlotFamily::Auto,
        }
    }

    fn slot_entries_for_family(&self, family: SlotFamily) -> Rc<Vec<SlotEntry>> {
        if self.save_load_uses_v58() {
            self.cached_v58_slot_entries(family)
        } else {
            self.older_slot_entries(family)
        }
    }

    pub(super) fn current_slot_entries(&self) -> Rc<Vec<SlotEntry>> {
        self.slot_entries_for_family(self.current_save_load_family())
    }

    pub fn save_load_page_count(&self) -> usize {
        if self.save_load_uses_v58() {
            let layout = self.save_load_layout_pack();
            return v58_page_count(self.current_save_load_family(), &layout);
        }
        if self.save_load_tab == SaveLoadTab::Normal {
            self.older_pages().len()
        } else {
            1
        }
    }

    pub fn current_save_load_page_entries(&self) -> Vec<SlotEntry> {
        let family = self.current_save_load_family();
        let entries = self.current_slot_entries();
        if self.save_load_older() {
            return (0..V57_PAGE_SLOTS)
                .map(|row| {
                    let slot = self.older_slot_at(family, row);
                    entries
                        .iter()
                        .find(|entry| entry.slot == slot)
                        .cloned()
                        .unwrap_or_else(|| SlotEntry::empty(slot))
                })
                .collect();
        }
        let pages = self.save_load_page_count().max(1);
        let page = (self.save_load_page.page() as usize).min(pages - 1);
        let start = if family == SlotFamily::Normal {
            page * 8
        } else {
            0
        };
        let mut out: Vec<SlotEntry> = entries
            .iter()
            .skip(start)
            .take(SAVE_LOAD_GRID_SLOTS)
            .cloned()
            .collect();
        while out.len() < SAVE_LOAD_GRID_SLOTS {
            let loc = v58_slot_location(family, page, out.len());
            out.push(SlotEntry::empty(loc.slot));
        }
        out
    }

    pub fn save_load_selected_slot(&self) -> Option<u32> {
        let entries = self.current_save_load_page_entries();
        let row = self
            .system_selected_index
            .min(entries.len().saturating_sub(1));
        entries.get(row).map(|entry| entry.slot)
    }

    pub fn save_load_display_page(&self) -> usize {
        if self.save_load_older() {
            return if self.save_load_tab == SaveLoadTab::Normal {
                self.older_page() as usize
            } else {
                1
            };
        }
        let pages = self.save_load_page_count().max(1);
        (self.save_load_page.page() as usize).min(pages - 1) + 1
    }

    pub(super) fn save_load_tab_label(&self) -> &'static str {
        match self.save_load_tab {
            SaveLoadTab::Normal => "NORMAL",
            SaveLoadTab::Quick => "QUICK",
            SaveLoadTab::Auto => "AUTO",
        }
    }

    fn update_save_load_page_indicator(&mut self) {
        if self.save_load_older() {
            self.older_mirror_page();
            return;
        }
        let pages = self.save_load_page_count().max(1);
        self.save_load_page.set_page_limit(Some(pages));
        let page = (self.save_load_page.page() as usize).min(pages - 1) as u8;
        self.save_load_page.set_page(page);
        self.save_load_state
            .page_selector
            .set_page_limit(Some(pages));
        self.save_load_state.page_selector.set_page(page);
    }

    /// Columns and rows of the card grid.
    fn save_load_grid(&self) -> (i32, i32) {
        if self.save_load_older() {
            return (3, 2);
        }
        let layout = self.save_load_layout_pack();
        (
            layout.columns.max(1) as i32,
            layout.rows.max(1) as i32,
        )
    }

    pub(super) fn save_load_grid_delta(&mut self, dx: i32, dy: i32) -> usize {
        let (columns, rows) = self.save_load_grid();
        let count = (columns * rows).min(SAVE_LOAD_GRID_SLOTS as i32).max(1);
        let current = self.system_selected_index.min((count - 1) as usize) as i32;
        let mut col = current % columns;
        let mut row = current / columns;
        col = (col + dx).clamp(0, columns - 1);
        row = (row + dy).clamp(0, rows - 1);
        let next = (row * columns + col).min(count - 1) as usize;
        self.system_selected_index = next;
        next
    }

    pub fn save_load_page_jump(&mut self, delta: i32) -> usize {
        if self.save_load_older() {
            return self.older_page_jump(delta);
        }
        let family = self.current_save_load_family();
        let pages = self.save_load_page_count().max(1);
        let current_page = (self.save_load_page.page() as usize).min(pages - 1);
        let next_page = (current_page as i32 + delta.signum()).clamp(0, pages as i32 - 1) as usize;
        let row = self.system_selected_index.min(SAVE_LOAD_GRID_SLOTS - 1);
        self.set_save_load_page_limit(pages);
        self.set_save_load_page(next_page as u8);
        self.remember_save_load_page();
        self.system_selected_index = row;
        self.system_scroll = 0;
        let slot = v58_slot_location(family, next_page, row).slot;
        self.emit_save_load_event(
            "page_jump",
            Map::from_iter([
                ("slot".to_string(), json!(slot)),
                ("page".to_string(), json!(next_page + 1)),
                ("delta".to_string(), json!(delta)),
            ]),
        );
        row
    }

    pub(super) fn return_to_save_load_page(&mut self, selected_slot: Option<u32>) {
        let page = if self.save_load_state.mode == SaveLoadMode::Save {
            SystemPage::Save
        } else {
            SystemPage::Load
        };
        self.invalidate_slot_entries_cache();
        self.system_page = page;
        self.pending_slot = None;
        self.save_load_popup = None;
        self.save_load_hover = None;
        self.save_load_pressed = None;
        self.last_system_hits.clear();
        if let Some(slot) = selected_slot {
            let family = self.current_save_load_family();
            if self.save_load_uses_v58() {
                self.show_v58_slot(family, slot);
            } else {
                self.older_show_slot(family, slot);
            }
        }
        self.emit_save_load_event(
            "return_from_prompt",
            Map::from_iter([("selected_slot".to_string(), json!(selected_slot))]),
        );
    }

    pub(super) fn set_save_load_page_limit(&mut self, pages: usize) {
        self.save_load_page.set_page_limit(Some(pages));
        self.save_load_state
            .page_selector
            .set_page_limit(Some(pages));
    }

    pub(super) fn set_save_load_page(&mut self, page: u8) {
        self.save_load_page.set_page(page);
        self.save_load_state.page_selector.set_page(page);
    }

    /// Turn to the v5.8 page holding `slot` and select its cell.
    fn show_v58_slot(&mut self, family: SlotFamily, slot: u32) {
        let (page_index, row) = v58_slot_page_row(family, slot);
        let pages = self.save_load_page_count().max(1);
        let page_index = page_index.min(pages - 1);
        self.set_save_load_page_limit(pages);
        self.set_save_load_page(page_index as u8);
        self.update_save_load_page_indicator();
        if family == SlotFamily::Normal {
            self.remember_save_load_page();
        }
        self.system_selected_index = row.min(SAVE_LOAD_GRID_SLOTS - 1);
        self.system_scroll = 0;
    }

    pub fn open_save_load_page_at_slot(&mut self, page: SystemPage, slot: u32) {
        self.open_system_page(page, 0);
        let family = SlotFamily::Normal;
        if self.save_load_uses_v58() {
            self.show_v58_slot(family, slot.max(1));
        } else {
            self.older_show_slot(family, slot.max(1));
        }
    }

    fn slot_view_from_entry(&self, family: SlotFamily, entry: &SlotEntry) -> SaveLoadSlotView {
        // Avoid a per-frame file stat here: the screen's thumbnail cache
        // handles missing files once per invalidation.
        let thumbnail_path = if entry.exists {
            match entry.thumbnail_kind {
                crate::persistence::SlotThumbnailKind::NativePng => {
                    save_store_thumbnail_path(&self.save_store, family, entry.slot).ok()
                }
                crate::persistence::SlotThumbnailKind::OriginalBmp => {
                    self.save_store.original_bmp_path_for(family, entry.slot).ok()
                }
                crate::persistence::SlotThumbnailKind::Missing => None,
            }
        } else {
            None
        };
        if entry.error.is_some() && entry.metadata.is_none() {
            // A damaged file is not listed; the log has its error.
            return SaveLoadSlotView::empty(entry.slot);
        }
        if let Some(metadata) = &entry.metadata {
            SaveLoadSlotView {
                slot: entry.slot,
                exists: entry.exists,
                error: entry.error.clone(),
                title: metadata.title.clone(),
                comment: metadata.comment.clone().unwrap_or_default(),
                date: metadata.date.clone(),
                is_new: entry.is_new,
                thumbnail_path,
            }
        } else {
            SaveLoadSlotView {
                slot: entry.slot,
                exists: entry.exists,
                error: entry.error.clone(),
                title: String::new(),
                comment: String::new(),
                date: String::new(),
                is_new: entry.is_new,
                thumbnail_path,
            }
        }
    }

    fn slot_view_for(&self, family: SlotFamily, slot: u32) -> SaveLoadSlotView {
        let entries = self.slot_entries_for_family(family);
        if let Some(entry) = entries.iter().find(|entry| entry.slot == slot) {
            return self.slot_view_from_entry(family, entry);
        }
        SaveLoadSlotView::empty(slot)
    }

    fn current_save_load_dialog_kind(&self) -> Option<SaveLoadDialogKind> {
        let slot = self.pending_slot.unwrap_or(1);
        match self.system_page {
            SystemPage::ConfirmSave => Some(SaveLoadDialogKind::SaveConfirm),
            SystemPage::ConfirmOverwrite => Some(SaveLoadDialogKind::OverwriteConfirm),
            SystemPage::ConfirmLoad => Some(SaveLoadDialogKind::LoadConfirm),
            SystemPage::ConfirmQuickSave => Some(SaveLoadDialogKind::QuickSaveConfirm),
            SystemPage::ConfirmQuickLoad => Some(SaveLoadDialogKind::QuickLoadConfirm),
            SystemPage::ConfirmDeleteSlot => Some(SaveLoadDialogKind::DeleteSlot { slot }),
            SystemPage::ConfirmDeleteAll => Some(match self.save_load_tab {
                SaveLoadTab::Quick => SaveLoadDialogKind::DeleteQuickAll,
                SaveLoadTab::Auto => SaveLoadDialogKind::DeleteAutoAll,
                SaveLoadTab::Normal => {
                    if self.save_load_state.mode == SaveLoadMode::Save {
                        SaveLoadDialogKind::DeletePage
                    } else {
                        SaveLoadDialogKind::DeletePage
                    }
                }
            }),
            SystemPage::ConfirmTitle => Some(SaveLoadDialogKind::TitleConfirm),
            SystemPage::SaveLoadError => Some(SaveLoadDialogKind::Error {
                message: self
                    .save_load_error_prompt
                    .clone()
                    .or_else(|| self.system_message.clone())
                    .unwrap_or_else(|| MessageId::Load.text().into()),
            }),
            _ => None,
        }
    }

    pub(super) fn save_load_view(&self) -> SaveLoadView {
        let family = self.current_save_load_family();
        let older = self.save_load_older().then(|| self.older_page_view());
        let (page, pages, slots) = if let Some(view) = &older {
            let index = view.pages.binary_search(&view.page).unwrap_or(0);
            let slots = self
                .current_save_load_page_entries()
                .iter()
                .map(|entry| self.slot_view_from_entry(family, entry))
                .collect();
            (index, view.pages.len(), slots)
        } else {
            let entries = self.current_slot_entries();
            let pages = self.save_load_page_count().max(1);
            let page = (self.save_load_page.page() as usize).min(pages - 1);
            let start = if family == SlotFamily::Normal {
                page * SAVE_LOAD_GRID_SLOTS
            } else {
                0
            };
            let mut slots: Vec<SaveLoadSlotView> = entries
                .iter()
                .skip(start)
                .take(SAVE_LOAD_GRID_SLOTS)
                .map(|entry| self.slot_view_from_entry(family, entry))
                .collect();
            let newest = self.newest_save_slot();
            for slot in &mut slots {
                slot.is_new = slot.exists && newest == Some(slot.slot);
            }
            while slots.len() < SAVE_LOAD_GRID_SLOTS {
                let loc = v58_slot_location(family, page, slots.len());
                slots.push(SaveLoadSlotView::empty(loc.slot));
            }
            slots.truncate(SAVE_LOAD_GRID_SLOTS);
            (page, pages, slots)
        };
        let last_cell = slots.len().saturating_sub(1);
        // A failure's own box covers this page; no second dialog under it.
        let dialog = self
            .current_save_load_dialog_kind()
            .filter(|_| !self.message_covers_save_load_error());
        let dialog_slot = if dialog.is_some()
            && !matches!(dialog, Some(SaveLoadDialogKind::Error { .. }))
            && !matches!(dialog, Some(SaveLoadDialogKind::TitleConfirm))
        {
            let pending_family = self.pending_family;
            let slot = self.pending_slot.unwrap_or(1);
            let view = self.slot_view_for(pending_family, slot);
            Some(view)
        } else {
            None
        };
        SaveLoadView {
            mode: self.save_load_state.mode,
            tab: self.save_load_tab,
            load_from_title: self.save_load_from_title,
            page,
            page_count: pages,
            selected: self.system_selected_index.min(last_cell),
            hover: self.save_load_hover,
            pressed: self.save_load_pressed,
            popup: self.save_load_popup,
            dialog,
            dialog_selected: self.system_selected_index.min(1),
            dialog_slot,
            pending_slot: self.pending_slot.unwrap_or(1),
            pending_save: if self.system_page_is_save_dialog() {
                self.pending_save.clone()
            } else {
                None
            },
            slots,
            older,
            error_message: self
                .save_load_error_prompt
                .clone()
                .or_else(|| self.system_message.clone()),
        }
    }

    pub(super) fn system_page_is_save_dialog(&self) -> bool {
        matches!(
            self.system_page,
            SystemPage::ConfirmSave | SystemPage::ConfirmOverwrite
        )
    }

    pub(super) fn ensure_pending_save_dialog_data(&mut self, composed_frame: &FrameBuffer) {
        if !self.system_page_is_save_dialog() {
            return;
        }
        let slot = self.pending_slot.unwrap_or(1);
        let family = self.pending_family;
        if self.pending_save.is_some() && self.pending_save_key == Some((slot, family)) {
            return;
        }
        let metadata = crate::persistence::metadata_from_runtime_with_epoch(
            &mut self.runtime,
            slot,
            self.wall_clock_epoch,
        );
        let whole = self.whole_line_frame();
        let preview = Some(Rc::new(capture_image_from_frame(
            whole.as_ref().unwrap_or(composed_frame),
        )));
        let title = metadata.title.clone();
        // The box shows exactly what the save will store as its comment.
        let comment = metadata.comment.unwrap_or_default();
        let caption = crate::persistence::resolve_display_caption(&comment, &title).to_string();
        self.pending_save = Some(SaveLoadPendingSave {
            date: metadata.date,
            caption,
            title,
            comment,
            preview,
        });
        self.pending_save_key = Some((slot, family));
    }

    /// Deterministic wall-clock injection for save timestamp tests. `None`
    /// restores the host local wall clock.
    pub fn set_wall_clock_epoch(&mut self, epoch_seconds: Option<i64>) {
        self.wall_clock_epoch = epoch_seconds;
    }

    pub fn pending_save_data(&self) -> Option<&SaveLoadPendingSave> {
        self.pending_save.as_ref()
    }

    pub(super) fn begin_save_load_modal_flags(&mut self) {
        if self.save_load_modal_flags.is_some() {
            return;
        }
        let before = self.modal_context();
        let flags = SaveLoadModalFlags {
            modal_flag_b: self.runtime.modal_flag_b,
            overlay_visible: self.runtime.overlay_visible,
            skip_flags: self.runtime.skip_flags,
            auto_flags: self.runtime.auto_flags,
        };
        self.save_load_modal_flags = Some(flags);
        self.runtime.modal_flag_b = 0;
        self.emit_modal_enter("save_load_modal_flags", before, false);
    }

    pub(super) fn finish_save_load_modal_flags(&mut self, restore: bool, action: &str) {
        let Some(flags) = self.save_load_modal_flags.take() else {
            return;
        };
        if restore {
            self.runtime.modal_flag_b = flags.modal_flag_b;
            self.runtime.overlay_visible = flags.overlay_visible;
            self.runtime.skip_flags = flags.skip_flags;
            self.runtime.auto_flags = flags.auto_flags;
        }
        self.emit_modal_leave("save_load_modal_flags", action, restore, false);
    }

    pub(super) fn enter_v58_error_prompt(&mut self) {
        if self.system_active {
            self.system_page = SystemPage::SaveLoadError;
            self.system_selected_index = 0;
            self.system_scroll = 0;
            self.save_load_hover = None;
            self.save_load_pressed = None;
            self.save_load_popup = None;
            self.last_system_hits.clear();
            self.last_save_load_hits.clear();
        }
    }

    pub(super) fn apply_page_limit_for_current_tab(&mut self) {
        if self.save_load_older() {
            self.older_mirror_page();
            return;
        }
        let pages = self.save_load_page_count().max(1);
        self.set_save_load_page_limit(pages);
        let page = (self.save_load_page.page() as usize).min(pages - 1) as u8;
        self.set_save_load_page(page);
    }

    fn switch_load_tab_v58(&mut self, tab: SaveLoadTab) {
        if self.save_load_state.mode != SaveLoadMode::Load {
            return;
        }
        if self.save_load_older() {
            self.save_load_tab = tab;
            self.save_load_state.tab = tab;
            self.save_load_state.selected_slot = 0;
            self.system_selected_index = 0;
            self.system_scroll = 0;
            self.save_load_hover = None;
            self.save_load_pressed = None;
            self.save_load_popup = None;
            self.older_switch_load_tab(tab);
            self.apply_page_limit_for_current_tab();
            self.emit_save_load_event(
                "tab_switch",
                Map::from_iter([("tab".to_string(), json!(tab.as_str()))]),
            );
            return;
        }
        self.save_load_tab = tab;
        self.save_load_state.tab = tab;
        self.save_load_state.selected_slot = 0;
        self.system_selected_index = 0;
        self.system_scroll = 0;
        self.save_load_hover = None;
        self.save_load_pressed = None;
        self.save_load_popup = None;
        self.set_save_load_page(0);
        self.apply_page_limit_for_current_tab();
        self.restore_remembered_page();
        self.emit_save_load_event(
            "tab_switch",
            Map::from_iter([("tab".to_string(), json!(tab.as_str()))]),
        );
    }

    fn switch_save_load_mode(&mut self) {
        let current = self.save_load_state.mode;
        let next = match current {
            SaveLoadMode::Save => SaveLoadMode::Load,
            SaveLoadMode::Load => {
                if self.save_load_from_title {
                    self.runtime.vm.emit(
                        "save_load_mode_switch_disabled",
                        Map::from_iter([
                            ("from".to_string(), json!("load")),
                            ("to".to_string(), json!("save")),
                            ("reason".to_string(), json!("load_opened_from_title")),
                        ]),
                    );
                    return;
                }
                SaveLoadMode::Save
            }
        };
        self.save_load_state.mode = next;
        self.save_load_state.tab = SaveLoadTab::Normal;
        self.save_load_tab = SaveLoadTab::Normal;
        self.system_page = match next {
            SaveLoadMode::Save => SystemPage::Save,
            SaveLoadMode::Load => SystemPage::Load,
        };
        self.save_load_popup = None;
        self.save_load_hover = None;
        self.save_load_pressed = None;
        if self.save_load_older() {
            self.older_switch_mode();
        }
        self.apply_page_limit_for_current_tab();
        self.restore_remembered_page();
        self.runtime.vm.emit(
            "save_load_mode_switch",
            Map::from_iter([
                ("from".to_string(), json!(current.as_str())),
                ("to".to_string(), json!(next.as_str())),
                ("tab".to_string(), json!("normal")),
                ("page".to_string(), json!(self.save_load_display_page())),
            ]),
        );
    }

    pub(super) fn save_load_timestamp_string(&self) -> String {
        crate::persistence::current_local_timestamp_at(self.wall_clock_epoch)
    }

    /// Open the per-slot delete confirmation prompt.
    pub fn request_delete_slot(&mut self, slot: u32) {
        self.reset_all_held_repeats();
        let family = self.current_save_load_family();
        if self.save_load_uses_v58() {
            let native_exists = self
                .save_store
                .slot_path_for_v58(family, slot)
                .map(|path| path.is_file())
                .unwrap_or(false);
            let original_exists = self.original_slot_files_exist(family, slot);
            if !native_exists && original_exists && !self.save_store.original_save_delete {
                self.report_original_delete_blocked(family, slot);
                return;
            }
        }
        self.pending_family = family;
        self.pending_slot = Some(slot);
        self.save_load_state.request_delete_slot_confirm(slot);
        self.open_system_page(SystemPage::ConfirmDeleteSlot, 0);
        self.pending_family = self.current_save_load_family();
        self.pending_slot = Some(slot);
    }

    /// Open the delete-all prompt for the current save/load tab.
    pub fn request_delete_all(&mut self) {
        let selected_slot = self.save_load_selected_slot().unwrap_or(1);
        let family = self.current_save_load_family();
        self.pending_family = family;
        if self.save_load_older() {
            self.older_note_delete_all(family);
        }
        if self.save_load_uses_v58() {
            let (start, end) = if family == SlotFamily::Normal {
                let page = self.save_load_page.page() as u32;
                (page * 8 + 1, page * 8 + 8)
            } else {
                (1, crate::persistence::V58_QUICK_AUTO_MAX_SLOTS)
            };
            let originals: Vec<String> = self
                .save_store
                .list_original_saves(None)
                .entries
                .into_iter()
                .filter(|entry| {
                    entry.location.family == family
                        && entry.location.logical_slot >= start
                        && entry.location.logical_slot <= end
                })
                .map(|entry| entry.filename)
                .collect();
            if !originals.is_empty() {
                let names = originals.join(", ");
                if self.save_store.original_save_delete {
                    let message = format!(
                        "delete-all confirmation includes {} original file(s): {names}",
                        originals.len()
                    );
                    self.system_message = Some(MessageId::DeleteOriginals.text().into());
                    self.runtime.vm.add_diagnostic(
                        "app.original_delete_all_confirmation",
                        message,
                        "warning",
                        Map::from_iter([
                            ("count".to_string(), json!(originals.len())),
                            ("files".to_string(), json!(originals)),
                        ]),
                    );
                } else {
                    let message = format!(
                        "delete-all will delete native JSON/PNG only and skip {} original file(s) under read-only policy: {names}",
                        originals.len()
                    );
                    self.log(message.clone());
                    self.runtime.vm.add_diagnostic(
                        "app.original_delete_all_skipped",
                        message,
                        "warning",
                        Map::from_iter([
                            ("count".to_string(), json!(originals.len())),
                            ("files".to_string(), json!(originals)),
                        ]),
                    );
                }
            }
        }
        self.save_load_state
            .request_delete_all_confirm(self.save_load_tab);
        self.open_system_page(SystemPage::ConfirmDeleteAll, 0);
        self.pending_family = self.current_save_load_family();
        self.pending_slot = Some(selected_slot);
    }

    pub(super) fn accept_delete_all_current_tab(&mut self) -> usize {
        let family = self.current_save_load_family();
        if self.save_load_older() {
            return self.older_delete_all(family);
        }
        let mut deleted = 0usize;
        let mut original_removed: Vec<String> = Vec::new();
        let mut original_skipped: Vec<String> = Vec::new();
        if family == SlotFamily::Quick {
            deleted += self.delete_all_quick_saves();
        }
        let (start, end) = if family == SlotFamily::Normal {
            let page = self.save_load_page.page() as u32;
            (page * 8 + 1, page * 8 + 8)
        } else {
            (1, crate::persistence::V58_QUICK_AUTO_MAX_SLOTS)
        };
        for slot in start..=end {
            if self
                .save_store
                .delete_slot_family_v58(family, slot)
                .unwrap_or(false)
            {
                deleted += 1;
            }
        }
        let originals: Vec<(u32, String)> = self
            .save_store
            .list_original_saves(None)
            .entries
            .into_iter()
            .filter(|entry| {
                entry.location.family == family
                    && entry.location.logical_slot >= start
                    && entry.location.logical_slot <= end
            })
            .map(|entry| (entry.location.logical_slot, entry.filename))
            .collect();
        if !originals.is_empty() {
            if self.save_store.original_save_delete {
                let mut slots: Vec<u32> = originals
                    .iter()
                    .map(|(slot, _)| *slot)
                    .collect();
                slots.sort_unstable();
                slots.dedup();
                for slot in slots {
                    if let Ok(result) = self.save_store.delete_original_slot_files(family, slot)
                    {
                        original_removed.extend(result.removed_files);
                    }
                }
                original_removed.sort();
            } else {
                original_skipped = originals.into_iter().map(|(_, name)| name).collect();
                original_skipped.sort();
            }
        }
        self.invalidate_slot_entries_cache();
        let mut message = format!("deleted {deleted} {} slot(s)", family.as_str());
        if !original_removed.is_empty() {
            message.push_str(&format!(
                "; removed {} original file(s): {}",
                original_removed.len(),
                original_removed.join(", ")
            ));
        }
        if !original_skipped.is_empty() {
            message.push_str(&format!(
                "; skipped {} original file(s) under read-only policy: {}",
                original_skipped.len(),
                original_skipped.join(", ")
            ));
        }
        let id = if original_skipped.is_empty() {
            MessageId::DeletedAll
        } else {
            MessageId::DeletedAllKept
        };
        self.system_message = Some(id.with_number(deleted));
        self.log_diagnostic("app.slots_deleted_all", message, "info");
        if !original_skipped.is_empty() {
            self.runtime.vm.add_diagnostic(
                "app.original_slot_delete_blocked",
                format!(
                    "bulk delete skipped {} original build-D file(s) under default read-only policy: {}",
                    original_skipped.len(),
                    original_skipped.join(", ")
                ),
                "warning",
                Map::new(),
            );
        }
        if !original_removed.is_empty() || !original_skipped.is_empty() {
            self.runtime.vm.emit(
                "original_save_deleted",
                Map::from_iter([
                    ("family".to_string(), json!(family.as_str())),
                    ("deleted".to_string(), json!(!original_removed.is_empty())),
                    ("removed_files".to_string(), json!(original_removed)),
                    ("skipped_files".to_string(), json!(original_skipped)),
                    ("bulk".to_string(), json!(true)),
                ]),
            );
        }
        deleted
    }

    pub(super) fn update_save_load_prompt(&mut self) {
        match self.system_page {
            SystemPage::ConfirmSave => {
                let slot = self.pending_slot.unwrap_or(1);
                self.save_load_state.request_save_confirm(slot);
            }
            SystemPage::ConfirmOverwrite => {
                let slot = self.pending_slot.unwrap_or(1);
                self.save_load_state.request_overwrite_confirm(slot);
            }
            SystemPage::ConfirmLoad => {
                let slot = self.pending_slot.unwrap_or(1);
                self.save_load_state.request_load_confirm(slot);
            }
            SystemPage::ConfirmQuickSave => {
                let slot = self.pending_slot.unwrap_or(1);
                self.save_load_state
                    .request_quick_save_overwrite_confirm(slot);
            }
            SystemPage::ConfirmQuickLoad => {
                let slot = self.pending_slot.unwrap_or(1);
                self.save_load_state.request_quick_load_confirm(slot);
            }
            SystemPage::ConfirmDeleteSlot => {
                let slot = self.pending_slot.unwrap_or(1);
                self.save_load_state.request_delete_slot_confirm(slot);
            }
            SystemPage::ConfirmDeleteAll => {
                self.save_load_state
                    .request_delete_all_confirm(self.save_load_tab);
            }
            SystemPage::ConfirmTitle => {
                self.save_load_state.request_title_return_confirm();
            }
            SystemPage::SaveLoadError => {}
            _ => {}
        }
        if self.system_page_is_save_dialog() {
            self.pending_save = None;
            self.pending_save_key = None;
        }
    }

    pub(super) fn save_load_v58_modal_active(&self) -> bool {
        // The quick-load and quick-save prompts are plain yes/no prompts.
        if self.quick_state.dialog.is_some() || self.system_page == SystemPage::ConfirmQuickSave {
            return false;
        }
        self.system_page.is_save_load_flow()
    }

    pub(super) fn save_load_frame_size(&self) -> (i32, i32) {
        if self.last_frame_size.0 > 0 && self.last_frame_size.1 > 0 {
            self.last_frame_size
        } else {
            self.game_resolution()
        }
    }

    pub(super) fn handle_save_load_v58_key(&mut self, key: u32) {
        if self.save_load_popup.is_some() {
            self.handle_page_list_key(key);
            return;
        }
        if self.current_save_load_dialog_kind().is_some() {
            match key {
                SDLK_ESCAPE | SDLK_BACKSPACE => self.system_back(),
                SDLK_LEFT | SDLK_UP => self.system_select_delta(-1),
                SDLK_RIGHT | SDLK_DOWN => self.system_select_delta(1),
                SDLK_RETURN => self.system_activate(),
                SDLK_SPACE => {
                    self.note_space_fallback();
                    self.system_activate();
                }
                _ => {}
            }
            return;
        }
        match key {
            SDLK_ESCAPE => self.system_back(),
            SDLK_UP => {
                self.note_system_repeat_edge(1);
                self.save_load_grid_delta(0, -1);
            }
            SDLK_DOWN => {
                self.note_system_repeat_edge(2);
                self.save_load_grid_delta(0, 1);
            }
            SDLK_LEFT => {
                self.note_system_repeat_edge(3);
                self.save_load_grid_delta(-1, 0);
            }
            SDLK_RIGHT => {
                self.note_system_repeat_edge(4);
                self.save_load_grid_delta(1, 0);
            }
            SDLK_RETURN => self.system_activate(),
            SDLK_SPACE => {
                self.note_space_fallback();
                self.system_activate();
            }
            SDLK_PAGEUP => {
                self.note_system_repeat_edge(9);
                self.input_page_delta(-1, 9);
            }
            SDLK_PAGEDOWN => {
                self.note_system_repeat_edge(10);
                self.input_page_delta(1, 10);
            }
            SDLK_DELETE => {
                let row = self.system_selected_index.min(SAVE_LOAD_GRID_SLOTS - 1);
                let view = self.save_load_view();
                if let Some(slot_view) = view.slots.get(row) {
                    if slot_view.exists {
                        self.request_delete_slot(slot_view.slot);
                    } else {
                        self.runtime.vm.emit(
                            "save_load_click_disabled",
                            Map::from_iter([
                                ("action".to_string(), json!("delete_empty_slot")),
                                ("slot".to_string(), json!(slot_view.slot)),
                            ]),
                        );
                    }
                }
            }
            SDLK_BACKSPACE => {
                self.note_backspace_fallback();
                let row = self.system_selected_index.min(SAVE_LOAD_GRID_SLOTS - 1);
                let view = self.save_load_view();
                if let Some(slot_view) = view.slots.get(row) {
                    if slot_view.exists {
                        self.request_delete_slot(slot_view.slot);
                    }
                }
            }
            SDLK_TAB => {
                if self.save_load_state.mode == SaveLoadMode::Load {
                    let next = self.save_load_tab.next();
                    self.switch_load_tab_v58(next);
                }
            }
            SDLK_A if !self.selection_active() => self.toggle_auto_mode(),
            SDLK_S if !self.selection_active() => self.toggle_skip_mode(),
            _ => {}
        }
    }

    fn save_load_v58_hit_at_point(&self, x: f32, y: f32) -> Option<i32> {
        let (w, h) = self.save_load_frame_size();
        let view = self.save_load_view();
        self.save_load_screen
            .as_ref()
            .and_then(|screen| screen.hit_at(&view, x, y, w, h))
    }

    pub(super) fn handle_save_load_v58_mouse_move(&mut self, x: f32, y: f32) {
        let hit = self.save_load_v58_hit_at_point(x, y);
        self.save_load_hover = hit.filter(|id| *id >= 0);
        let view = self.save_load_view();
        if view.dialog.is_some() {
            if let Some(id) = hit {
                if matches!(
                    id,
                    SAVE_LOAD_HIT_DIALOG_ACCEPT
                        | SAVE_LOAD_HIT_DIALOG_YES
                        | SAVE_LOAD_HIT_DIALOG_OK
                ) {
                    self.system_selected_index = 0;
                } else if matches!(id, SAVE_LOAD_HIT_DIALOG_CANCEL | SAVE_LOAD_HIT_DIALOG_NO) {
                    self.system_selected_index = 1;
                }
            }
            return;
        }
        if view.popup.is_some() {
            self.page_list_motion(x, y);
            return;
        }
        if let Some(id) = hit {
            if (SAVE_LOAD_HIT_CARD_BASE..SAVE_LOAD_HIT_CARD_BASE + 8).contains(&id) {
                self.system_selected_index = (id - SAVE_LOAD_HIT_CARD_BASE) as usize;
            } else if (SAVE_LOAD_HIT_DELETE_X_BASE..SAVE_LOAD_HIT_DELETE_X_BASE + 8).contains(&id) {
                self.system_selected_index = (id - SAVE_LOAD_HIT_DELETE_X_BASE) as usize;
            }
        }
    }

    pub(super) fn handle_save_load_v58_mouse_down(&mut self, button: Option<u32>, x: f32, y: f32) {
        if button == Some(SDL_BUTTON_RIGHT) {
            if self.save_load_popup.is_some() {
                self.close_save_load_popup();
            } else {
                self.system_back();
            }
            return;
        }
        if button != Some(SDL_BUTTON_LEFT) {
            return;
        }
        let hit = self.save_load_v58_hit_at_point(x, y);
        self.save_load_pressed = hit;
        if self.save_load_popup.is_some() {
            self.page_list_press(hit, x, y);
        } else if self.save_load_older() {
            // These act when the button is released over the same control.
            self.older_press(hit);
        } else {
            self.activate_save_load_hit(hit);
        }
    }

    pub(super) fn handle_save_load_v58_mouse_up(&mut self, button: Option<u32>, x: f32, y: f32) {
        let pressed = self.save_load_pressed.take();
        if button != Some(SDL_BUTTON_LEFT) || self.save_load_frame_size().0 <= 0 {
            return;
        }
        let hit = self.save_load_v58_hit_at_point(x, y);
        if self.save_load_popup.is_some() {
            self.page_list_release(pressed, hit);
        } else if self.older_release(hit) {
            self.activate_save_load_hit(hit);
        }
    }

    /// Do what the control with hit id `hit` does.
    pub(super) fn activate_save_load_hit(&mut self, hit: Option<i32>) {
        let view = self.save_load_view();
        if view.dialog.is_some() {
            if let Some(id) = hit {
                if matches!(
                    id,
                    SAVE_LOAD_HIT_DIALOG_ACCEPT
                        | SAVE_LOAD_HIT_DIALOG_YES
                        | SAVE_LOAD_HIT_DIALOG_OK
                ) {
                    self.system_selected_index = 0;
                    self.system_activate();
                } else if matches!(id, SAVE_LOAD_HIT_DIALOG_CANCEL | SAVE_LOAD_HIT_DIALOG_NO) {
                    self.system_selected_index = 1;
                    self.system_activate();
                }
            }
            return;
        }
        let Some(id) = hit else {
            return;
        };
        if self.save_load_older() && self.activate_older_hit(id) {
            return;
        }
        if id == SAVE_LOAD_HIT_PAGE_PREV {
            let page = self.save_load_page.page() as i32;
            if page > 0 {
                self.save_load_page_jump(-1);
            }
            return;
        }
        if id == SAVE_LOAD_HIT_PAGE_NEXT {
            let page = self.save_load_page.page() as i32;
            let pages = self.save_load_page_count() as i32;
            if page + 1 < pages {
                self.save_load_page_jump(1);
            }
            return;
        }
        if id == SAVE_LOAD_HIT_PAGE_DISPLAY {
            self.open_save_load_popup();
            return;
        }
        if (SAVE_LOAD_HIT_CARD_BASE..SAVE_LOAD_HIT_CARD_BASE + 8).contains(&id) {
            self.system_selected_index = (id - SAVE_LOAD_HIT_CARD_BASE) as usize;
            self.system_activate();
            return;
        }
        if (SAVE_LOAD_HIT_DELETE_X_BASE..SAVE_LOAD_HIT_DELETE_X_BASE + 8).contains(&id) {
            let row = (id - SAVE_LOAD_HIT_DELETE_X_BASE) as usize;
            self.system_selected_index = row;
            if let Some(slot_view) = view.slots.get(row) {
                if slot_view.exists {
                    let slot = slot_view.slot;
                    self.request_delete_slot(slot);
                } else {
                    self.runtime.vm.emit(
                        "save_load_click_disabled",
                        Map::from_iter([
                            ("action".to_string(), json!("delete_empty_slot")),
                            ("slot".to_string(), json!(slot_view.slot)),
                        ]),
                    );
                }
            }
            return;
        }
        match id {
            SAVE_LOAD_HIT_TAB_NORMAL => self.switch_load_tab_v58(SaveLoadTab::Normal),
            SAVE_LOAD_HIT_TAB_QUICK => self.switch_load_tab_v58(SaveLoadTab::Quick),
            SAVE_LOAD_HIT_TAB_AUTO => self.switch_load_tab_v58(SaveLoadTab::Auto),
            SAVE_LOAD_HIT_SWITCH => self.switch_save_load_mode(),
            SAVE_LOAD_HIT_TITLE => {
                let slot = self.save_load_selected_slot().unwrap_or(1);
                let family = self.current_save_load_family();
                self.save_load_state.request_title_return_confirm();
                self.system_set_page(SystemPage::ConfirmTitle);
                self.pending_slot = Some(slot);
                self.pending_family = family;
                self.emit_save_load_event(
                    "prompt_title",
                    Map::from_iter([("slot".to_string(), json!(slot))]),
                );
            }
            SAVE_LOAD_HIT_CANCEL => self.close_system_menu(),
            SAVE_LOAD_HIT_BULK_DELETE => {
                if view.slots.iter().any(|slot| slot.exists) {
                    self.request_delete_all();
                } else {
                    self.runtime.vm.emit(
                        "save_load_click_disabled",
                        Map::from_iter([("action".to_string(), json!("bulk_delete_empty_page"))]),
                    );
                }
            }
            _ => {}
        }
    }
}
