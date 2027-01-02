//! The mouse wheel: whole steps, each acting once on the screen it was made on.

use super::*;

/// One wheel step, in the units the events are counted in.
const STEP: i32 = 120;
/// Most steps one event acts on.
const MOST_STEPS: i32 = 64;

/// What tells one screen from another for the wheel.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(super) struct WheelScreen {
    open: [bool; 13],
    system_page: Option<SystemPage>,
    gallery: Option<GalleryKind>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Wheel {
    /// The part of a step a smooth wheel has moved so far.
    part: i32,
    screen: WheelScreen,
    /// The step being acted on: 1 is up, -1 is down.
    pub(super) step: i32,
    /// A gallery has taken its step for this frame.
    pub(super) gallery_stepped: bool,
}

impl InteractiveApp {
    fn wheel_screen(&self) -> WheelScreen {
        WheelScreen {
            open: [
                self.title_menu_active,
                self.gallery_active,
                self.gallery_active && self.gallery_view.detail.is_some(),
                self.music_mode_active,
                self.controller_screen_active,
                self.system_active,
                self.system_active && self.save_load_popup.is_some(),
                self.pause_active,
                self.selection_screen.is_some(),
                self.map_screen.is_some(),
                self.runtime.vm.current_menu.is_some(),
                self.message_box.is_some(),
                self.replay_transition_blocks_input(),
            ],
            system_page: self.system_active.then_some(self.system_page),
            gallery: self.gallery_active.then_some(self.gallery_view.kind),
        }
    }

    /// Part of a step moved on one screen does not count on another.
    pub(super) fn forget_wheel_on_screen_change(&mut self) {
        let screen = self.wheel_screen();
        if screen != self.wheel.screen {
            self.wheel.screen = screen;
            self.wheel.part = 0;
        }
    }

    /// Add one event's movement, in steps, and return the whole steps it
    /// completes: positive is up.
    pub(super) fn take_wheel_steps(&mut self, moved: f32) -> i32 {
        self.forget_wheel_on_screen_change();
        let moved = (moved * STEP as f32).round() as i32;
        // Turning back starts a new step.
        if moved.signum() * self.wheel.part.signum() < 0 {
            self.wheel.part = 0;
        }
        let total = self.wheel.part.saturating_add(moved);
        self.wheel.part = total % STEP;
        (total / STEP).clamp(-MOST_STEPS, MOST_STEPS)
    }
}
