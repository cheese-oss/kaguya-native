//! Every sentence the program itself says to the player. `{n}` is a number and
//! `{file}` is a file name without folders. Details belong in the log, never in
//! these texts.

macro_rules! messages {
    ($($variant:ident => $id:literal, $text:expr;)*) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum MessageId {
            $($variant,)*
        }

        impl MessageId {
            pub const ALL: &'static [MessageId] = &[$(Self::$variant,)*];

            /// Name used in the log.
            pub fn id(self) -> &'static str {
                match self {
                    $(Self::$variant => $id,)*
                }
            }

            /// The text as shown; empty for problems that are only logged.
            pub fn text(self) -> &'static str {
                match self {
                    $(Self::$variant => $text,)*
                }
            }
        }
    };
}

const STORY_SCRIPT: &str = "This part of the story could not be played. You will return to the title screen. You can load an earlier save.";

messages! {
    StoryScript => "story-script", STORY_SCRIPT;
    ReplayScript => "replay-script", "This scene could not be played to the end. You will return to the title screen.";
    ReplayStart => "replay-start", "This scene could not be opened. Please choose another one.";
    StoryEnd => "story-end", "The story could not be ended correctly. You will return to the title screen.\nScript: {file}";
    ReplayEnd => "replay-end", "The script of this scene could not be ended correctly. You will return to the title screen.\nScript: {file}";
    SelectionUnshown => "selection-unshown", "The selection screen cannot be shown. Load a save or return to the title screen.";
    NewGame => "new-game", "A new game could not be started. Please check that the game files are complete.";
    Text => "text", STORY_SCRIPT;
    Silent => "silent", "";
    QuickNone => "quick-none", "There is no quick save yet.";
    QuickLoad => "quick-load", "The quick save could not be loaded. Nothing has changed.";
    Load => "load", "This save could not be loaded. Please choose another one.";
    Save => "save", "The game could not be saved. Check for free disk space, then try again or choose another slot.";
    QuickSave => "quick-save", "The quick save could not be written. Check for free disk space, then try again.";
    Delete => "delete", "This save could not be deleted. Please try again.";
    NameFirst => "name-first", "Please enter a first name.";
    NameFamily => "name-family", "Please enter a family name.";
    Startup => "startup", "The game could not start. Please check the installation. Details are in the log file.";
    SystemData => "system-data", "Your settings could not be read. Default settings are used for now; the old file has been kept.";
    Display => "display", "The display stopped working and the game has to close.";
    Fullscreen => "fullscreen", "Full screen is not available. The game stays in a window.";
    General => "general", "Something went wrong. You will return to the title screen. Details are in the log file.";
    // Status lines of the save and load screens, galleries and settings.
    Saved => "saved", "Saved to slot {n}.";
    QuickSaved => "quick-saved", "Quick save done.";
    Deleted => "deleted", "Slot {n} was deleted.";
    DeletedAll => "deleted-all", "Saved data deleted: {n}.";
    DeletedAllKept => "deleted-all-kept", "Saved data deleted: {n}. Saves made by the original game were kept.";
    SlotEmpty => "slot-empty", "Slot {n} is empty.";
    AutoSlot => "auto-slot", "Auto-save slots are filled by the game. Please choose another kind of slot.";
    OriginalKept => "original-kept", "This save was made by the original game and has been kept.";
    OverwriteOriginal => "overwrite-original", "The original game's save in this slot will be replaced too.";
    DeleteOriginals => "delete-originals", "Saves made by the original game will be deleted too.";
    SettingsSaved => "settings-saved", "Settings saved.";
    SettingsNotSaved => "settings-not-saved", "Your settings could not be saved. Check for free disk space.";
    GalleryUnavailable => "gallery-unavailable", "This gallery is not available for this game.";
    ScreenUnavailable => "screen-unavailable", "This screen is not available yet. Press Enter or click to continue.";
    NoMorePages => "no-more-pages", "No more pages can be added.";
}

impl MessageId {
    pub fn with_number(self, n: impl std::fmt::Display) -> String {
        self.text().replace("{n}", &n.to_string())
    }

    /// The text naming a file, without any folder.
    pub fn with_file(self, file: &str) -> String {
        let name = file.rsplit(['/', '\\']).next().unwrap_or(file);
        self.text().replace("{file}", name)
    }
}
