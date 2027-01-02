//! The page list opened by the page-display button, on the newer (v5.8) and
//! the older (v5.7) screen.
//!
//! Both are a column of rows at the right with an up button, a down button and
//! a slider. [`PageList`] holds where those are and how the slider's position
//! relates to the first listed row; [`SaveLoadPagePopup`] is what changes
//! while the list is open.

use super::*;

/// Rows of the newer list.
pub const NEWER_LIST_ROWS: usize = 11;
/// Hit id of the slider track, thumb included.
pub const SAVE_LOAD_HIT_POPUP_BAR: i32 = 96;
/// The dim behind the list: black at this alpha.
pub const PAGE_LIST_DIM_ALPHA: u8 = 160;

const NEWER_UP_RECT: Rect = Rect::new(1036, 189, 170, 35);
const NEWER_ROW_RECT: Rect = Rect::new(1036, 224, 170, 33);
const NEWER_BAR_RECT: Rect = Rect::new(1214, 207, 25, 398);
const NEWER_THUMB_HEIGHT: i32 = 51;
const OLDER_UP_RECT: Rect = Rect::new(1128, 150, 123, 41);
const OLDER_ROW_RECT: Rect = Rect::new(1128, 191, 123, 39);
const OLDER_BAR_RECT: Rect = Rect::new(1254, 153, 24, 468);
const OLDER_THUMB_HEIGHT: i32 = 52;

/// The state of an open page list.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SaveLoadPagePopup {
    /// Position in the page sequence of the top row.
    pub first: u16,
    /// Row holding the keyboard focus.
    pub focus: Option<u8>,
    /// Top of the slider thumb where the pointer left it. `None` puts it
    /// where `first` says.
    pub thumb: Option<i32>,
    /// While the thumb is dragged, how far below its top it was taken.
    pub drag: Option<i32>,
    /// Newer list: bit `page - 1` is set when the page holds a normal save.
    pub marked: u64,
    /// Newer list: the page of the newest normal save.
    pub newest: Option<u8>,
}

/// Which pages an open list offers, and where its parts are.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageList {
    pub older: bool,
    /// Every page the list can reach, in order.
    pub pages: Vec<u32>,
    /// The page the screen shows.
    pub current: u32,
}

impl PageList {
    pub fn of(view: &SaveLoadView) -> Self {
        match &view.older {
            Some(older) => Self {
                older: true,
                pages: older.pages.clone(),
                current: older.page,
            },
            None => Self {
                older: false,
                pages: (1..=view.page_count.max(1) as u32).collect(),
                current: view.page as u32 + 1,
            },
        }
    }

    /// How many rows are shown.
    pub fn rows(&self) -> usize {
        let most = if self.older {
            older::OLDER_POPUP_ROWS
        } else {
            NEWER_LIST_ROWS
        };
        self.pages.len().min(most)
    }

    /// The largest position the top row can have.
    pub fn max_first(&self) -> usize {
        self.pages.len() - self.rows()
    }

    /// The top row on opening: the current page, as far as the end allows.
    pub fn opening_first(&self) -> usize {
        self.pages
            .iter()
            .position(|page| *page == self.current)
            .unwrap_or(0)
            .min(self.max_first())
    }

    pub fn page_at(&self, popup: SaveLoadPagePopup, row: usize) -> Option<u32> {
        (row < self.rows())
            .then(|| self.pages.get(popup.first as usize + row).copied())
            .flatten()
    }

    pub fn up_rect(&self) -> Rect {
        if self.older {
            OLDER_UP_RECT
        } else {
            NEWER_UP_RECT
        }
    }

    pub fn row_rect(&self, row: usize) -> Rect {
        let base = if self.older {
            OLDER_ROW_RECT
        } else {
            NEWER_ROW_RECT
        };
        Rect::new(
            base.x,
            base.y + row as i32 * base.height,
            base.width,
            base.height,
        )
    }

    /// The down button sits directly under the last row.
    pub fn down_rect(&self) -> Rect {
        let up = self.up_rect();
        Rect::new(up.x, self.row_rect(self.rows()).y, up.width, up.height)
    }

    /// The slider track; the older list has one only when it can scroll.
    pub fn bar_rect(&self) -> Option<Rect> {
        match self.older {
            true => (self.max_first() > 0).then_some(OLDER_BAR_RECT),
            false => Some(NEWER_BAR_RECT),
        }
    }

