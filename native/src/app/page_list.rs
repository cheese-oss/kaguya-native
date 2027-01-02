//! Input to the save/load screen's page list, the page each newer screen
//! remembers, and the newer screen's one NEW badge.

use std::cmp::Reverse;

use super::*;
use crate::persistence::parse_stored_timestamp;
use crate::save_load::PageList;

/// Frames a held control of the older list waits before it acts again; after
/// that it acts every frame.
const LIST_REPEAT_DELAY_FRAMES: u32 = 15;

/// What is being held down over the older list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ListHolder {
    /// The up or down button under the pointer.
    Button(i32),
    Key(u32),
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ListHeld {
    by: ListHolder,
    frames: u32,
}

/// The slot of the newest save among `entries`: the latest stored date and
/// time, the lowest slot among equals.
fn newest_saved_slot(entries: &[SlotEntry]) -> Option<u32> {
    entries
        .iter()
        .filter(|entry| entry.exists)
        .filter_map(|entry| Some((entry.slot, entry.metadata.as_ref()?)))
        .max_by_key(|(slot, metadata)| (parse_stored_timestamp(&metadata.date), Reverse(*slot)))
        .map(|(slot, _)| slot)
}

fn row_of(hit: i32) -> Option<usize> {
    (SAVE_LOAD_HIT_POPUP_ROW_BASE..SAVE_LOAD_HIT_POPUP_ROW_BASE + 11)
        .contains(&hit)
        .then(|| (hit - SAVE_LOAD_HIT_POPUP_ROW_BASE) as usize)
}

impl InteractiveApp {
    /// On the newer screen only the newest save of the family wears NEW.
    pub(super) fn newest_save_slot(&self) -> Option<u32> {
        newest_saved_slot(&self.current_slot_entries())
    }

    fn remembered_index(&self) -> usize {
        usize::from(self.save_load_state.mode == SaveLoadMode::Load)
    }

    /// Note the page the newer Save or Load screen was turned to.
    pub(super) fn remember_save_load_page(&mut self) {
        if !self.save_load_older() && self.save_load_tab == SaveLoadTab::Normal {
            self.remembered_pages[self.remembered_index()] = self.save_load_page.page();
        }
    }

    /// Turn the newer screen back to the page its mode last showed.
    pub(super) fn restore_remembered_page(&mut self) {
        if self.save_load_older() || self.save_load_tab != SaveLoadTab::Normal {
            return;
        }
        let pages = self.save_load_page_count().max(1);
        let page = usize::from(self.remembered_pages[self.remembered_index()]).min(pages - 1);
        self.set_save_load_page_limit(pages);
        self.set_save_load_page(page as u8);
    }

    fn emit_page_list(&mut self, action: &str, mut data: Map<String, Value>) {
        data.insert("action".to_string(), json!(action));
        self.runtime.vm.emit("save_load_page_popup", data);
    }

    pub(super) fn open_save_load_popup(&mut self) {
        if self.save_load_tab != SaveLoadTab::Normal {
            return;
        }
        let list = PageList::of(&self.save_load_view());
        let mut popup = SaveLoadPagePopup {
            first: list.opening_first() as u16,
            ..SaveLoadPagePopup::default()
        };
        if !list.older {
            let entries = self.current_slot_entries();
            let page_of = |slot| v58_slot_page_row(SlotFamily::Normal, slot).0 + 1;
            for entry in entries.iter() {
                let page = page_of(entry.slot);
                if entry.exists && entry.metadata.is_some() && (1..=64).contains(&page) {
                    popup.marked |= 1 << (page - 1);
                }
            }
            popup.newest = newest_saved_slot(&entries).map(|slot| page_of(slot) as u8);
        }
        self.page_list_held = None;
        self.save_load_popup = Some(popup);
        self.save_load_hover = None;
        let count = list.pages.len();
        self.emit_page_list(
            "open",
            Map::from_iter([
                ("page".to_string(), json!(list.current)),
                ("page_count".to_string(), json!(count)),
            ]),
        );
    }

    pub(super) fn close_save_load_popup(&mut self) {
        if self.save_load_popup.take().is_some() {
            self.page_list_held = None;
            self.save_load_hover = None;
            self.reset_all_held_repeats();
            self.emit_page_list("close", Map::new());
        }
    }

