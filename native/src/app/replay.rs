//! Scene replay: the start and end transitions, the wipes between the title
//! and the galleries, leaving early, what is unavailable meanwhile, and a
//! script that ends the wrong way.

use super::messages::AfterMessage;
use super::*;

/// Updates per cross-fade to or from black.
pub const REPLAY_FADE_FRAMES: i32 = 16;
/// Updates of the wipe that uncovers the gallery.
pub const REPLAY_WIPE_FRAMES: i32 = 13;
/// Band width of that wipe on a 1280 pixel wide screen.
pub const REPLAY_WIPE_BAND_WIDTH: i32 = 64;

const BLACK: [u8; 4] = [0, 0, 0, 255];

fn wipe_band(width: i32) -> i32 {
    (REPLAY_WIPE_BAND_WIDTH * width / 1280).max(1)
}

/// `elapsed` updates into a closing wipe: vertical bands, each covered from
/// its left edge at the same time.
pub(super) fn draw_closing_wipe(frame: &mut FrameBuffer, elapsed: i32) {
    let frames = REPLAY_WIPE_FRAMES;
    let band = wipe_band(frame.width);
    let covered = (band * elapsed.clamp(0, frames) + frames - 1) / frames;
    if covered > 0 {
        for left in (0..frame.width).step_by(band as usize) {
            frame.fill_rect(left, 0, covered, frame.height, BLACK);
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplayStage {
    /// The gallery fades to black before the scene starts.
    LeaveGallery,
    /// The scene appears from black.
    EnterScene,
    /// The last picture fades to black; all sounds go on.
    LeaveScene,
    /// The wipe that uncovers the gallery.
    RevealGallery,
    /// The title or a gallery closes to black before another takes its place.
    CloseScreen,
    /// The title or gallery that took its place is uncovered.
    OpenScreen,
}

impl ReplayStage {
    fn frames(self) -> i32 {
        match self {
            Self::RevealGallery | Self::OpenScreen => REPLAY_WIPE_FRAMES,
            // One more than the wipe, so that the fully black frame is shown.
            Self::CloseScreen => REPLAY_WIPE_FRAMES + 1,
            _ => REPLAY_FADE_FRAMES,
        }
    }
}

/// A gallery item chosen for replay, waiting for the gallery to fade out.
pub(super) struct PendingReplay {
    pub(super) slot: usize,
    pub(super) target: crate::gallery::SceneReplayTarget,
    pub(super) cell: crate::gallery::GalleryCellData,
}

pub(super) struct ReplayTransition {
    stage: ReplayStage,
    elapsed: i32,
    pending: Option<PendingReplay>,
    /// The screen to show once this one has closed.
    change: Option<ScreenChange>,
    /// The picture being faded out when the scene ends.
    from: Option<FrameBuffer>,
}

impl ReplayTransition {
    fn new(stage: ReplayStage) -> Self {
        Self {
            stage,
            elapsed: 0,
            pending: None,
            change: None,
            from: None,
        }
    }
}

impl InteractiveApp {
    /// Whether a scene replay is running (script variable 5 is set).
    pub fn scene_replay_running(&self) -> bool {
        !self.title_menu_active
            && !self.gallery_active
            && self.runtime.vm.vars.values.get(5).is_some_and(|flag| *flag != 0)
    }

    pub fn replay_stage(&self) -> Option<ReplayStage> {
        self.replay_transition.as_ref().map(|t| t.stage)
    }

    /// Script file named by the box for a replay that cannot end, while it
    /// is shown.
    pub fn replay_script_error(&self) -> Option<&str> {
        self.message_box
            .as_ref()
            .filter(|open| open.id == MessageId::ReplayEnd)
            .and_then(|open| open.file.as_deref())
    }

    /// Input is not passed on during a transition.
    pub(super) fn replay_transition_blocks_input(&self) -> bool {
        self.replay_transition.is_some()
    }

    pub(super) fn begin_replay_launch(&mut self, pending: PendingReplay) {
        self.gallery_view.hover = None;
        self.gallery_view.pressed = None;
        self.picture_pressed = None;
        let mut transition = ReplayTransition::new(ReplayStage::LeaveGallery);
        transition.pending = Some(pending);
        self.replay_transition = Some(transition);
    }

    pub(super) fn begin_replay_scene_fade_in(&mut self) {
        self.replay_transition = Some(ReplayTransition::new(ReplayStage::EnterScene));
    }

    pub(super) fn begin_screen_close(&mut self, change: ScreenChange) {
        let mut transition = ReplayTransition::new(ReplayStage::CloseScreen);
        transition.change = Some(change);
        self.replay_transition = Some(transition);
    }

    /// Advance the transition by one update. Returns the tick's result while
    /// the script must not run.
    pub(super) fn tick_replay_transition(&mut self) -> Option<bool> {
        let ctrl_held = self.input.held(6);
        let transition = self.replay_transition.as_mut()?;
        let stage = transition.stage;
        transition.elapsed += 1;
        // Holding the fast-forward key completes the transition at once.
        if ctrl_held {
            transition.elapsed = stage.frames();
        }
        if transition.elapsed < stage.frames() {
            // The scene already runs while it appears.
            return (stage != ReplayStage::EnterScene).then_some(true);
        }
        let (pending, change) = self
            .replay_transition
            .take()
            .map_or((None, None), |transition| {
                (transition.pending, transition.change)
            });
        match stage {
            ReplayStage::LeaveGallery => {
                if let Some(pending) = pending {
                    self.launch_gallery_scene_replay(pending);
                }
                Some(true)
            }
            ReplayStage::EnterScene => None,
            ReplayStage::LeaveScene => {
                self.finish_scene_replay();
                Some(true)
            }
            ReplayStage::CloseScreen => {
                if let Some(change) = change {
                    self.perform_screen_change(change);
                    self.replay_transition =
                        Some(ReplayTransition::new(ReplayStage::OpenScreen));
                }
                Some(true)
            }
            ReplayStage::RevealGallery | ReplayStage::OpenScreen => Some(true),
        }
    }

    /// Stop button or menu item: end the replay as 0x16 would.
    pub fn stop_scene_replay(&mut self) -> bool {
        if !self.scene_replay_running() || self.replay_transition.is_some() {
            return false;
        }
        self.log("scene replay stopped by the player");
        self.begin_scene_replay_end();
        true
    }

    /// The scene is over: fade out what is on screen, sounds still playing.
    pub(super) fn begin_scene_replay_end(&mut self) {
        // Menus over the scene are not part of the picture that fades.
        let covered = self.system_active;
        let mut from = if covered {
            self.uncovered_frame().cloned()
        } else {
            self.last_frame.clone()
        };
        if self.system_active {
            self.close_system_menu();
        }
        self.pause_active = false;
        self.close_transparency_popup();
        self.title_return_confirm_active = false;
        self.abort_selection_for_reset();
        if from.is_none() {
            from = self.render_frame().ok().map(|(frame, _)| frame);
        }
        self.switch_auto_and_skip_off();
        self.waiting_text = false;
        self.menu_waiting = false;
        self.picture_pressed = None;
        self.runtime.ended = false;
        let mut transition = ReplayTransition::new(ReplayStage::LeaveScene);
        transition.from = from;
        self.replay_transition = Some(transition);
    }

    fn finish_scene_replay(&mut self) {
        let marker = self.gallery_replay_return.take().unwrap_or_else(|| {
            // A replay started from the command line has no gallery to restore.
            GalleryReplayReturn {
                view: GalleryView::new(GalleryKind::Scene),
                from_title: true,
                label_name: String::new(),
            }
        });
        self.ensure_gallery_screen();
        if !self.gallery_has_groups(GalleryKind::Scene) {
            self.leave_replay_to_title();
            return;
        }
        self.return_to_gallery_after_replay(marker);
        self.replay_transition = Some(ReplayTransition::new(ReplayStage::RevealGallery));
    }

    /// The script ran to its end without reaching 0x16: the box names the
    /// script, then the title follows.
    pub(super) fn end_replay_at_script_end(&mut self, error: String) {
        let script = self.runtime.vm.script_name.clone().unwrap_or_default();
        self.log(format!(
            "scene replay could not end script {script:?}: {error}"
        ));
        self.runtime.vm.add_diagnostic(
            "app.scene_replay_script_end",
            format!("scene replay: script {script:?} ended without instruction 0x16: {error}"),
            "warning",
            Map::new(),
        );
        self.switch_auto_and_skip_off();
        self.waiting_text = false;
        self.runtime.ended = false;
        let mut details = self.script_details();
        details.insert("reason".into(), json!(error));
        self.show_message_naming(
            MessageId::ReplayEnd,
            MessageId::ReplayEnd.with_file(&script),
            AfterMessage::Title,
            Some(script),
            details,
        );
    }

    pub(super) fn leave_replay_to_title(&mut self) {
        self.gallery_replay_return = None;
        self.gallery_replay_flag = 0;
        self.clear_running_scene();
        self.clear_replay_state();
        self.runtime.ended = false;
        self.open_title_menu();
        self.title_menu_selected = 0;
        self.title_menu_message = None;
    }

    /// Nothing a replay set is carried into what follows.
    pub(super) fn clear_replay_state(&mut self) {
        self.runtime.vm.clear_after_scene_replay();
        self.runtime.vm.load_replay_state = false;
        self.switch_auto_and_skip_off();
    }

    pub(super) fn switch_auto_and_skip_off(&mut self) {
        self.auto_mode = false;
        self.skip_mode = false;
        self.runtime.set_auto_mode_flag(false);
        self.runtime.set_skip_mode_flag(false);
        self.runtime.update_fast_forwarding(false);
        self.auto_wait_counter = -1;
    }

    /// Black over the frame for the transition's current step.
    pub(super) fn draw_replay_transition(&self, frame: &mut FrameBuffer) {
        let Some(transition) = self.replay_transition.as_ref() else {
            return;
        };
        let frames = transition.stage.frames();
        let elapsed = transition.elapsed.clamp(0, frames);
        let (width, height) = (frame.width, frame.height);
        match transition.stage {
            ReplayStage::LeaveGallery | ReplayStage::LeaveScene => {
                let alpha = (elapsed * 255 / frames) as u8;
                frame.fill_rect(0, 0, width, height, [0, 0, 0, alpha]);
            }
            ReplayStage::EnterScene => {
                let alpha = ((frames - elapsed) * 255 / frames) as u8;
                frame.fill_rect(0, 0, width, height, [0, 0, 0, alpha]);
            }
            ReplayStage::CloseScreen => draw_closing_wipe(frame, elapsed),
            ReplayStage::RevealGallery | ReplayStage::OpenScreen => {
                let band = wipe_band(width);
                let shown = (band * elapsed + frames - 1) / frames;
                if shown < band {
                    for left in (0..width).step_by(band as usize) {
                        frame.fill_rect(left + shown, 0, band - shown, height, BLACK);
                    }
                }
            }
        }
    }

    /// While the scene fades out, the frame comes from what was on screen.
    pub(super) fn replay_fade_out_frame(&self) -> Option<FrameBuffer> {
        let transition = self.replay_transition.as_ref()?;
        let from = transition.from.as_ref()?;
        let mut frame = from.clone();
        self.draw_replay_transition(&mut frame);
        Some(frame)
    }
}
