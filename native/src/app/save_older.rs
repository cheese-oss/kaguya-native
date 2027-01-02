//! The older generation's page list, its delete actions and its mouse
//! handling on the save/load screen.

use super::messages::AfterMessage;
use super::*;
use crate::persistence::{V57_MAX_PAGE, v57_max_slots_for_family};
use crate::system::SAVE_LOAD_REPEAT_DELAY_FRAMES;

/// Frames a held arrow waits before it acts again.
const HELD_REPEAT_FRAMES: u32 = SAVE_LOAD_REPEAT_DELAY_FRAMES as u32;

#[derive(Debug, Default)]
pub(super) struct OlderPaging {
    /// The active page; 0 before the screen has been opened.
    page: u32,
    /// Active index in the page list of the leftmost tab.
    window: usize,
    /// Pages listed although they may hold no save (including empty added
    /// pages and persisted list entries).
    added: BTreeSet<u32>,
    /// Remembered selected page and three-tab window for Save mode.
    save_page: u32,
    save_window: usize,
    /// Remembered selected page and three-tab window for Load mode normal.
    load_page: u32,
    load_window: usize,
    /// The page a delete-all prompt is about.
    pending_delete: Option<u32>,
    /// The control the left button went down on (`Some(None)`: on none).
    press: Option<Option<i32>>,
    held_frames: u32,
    repeated: bool,
}

fn page_of(slot: u32) -> u32 {
    (slot.max(1) - 1) / V57_PAGE_SLOTS + 1
}

impl InteractiveApp {
    pub(super) fn older_max_page(&self) -> u32 {
        self.save_load_screen
            .as_ref()
            .map(|screen| screen.pack.older_layout.max_page as u32)
            .unwrap_or(V57_MAX_PAGE)
            .clamp(1, V57_MAX_PAGE)
    }

    /// Pages that hold a normal save.
    fn older_occupied_pages(&self) -> BTreeSet<u32> {
        let max = self.older_max_page();
        self.cached_slot_entries()
            .iter()
            .filter(|entry| entry.exists)
            .map(|entry| page_of(entry.slot))
            .filter(|page| (1..=max).contains(page))
            .collect()
    }

    fn older_base_pages(&self) -> BTreeSet<u32> {
        let max = self.older_max_page();
        let mut pages = self.older_occupied_pages();
        for page in &self.older_paging.added {
            if (1..=max).contains(page) {
                pages.insert(*page);
            }
        }
        pages
    }

    pub(super) fn older_page(&self) -> u32 {
        if self.older_paging.page != 0 {
            return self.older_paging.page.clamp(1, self.older_max_page());
        }
        self.older_base_pages().into_iter().next().unwrap_or(1)
    }

    /// The page list: pages with saves, pages added/listed, and the current one.
    pub(super) fn older_pages(&self) -> Vec<u32> {
        let mut pages = self.older_base_pages();
        pages.insert(self.older_page());
        if pages.is_empty() {
            pages.insert(1);
        }
        pages.into_iter().collect()
    }

    pub(super) fn older_page_view(&self) -> OlderPageView {
        let pages = self.older_pages();
        let window = self
            .older_paging
            .window
            .min(pages.len().saturating_sub(3));
        OlderPageView {
            page: self.older_page(),
            occupied: self.older_occupied_pages().into_iter().collect(),
            max_page: self.older_max_page(),
            window,
            pages,
        }
    }

    /// The logical slot in cell `row` of the page shown.
    pub(super) fn older_slot_at(&self, family: SlotFamily, row: u32) -> u32 {
        if family == SlotFamily::Normal {
            (self.older_page() - 1) * V57_PAGE_SLOTS + row + 1
        } else {
            row + 1
        }
    }

    /// Keep the shared page index (events, saved state) in step.
    pub(super) fn older_mirror_page(&mut self) {
        let index = if self.save_load_tab == SaveLoadTab::Normal {
            let page = self.older_page();
            self.older_pages().binary_search(&page).unwrap_or(0)
        } else {
            0
        };
        self.set_save_load_page_limit(usize::from(u8::MAX));
        self.set_save_load_page(index.min(usize::from(u8::MAX) - 1) as u8);
    }

    fn older_mode_is_save(&self) -> bool {
        self.save_load_state.mode == SaveLoadMode::Save
    }

    fn older_sync_mode_state(&mut self) {
        if self.older_mode_is_save() {
            self.older_paging.save_page = self.older_paging.page;
            self.older_paging.save_window = self.older_paging.window;
        } else if self.save_load_tab == SaveLoadTab::Normal {
            self.older_paging.load_page = self.older_paging.page;
            self.older_paging.load_window = self.older_paging.window;
        }
    }