    /// The open list and its state.
    fn open_page_list(&self) -> Option<(PageList, SaveLoadPagePopup)> {
        let popup = self.save_load_popup?;
        Some((PageList::of(&self.save_load_view()), popup))
    }

    /// Change the list's state with `change`, reporting a scroll.
    fn change_page_list(&mut self, change: impl FnOnce(&PageList, &mut SaveLoadPagePopup)) {
        let Some((list, mut popup)) = self.open_page_list() else {
            return;
        };
        let before = popup.first;
        change(&list, &mut popup);
        self.save_load_popup = Some(popup);
        if popup.first != before {
            let delta = i32::from(popup.first) - i32::from(before);
            let page = list.pages.get(usize::from(popup.first)).copied();
            self.emit_page_list(
                "step",
                Map::from_iter([
                    ("page".to_string(), json!(page)),
                    ("delta".to_string(), json!(delta)),
                ]),
            );
        }
    }

    fn scroll_page_list(&mut self, rows: i32) {
        self.change_page_list(|list, popup| list.scroll_by(popup, rows));
    }

    /// Show the page of row `row`; the current page's row does nothing.
    fn choose_page_row(&mut self, row: usize) {
        let Some((list, popup)) = self.open_page_list() else {
            return;
        };
        let Some(page) = list.page_at(popup, row).filter(|page| *page != list.current) else {
            return;
        };
        self.save_load_popup = None;
        self.page_list_held = None;
        self.save_load_hover = None;
        self.reset_all_held_repeats();
        if list.older {
            self.older_add_and_select(page);
        } else {
            self.set_save_load_page((page - 1) as u8);
            self.remember_save_load_page();
        }
        self.emit_page_list(
            "jump",
            Map::from_iter([
                ("page".to_string(), json!(page)),
                ("page_count".to_string(), json!(list.pages.len())),
            ]),
        );
    }

    /// Up and Down move the focus between the rows; the older list scrolls
    /// when the focus is already on the end row.
    fn move_page_focus(&mut self, delta: i32) {
        self.change_page_list(|list, popup| {
            let rows = list.rows() as i32;
            let next = match popup.focus {
                None if delta < 0 => 0,
                None => rows - 1,
                Some(row) => {
                    let next = i32::from(row) + delta;
                    if list.older && !(0..rows).contains(&next) {
                        list.scroll_by(popup, delta);
                    }
                    next.clamp(0, rows - 1)
                }
            };
            popup.focus = Some(next as u8);
        });
    }

    fn page_list_key_action(&mut self, key: u32) {
        match key {
            SDLK_UP => self.move_page_focus(-1),
            SDLK_DOWN => self.move_page_focus(1),
            SDLK_PAGEUP => self.scroll_page_list(-(OLDER_POPUP_ROWS as i32)),
            SDLK_PAGEDOWN => self.scroll_page_list(OLDER_POPUP_ROWS as i32),
            _ => {}
        }
    }

    /// A key while the list is open. Nothing under the list sees it.
    pub(super) fn handle_page_list_key(&mut self, key: u32) {
        let older = self.save_load_older();
        match key {
            SDLK_ESCAPE => self.close_save_load_popup(),
            SDLK_RETURN | SDLK_SPACE => {
                if key == SDLK_SPACE {
                    self.note_space_fallback();
                }
                if let Some(row) = self.save_load_popup.and_then(|popup| popup.focus) {
                    self.choose_page_row(usize::from(row));
                }
            }
            SDLK_UP | SDLK_DOWN => {
                if older {
                    self.hold_page_list_key(key);
                } else {
                    self.page_list_key_action(key);
                }
            }
            SDLK_PAGEUP | SDLK_PAGEDOWN if older => self.hold_page_list_key(key),
            _ => {}
        }
    }

    /// The older list repeats held keys itself.
    fn hold_page_list_key(&mut self, key: u32) {
        let by = ListHolder::Key(key);
        if self.page_list_held.is_some_and(|held| held.by == by) {
            return;
        }
        self.page_list_held = Some(ListHeld { by, frames: 0 });
        self.page_list_key_action(key);
    }

    pub(super) fn page_list_key_up(&mut self, key: u32) {
        if self
            .page_list_held
            .is_some_and(|held| held.by == ListHolder::Key(key))
        {
            self.page_list_held = None;
        }
    }

