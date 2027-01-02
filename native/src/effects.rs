//! Effect settings, the 60 Hz time base, effect speed steps and cyclic layer
//! motion.

/// Every wait, transition, animation and motion is counted in 60 Hz frames.
pub const FRAMES_PER_SECOND: f64 = 60.0;

/// Default "animation and effect speed" setting (2).
pub const DEFAULT_EFFECT_SPEED: i32 = 2;

/// Progress units per frame for a stored speed (0..3); never zero.
pub fn step_for_speed(speed: i32) -> i32 {
    match speed {
        1 => 8,
        2 => 16,
        3 => 32,
        _ => 4,
    }
}

/// Player options that control timing and effects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EffectSettings {
    /// Stored speed, 0 to 3; other values behave as the slowest step.
    pub speed: i32,
    /// Off: animations stay on their first frame.
    pub animations: bool,
    /// Off: animations inside the choice menu stay on their first frame. The
    /// choice menu currently draws no animated art, so nothing reads this.
    pub choice_animations: bool,
    /// Off: transitions, shakes and flashes show their end state at once.
    pub screen_effects: bool,
    /// Automatic save when a choice menu is displayed.
    pub auto_save_choices: bool,
}

impl Default for EffectSettings {
    fn default() -> Self {
        Self {
            speed: DEFAULT_EFFECT_SPEED,
            animations: true,
            choice_animations: true,
            screen_effects: true,
            auto_save_choices: true,
        }
    }
}

const MOTION_OFFSET: i32 = 10;

/// Cyclic toss (value 0) or roll (value 1) of the scene layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CyclicMotion {
    value: i32,
    /// Frames since the motion was created; frame 0 is not yet displayed.
    frame: u32,
}

impl Default for CyclicMotion {
    fn default() -> Self {
        Self {
            value: -1,
            frame: 0,
        }
    }
}

impl CyclicMotion {
    pub fn value(&self) -> i32 {
        self.value
    }

    /// Apply a script operand. Repeating the stored value does not restart.
    pub fn set(&mut self, value: i32) {
        if value != self.value {
            self.value = value;
            self.frame = 0;
        }
    }

    /// Count one frame.
    pub fn advance(&mut self) {
        // The pattern repeats every 4 frames.
        self.frame = (self.frame + 1) % 4;
    }

    /// Offset of the scene layers: the positive offset for the first 2 frames,
    /// then the negative one.
    pub fn offset(&self) -> (i32, i32) {
        let signed = if self.frame < 2 {
            MOTION_OFFSET
        } else {
            -MOTION_OFFSET
        };
        match self.value {
            0 => (0, signed),
            1 => (signed, 0),
            _ => (0, 0),
        }
    }
}