    fn thumb_height(&self) -> i32 {
        if self.older {
            OLDER_THUMB_HEIGHT
        } else {
            NEWER_THUMB_HEIGHT
        }
    }

    pub fn thumb_rect(&self, popup: SaveLoadPagePopup) -> Option<Rect> {
        let bar = self.bar_rect()?;
        let height = self.thumb_height();
        let travel = bar.height - height;
        let max = self.max_first().max(1) as i32;
        let top = popup
            .thumb
            .unwrap_or_else(|| bar.y + (popup.first as i32).min(max) * travel / max);
        Some(Rect::new(bar.x, top, bar.width, height))
    }

    /// Move the top row to `first`, within range.
    pub fn scroll_to(&self, popup: &mut SaveLoadPagePopup, first: i64) {
        popup.first = first.clamp(0, self.max_first() as i64) as u16;
        popup.thumb = None;
    }

    pub fn scroll_by(&self, popup: &mut SaveLoadPagePopup, rows: i32) {
        self.scroll_to(popup, i64::from(popup.first) + i64::from(rows));
    }

    /// Put the thumb's top at height `top` and list the nearest row, halves
    /// upward.
    pub fn place_thumb(&self, popup: &mut SaveLoadPagePopup, top: i32) {
        let Some(bar) = self.bar_rect() else {
            return;
        };
        let travel = i64::from(bar.height - self.thumb_height());
        let along = i64::from(top - bar.y).clamp(0, travel);
        let max = self.max_first() as i64;
        popup.first = ((along * max * 2 + travel) / (travel * 2)) as u16;
        popup.thumb = Some(bar.y + along as i32);
    }
}

impl SaveLoadScreen {
    /// The controls of the newer list, the dim last.
    pub(super) fn page_list_hits(
        view: &SaveLoadView,
        popup: SaveLoadPagePopup,
        width: i32,
        height: i32,
    ) -> Vec<MenuHitRegion> {
        let list = PageList::of(view);
        let mut hits = Vec::new();
        let mut push = |index, label: String, rect| {
            hits.push(MenuHitRegion {
                index,
                label,
                rect: scaled_rect(rect, width, height),
            })
        };
        push(SAVE_LOAD_HIT_POPUP_UP, "Previous Pages".into(), list.up_rect());
        push(SAVE_LOAD_HIT_POPUP_DOWN, "Next Pages".into(), list.down_rect());
        for row in 0..list.rows() {
            if let Some(page) = list.page_at(popup, row) {
                push(
                    SAVE_LOAD_HIT_POPUP_ROW_BASE + row as i32,
                    format!("Page {page:03}"),
                    list.row_rect(row),
                );
            }
        }
        if let Some(bar) = list.bar_rect() {
            push(SAVE_LOAD_HIT_POPUP_BAR, "Page Bar".into(), bar);
        }
        push(-1, "Page List".into(), Rect::new(0, 0, 1280, 720));
        hits
    }

    /// Draw the picture of `key` at `rect`; Load prefers the twin.
    fn page_list_picture(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        load: bool,
        key: &str,
        rect: Rect,
    ) -> bool {
        let twin = format!("load:{key}");
        (load && self.draw_asset_in_rect(game, frame, &[twin.as_str()], rect))
            || self.draw_asset_in_rect(game, frame, &[key], rect)
    }

    fn page_list_plain(frame: &mut FrameBuffer, rect: Rect, fill: [u8; 4]) {
        let target = scaled_rect(rect, frame.width, frame.height);
        frame.fill_rect(target.x, target.y, target.width, target.height, fill);
        frame.draw_rect_outline(target, [224, 230, 244, 255], 1);
    }

    fn page_list_text(frame: &mut FrameBuffer, text: &str, x: i32, y: i32) {
        let at = scaled_rect(Rect::new(x, y, 1, 1), frame.width, frame.height);
        let scale = if frame.height >= 600 { 2 } else { 1 };
        draw_text(frame, text, at.x, at.y, [248, 250, 255, 255], scale, 0);
    }