    /// A point of the frame in design coordinates.
    fn page_list_design(&self, x: f32, y: f32) -> (i32, i32) {
        let (width, height) = self.save_load_frame_size();
        (
            (x * 1280.0 / width.max(1) as f32) as i32,
            (y * 720.0 / height.max(1) as f32) as i32,
        )
    }

    /// A left press on the open list. The older list acts at once; the newer
    /// one's buttons and rows act when released.
    pub(super) fn page_list_press(&mut self, hit: Option<i32>, x: f32, y: f32) {
        self.save_load_hover = hit.filter(|id| *id >= 0);
        let older = self.save_load_older();
        let (x, y) = self.page_list_design(x, y);
        match hit {
            Some(SAVE_LOAD_HIT_POPUP_BAR) => self.change_page_list(|list, popup| {
                let Some(thumb) = list.thumb_rect(*popup) else {
                    return;
                };
                if (thumb.x..thumb.x + thumb.width).contains(&x)
                    && (thumb.y..thumb.y + thumb.height).contains(&y)
                {
                    popup.drag = Some(y - thumb.y);
                } else if list.older {
                    let rows = list.rows() as i32;
                    list.scroll_by(popup, if y < thumb.y { -rows } else { rows });
                } else {
                    list.place_thumb(popup, y);
                }
            }),
            Some(id @ (SAVE_LOAD_HIT_POPUP_UP | SAVE_LOAD_HIT_POPUP_DOWN)) if older => {
                self.page_list_held = Some(ListHeld {
                    by: ListHolder::Button(id),
                    frames: 0,
                });
                self.scroll_page_list(if id == SAVE_LOAD_HIT_POPUP_UP { -1 } else { 1 });
            }
            Some(id) if older => {
                if let Some(row) = row_of(id) {
                    self.choose_page_row(row);
                }
            }
            _ => {}
        }
    }

    /// The left button went up; `pressed` is what it went down on.
    pub(super) fn page_list_release(&mut self, pressed: Option<i32>, hit: Option<i32>) {
        self.page_list_held = None;
        let older = self.save_load_older();
        if let Some(popup) = self.save_load_popup.as_mut()
            && popup.drag.take().is_some()
            && older
        {
            // The older thumb comes to rest where its row puts it.
            popup.thumb = None;
        }
        if older || pressed != hit {
            return;
        }
        match hit {
            Some(SAVE_LOAD_HIT_POPUP_UP) => self.scroll_page_list(-1),
            Some(SAVE_LOAD_HIT_POPUP_DOWN) => self.scroll_page_list(1),
            Some(id) => {
                if let Some(row) = row_of(id) {
                    self.choose_page_row(row);
                }
            }
            None => {}
        }
    }

    /// The thumb follows a drag.
    pub(super) fn page_list_motion(&mut self, x: f32, y: f32) {
        let Some(grab) = self.save_load_popup.and_then(|popup| popup.drag) else {
            return;
        };
        let (_, y) = self.page_list_design(x, y);
        self.change_page_list(|list, popup| list.place_thumb(popup, y - grab));
    }

    /// One row per wheel step; positive `step` is up.
    pub(super) fn page_list_wheel(&mut self, step: i32) {
        self.scroll_page_list(-step);
    }

    pub(super) fn page_list_repeat_tick(&mut self) {
        let Some(mut held) = self.page_list_held else {
            return;
        };
        let down = match held.by {
            ListHolder::Button(id) => {
                self.save_load_pressed == Some(id) && self.save_load_hover == Some(id)
            }
            ListHolder::Key(key) => self.keys_down.contains(&key),
        };
        if !down {
            // A button keeps its hold while the pointer is off it.
            held.frames = 0;
            self.page_list_held = match held.by {
                ListHolder::Button(_) => Some(held),
                ListHolder::Key(_) => None,
            };
            return;
        }
        held.frames += 1;
        self.page_list_held = Some(held);
        if held.frames >= LIST_REPEAT_DELAY_FRAMES {
            match held.by {
                ListHolder::Button(SAVE_LOAD_HIT_POPUP_UP) => self.scroll_page_list(-1),
                ListHolder::Button(_) => self.scroll_page_list(1),
                ListHolder::Key(key) => self.page_list_key_action(key),
            }
        }
    }
}
