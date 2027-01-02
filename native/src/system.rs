//! System-screen and input state machines.
//!
//! Mouse click presets, held-repeat timings, release-driven page selection,
//! command strip actions, backlog lifecycle composition, and state machines
//! for the selection menu, map, page, title, gallery and save/load screens.
//! Title-specific art and data are placeholders with diagnostics.

use std::collections::BTreeSet;

use serde_json::{Map, Value, json};

/// Save/load list repeat delay at 60 Hz.
pub const SAVE_LOAD_REPEAT_DELAY_FRAMES: i32 = 30;
/// Held-repeat timings: 30-frame initial delay, 15-frame repeat interval for
/// backlog/list navigation.
pub const HELD_REPEAT_INITIAL_DELAY_FRAMES: i32 = 30;
pub const HELD_REPEAT_INTERVAL_FRAMES: i32 = 15;
/// List/scrollbar hold threshold.
pub const SCROLL_REPEAT_THRESHOLD_FRAMES: i32 = 15;
/// List/scrollbar repeat step.
pub const SCROLL_REPEAT_ITEM_STEP: i32 = 10;
/// Values written to the mouse click lock counter.
pub const MOUSE_LOCK_TRANSITION_WRITE: i32 = 5;
pub const MOUSE_LOCK_CLEAR_WRITE: i32 = 0;
pub const MOUSE_LOCK_UI_CLOSE_WRITE: i32 = 1;

/// Mouse button selectors of a click assignment.
pub const MOUSE_SELECTOR_DISABLED: u8 = 0;
pub const MOUSE_SELECTOR_RIGHT: u8 = 1;
pub const MOUSE_SELECTOR_LEFT: u8 = 2;
pub const MOUSE_SELECTOR_MIDDLE: u8 = 3;

/// Click presets 0..5 (default 1). Each row holds a marker (1 only for preset
/// 0), then erase, save, load, skip, auto.
pub const CLICK_PRESETS: [(u8, [u8; 6]); 6] = [
    (0, [1, 3, 0, 0, 0, 0]),
    (1, [0, 1, 0, 0, 0, 0]),
    (2, [0, 3, 0, 1, 0, 0]),
    (3, [0, 3, 1, 0, 0, 0]),
    (4, [0, 3, 0, 0, 1, 0]),
    (5, [0, 3, 0, 0, 0, 1]),
];

pub fn click_preset_row(preset: u8) -> Option<[u8; 6]> {
    CLICK_PRESETS
        .iter()
        .find(|(index, _)| *index == preset)
        .map(|(_, fields)| *fields)
}

/// True if any entry of any key-binding slot is currently held.
pub fn any_slot_held(slots: &[Vec<crate::input::BindingEntry>], current_index: usize) -> bool {
    slots.iter().any(|entries| {
        entries
            .iter()
            .any(|entry| entry.current(current_index) != 0)
    })
}

/// Direction for the release-driven three-wide page selector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageDirection {
    Up,
    Down,
    Left,
    Right,
}

impl PageDirection {
    pub fn delta(self) -> i32 {
        match self {
            Self::Up | Self::Left => -1,
            Self::Down | Self::Right => 1,
        }
    }
    pub fn slot(self) -> u8 {
        match self {
            Self::Up => 1,
            Self::Down => 2,
            Self::Left => 3,
            Self::Right => 4,
        }
    }
}

/// Three-slot page selector: arrow rising edges arm a direction;
/// the selected page updates only once that key is released, with a
/// three-wide wrap (`+1`/`-1` modulo 3).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreePageSelector {
    page: u8,
    armed: Option<PageDirection>,
    /// Optional page mode; -1 and -2 are special.
    pub page_mode: Option<i32>,
    /// Optional page limit (v5.8 normal save uses 50 pages). `None` gives the
    /// three-page wrap of older titles.
    pub page_limit: Option<u8>,
}

impl Default for ThreePageSelector {
    fn default() -> Self {
        Self::new()
    }
}

impl ThreePageSelector {
    pub fn new() -> Self {
        Self {
            page: 0,
            armed: None,
            page_mode: None,
            page_limit: None,
        }
    }

    pub fn page(&self) -> u8 {
        self.page
    }

    pub fn armed(&self) -> Option<PageDirection> {
        self.armed
    }

    pub fn set_page_limit(&mut self, limit: Option<usize>) {
        self.page_limit = limit.map(|limit| limit.max(1).min(u8::MAX as usize) as u8);
        if let Some(limit) = self.page_limit {
            if self.page >= limit {
                self.page = limit - 1;
            }
        }
    }

    pub fn set_page(&mut self, page: u8) {
        self.page = match self.page_limit {
            Some(limit) => page.min(limit.saturating_sub(1)),
            None => page % 3,
        };
    }

    /// Rising edge of an arrow key arms a page step. Returns true if this
    /// edge changed the armed direction.
    pub fn on_arrow_edge(&mut self, direction: PageDirection) -> bool {
        if self.armed == Some(direction) {
            return false;
        }
        self.armed = Some(direction);
        true
    }