    /// The newer list over its dim.
    pub(super) fn draw_page_list(
        &mut self,
        game: &Game,
        frame: &mut FrameBuffer,
        view: &SaveLoadView,
        popup: SaveLoadPagePopup,
    ) {
        frame.fill_rect(
            0,
            0,
            frame.width,
            frame.height,
            [0, 0, 0, PAGE_LIST_DIM_ALPHA],
        );
        let list = PageList::of(view);
        let load = view.mode == SaveLoadMode::Load;
        let pointer = |id: i32| view.hover == Some(id);
        let pressed = |id: i32| view.pressed == Some(id) && view.hover == Some(id);

        let first = popup.first as usize;
        for (id, family, rect, at_end, arrow) in [
            (
                SAVE_LOAD_HIT_POPUP_UP,
                "page.popup_up",
                list.up_rect(),
                first == 0,
                "^",
            ),
            (
                SAVE_LOAD_HIT_POPUP_DOWN,
                "page.popup_down",
                list.down_rect(),
                first >= list.max_first(),
                "v",
            ),
        ] {
            let state = if at_end {
                "off"
            } else if pressed(id) {
                "click"
            } else if pointer(id) {
                "hover"
            } else {
                "normal"
            };
            let key = format!("{family}.{state}");
            if !self.page_list_picture(game, frame, load, &key, rect) {
                let fill = match state {
                    "off" => [90, 94, 108, 235],
                    "hover" | "click" => [76, 96, 140, 235],
                    _ => [54, 62, 82, 235],
                };
                Self::page_list_plain(frame, rect, fill);
                Self::page_list_text(frame, arrow, rect.x + 79, rect.y + 10);
            }
        }

        for row in 0..list.rows() {
            let Some(page) = list.page_at(popup, row) else {
                continue;
            };
            let id = SAVE_LOAD_HIT_POPUP_ROW_BASE + row as i32;
            let rect = list.row_rect(row);
            let current = page == list.current;
            let over = pointer(id) || popup.focus == Some(row as u8);
            let (state, digits) = if current {
                let state = if over || pressed(id) {
                    "off_hover"
                } else {
                    "off"
                };
                (state, "click")
            } else if pressed(id) {
                ("click", "click")
            } else if over {
                ("hover", "hover")
            } else {
                ("normal", "normal")
            };
            let key = format!("page.popup_button.{state}");
            // A title without the pointed-at disabled picture keeps the
            // disabled one.
            let drawn = self.page_list_picture(game, frame, load, &key, rect)
                || (state == "off_hover"
                    && self.page_list_picture(game, frame, load, "page.popup_button.off", rect));
            if !drawn {
                let fill = match state {
                    "off" => [214, 150, 188, 240],
                    "off_hover" => [232, 176, 210, 245],
                    "hover" | "click" => [76, 96, 140, 235],
                    _ => [42, 50, 70, 230],
                };
                Self::page_list_plain(frame, rect, fill);
            }
            for (i, ch) in format!("{page:03}").chars().enumerate() {
                let at = Rect::new(rect.x + 59 + i as i32 * 20, rect.y + 4, 13, 24);
                let key = format!("page.popup_digits.{ch}.{digits}");
                if !self.page_list_picture(game, frame, load, &key, at) {
                    Self::page_list_text(frame, &ch.to_string(), at.x + 1, at.y + 5);
                }
            }
            if page <= 64 && popup.marked & (1 << (page - 1)) != 0 {
                let at = Rect::new(rect.x + 31, rect.y + 7, 19, 19);
                let name = if current { "current" } else { "normal" };
                let key = format!("page.popup_saved_mark.{name}");
                if !self.page_list_picture(game, frame, load, &key, at) {
                    let dot = scaled_rect(
                        Rect::new(at.x + 5, at.y + 5, 9, 9),
                        frame.width,
                        frame.height,
                    );
                    let color = if current {
                        [40, 20, 32, 255]
                    } else {
                        [244, 186, 214, 255]
                    };
                    frame.fill_rect(dot.x, dot.y, dot.width, dot.height, color);
                }
            }
            if popup.newest.map(u32::from) == Some(page) {
                let at = Rect::new(rect.x + 129, rect.y + 1, 41, 30);
                if !self.page_list_picture(game, frame, load, "page.popup_new", at) {
                    Self::page_list_text(frame, "NEW", at.x + 2, at.y + 8);
                }
            }
        }

        if let Some(bar) = list.bar_rect()
            && !self.page_list_picture(game, frame, load, "page.popup_bar", bar)
        {
            Self::page_list_plain(frame, bar, [30, 36, 52, 230]);
        }
        if let Some(thumb) = list.thumb_rect(popup) {
            let state = if popup.drag.is_some() {
                "click"
            } else {
                "normal"
            };
            let key = format!("page.slide.{state}");
            if !self.page_list_picture(game, frame, load, &key, thumb) {
                Self::page_list_plain(frame, thumb, [244, 186, 214, 250]);
            }
        }
    }
}