    fn older_persist_state(&mut self) {
        self.older_sync_mode_state();
        self.persist_config();
    }

    /// Restore the active page/window from the remembered state of the
    /// current mode (Save or Load's normal category).
    fn older_restore_active_for_mode(&mut self) {
        let mode_save = self.older_mode_is_save();
        let max = self.older_max_page();
        let (stored_page, stored_window) = if mode_save {
            (
                self.older_paging.save_page,
                self.older_paging.save_window,
            )
        } else {
            (
                self.older_paging.load_page,
                self.older_paging.load_window,
            )
        };
        let mut base = self.older_base_pages();
        let stored_valid = (1..=max).contains(&stored_page);
        if stored_valid {
            base.insert(stored_page);
        }
        if base.is_empty() {
            base.insert(1);
        }
        let pages: Vec<u32> = base.into_iter().collect();
        let page = if stored_valid && pages.binary_search(&stored_page).is_ok() {
            stored_page
        } else {
            pages.first().copied().unwrap_or(1)
        };
        let index = pages.binary_search(&page).unwrap_or(0);
        let max_window = pages.len().saturating_sub(3);
        let mut window = if stored_valid { stored_window } else { 0 };
        window = window.min(max_window);
        if index < window {
            window = index;
        } else if index >= window + 3 {
            window = index.saturating_sub(2).min(max_window);
        }
        self.older_paging.page = page;
        self.older_paging.window = window;
        self.older_sync_mode_state();
        self.older_mirror_page();
    }

    /// Show `page`, scrolling the tabs no further than needed to include it.
    fn older_select_page(&mut self, page: u32) {
        // A listed page stays listed when another is chosen, saves or none.
        if self.older_paging.page != 0 {
            self.older_paging.added.insert(self.older_paging.page);
        }
        self.older_paging.page = page.clamp(1, self.older_max_page());
        let pages = self.older_pages();
        let index = pages
            .binary_search(&self.older_paging.page)
            .unwrap_or(0);
        let window = self.older_paging.window;
        self.older_paging.window = window
            .min(index)
            .max(index.saturating_sub(2))
            .min(pages.len().saturating_sub(3));
        self.older_mirror_page();
        self.older_persist_state();
    }

    pub(super) fn older_add_and_select(&mut self, page: u32) {
        self.older_paging.added.insert(page);
        self.older_select_page(page);
    }

    pub(super) fn older_keep_current_page(&mut self) {
        let page = self.older_page();
        self.older_paging.added.insert(page);
        self.older_persist_state();
    }

    /// The screen has just been opened: show the remembered page/window of
    /// this mode, or the first page and leftmost tabs when nothing is stored.
    pub(super) fn older_open(&mut self) {
        self.older_paging.pending_delete = None;
        self.older_paging.press = None;
        self.older_paging.held_frames = 0;
        self.older_paging.repeated = false;
        self.older_restore_active_for_mode();
    }

    /// Switching between Save and Load restores that mode's remembered page.
    pub(super) fn older_switch_mode(&mut self) {
        self.older_restore_active_for_mode();
    }

    /// Switching Load's category restores the normal page when coming back.
    pub(super) fn older_switch_load_tab(&mut self, tab: SaveLoadTab) {
        if tab == SaveLoadTab::Normal {
            self.older_restore_active_for_mode();
        } else {
            self.older_mirror_page();
        }
    }

    pub(super) fn older_show_slot(&mut self, family: SlotFamily, slot: u32) {
        let slot = slot.clamp(1, v57_max_slots_for_family(family));
        if family == SlotFamily::Normal {
            self.older_select_page(page_of(slot));
        }
        self.system_selected_index = ((slot - 1) % V57_PAGE_SLOTS) as usize;
        self.system_scroll = 0;
    }

    pub(super) fn older_page_jump(&mut self, delta: i32) -> usize {
        let row = self
            .system_selected_index
            .min(V57_PAGE_SLOTS as usize - 1);
        if self.save_load_tab != SaveLoadTab::Normal {
            return row;
        }
        let pages = self.older_pages();
        let current = pages.binary_search(&self.older_page()).unwrap_or(0) as i32;
        let next = (current + delta.signum()).clamp(0, pages.len() as i32 - 1) as usize;
        if next as i32 == current {
            return row;
        }
        self.older_select_page(pages[next]);
        self.system_selected_index = row;
        self.system_scroll = 0;
        let slot = self.older_slot_at(SlotFamily::Normal, row as u32);
        self.emit_save_load_event(
            "page_jump",
            Map::from_iter([
                ("slot".to_string(), json!(slot)),
                ("page".to_string(), json!(pages[next])),
                ("delta".to_string(), json!(delta)),
            ]),
        );
        row
    }