    /// Held-key release completes the armed step. Returns the new page when a
    /// step occurred.
    pub fn on_arrow_release(&mut self, direction: PageDirection) -> Option<u8> {
        if self.armed != Some(direction) {
            return None;
        }
        self.armed = None;
        Some(self.step(direction.delta()))
    }

    /// Large arrow-key left/right transition wraps modulo 3.
    pub fn large_step(&mut self, delta: i32) -> u8 {
        self.armed = None;
        self.step(delta)
    }

    fn step(&mut self, delta: i32) -> u8 {
        let value = self.page as i32 + delta;
        self.page = match self.page_limit {
            Some(limit) => value.clamp(0, limit.saturating_sub(1) as i32) as u8,
            None => value.rem_euclid(3) as u8,
        };
        self.page
    }
}

/// Frame-countdown held-repeat state for save/load list navigation.
/// The initial edge acts immediately and reloads the 30-frame delay.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldRepeat {
    pub slot: u8,
    pub delay: i32,
    pub repeat_interval: i32,
    pub remaining: i32,
    pub active: bool,
}

impl HeldRepeat {
    pub fn new(slot: u8, delay: i32) -> Self {
        Self::with_intervals(slot, delay, delay)
    }

    pub fn with_intervals(slot: u8, initial_delay: i32, repeat_interval: i32) -> Self {
        Self {
            slot,
            delay: initial_delay.max(0),
            repeat_interval: repeat_interval.max(0),
            remaining: 0,
            active: false,
        }
    }

    pub fn save_load(slot: u8) -> Self {
        Self::new(slot, SAVE_LOAD_REPEAT_DELAY_FRAMES)
    }

    pub fn backlog(slot: u8) -> Self {
        Self::with_intervals(
            slot,
            HELD_REPEAT_INITIAL_DELAY_FRAMES,
            HELD_REPEAT_INTERVAL_FRAMES,
        )
    }

    pub fn edge(&mut self, held: bool) -> bool {
        if !held {
            self.active = false;
            self.remaining = 0;
            return false;
        }
        self.active = true;
        self.remaining = self.delay;
        true
    }

    pub fn reset(&mut self) {
        self.active = false;
        self.remaining = 0;
    }

    /// Advance one 60 Hz frame. Returns true when a repeat action should run
    /// and reloads the delay.
    pub fn tick(&mut self, held: bool) -> bool {
        if !self.active {
            return false;
        }
        if !held {
            self.reset();
            return false;
        }
        self.remaining -= 1;
        if self.remaining <= 0 {
            self.remaining = self.repeat_interval;
            true
        } else {
            false
        }
    }
}

/// List/scrollbar repeat accumulator: held PgUp/PgDn
/// accumulate to a 15-frame threshold, then compute a step subtracting ten
/// items (clamped to >= 0), reset the accumulator, and reload the threshold as
/// 0 when the item counter is `<=` the prior threshold, otherwise 15.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScrollbarRepeat {
    pub slot: u8,
    pub accumulator: i32,
    pub threshold: i32,
}

impl ScrollbarRepeat {
    pub fn new(slot: u8) -> Self {
        Self {
            slot,
            accumulator: 0,
            threshold: SCROLL_REPEAT_THRESHOLD_FRAMES,
        }
    }

    pub fn reset(&mut self) {
        self.accumulator = 0;
        self.threshold = SCROLL_REPEAT_THRESHOLD_FRAMES;
    }

    /// Returns the item-index delta (-10) when the threshold fired. `counter`
    /// is the item index before subtracting ten.
    pub fn tick(&mut self, held: bool, counter: i32) -> Option<i32> {
        if !held {
            self.accumulator = 0;
            return None;
        }
        self.accumulator += 1;
        if self.accumulator < self.threshold {
            return None;
        }
        let old_threshold = self.threshold;
        self.accumulator = 0;
        self.threshold = if counter <= old_threshold {
            0
        } else {
            SCROLL_REPEAT_THRESHOLD_FRAMES
        };
        Some(-SCROLL_REPEAT_ITEM_STEP)
    }

    pub fn apply_step(current: usize, delta: i32) -> usize {
        let value = current as i32 + delta;
        value.max(0) as usize
    }
}

/// Command-strip slot actions.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandStripAction {
    QuickLoad,
    QuickSave,
    Load,
    Save,
    Auto,
    Skip,
    Voice,
    Transparency,
    Likability,
    StopTitle,
    HideEvent,
    CloseSentinel,
}

impl CommandStripAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::QuickLoad => "quick_load",
            Self::QuickSave => "quick_save",
            Self::Load => "load_screen",
            Self::Save => "save_screen",
            Self::Auto => "toggle_auto",
            Self::Skip => "enable_skip",
            Self::Voice => "voice_replay",
            Self::Transparency => "transparency_popup",
            Self::Likability => "likability",
            Self::StopTitle => "title_prompt",
            Self::HideEvent => "hide_window_event",
            Self::CloseSentinel => "close_sentinel",
        }
    }

    /// Action-id to scene-key map.
    pub fn scene_key(self) -> Option<&'static str> {
        match self {
            Self::QuickLoad => Some("quick load"),
            Self::QuickSave => Some("quick save"),
            Self::Load => Some("load screen"),
            Self::Save => Some("save screen"),
            Self::StopTitle => Some("return to title"),
            Self::Likability => Some("likability screen"),
            _ => None,
        }
    }
}

