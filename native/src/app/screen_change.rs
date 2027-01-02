//! Changes between the title screen and the galleries: the old screen closes
//! to black and the new one opens from it.

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ScreenChange {
    /// The picture or scene gallery, from the title.
    Gallery(GalleryKind),
    /// The music gallery, from the title, with one of its controls focused.
    Music(Option<usize>),
    /// A gallery's own switch to another gallery or to the title.
    Switch(GallerySwitchTarget),
    /// A gallery left by Esc, a right press or the window menu.
    Close(&'static str),
}

impl InteractiveApp {
    /// Whether the screen shown is the title or a gallery that belongs to it.
    fn on_title_side(&self) -> bool {
        if self.system_active || self.likability_active {
            return false;
        }
        if self.music_gallery_active {
            return self.music_from_title;
        }
        if self.gallery_active {
            return self.gallery_from_title;
        }
        self.title_menu_active
    }

    /// Whether `change` leads to a screen that is there to be shown.
    fn screen_available(&mut self, change: ScreenChange) -> bool {
        let kind = match change {
            ScreenChange::Gallery(kind) => kind,
            ScreenChange::Switch(GallerySwitchTarget::Cg) => GalleryKind::Cg,
            ScreenChange::Switch(GallerySwitchTarget::Scene) => GalleryKind::Scene,
            ScreenChange::Music(_) | ScreenChange::Switch(GallerySwitchTarget::Music) => {
                self.ensure_music_screen();
                return self.music_screen.is_some();
            }
            ScreenChange::Switch(GallerySwitchTarget::Title) | ScreenChange::Close(_) => {
                return true;
            }
        };
        self.ensure_gallery_screen();
        self.gallery_has_groups(kind)
    }

    /// Change screens with the two wipes. Over a story there are none, and a
    /// screen that is not there is reported at once. Returns whether the
    /// change will happen.
    pub(super) fn change_screen(&mut self, change: ScreenChange) -> bool {
        if !self.on_title_side() || !self.screen_available(change) {
            return self.perform_screen_change(change);
        }
        self.gallery_view.hover = None;
        self.gallery_view.pressed = None;
        self.music_view.pressed = None;
        self.picture_pressed = None;
        if let Some(screen) = self.title_screen.as_mut() {
            screen.clear_pressed();
        }
        self.begin_screen_close(change);
        true
    }

    /// Switch screens now; the screen that appears starts its own music.
    pub(super) fn perform_screen_change(&mut self, change: ScreenChange) -> bool {
        match change {
            ScreenChange::Gallery(kind) => {
                return self.open_gallery_mode(kind, self.title_menu_active);
            }
            ScreenChange::Music(focus) => return self.open_music_gallery_with_focus(focus),
            ScreenChange::Switch(target) => {
                if self.gallery_active {
                    self.switch_gallery_mode(target);
                } else {
                    self.switch_music_gallery_target(target);
                }
            }
            ScreenChange::Close(reason) => {
                if self.gallery_active {
                    self.close_gallery_mode(reason);
                } else {
                    self.close_music_gallery(reason);
                }
            }
        }
        true
    }
}