    /// The controls only the older screen has. False if `id` is shared.
    pub(super) fn activate_older_hit(&mut self, id: i32) -> bool {
        if id == SAVE_LOAD_HIT_PAGE_PREV {
            self.older_page_jump(-1);
        } else if id == SAVE_LOAD_HIT_PAGE_NEXT {
            self.older_page_jump(1);
        } else if id == SAVE_LOAD_HIT_PAGE_ADD {
            if let Some(page) = self.older_page_view().next_add_page() {
                self.older_add_and_select(page);
                self.emit_save_load_event(
                    "page_add",
                    Map::from_iter([("page".to_string(), json!(page))]),
                );
            } else {
                let max = self.older_max_page() as usize;
                let mut details = Map::new();
                details.insert("page_count".into(), json!(max));
                self.show_message(
                    MessageId::NoMorePages,
                    MessageId::NoMorePages.text().into(),
                    AfterMessage::Stay,
                    details,
                );
            }
        } else if let Some(page) = self.older_tab_page(id, SAVE_LOAD_HIT_PAGE_TAB_BASE) {
            self.older_select_page(page);
        } else if let Some(page) = self.older_tab_page(id, SAVE_LOAD_HIT_PAGE_TAB_DELETE_BASE) {
            if self.older_page_view().can_delete(page) {
                self.request_delete_all();
                self.older_paging.pending_delete = Some(page);
            }
        } else {
            return false;
        }
        true
    }

    /// The page of the shown tab that `id` belongs to, counting from `base`.
    fn older_tab_page(&self, id: i32, base: i32) -> Option<u32> {
        let index = usize::try_from(id - base).ok().filter(|i| *i < 3)?;
        self.older_page_view().visible().get(index).copied()
    }

    pub(super) fn older_note_delete_all(&mut self, family: SlotFamily) {
        self.older_paging.pending_delete =
            (family == SlotFamily::Normal).then(|| self.older_page());
    }

    fn older_remember_after_delete(&mut self, old_pages: &[u32], new_pages: &[u32]) {
        let max_window = new_pages.len().saturating_sub(3);
        let reposition = |selected: u32, window: usize| -> (u32, usize) {
            let selected = if selected != 0 && old_pages.binary_search(&selected).is_ok() {
                selected
            } else {
                old_pages.first().copied().unwrap_or(1)
            };
            let old_index = old_pages.binary_search(&selected).unwrap_or(0);
            let new_index = old_index.min(new_pages.len().saturating_sub(1));
            let new_page = new_pages.get(new_index).copied().unwrap_or(1);
            (new_page, window.min(max_window))
        };
        let (save_page, save_window) =
            reposition(self.older_paging.save_page, self.older_paging.save_window);
        let (load_page, load_window) =
            reposition(self.older_paging.load_page, self.older_paging.load_window);
        self.older_paging.save_page = save_page;
        self.older_paging.save_window = save_window;
        self.older_paging.load_page = load_page;
        self.older_paging.load_window = load_window;
        let max = self.older_max_page();
        for page in [save_page, load_page] {
            if (1..=max).contains(&page) {
                self.older_paging.added.insert(page);
            }
        }
        if self.older_mode_is_save() {
            self.older_paging.page = save_page;
            self.older_paging.window = save_window;
        } else if self.save_load_tab == SaveLoadTab::Normal {
            self.older_paging.page = load_page;
            self.older_paging.window = load_window;
        }
        self.older_mirror_page();
        self.older_persist_state();
    }

    /// Delete the prompted page, or every shown quick or auto save. Returns
    /// how many saves went.
    pub(super) fn older_delete_all(&mut self, family: SlotFamily) -> usize {
        let old_pages = self.older_pages();
        let page = self.older_paging.pending_delete.take().unwrap_or_else(|| self.older_page());
        let first = if family == SlotFamily::Normal {
            (page - 1) * V57_PAGE_SLOTS + 1
        } else {
            1
        };
        let slots = first..first + V57_PAGE_SLOTS;
        let listed: Vec<u32> = self
            .current_slot_entries()
            .iter()
            .filter(|entry| entry.exists && slots.contains(&entry.slot))
            .map(|entry| entry.slot)
            .collect();
        if family == SlotFamily::Quick {
            self.delete_all_quick_saves();
        }
        let mut deleted = 0usize;
        for slot in slots {
            let removed = self.save_store.delete_slot_family_v57(family, slot);
            // Quick saves may already be gone with their original files.
            let gone = family == SlotFamily::Quick
                && self
                    .save_store
                    .slot_path_for_v57(family, slot)
                    .is_ok_and(|path| !path.exists());
            if listed.contains(&slot) && (gone || matches!(removed, Ok(true))) {
                deleted += 1;
            } else if let Err(exc) = removed {
                self.log(format!(
                    "warning: could not delete {} slot {slot}: {exc}",
                    family.as_str()
                ));
            }
        }
        self.invalidate_slot_entries_cache();
        if family == SlotFamily::Normal {
            self.older_paging.added.remove(&page);
            let max = self.older_max_page();
            let mut new_base = self.older_occupied_pages();
            for listed_page in &self.older_paging.added {
                if (1..=max).contains(listed_page) {
                    new_base.insert(*listed_page);
                }
            }
            new_base.remove(&page);
            if new_base.is_empty() {
                new_base.insert(1);
            }
            let new_pages: Vec<u32> = new_base.into_iter().collect();
            self.older_remember_after_delete(&old_pages, &new_pages);
        }
        self.system_message = Some(MessageId::DeletedAll.with_number(deleted));
        self.log_diagnostic(
            "app.slots_deleted_all",
            format!("deleted {deleted} {} slot(s)", family.as_str()),
            "info",
        );
        deleted
    }