pub fn command_strip_action(slot: u8) -> CommandStripAction {
    match slot {
        0 => CommandStripAction::QuickLoad,
        1 => CommandStripAction::QuickSave,
        2 => CommandStripAction::Load,
        3 => CommandStripAction::Save,
        4 => CommandStripAction::Auto,
        5 => CommandStripAction::Skip,
        6 => CommandStripAction::Voice,
        7 => CommandStripAction::Transparency,
        8 => CommandStripAction::Likability,
        9 => CommandStripAction::StopTitle,
        10 => CommandStripAction::HideEvent,
        _ => CommandStripAction::CloseSentinel,
    }
}

/// Command-strip GUI state: active/hovered slot index, slots
/// 0..10 actionable, 11 closes the strip state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandStripState {
    pub active_slot: Option<u8>,
    pub hovered_slot: Option<u8>,
    pub refreshing: bool,
}

impl Default for CommandStripState {
    fn default() -> Self {
        Self::new()
    }
}

impl CommandStripState {
    pub fn new() -> Self {
        Self {
            active_slot: None,
            hovered_slot: None,
            refreshing: false,
        }
    }

    /// Refresh after auto/skip flag changes.
    pub fn refresh(&mut self) -> Option<u8> {
        self.refreshing = true;
        self.active_slot
    }

    pub fn hover(&mut self, slot: Option<u8>) {
        self.hovered_slot = slot.filter(|slot| *slot <= 11);
    }

    /// Activate a slot; slot 11 is the close/no-selection sentinel.
    pub fn activate(&mut self, slot: u8) -> CommandStripAction {
        let action = command_strip_action(slot);
        if action == CommandStripAction::CloseSentinel {
            self.active_slot = Some(11);
            self.hovered_slot = None;
        } else if slot <= 10 {
            self.active_slot = Some(slot);
        }
        action
    }

    pub fn close(&mut self) {
        self.active_slot = Some(11);
        self.hovered_slot = None;
    }

    pub fn is_closed(&self) -> bool {
        self.active_slot == Some(11) || self.active_slot.is_none()
    }
}

/// How the backlog is laid out. Up to four entries are all shown at once; with
/// more, a scroll range and the offset are set.
pub const BACKLOG_FOUR_ENTRY_THRESHOLD: usize = 4;

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct BacklogComposition {
    pub whole_set_call: bool,
    pub range_start: usize,
    pub range_end: usize,
    pub scroll_offset: usize,
}

impl BacklogComposition {
    pub fn from_count(count: usize) -> Self {
        if count <= BACKLOG_FOUR_ENTRY_THRESHOLD {
            Self {
                whole_set_call: true,
                range_start: 0,
                range_end: count,
                scroll_offset: 0,
            }
        } else {
            // Scroll range 0..count-4, starting at the newest entries.
            Self {
                whole_set_call: false,
                range_start: 0,
                range_end: count - BACKLOG_FOUR_ENTRY_THRESHOLD,
                scroll_offset: count - BACKLOG_FOUR_ENTRY_THRESHOLD,
            }
        }
    }

    pub fn scroll_by(&mut self, delta: i32) {
        self.scroll_offset = (self.scroll_offset as i32 + delta).max(0) as usize;
    }
}

/// Backlog modal lifecycle snapshot.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BacklogModalLifecycle {
    pub state: u8,
    pub active: bool,
    pub saved_overlay_visible: i32,
    pub saved_overlay_flag_a: i32,
    pub saved_overlay_flag_b: i32,
}

impl Default for BacklogModalLifecycle {
    fn default() -> Self {
        Self::new()
    }
}

impl BacklogModalLifecycle {
    pub fn new() -> Self {
        Self {
            state: 3,
            active: false,
            saved_overlay_visible: 0,
            saved_overlay_flag_a: 0,
            saved_overlay_flag_b: 0,
        }
    }

    /// Save the overlay flags, then clear them.
    pub fn open(
        &mut self,
        overlay_visible: i32,
        overlay_flag_a: i32,
        overlay_flag_b: i32,
    ) -> (i32, i32, i32) {
        self.active = true;
        self.state = 0;
        self.saved_overlay_visible = overlay_visible;
        self.saved_overlay_flag_a = overlay_flag_a;
        self.saved_overlay_flag_b = overlay_flag_b;
        // The overlay flags stay zero until the log is closed.
        (0, 0, 0)
    }

    /// When the log reports closed, advance to state 2.
    pub fn poll(&mut self, widget_busy: bool) -> bool {
        if !self.active {
            return false;
        }
        if widget_busy {
            self.state = 1;
            return false;
        }
        self.state = 2;
        true
    }

