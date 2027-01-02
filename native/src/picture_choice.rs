//! The picture choice prompt (program id 19): up to four picture buttons.
//!
//! An open prompt is a `current_menu` without text rows, so that it pauses,
//! saves and loads like a choice menu.

use std::rc::Rc;
use serde_json::Value;

use crate::alp::Image;
use crate::game::Game;
use crate::render::{FrameBuffer, draw_text};
use crate::screen_assets::{AssetRef, find_vrm_archive};
use crate::ui::{Rect, scaled_rect};

/// Key of the offered button numbers in the menu value.
pub const BUTTONS_KEY: &str = "picture_buttons";

const BASE_NAMES: [&str; 4] = [
    "特殊選択肢_83101015",
    "特殊選択肢_10158310",
    "特殊選択肢_10150831",
    "特殊選択肢_08311015",
];
const STATES: [&str; 3] = ["on", "target", "click"];
/// Where a button goes when its pictures cannot say, on a 1280x720 screen.
const KNOWN_POSITIONS: [(i32, i32); 4] = [(176, 97), (822, 97), (176, 322), (822, 322)];
const KNOWN_SIZE: (i32, i32) = (227, 166);

pub struct PictureButton {
    pub number: u8,
    pub rect: Rect,
    /// Normal, pointed at and pressed; `None` if any of them is unusable.
    images: Option<[Rc<Image>; 3]>,
}

/// The buttons an open menu offers, or `None` for a text choice menu.
pub fn buttons_of(menu: &Value) -> Option<Vec<u8>> {
    let numbers = menu.get(BUTTONS_KEY)?.as_array()?;
    Some(
        numbers
            .iter()
            .filter_map(Value::as_u64)
            .filter(|&n| n < 4)
            .map(|n| n as u8)
            .collect(),
    )
}

pub fn offered_by(mask: i32) -> Vec<u8> {
    (0..4).filter(|n| mask & (1 << n) != 0).collect()
}

fn load(game: &Game, number: u8, state: &str) -> Option<Rc<Image>> {
    let name = format!("{}_{state}.alp", BASE_NAMES[usize::from(number)]);
    let archive_index = find_vrm_archive(game)?;
    let entry = game.archive_sources[archive_index]
        .archive
        .entries
        .iter()
        .find(|entry| entry.name.eq_ignore_ascii_case(&name))?;
    let asset = AssetRef::Archive {
        archive_index,
        entry_index: entry.index,
        entry_name: entry.name.clone(),
    };
    game.get_image(&asset.to_resolved_file("picture_choice"), &mut Vec::new())
        .ok()
}

/// Names of the pictures of `numbers` that are missing or cannot be read.
pub fn missing_pictures(game: &Game, numbers: &[u8]) -> Vec<String> {
    let mut missing = Vec::new();
    for &number in numbers {
        for state in STATES {
            if load(game, number, state).is_none() {
                missing.push(format!("{}_{state}.alp", BASE_NAMES[usize::from(number)]));
            }
        }
    }
    missing
}

pub fn has_any_picture(game: &Game) -> bool {
    (0..4).any(|number| STATES.iter().any(|state| load(game, number, state).is_some()))
}

/// The buttons with their rectangles in a `width` x `height` game frame.
pub fn layout(game: &Game, numbers: &[u8], width: i32, height: i32) -> Vec<PictureButton> {
    numbers
        .iter()
        .map(|&number| {
            let [on, target, click] = STATES.map(|state| load(game, number, state));
            let images = match (on, target, click) {
                (Some(on), Some(target), Some(click)) => Some([on, target, click]),
                _ => None,
            };
            let rect = match &images {
                Some([on, ..]) if on.positioned => Rect::new(
                    on.offset_x,
                    on.offset_y,
                    on.width as i32,
                    on.height as i32,
                ),
                _ => {
                    let (x, y) = KNOWN_POSITIONS[usize::from(number)];
                    let (w, h) = KNOWN_SIZE;
                    scaled_rect(Rect::new(x, y, w, h), width, height)
                }
            };
            PictureButton {
                number,
                rect,
                images,
            }
        })
        .collect()
}

/// `pointer` is the button under the pointer and whether it is held down.
pub fn draw(frame: &mut FrameBuffer, buttons: &[PictureButton], pointer: Option<(u8, bool)>) {
    for button in buttons {
        let rect = button.rect;
        if let Some(images) = &button.images {
            let state = match pointer {
                Some((number, pressed)) if number == button.number => 1 + usize::from(pressed),
                _ => 0,
            };
            frame.draw_image_scaled(&images[state], rect.x, rect.y, rect.width, rect.height);
        } else {
            frame.fill_rect(rect.x, rect.y, rect.width, rect.height, [230, 230, 230, 255]);
            frame.fill_rect(
                rect.x + 2,
                rect.y + 2,
                rect.width - 4,
                rect.height - 4,
                [40, 40, 40, 255],
            );
            let scale = (rect.height / 20).max(1);
            draw_text(
                frame,
                &(button.number + 1).to_string(),
                rect.x + (rect.width - 5 * scale) / 2,
                rect.y + (rect.height - 7 * scale) / 2,
                [255, 255, 255, 255],
                scale,
                0,
            );
        }
    }
}
