//! Progressive text reveal, automatic advance delay and skip timing.

use super::*;

impl InteractiveApp {
    fn current_body_glyphs(&self) -> usize {
        self.runtime
            .vm
            .current_text
            .as_ref()
            .and_then(|text| text.get("text"))
            .and_then(Value::as_str)
            .map(crate::render::body_glyph_count)
            .unwrap_or(0)
    }

    /// Present a new line: nothing is revealed and no countdown exists yet.
    /// While fast-forwarding, and for a line without glyphs, the reveal is
    /// complete at once.
    pub(super) fn start_text_line(&mut self) {
        let glyphs = self.current_body_glyphs();
        self.reveal_glyphs = (glyphs > 0).then_some(0);
        self.reveal_idle = 0;
        self.auto_wait_counter = -1;
        self.skip_wait_counter = self.skip_delay_frames;
        self.present_line_read_state();
        let fast_forwarding = self.runtime.is_fast_forwarding(self.input.held(6));
        self.runtime.update_fast_forwarding(fast_forwarding);
        if fast_forwarding || glyphs == 0 {
            self.complete_reveal();
        }
    }

    /// Whether the displayed line still has glyphs to appear.
    pub fn text_revealing(&self) -> bool {
        self.waiting_text && self.selection_screen.is_none() && self.reveal_glyphs.is_some()
    }

    /// Show the whole line now; the auto countdown starts here.
    pub(super) fn complete_reveal(&mut self) {
        self.reveal_glyphs = None;
        self.arm_auto_wait();
    }

    /// One update of the reveal. The speed setting is read every time, so a
    /// change applies from the next update.
    pub(super) fn step_reveal(&mut self) {
        let Some(shown) = self.reveal_glyphs else {
            return;
        };
        let (count, idle_updates) = match self.text_speed {
            1 => (2, 0),
            2 => (1, 0),
            3 => (1, 2),
            4 => (1, 4),
            _ => (usize::MAX, 0),
        };
        if shown > 0 && self.reveal_idle < idle_updates {
            self.reveal_idle += 1;
            return;
        }
        self.reveal_idle = 0;
        let shown = shown.saturating_add(count);
        if shown >= self.current_body_glyphs() {
            self.complete_reveal();
        } else {
            self.reveal_glyphs = Some(shown);
        }
    }

    /// Start the countdown of the current line if auto mode is on and it has
    /// none yet. A countdown, once started, is kept until the next line.
    pub(super) fn arm_auto_wait(&mut self) {
        if self.auto_wait_counter >= 0 || !self.runtime.auto_mode_flag() {
            return;
        }
        self.auto_wait_counter = if self.auto_delay_frames >= 0 {
            self.auto_delay_frames
        } else {
            let wait = match self.auto_wait {
                0..=4 => self.auto_wait,
                _ => crate::persistence::ENV_DEFAULT_AUTO_WAIT,
            };
            i32::try_from(self.current_body_glyphs().max(30))
                .unwrap_or(i32::MAX)
                .saturating_mul(wait)
        };
    }

    /// The player's advance input: it first completes a line that is still
    /// appearing, and only the next one leaves the line.
    pub fn advance_input(&mut self) {
        if self.text_revealing() {
            if self.message_window_erased {
                self.message_window_erased = false;
                self.runtime.restore_message_window();
            }
            self.complete_reveal();
        } else {
            self.advance_text();
        }
    }

    /// The screen with the whole line, for pictures such as save thumbnails;
    /// `None` when the last drawn screen already shows all of it.
    pub(super) fn whole_line_frame(&mut self) -> Option<FrameBuffer> {
        if !self.text_revealing() {
            return None;
        }
        let overlay = self.options.overlay;
        let (mut frame, _) = self
            .runtime
            .render_frame_with_renderer(overlay, None, self.text_renderer.as_mut())
            .ok()?;
        if self.command_strip_visible() {
            let hits = self.current_command_strip_regions();
            self.draw_command_strip_overlay(&mut frame, &hits);
        }
        Some(frame)
    }
}