    /// Return the saved (overlay_visible, flag a, flag b)
    /// and marks inactive.
    pub fn restore(&mut self) -> (i32, i32, i32) {
        self.active = false;
        self.state = 3;
        (
            self.saved_overlay_visible,
            self.saved_overlay_flag_a,
            self.saved_overlay_flag_b,
        )
    }
}

/// Selection menu state machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SelectionMenuState {
    pub state: u8,
    pub entered: bool,
    pub saved_skip_flags: i32,
    pub saved_overlay_visible: i32,
    pub exit_prompt_active: bool,
    pub queued: BTreeSet<String>,
    pub save_chosen: i32,
}

impl Default for SelectionMenuState {
    fn default() -> Self {
        Self::new()
    }
}

impl SelectionMenuState {
    pub fn new() -> Self {
        Self {
            state: 0,
            entered: false,
            saved_skip_flags: 0,
            saved_overlay_visible: 0,
            exit_prompt_active: false,
            queued: BTreeSet::new(),
            save_chosen: 0,
        }
    }

    /// Entry: save the flags, keep the skip bit (`& 2`) only when
    /// `selection_options & 0x08` is set (otherwise clear it), and hide the
    /// overlay.
    pub fn enter(
        &mut self,
        skip_flags: i32,
        overlay_visible: i32,
        selection_options: i32,
    ) -> (i32, i32) {
        self.entered = true;
        self.saved_skip_flags = skip_flags;
        self.saved_overlay_visible = overlay_visible;
        self.state = 12;
        let new_skip_flags = if selection_options & 0x08 != 0 {
            skip_flags & 2
        } else {
            0
        };
        (new_skip_flags, 0)
    }

    /// Action dispatcher. Returns the scene key to queue when the
    /// action is recognized and not already queued.
    pub fn handle_action(&mut self, action: &str) -> Option<String> {
        let key = match action {
            "save screen" | "save" => {
                self.save_chosen = 1;
                "save screen"
            }
            "load screen" | "load" => "load screen",
            "quick save" | "quick_save" => "quick save",
            "quick load" | "quick_load" => {
                // A queued load-after scene follows quick load.
                if self.queued.insert("after load".into()) {
                    return Some("after load".into());
                }
                return None;
            }
            "settings screen" | "settings" => "settings screen",
            "return to title" | "title" => "return to title",
            "likability screen" | "likability" => "likability screen",
            _ => return None,
        };
        if self.queued.insert(key.into()) {
            Some(key.into())
        } else {
            None
        }
    }

    /// Exit: restore the saved skip flag when `selection_options & 8`, else set
    /// 1; also sets the input flag, auto bit 0 and overlay visibility.
    /// `call_result` is never modified.
    pub fn exit(
        &mut self,
        current_skip_flags: i32,
        current_auto_flags: i32,
        selection_options: i32,
    ) -> (i32, i32, i32, i32) {
        self.entered = false;
        self.state = 2;
        let new_skip_flags = if selection_options & 0x08 != 0 {
            self.saved_skip_flags
        } else {
            1
        };
        let _ = current_skip_flags;
        (new_skip_flags, 1, current_auto_flags | 1, 1)
    }

    /// Exit confirmation prompt; only active when the confirm-leave setting is
    /// nonzero. Result `6` accepts and asks the host to return to the title.
    pub fn begin_exit_prompt(
        &mut self,
        confirm_leave_setting: i32,
    ) -> Option<SelectionMenuPrompt> {
        if confirm_leave_setting == 0 {
            return None;
        }
        self.exit_prompt_active = true;
        self.state = 10;
        Some(SelectionMenuPrompt::ExitConfirm)
    }