    pub(super) fn older_apply_config(&mut self, config: &GameConfig) {
        let max = self.older_max_page();
        self.older_paging.added = config
            .save_load_v57_pages
            .iter()
            .copied()
            .filter(|page| (1..=max).contains(page))
            .collect();
        let page = |value: Option<u32>| {
            value
                .filter(|page| (1..=max).contains(page))
                .unwrap_or(0)
        };
        self.older_paging.save_page = page(config.save_load_v57_save_page);
        self.older_paging.save_window = config.save_load_v57_save_window.unwrap_or(0);
        self.older_paging.load_page = page(config.save_load_v57_load_page);
        self.older_paging.load_window = config.save_load_v57_load_window.unwrap_or(0);
    }

    /// Occupied pages known from the slot cache, without starting a scan
    /// (saving settings must not read the save directory).
    fn older_cached_occupied_pages(&self) -> BTreeSet<u32> {
        let max = self.older_max_page();
        let cache = self.slot_entries_cache_v58.borrow();
        let Some(entries) = cache.get(&(SlotFamily::Normal, String::new())) else {
            return BTreeSet::new();
        };
        entries
            .iter()
            .filter(|entry| entry.exists)
            .map(|entry| page_of(entry.slot))
            .filter(|page| (1..=max).contains(page))
            .collect()
    }

    pub(super) fn older_export_state(
        &self,
    ) -> (Vec<u32>, Option<u32>, Option<usize>, Option<u32>, Option<usize>) {
        let max = self.older_max_page();
        let mut pages = self.older_cached_occupied_pages();
        for page in &self.older_paging.added {
            if (1..=max).contains(page) {
                pages.insert(*page);
            }
        }
        for page in [
            self.older_paging.page,
            self.older_paging.save_page,
            self.older_paging.load_page,
        ] {
            if (1..=max).contains(&page) {
                pages.insert(page);
            }
        }
        let save_page = (self.older_paging.save_page > 0)
            .then_some(self.older_paging.save_page);
        let save_window = save_page.map(|_| self.older_paging.save_window);
        let load_page = (self.older_paging.load_page > 0)
            .then_some(self.older_paging.load_page);
        let load_window = load_page.map(|_| self.older_paging.load_window);
        (
            pages.into_iter().collect(),
            save_page,
            save_window,
            load_page,
            load_window,
        )
    }

    pub(super) fn older_press(&mut self, hit: Option<i32>) {
        self.older_paging.press = Some(hit);
        self.older_paging.held_frames = 0;
        self.older_paging.repeated = false;
    }

    /// Whether releasing over `hit` is a click on it.
    pub(super) fn older_release(&mut self, hit: Option<i32>) -> bool {
        let repeated = std::mem::take(&mut self.older_paging.repeated);
        self.older_paging.press.take() == Some(hit) && !repeated
    }

    /// An arrow held under the mouse acts again every so often.
    pub(super) fn older_repeat_tick(&mut self) {
        let Some(Some(id)) = self.older_paging.press else {
            return;
        };
        let arrow = matches!(
            id,
            SAVE_LOAD_HIT_PAGE_PREV
                | SAVE_LOAD_HIT_PAGE_NEXT
        );
        // `save_load_pressed` is cleared by a release anywhere.
        if !arrow || self.save_load_pressed != Some(id) || self.save_load_hover != Some(id) {
            self.older_paging.held_frames = 0;
            return;
        }
        self.older_paging.held_frames += 1;
        if self.older_paging.held_frames >= HELD_REPEAT_FRAMES {
            self.older_paging.held_frames = 0;
            self.older_paging.repeated = true;
            self.activate_save_load_hit(Some(id));
        }
    }
}
