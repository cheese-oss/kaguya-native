//! The gauge popup of program 23 in the interactive player.

use super::*;
use crate::page_screen::{PageScreenData, Phase, Pictures, Popup, find_sound};
use crate::screen_assets::AssetRef;

/// Sound slot of the popup, apart from the slots scripts use, so that it
/// replaces none of the scene's sounds.
const SOUND_SLOT: i32 = 23;

pub struct PagePopup {
    pub popup: Popup,
    pictures: Pictures,
    sound: Option<String>,
}

impl PagePopup {
    pub(super) fn draw(&self, frame: &mut FrameBuffer) {
        self.pictures.draw(frame, &self.popup);
    }
}

impl InteractiveApp {
    /// The popup's values and timing while it is open.
    pub fn page_popup_state(&self) -> Option<&Popup> {
        self.page_popup.as_ref().map(|open| &open.popup)
    }

    /// Open the popup for the call the script just made. Without data or a
    /// usable row nothing changes and the script goes on.
    pub(super) fn try_open_page_popup(&mut self) -> bool {
        let data = self.ui_pack.as_ref().map(|pack| &pack.page_screen);
        let section = match data {
            Some(PageScreenData::Usable(section)) => section.clone(),
            Some(PageScreenData::Invalid) => {
                self.log_diagnostic(
                    "page_screen.data_invalid",
                    "program 23: page_screen data is not usable; continuing without the popup"
                        .into(),
                    "warning",
                );
                return false;
            }
            Some(PageScreenData::Missing) | None => {
                self.log_diagnostic(
                    "page_screen.data_missing",
                    "program 23: no page_screen data; continuing without the popup".into(),
                    "warning",
                );
                return false;
            }
        };
        let mut notes = Vec::new();
        let variables = &self.runtime.vm.vars.values;
        let popup = Popup::open(
            &section,
            &|index| variables.get(usize::try_from(index).ok()?).copied(),
            &mut notes,
        );
        let open = popup.map(|mut popup| {
            let pictures = Pictures::load(self.runtime.game(), &section, &mut popup, &mut notes);
            PagePopup {
                popup,
                pictures,
                sound: section.sound.clone(),
            }
        });
        for (code, message) in notes {
            self.log_diagnostic(code, message, "warning");
        }
        let Some(open) = open else {
            return false;
        };
        let rows = open.popup.rows.len();
        self.page_popup = Some(open);
        // Keys already down do nothing until they are pressed again.
        self.swallowed_keys.extend(self.keys_down.iter().copied());
        self.emit_json("page_screen_open", json!({ "rows": rows }));
        true
    }

    /// A key pressed while the popup is open. Only Enter and Ctrl act.
    pub(super) fn handle_page_popup_key(&mut self, key: u32, was_down: bool) {
        self.swallowed_keys.insert(key);
        let Some(open) = self.page_popup.as_mut() else {
            return;
        };
        // A Ctrl tap between two updates counts.
        if self.input.keyboard.ctrl_down() {
            open.popup.hurry();
        } else if key == SDLK_RETURN && !was_down {
            open.popup.press();
        }
    }

    pub(super) fn tick_page_popup(&mut self) {
        let hurried = self.input.held(6) || self.runtime.skip_mode_flag();
        let Some(open) = self.page_popup.as_mut() else {
            return;
        };
        if hurried {
            open.popup.hurry();
        }
        let sound = open.popup.tick().then(|| open.sound.clone()).flatten();
        let done = open.popup.phase == Phase::Done;
        if let Some(selector) = sound {
            self.play_page_popup_sound(&selector);
        }
        if done {
            self.finish_page_popup();
        }
    }

    /// Close the popup and write the increased values.
    pub(super) fn finish_page_popup(&mut self) {
        let Some(open) = self.page_popup.take() else {
            return;
        };
        for row in &open.popup.rows {
            let Some(value) = row.write else {
                continue;
            };
            let variable = i64::from(row.variable);
            if let Err(exc) = self.runtime.vm.vars.set(variable, i64::from(value)) {
                self.log_diagnostic("page_screen.write_failed", exc.to_string(), "warning");
            }
        }
        self.emit_json("page_screen_close", json!({}));
    }

    /// Play the heart-up effect once, at effect volume.
    fn play_page_popup_sound(&mut self, selector: &str) {
        let Some(AssetRef::Archive {
            archive_index,
            entry_index,
            entry_name,
        }) = find_sound(self.runtime.game(), selector)
        else {
            self.log_diagnostic(
                "page_screen.sound_missing",
                "program 23: the popup's sound is not in the effect archive".into(),
                "warning",
            );
            return;
        };
        if self.runtime.vm.se_suppressed() || self.runtime.vm.effects_fast_forward_suppressed() {
            return;
        }
        let Some(volume) = self
            .runtime
            .audio_settings
            .third_bank_evaluation(&entry_name, 70)
        else {
            return;
        };
        self.emit_json(
            "audio",
            json!({
                "command": "se",
                "action": "play",
                "bank": "third",
                "slot": SOUND_SLOT,
                "one_shot": true,
                "looped": false,
                "source": "page_screen",
                "resolved_name": entry_name,
                "archive_index": archive_index,
                "entry_index": entry_index,
                "volume": volume,
            }),
        );
        self.process_audio_events();
    }
}