    pub fn resolve_exit_prompt(&mut self, result: i32) -> Option<HostCommand> {
        if !self.exit_prompt_active {
            return None;
        }
        self.exit_prompt_active = false;
        if result == 6 {
            Some(HostCommand::ReturnToTitle)
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionMenuPrompt {
    ExitConfirm,
}

/// Request from the runtime to its host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostCommand {
    Quit,
    ReturnToTitle,
}

pub const MAP_STATE_COUNT: u8 = 13;

/// Map location entry of the map screen (13 states).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapLocation {
    pub id: i32,
    pub flags: i32,
    pub locked: bool,
    pub hitcheck_asset: String,
    pub click_asset: String,
    pub target_asset: String,
    pub lock_asset: Option<String>,
    pub label: String,
}

impl MapLocation {
    pub fn new(id: i32, label: impl Into<String>) -> Self {
        Self {
            id,
            flags: 0,
            locked: false,
            hitcheck_asset: format!("map_loc_{id}_hitcheck.bmp"),
            click_asset: format!("map_loc_{id}_click.bmp"),
            target_asset: format!("map_loc_{id}_target.bmp"),
            lock_asset: Some(format!("map_loc_{id}_lock.bmp")),
            label: label.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapScreenState {
    pub state: u8,
    pub time_raw: i32,
    pub time_index: u8,
    pub page_place: i32,
    pub shared_flags: i32,
    pub selected_location: Option<i32>,
    pub completed_location: Option<i32>,
    pub queued: BTreeSet<String>,
    pub failure_message: Option<String>,
    pub locations: Vec<MapLocation>,
}

impl Default for MapScreenState {
    fn default() -> Self {
        Self::new()
    }
}

impl MapScreenState {
    pub fn new() -> Self {
        Self {
            state: 0,
            time_raw: 0,
            time_index: 0,
            page_place: -1,
            shared_flags: 0,
            selected_location: None,
            completed_location: None,
            queued: BTreeSet::new(),
            failure_message: None,
            locations: Vec::new(),
        }
    }

    pub fn update_time(&mut self, raw: i32) -> (u8, bool) {
        self.time_raw = raw;
        let clamped = raw.clamp(0, 2) as u8;
        self.time_index = clamped;
        (clamped, raw < 0 || raw > 2)
    }

    pub fn base_asset_name(&self) -> String {
        format!("map_time_{}.bmp", self.time_index)
    }

    /// Entry: keep bit 2 of the skip and auto flags, clear the input flag, page
    /// (-1) and overlay visibility, and copy the shared flags.
    pub fn enter(
        &mut self,
        skip_flags: i32,
        auto_flags: i32,
        shared_flags: i32,
    ) -> (i32, i32, i32, i32, i32) {
        self.state = 12;
        self.page_place = -1;
        self.shared_flags = shared_flags;
        self.selected_location = None;
        self.completed_location = None;
        (
            skip_flags & 2,
            auto_flags & 2,
            0,
            -1,
            0,
        )
    }

    pub fn set_state(&mut self, state: u8) {
        self.state = state % 13;
    }

    /// Shared system-command input dispatcher.
    pub fn queue_system_command(&mut self, command: &str) -> Option<String> {
        let key = match command {
            "save" | "save screen" => "save screen",
            "load" | "load screen" => "load screen",
            "quick_save" | "quick save" => "quick save",
            "quick_load" | "quick load" => "quick load",
            "settings" | "settings screen" => "settings screen",
            "title" | "return to title" => "return to title",
            "likability" | "likability screen" => "likability screen",
            _ => return None,
        };
        if self.queued.insert(key.into()) {
            Some(key.into())
        } else {
            None
        }
    }

    pub fn add_location(&mut self, location: MapLocation) {
        self.locations.push(location);
    }

    pub fn select_location(&mut self, id: i32) -> Result<(), String> {
        let Some(location) = self.locations.iter().find(|location| location.id == id) else {
            return Err(format!("map location {id} not found"));
        };
        if location.locked {
            return Err(format!("map location {id} is locked"));
        }
        self.selected_location = Some(id);
        Ok(())
    }

    /// Decidable completion hand-off: selected location becomes completed and
    /// an event is emitted. Which result variable or setting receives the
    /// location is title data, so nothing is written.
    pub fn complete_selection(&mut self) -> Option<MapCompletion> {
        let id = self.selected_location?;
        self.completed_location = Some(id);
        self.state = 3;
        Some(MapCompletion {
            location_id: id,
            result_write_branch_unknown: true,
        })
    }

    pub fn to_json(&self) -> Value {
        json!({
            "state": self.state,
            "state_count": MAP_STATE_COUNT,
            "time_raw": self.time_raw,
            "time_index": self.time_index,
            "base_asset": self.base_asset_name(),
            "page_place": self.page_place,
            "shared_flags": self.shared_flags,
            "selected_location": self.selected_location,
            "completed_location": self.completed_location,
            "queued": self.queued.iter().cloned().collect::<Vec<_>>(),
            "failure_message": self.failure_message,
            "locations": self.locations.iter().map(|loc| json!({
                "id": loc.id, "flags": loc.flags, "locked": loc.locked,
                "hitcheck": loc.hitcheck_asset, "click": loc.click_asset,
                "target": loc.target_asset, "lock": loc.lock_asset,
                "label": loc.label
            })).collect::<Vec<_>>(),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapCompletion {
    pub location_id: i32,
    pub result_write_branch_unknown: bool,
}

/// Scribble page modal: saves and restores overlay visibility.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScribblePageState {
    pub state: u8,
    pub background: String,
    pub saved_handoff: i32,
    pub dialog_visible: bool,
    pub chosen_page: Option<i32>,
}

impl ScribblePageState {
    pub fn construct(handoff: i32) -> Self {
        Self {
            state: 0,
            background: "bg_black.bgd".into(),
            saved_handoff: handoff,
            dialog_visible: true,
            chosen_page: None,
        }
    }

    /// State 0 attaches/shows the page dialog; state 1 polls and closes when
    /// idle. Returns the new state.
    pub fn poll_dialog(&mut self, dialog_busy: bool) -> u8 {
        if self.state == 0 {
            self.state = 1;
            self.dialog_visible = true;
            return self.state;
        }
        if self.state == 1 && !dialog_busy {
            self.dialog_visible = false;
            self.state = 2;
        }
        self.state
    }

    /// State 2 returns the saved value to restore.
    pub fn restore_handoff(&mut self) -> i32 {
        self.state = 2;
        self.dialog_visible = false;
        self.saved_handoff
    }

    pub fn to_json(&self) -> Value {
        json!({
            "state": self.state,
            "background": self.background,
            "saved_handoff": self.saved_handoff,
            "dialog_visible": self.dialog_visible,
            "chosen_page": self.chosen_page,
            "selection_unsupported": true,
        })
    }
}

/// Number of title screen states.
pub const TITLE_STATE_COUNT: usize = 21;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TitleStateAction {
    NewGame,
    SettingsReturn,
    CgMode,
    ReplayMode,
    MusicMode,
    ContinueLoad,
    PromptConfirm,
}

pub fn title_state_action(state: u8) -> Option<TitleStateAction> {
    match state {
        6 => Some(TitleStateAction::NewGame),
        3 | 4 => Some(TitleStateAction::SettingsReturn),
        9 => Some(TitleStateAction::CgMode),
        12 => Some(TitleStateAction::ReplayMode),
        15 => Some(TitleStateAction::MusicMode),
        16 => Some(TitleStateAction::ContinueLoad),
        17..=20 => Some(TitleStateAction::PromptConfirm),
        _ => None,
    }
}

pub fn title_action_scene_key(action: TitleStateAction) -> Option<&'static str> {
    match action {
        TitleStateAction::NewGame => Some("story"),
        TitleStateAction::CgMode => Some("picture gallery"),
        TitleStateAction::ReplayMode => Some("scene gallery"),
        TitleStateAction::MusicMode => Some("music gallery"),
        TitleStateAction::ContinueLoad => Some("load screen"),
        _ => None,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TitleScreenState {
    pub state: u8,
    pub replay_entry: bool,
}

impl Default for TitleScreenState {
    fn default() -> Self {
        Self::new()
    }
}

impl TitleScreenState {
    pub fn new() -> Self {
        Self {
            state: 0,
            replay_entry: false,
        }
    }

    /// Reset the flags on title entry.
    pub fn reset_for_entry(&mut self, replay_variable: i32) -> (i32, i32, i32, i32, i32) {
        self.replay_entry = replay_variable != 0;
        // skip flags, value c, flag e, flag f, overlay flag b
        (1, 1, 0, 0, 1)
    }

    pub fn set_state(&mut self, state: u8) {
        self.state = state.min((TITLE_STATE_COUNT - 1) as u8);
    }

    pub fn enter_action(&mut self, action: TitleStateAction) -> u8 {
        let state = match action {
            TitleStateAction::NewGame => 6,
            TitleStateAction::SettingsReturn => 3,
            TitleStateAction::CgMode => 9,
            TitleStateAction::ReplayMode => 12,
            TitleStateAction::MusicMode => 15,
            TitleStateAction::ContinueLoad => 16,
            TitleStateAction::PromptConfirm => 17,
        };
        self.state = state;
        state
    }
}

/// Gallery page controller (F5/F6 slots 18/19).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GalleryPageController {
    pub item_count: usize,
    pub page_size: usize,
    pub page: usize,
    pub held_f5: bool,
    pub held_f6: bool,
    pub repeat_counter: i32,
}

impl GalleryPageController {
    pub fn new(item_count: usize, page_size: usize) -> Self {
        Self {
            item_count,
            page_size: page_size.max(1),
            page: 0,
            held_f5: false,
            held_f6: false,
            repeat_counter: 0,
        }
    }

    pub fn page_count(&self) -> usize {
        ((self.item_count + self.page_size - 1) / self.page_size).max(1)
    }

    pub fn step(&mut self, delta: i32) -> usize {
        let count = self.page_count() as i32;
        self.page = ((self.page as i32 + delta) % count + count) as usize % count as usize;
        self.page
    }

    /// F5/F6 rising edges change page and reset held-repeat state.
    pub fn on_f5_edge(&mut self) -> usize {
        self.held_f5 = true;
        self.held_f6 = false;
        self.repeat_counter = SAVE_LOAD_REPEAT_DELAY_FRAMES;
        self.step(-1)
    }

    pub fn on_f6_edge(&mut self) -> usize {
        self.held_f5 = false;
        self.held_f6 = true;
        self.repeat_counter = SAVE_LOAD_REPEAT_DELAY_FRAMES;
        self.step(1)
    }

    /// Held-state repeat while the page key remains down.
    pub fn tick(&mut self, f5_held: bool, f6_held: bool) -> Option<usize> {
        let changed = f5_held != self.held_f5 || f6_held != self.held_f6;
        self.held_f5 = f5_held;
        self.held_f6 = f6_held;
        if !f5_held && !f6_held {
            self.repeat_counter = 0;
            return None;
        }
        if changed {
            self.repeat_counter = SAVE_LOAD_REPEAT_DELAY_FRAMES;
            return None;
        }
        self.repeat_counter -= 1;
        if self.repeat_counter <= 0 {
            self.repeat_counter = SAVE_LOAD_REPEAT_DELAY_FRAMES;
            Some(self.step(if f5_held { -1 } else { 1 }))
        } else {
            None
        }
    }
}

/// Music playback four-button strip: slots `{14,15,16,17}`.
pub const MUSIC_BUTTON_STRIP_SLOTS: [u8; 4] = [14, 15, 16, 17];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MusicButtonStripState {
    pub held_button: Option<usize>,
}

impl Default for MusicButtonStripState {
    fn default() -> Self {
        Self::new()
    }
}

impl MusicButtonStripState {
    pub fn new() -> Self {
        Self { held_button: None }
    }

    pub fn update_held(&mut self, held_slots: [bool; 4]) {
        self.held_button = held_slots.iter().position(|held| *held);
    }

    pub fn edge_activation(&mut self, edge_slots: [bool; 4]) -> Option<usize> {
        edge_slots.iter().position(|edge| *edge)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuCommand {
    CgMode,
    ReplayMode,
    MusicMode,
    Title,
    MenuShow,
    Next,
    Prev,
    WindowErase,
    Back,
}

impl MenuCommand {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::CgMode => "cg_mode",
            Self::ReplayMode => "replay_mode",
            Self::MusicMode => "music_mode",
            Self::Title => "title",
            Self::MenuShow => "menu_show",
            Self::Next => "next",
            Self::Prev => "prev",
            Self::WindowErase => "window_erase",
            Self::Back => "back",
        }
    }

    pub fn gui_command_label(self) -> Option<&'static str> {
        match self {
            Self::MenuShow => Some("メニュー表示"),
            Self::Next => Some("次へ"),
            Self::Prev => Some("前へ"),
            Self::WindowErase => Some("ウィンドウ消去"),
            Self::Back => Some("戻る"),
            _ => None,
        }
    }

    pub fn scene_key(self) -> Option<&'static str> {
        match self {
            Self::CgMode => Some("picture gallery"),
            Self::ReplayMode => Some("scene gallery"),
            Self::MusicMode => Some("music gallery"),
            Self::Title => Some("title"),
            _ => None,
        }
    }
}

/// Save/load screen mode (flag 1 save, 0 load).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveLoadMode {
    Save,
    Load,
}

impl SaveLoadMode {
    pub fn from_mode_flag(arg: i32) -> Self {
        if arg != 0 {
            Self::Save
        } else {
            Self::Load
        }
    }
    pub fn mode_flag(self) -> i32 {
        match self {
            Self::Save => 1,
            Self::Load => 0,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Save => "save",
            Self::Load => "load",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveLoadTab {
    Normal,
    Quick,
    Auto,
}

impl SaveLoadTab {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Quick => "quick",
            Self::Auto => "auto",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Normal => Self::Quick,
            Self::Quick => Self::Auto,
            Self::Auto => Self::Normal,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveLoadPrompt {
    SaveConfirm { slot: u32 },
    OverwriteConfirm { slot: u32 },
    LoadConfirm { slot: u32 },
    QuickSaveOverwriteConfirm { slot: u32 },
    QuickLoadConfirm { slot: u32 },
    TitleReturnConfirm,
    DeleteSlotConfirm { slot: u32 },
    DeleteAllConfirm { tab: SaveLoadTab },
    Error { message: String },
}

/// Save/load screen state (15 states).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaveLoadScreenState {
    pub mode: SaveLoadMode,
    pub state: u8,
    pub page_selector: ThreePageSelector,
    pub tab: SaveLoadTab,
    pub selected_slot: usize,
    pub page_cursor: i32,
    pub timestamp: String,
    pub prompt: Option<SaveLoadPrompt>,
    pub queued_scene: Option<String>,
    pub error_message: Option<String>,
    pub widget_states: Vec<u8>,
}

impl SaveLoadScreenState {
    pub const STATE_COUNT: u8 = 15;

    pub fn new(mode: SaveLoadMode) -> Self {
        Self {
            mode,
            state: 0,
            page_selector: ThreePageSelector::new(),
            tab: SaveLoadTab::Normal,
            selected_slot: 0,
            page_cursor: 0,
            timestamp: String::new(),
            prompt: None,
            queued_scene: None,
            error_message: None,
            widget_states: Vec::new(),
        }
    }

    /// Initialization: clears slot/page fields, resets the page cursor and
    /// records the current timestamp string.
    pub fn init(&mut self, timestamp: impl Into<String>) {
        self.state = 0;
        self.selected_slot = 0;
        self.page_selector = ThreePageSelector::new();
        self.page_cursor = 0x3A;
        self.timestamp = timestamp.into();
        self.prompt = None;
        self.queued_scene = None;
        self.error_message = None;
        self.widget_states = vec![0; 7];
    }

    pub fn set_state(&mut self, state: u8) {
        self.state = state % Self::STATE_COUNT;
    }

    pub fn tab_edge(&mut self) -> SaveLoadTab {
        self.tab = self.tab.next();
        self.selected_slot = 0;
        self.tab
    }

    pub fn page_arrow_edge(&mut self, direction: PageDirection) {
        self.page_selector.on_arrow_edge(direction);
    }

    pub fn page_arrow_release(&mut self, direction: PageDirection) -> Option<u8> {
        self.page_selector.on_arrow_release(direction)
    }

    pub fn request_save_confirm(&mut self, slot: u32) {
        self.prompt = Some(SaveLoadPrompt::SaveConfirm { slot });
    }

    pub fn request_overwrite_confirm(&mut self, slot: u32) {
        self.prompt = Some(SaveLoadPrompt::OverwriteConfirm { slot });
    }

    pub fn request_load_confirm(&mut self, slot: u32) {
        self.prompt = Some(SaveLoadPrompt::LoadConfirm { slot });
    }

    pub fn request_quick_save_overwrite_confirm(&mut self, slot: u32) {
        self.prompt = Some(SaveLoadPrompt::QuickSaveOverwriteConfirm { slot });
    }

    pub fn request_quick_load_confirm(&mut self, slot: u32) {
        self.prompt = Some(SaveLoadPrompt::QuickLoadConfirm { slot });
    }

    pub fn request_title_return_confirm(&mut self) {
        self.prompt = Some(SaveLoadPrompt::TitleReturnConfirm);
    }

    pub fn request_delete_slot_confirm(&mut self, slot: u32) {
        self.prompt = Some(SaveLoadPrompt::DeleteSlotConfirm { slot });
    }

    pub fn request_delete_all_confirm(&mut self, tab: SaveLoadTab) {
        self.prompt = Some(SaveLoadPrompt::DeleteAllConfirm { tab });
    }

    pub fn request_error(&mut self, message: impl Into<String>) {
        let message = message.into();
        self.error_message = Some(message.clone());
        self.prompt = Some(SaveLoadPrompt::Error { message });
        self.state = 13;
    }

    /// Apply a shared prompt result. Returns true when the user accepted.
    pub fn resolve_prompt(&mut self, result: i32) -> Option<SaveLoadPrompt> {
        let prompt = self.prompt.take()?;
        let accepted = result == 1 || result == 2;
        if matches!(prompt, SaveLoadPrompt::Error { .. }) {
            self.error_message = None;
            return Some(prompt);
        }
        if !accepted {
            return Some(SaveLoadPrompt::Error {
                message: "cancelled".into(),
            });
        }
        if matches!(prompt, SaveLoadPrompt::LoadConfirm { .. } | SaveLoadPrompt::QuickLoadConfirm { .. })
        {
            self.queued_scene = Some("after load".into());
        }
        Some(prompt)
    }

    pub fn queue_post_load(&mut self) {
        self.queued_scene = Some("after load".into());
    }

    pub fn to_json(&self) -> Value {
        json!({
            "mode": self.mode.as_str(),
            "state": self.state,
            "page": self.page_selector.page(),
            "tab": self.tab.as_str(),
            "selected_slot": self.selected_slot,
            "page_cursor": self.page_cursor,
            "timestamp": self.timestamp,
            "queued_scene": self.queued_scene,
            "error": self.error_message,
        })
    }
}

/// Post-load cleanup/progress state (states 0..4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostLoadState {
    pub state: u8,
    pub counter: i32,
    pub post_load_value: i32,
    pub progress: i32,
    pub target: i32,
    pub timestamp: String,
    pub cleanup_runs: usize,
}

impl PostLoadState {
    pub fn new(timestamp: impl Into<String>) -> Self {
        Self {
            state: 0,
            counter: 0x39,
            post_load_value: 2,
            progress: 0,
            target: 0x400,
            timestamp: timestamp.into(),
            cleanup_runs: 0,
        }
    }

    /// Advance one update step. Returns (state, cleaned_up) where cleanup
    /// runs at state 2 (resets scene/sound context, stops tracked sounds,
    /// asks for a cursor refresh).
    pub fn step(&mut self) -> (u8, bool) {
        match self.state {
            0 => {
                self.counter = 0x39;
                self.progress = 0;
                self.state = 1;
                (self.state, false)
            }
            1 => {
                self.progress = (self.progress + 0x100).min(self.target);
                if self.progress >= self.target {
                    self.state = 2;
                } else {
                    self.state = 3;
                }
                (self.state, false)
            }
            2 => {
                self.cleanup_runs += 1;
                self.state = 4;
                (self.state, true)
            }
            3 => {
                self.progress = (self.progress + 0x100).min(self.target);
                if self.progress >= self.target {
                    self.state = 2;
                }
                (self.state, false)
            }
            _ => {
                self.state = 4;
                (self.state, false)
            }
        }
    }

    pub fn complete(&mut self) -> usize {
        let mut steps = 0;
        while self.state != 4 && steps < 16 {
            self.step();
            steps += 1;
        }
        steps
    }

    pub fn to_json(&self) -> Value {
        json!({
            "state": self.state,
            "counter": self.counter,
            "post_load_value": self.post_load_value,
            "progress": self.progress,
            "target": self.target,
            "timestamp": self.timestamp,
            "cleanup_runs": self.cleanup_runs,
        })
    }
}

/// Build a `Value::Object` from key/value pairs (helper for event payloads).
pub fn object(pairs: Vec<(&str, Value)>) -> Value {
    let mut map = Map::new();
    for (key, value) in pairs {
        map.insert(key.to_string(), value);
    }
    Value::Object(map)
}
