//! Read state for command rows, choices and displayed messages.
//!
//! It belongs to command rows. `read_signatures` holds `row|N`, or the form
//! `N|speaker|text` that configurations and saves already contain; choice rows
//! are `choice|N`. Displayed message entries, which only `unread.ini` records,
//! are kept apart in `read_messages`.

use super::*;

use crate::persistence::{UnreadFlags, UnreadLayout};
use crate::unread;

impl InteractiveApp {
    fn row_is_read(&self, row: i32) -> bool {
        let prefix = format!("{row}|");
        self.read_signatures.contains(&format!("row|{row}"))
            || self
                .read_signatures
                .range(prefix.clone()..)
                .next()
                .is_some_and(|key| key.starts_with(&prefix))
    }

    pub(super) fn read_rows(&self) -> BTreeSet<u32> {
        self.read_signatures
            .iter()
            .filter_map(|key| {
                let (head, tail) = key.split_once('|')?;
                if head == "row" { tail } else { head }.parse().ok()
            })
            .collect()
    }

    fn read_choice_rows(&self) -> impl Iterator<Item = usize> + '_ {
        self.read_signatures
            .iter()
            .filter_map(|key| key.strip_prefix("choice|")?.parse().ok())
    }

    /// Union command IDs, in their order, into the running read state.
    pub(super) fn add_read_ids(&mut self, ids: impl IntoIterator<Item = u32>) {
        let mut listed: BTreeSet<u32> = self.read_command_ids_order.iter().copied().collect();
        let known = self.read_rows();
        for id in ids {
            if !known.contains(&id) {
                self.config_dirty |= self.read_signatures.insert(format!("row|{id}"));
            }
            if listed.insert(id) {
                self.read_command_ids_order.push(id);
            }
        }
    }

    /// A line is presented: decide once whether it was read before, which
    /// holds until it is left, then mark it.
    pub(super) fn present_line_read_state(&mut self) {
        let row = self.runtime.vm.current_command.unwrap_or(-1);
        self.line_already_read = self.row_is_read(row);
        self.update_current_line_read_status();
        if !self.waiting_text {
            return;
        }
        let key = self
            .current_text_signature
            .clone()
            .unwrap_or_else(|| format!("row|{row}"));
        let mut added = self.read_signatures.insert(key);
        if let Some(key) = self.current_two_version_row_key() {
            added |= self.read_signatures.insert(key);
        }
        let message = self
            .runtime
            .vm
            .current_text
            .as_ref()
            .and_then(|text| text.pointer("/messages/0/index"))
            .and_then(Value::as_u64);
        if let Some(message) = message {
            added |= self.read_messages.insert(message as usize);
        }
        if let Ok(id) = u32::try_from(row) {
            self.add_read_ids([id]);
        }
        if added {
            self.config_dirty = true;
            self.log("text marked read");
        }
    }

    pub(super) fn update_current_line_read_status(&mut self) {
        let already_read = self.current_text_signature.is_some() && self.line_already_read;
        self.runtime.text_already_read = already_read;
        self.runtime.vm.current_line_read = already_read;
    }

    /// Choices are kept with the other read state, so they are persisted.
    pub(super) fn remember_read_choices(&mut self) {
        for index in &self.runtime.vm.scene.read_choices {
            if self.read_signatures.insert(format!("choice|{index}")) {
                self.config_dirty = true;
            }
        }
    }

    pub(super) fn load_read_choices(&mut self) {
        let stored: Vec<i64> = self.read_choice_rows().map(|i| i as i64).collect();
        self.runtime.vm.scene.read_choices.extend(stored);
    }

    fn unread_ini_path(&self) -> std::path::PathBuf {
        self.save_store
            .save_dir
            .join(crate::persistence::LEGACY_UNREAD_FILENAME)
    }

    /// The message file's table sizes and how many sections the title writes.
    fn unread_shape(&self) -> ([usize; 3], usize) {
        let game = self.runtime.game();
        let counts = [
            game.messages.commands.len(),
            game.messages.choices.len(),
            game.messages.messages.len(),
        ];
        (counts, if game.params.version >= (5, 8) { 3 } else { 2 })
    }

    fn unread_diagnostic(&mut self, code: &str, message: String) {
        self.log(format!("warning: {message}"));
        self.runtime
            .vm
            .add_diagnostic(code, message, "warning", Map::new());
    }

    /// Union the flags of `unread.ini` into the running read state.
    pub(super) fn seed_read_state_from_unread_ini(&mut self) {
        // Rows known from the configuration come first in the saved order.
        let known = self.read_rows();
        self.add_read_ids(known);
        let data = match unread::read(&self.unread_ini_path()) {
            Ok(Some(data)) => data,
            Ok(None) => return,
            Err(exc) => {
                let message = format!("Save/unread.ini could not be read: {exc}");
                self.unread_diagnostic("app.unread_ini_invalid", message);
                return;
            }
        };
        let (counts, sections) = self.unread_shape();
        let file = unread::parse(&data, counts, sections);
        if let Some(damage) = &file.damage {
            let message = format!("Save/unread.ini is damaged ({damage}); using what is readable");
            self.unread_diagnostic("app.unread_ini_invalid", message);
        }
        let set = |index: usize| -> Vec<usize> {
            file.sections
                .get(index)
                .map(|flags| {
                    (0..flags.len().min(counts[index]))
                        .filter(|at| flags[*at] != 0)
                        .collect()
                })
                .unwrap_or_default()
        };
        // The text of the rows as well, the form configurations have held.
        let flags = UnreadFlags {
            command_read: file.sections.first().cloned().unwrap_or_default(),
            choice_read: Vec::new(),
            message_read: Vec::new(),
            layout: UnreadLayout::New3Section,
            old_section_mapping_unknown: false,
        };
        let before = self.read_signatures.len();
        let texts = crate::persistence::unread_read_signatures_with_names(
            &self.runtime.vm.game,
            &flags,
            &self.player_profile.given_name,
            &self.player_profile.family_name,
        );
        self.read_signatures.extend(texts);
        self.config_dirty |= self.read_signatures.len() != before;
        self.add_read_ids(set(0).into_iter().map(|row| row as u32));
        for at in set(1) {
            self.config_dirty |= self.read_signatures.insert(format!("choice|{at}"));
        }
        self.read_messages.extend(set(2));
        self.runtime.vm.add_diagnostic(
            "app.unread_ini_seeded",
            format!(
                "unread.ini read: {} command, {} choice and {} message flag(s) set",
                set(0).len(),
                set(1).len(),
                set(2).len()
            ),
            "info",
            Map::new(),
        );
    }

    /// Bring `unread.ini` up to date; called on every save and on exit. Like
    /// the other original-format files it is only written while
    /// `original_save_export` is on. Failure is reported, nothing else.
    pub(super) fn write_unread_ini(&mut self) {
        if !self.save_store.original_save_export {
            return;
        }
        self.remember_read_choices();
        let (counts, sections) = self.unread_shape();
        let flags = |count: usize, set: &mut dyn Iterator<Item = usize>| {
            let mut flags = vec![0u8; count];
            for at in set {
                if let Some(flag) = flags.get_mut(at) {
                    *flag = 1;
                }
            }
            flags
        };
        let own = [
            flags(counts[0], &mut self.read_rows().into_iter().map(|row| row as usize)),
            flags(counts[1], &mut self.read_choice_rows()),
            flags(counts[2], &mut self.read_messages.iter().copied()),
        ];
        match unread::merge_into(&self.unread_ini_path(), &own, sections) {
            Ok(None) => {}
            Ok(Some((copy, damage))) => {
                let message = format!(
                    "Save/unread.ini was damaged ({damage}); replaced it and kept the old one as {}",
                    copy.display()
                );
                self.unread_diagnostic("app.unread_ini_replaced", message);
            }
            Err(exc) => {
                let message = format!("Save/unread.ini could not be written: {exc}");
                self.unread_diagnostic("app.unread_ini_write_failed", message);
            }
        }
    }
}
