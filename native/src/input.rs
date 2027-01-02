//! Input subsystem: fixed key table, polling and edges,
//! keyboard/mouse handlers, mouse snapshot and key slot usage.

pub const SLOT_COUNT: usize = 51;

pub const VK_ESCAPE: u8 = 0x1B;
pub const VK_UP: u8 = 0x26;
pub const VK_DOWN: u8 = 0x28;
pub const VK_LEFT: u8 = 0x25;
pub const VK_RIGHT: u8 = 0x27;
pub const VK_RETURN: u8 = 0x0D;
pub const VK_CONTROL: u8 = 0x11;
pub const VK_BACK: u8 = 0x08;
pub const VK_DELETE: u8 = 0x2E;
pub const VK_PRIOR: u8 = 0x21;
pub const VK_NEXT: u8 = 0x22;
pub const VK_TAB: u8 = 0x09;
pub const VK_INSERT: u8 = 0x2D;
pub const VK_SHIFT: u8 = 0x10;
pub const VK_SPACE: u8 = 0x20;
pub const VK_HOME: u8 = 0x24;

/// Fixed default binding table `{slot, virtual-key}` (51 slots, builds A/C/D).
pub const DEFAULT_KEY_TABLE: [(u8, u8); SLOT_COUNT] = [
    (0, 0x1B),
    (1, 0x26),
    (2, 0x28),
    (3, 0x25),
    (4, 0x27),
    (5, 0x0D),
    (6, 0x11),
    (7, 0x08),
    (8, 0x2E),
    (9, 0x21),
    (10, 0x22),
    (11, 0x09),
    (12, 0x2D),
    (13, 0x10),
    (14, 0x70),
    (15, 0x71),
    (16, 0x72),
    (17, 0x73),
    (18, 0x74),
    (19, 0x75),
    (20, 0x76),
    (21, 0x77),
    (22, 0x78),
    (23, 0x79),
    (24, 0x7A),
    (25, 0x7B),
    (26, 0x20),
    (27, 0x24),
    (28, 0x30),
    (29, 0x31),
    (30, 0x32),
    (31, 0x33),
    (32, 0x34),
    (33, 0x35),
    (34, 0x36),
    (35, 0x37),
    (36, 0x38),
    (37, 0x39),
    (38, 0x60),
    (39, 0x61),
    (40, 0x62),
    (41, 0x63),
    (42, 0x64),
    (43, 0x65),
    (44, 0x66),
    (45, 0x67),
    (46, 0x68),
    (47, 0x69),
    (48, 0x49),
    (49, 0x4E),
    (50, 0x59),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputAction {
    CancelBack,
    Up,
    Down,
    Left,
    Right,
    Confirm,
    CtrlSkip,
    Backlog,
    Delete,
    PageUp,
    PageDown,
    TabToggle,
    MusicButton(usize),
    CgPageF5,
    CgPageF6,
    SpaceFallback,
    Unbound,
}

impl InputAction {
    pub fn as_str(&self) -> &'static str {
        match self {
            InputAction::CancelBack => "escape_cancel_back",
            InputAction::Up => "arrow_up",
            InputAction::Down => "arrow_down",
            InputAction::Left => "arrow_left",
            InputAction::Right => "arrow_right",
            InputAction::Confirm => "enter_confirm_advance",
            InputAction::CtrlSkip => "ctrl_held_skip",
            InputAction::Backlog => "backspace_open_backlog",
            InputAction::Delete => "delete_repeat",
            InputAction::PageUp => "page_up_repeat",
            InputAction::PageDown => "page_down_repeat",
            InputAction::TabToggle => "tab_toggle",
            InputAction::MusicButton(index) => {
                if *index == 0 {
                    "music_button_0"
                } else if *index == 1 {
                    "music_button_1"
                } else if *index == 2 {
                    "music_button_2"
                } else {
                    "music_button_3"
                }
            }
            InputAction::CgPageF5 => "cg_page_f5",
            InputAction::CgPageF6 => "cg_page_f6",
            InputAction::SpaceFallback => "space_fallback",
            InputAction::Unbound => "unbound",
        }
    }
}

/// What each key slot is used for.
pub fn action_for_slot(slot: u8) -> InputAction {
    match slot {
        0 => InputAction::CancelBack,
        1 => InputAction::Up,
        2 => InputAction::Down,
        3 => InputAction::Left,
        4 => InputAction::Right,
        5 => InputAction::Confirm,
        6 => InputAction::CtrlSkip,
        7 => InputAction::Backlog,
        8 => InputAction::Delete,
        9 => InputAction::PageUp,
        10 => InputAction::PageDown,
        11 => InputAction::TabToggle,
        14..=17 => InputAction::MusicButton((slot - 14) as usize),
        18 => InputAction::CgPageF5,
        19 => InputAction::CgPageF6,
        26 => InputAction::SpaceFallback,
        _ => InputAction::Unbound,
    }
}

pub fn action_usage_note(slot: u8) -> &'static str {
    match slot {
        0 => "Esc cancel/back and confirm dialogs",
        1..=4 => "arrow/list navigation with held repeat",
        5 => "Enter confirm/advance and wait skip edge",
        6 => "Ctrl held fast-forward/skip (not a toggle; suppresses other key states)",
        7 => "Backspace opens the backlog (history log)",
        8 => "Delete UI delete/clear edge and held repeat",
        9 | 10 => "PgUp/PgDn page/list navigation with held repeat",
        11 => "Tab scoped to save/load tab switching; not a top-menu-bar toggle",
        14..=17 => "F1..F4 music-playback mode buttons",
        18 | 19 => "F5/F6 CG-scene list paging",
        26 => "Space advances and confirms",
        _ => "not used",
    }
}

pub fn keycode_for_slot(slot: u8) -> Option<u8> {
    if slot as usize >= SLOT_COUNT {
        return None;
    }
    DEFAULT_KEY_TABLE
        .iter()
        .find_map(|&(s, vk)| (s == slot).then_some(vk))
}

pub fn slot_for_keycode(vk: u8) -> Option<u8> {
    DEFAULT_KEY_TABLE
        .iter()
        .find_map(|&(slot, key)| (key == vk).then_some(slot))
}

/// A key bound to a slot, with its state at the last two polls. The polls fill
/// `state_a` and `state_b` in turn; the table's `current_state_index` says
/// which of them is the latest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BindingEntry {
    pub keycode: u8,
    pub state_a: u8,
    pub state_b: u8,
}

impl BindingEntry {
    pub fn new(keycode: u8) -> Self {
        Self {
            keycode,
            state_a: 0,
            state_b: 0,
        }
    }
    pub fn current(&self, current_index: usize) -> u8 {
        if current_index == 0 {
            self.state_a
        } else {
            self.state_b
        }
    }
    pub fn previous(&self, current_index: usize) -> u8 {
        if current_index == 0 {
            self.state_b
        } else {
            self.state_a
        }
    }
    pub fn write_current(&mut self, current_index: usize, value: u8) {
        if current_index == 0 {
            self.state_a = value;
        } else {
            self.state_b = value;
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyBindingTable {
    pub slots: Vec<Vec<BindingEntry>>,
    pub current_state_index: usize,
    pub max_slot_count: usize,
}

impl Default for KeyBindingTable {
    fn default() -> Self {
        Self::new()
    }
}

impl KeyBindingTable {
    pub fn new() -> Self {
        let slots = (0..SLOT_COUNT)
            .map(|slot| {
                let keycode = DEFAULT_KEY_TABLE
                    .iter()
                    .find_map(|&(s, vk)| (s as usize == slot).then_some(vk))
                    .unwrap_or(0);
                vec![BindingEntry::new(keycode)]
            })
            .collect();
        Self {
            slots,
            current_state_index: 0,
            max_slot_count: SLOT_COUNT,
        }
    }

    pub fn reset(&mut self) {
        for slot in &mut self.slots {
            for entry in slot {
                entry.state_a = 0;
                entry.state_b = 0;
            }
        }
    }

    /// Toggle the current state index and write current key states.
    pub fn poll(&mut self, key_states: &KeyboardHandler) {
        self.current_state_index ^= 1;
        for slot in &mut self.slots {
            for entry in slot {
                let value = key_states.query(entry.keycode);
                entry.write_current(self.current_state_index, value);
            }
        }
    }

    pub fn poll_raw(&mut self, states: &[u8; 256]) {
        self.current_state_index ^= 1;
        for slot in &mut self.slots {
            for entry in slot {
                let value = states[entry.keycode as usize];
                entry.write_current(self.current_state_index, value);
            }
        }
    }

    pub fn held(&self, slot: u8) -> bool {
        self.slots
            .get(slot as usize)
            .map(|entries| {
                entries
                    .iter()
                    .any(|entry| entry.current(self.current_state_index) != 0)
            })
            .unwrap_or(false)
    }

    pub fn edge(&self, slot: u8) -> bool {
        self.slots
            .get(slot as usize)
            .map(|entries| {
                entries.iter().any(|entry| {
                    entry.current(self.current_state_index) != 0
                        && entry.previous(self.current_state_index) == 0
                })
            })
            .unwrap_or(false)
    }

    /// Key-binding scan: true when any slot entry is held.
    pub fn any_held(&self) -> bool {
        self.slots.iter().any(|entries| {
            entries
                .iter()
                .any(|entry| entry.current(self.current_state_index) != 0)
        })
    }
}

#[derive(Debug, Clone)]
pub struct KeyboardHandler {
    pub states: [u8; 256],
    pub ctrl_held: bool,
}

impl Default for KeyboardHandler {
    fn default() -> Self {
        Self {
            states: [0u8; 256],
            ctrl_held: false,
        }
    }
}

impl KeyboardHandler {
    pub fn new() -> Self {
        Self::default()
    }

    /// Key down: ignored messages or Ctrl suppression prevent setting other keys.
    pub fn handle_keydown(&mut self, vk: u8, ctrl_physically_down: bool, ignored: bool) -> bool {
        if ignored {
            return false;
        }
        if vk == VK_CONTROL {
            self.ctrl_held = true;
            self.states[VK_CONTROL as usize] = 1;
            return true;
        }
        if ctrl_physically_down || self.ctrl_held || self.states[VK_CONTROL as usize] != 0 {
            return false;
        }
        self.states[vk as usize] = 1;
        true
    }

    pub fn handle_keyup(&mut self, vk: u8) {
        self.states[vk as usize] = 0;
        if vk == VK_CONTROL {
            self.ctrl_held = false;
        }
    }

    pub fn handle_killfocus(&mut self) {
        self.reset();
    }

    pub fn handle_syskeyup(&mut self) {
        self.reset();
    }

    pub fn reset(&mut self) {
        self.states = [0u8; 256];
        self.ctrl_held = false;
    }

    pub fn query(&self, vk: u8) -> u8 {
        self.states[vk as usize]
    }

    pub fn ctrl_down(&self) -> bool {
        self.ctrl_held || self.states[VK_CONTROL as usize] != 0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Right,
    Middle,
}

impl MouseButton {
    pub fn index(self) -> usize {
        match self {
            MouseButton::Left => 0,
            MouseButton::Right => 1,
            MouseButton::Middle => 2,
        }
    }

    /// Map SDL button numbers (1=left, 2=middle, 3=right).
    pub fn from_sdl(button: u32) -> Option<Self> {
        match button {
            1 => Some(MouseButton::Left),
            2 => Some(MouseButton::Middle),
            3 => Some(MouseButton::Right),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct MouseEventHandler {
    pub held: [bool; 3],  // left, right, middle
    pub press: [bool; 3], // single-event press flags
    pub wheel_steps: i16, // signed
    pub wheel_accum: i32, // signed accumulator
}

impl MouseEventHandler {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn handle_button(&mut self, button: MouseButton, down: bool) {
        let idx = button.index();
        self.held[idx] = down;
        if down {
            self.press[idx] = true;
        }
    }

    pub fn handle_sdl_button(&mut self, button: u32, down: bool) -> bool {
        if let Some(button) = MouseButton::from_sdl(button) {
            self.handle_button(button, down);
            true
        } else {
            false
        }
    }

    /// Mouse move: held L=bit0, R=bit1, M=bit1.
    pub fn handle_move(&mut self, buttons_mask: u32) {
        let left = buttons_mask & 1 != 0;
        let right = buttons_mask & 2 != 0;
        self.held = [left, right, right];
    }

    /// Wheel accumulator: every full 120 units becomes one step.
    pub fn handle_wheel(&mut self, delta: i32) {
        self.wheel_accum = self.wheel_accum.wrapping_add(delta);
        while self.wheel_accum.abs() >= 120 {
            let steps = self.wheel_accum / 120;
            self.wheel_steps = self.wheel_steps.wrapping_add(steps as i16);
            self.wheel_accum %= 120;
        }
    }

    pub fn clear_edges(&mut self) {
        self.press = [false; 3];
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MouseSnapshot {
    pub held: [bool; 3],
    pub press_edges: [bool; 3],
    pub prev_held: [bool; 3],
    pub cursor_x: i32,
    pub cursor_y: i32,
    pub client_fields: [i32; 4],
    pub lock_counter: i32,
    pub second_counter: i32,
    pub cursor_changed: bool,
    pub wheel_step: i16,
    pub internal_flag: bool,
}

impl MouseSnapshot {
    pub fn new() -> Self {
        Self::default()
    }

    /// Per-frame update of the mouse snapshot.
    pub fn update(&mut self, event: &mut MouseEventHandler, cursor_x: i32, cursor_y: i32) {
        if self.lock_counter > 0 {
            self.lock_counter -= 1;
        }
        if self.second_counter > 0 {
            self.second_counter -= 1;
        }
        self.prev_held = self.held;
        self.held = event.held;
        self.press_edges = event.press;
        let changed = cursor_x != self.cursor_x || cursor_y != self.cursor_y;
        self.cursor_x = cursor_x;
        self.cursor_y = cursor_y;
        self.client_fields = [cursor_x, cursor_y, 0, 0];
        self.cursor_changed = changed;
        self.wheel_step = event.wheel_steps;
        self.internal_flag = false;
        // Event edges and wheel accumulator last one snapshot/update.
        event.press = [false; 3];
        event.wheel_accum = 0;
    }

    pub fn left_click(&self) -> bool {
        !self.prev_held[0] && self.held[0] && self.lock_counter == 0
    }

    pub fn right_click(&self) -> bool {
        self.prev_held[1] == false && self.held[1] && self.lock_counter == 0
    }

    /// Event press handling: mode 1=right, 2=left, 3=middle.
    pub fn press_flag(&self, mode: u8) -> bool {
        match mode {
            1 => self.press_edges[1],
            2 => self.press_edges[0],
            3 => self.press_edges[2],
            _ => false,
        }
    }

    pub fn set_lock(&mut self, frames: i32) {
        self.lock_counter = frames.max(0);
    }

    /// Lock mouse clicks before text or a transition: sets 5 unless a
    /// key-binding entry is currently active (then returns false).
    pub fn write_pre_text_transition_lock(&mut self, key_binding_active: bool) -> bool {
        if key_binding_active {
            return false;
        }
        self.lock_counter = crate::system::MOUSE_LOCK_TRANSITION_WRITE;
        true
    }

    /// Release the lock when a transition or input completes.
    pub fn write_transition_complete_lock(&mut self) {
        self.lock_counter = crate::system::MOUSE_LOCK_CLEAR_WRITE;
    }

    /// One-frame click suppression after a UI screen closes.
    pub fn write_ui_close_lock(&mut self) {
        self.lock_counter = crate::system::MOUSE_LOCK_UI_CLOSE_WRITE;
    }
}

#[derive(Debug, Clone)]
pub struct InputState {
    pub keyboard: KeyboardHandler,
    pub bindings: KeyBindingTable,
    pub mouse_event: MouseEventHandler,
    pub mouse: MouseSnapshot,
    pub cursor_x: i32,
    pub cursor_y: i32,
}

impl Default for InputState {
    fn default() -> Self {
        Self::new()
    }
}

impl InputState {
    pub fn new() -> Self {
        Self {
            keyboard: KeyboardHandler::new(),
            bindings: KeyBindingTable::new(),
            mouse_event: MouseEventHandler::new(),
            mouse: MouseSnapshot::new(),
            cursor_x: 0,
            cursor_y: 0,
        }
    }

    pub fn reset(&mut self) {
        self.keyboard.reset();
        self.bindings.reset();
        self.mouse_event = MouseEventHandler::new();
        self.mouse = MouseSnapshot::new();
    }

    pub fn poll(&mut self) {
        self.bindings.poll(&self.keyboard);
    }

    pub fn keydown(&mut self, vk: u8, ctrl_physically_down: bool, ignored: bool) -> bool {
        self.keyboard
            .handle_keydown(vk, ctrl_physically_down, ignored)
    }

    pub fn keyup(&mut self, vk: u8) {
        self.keyboard.handle_keyup(vk);
    }

    pub fn focus_lost(&mut self) {
        self.keyboard.handle_killfocus();
    }

    pub fn held(&self, slot: u8) -> bool {
        self.bindings.held(slot)
    }

    pub fn edge(&self, slot: u8) -> bool {
        self.bindings.edge(slot)
    }

    pub fn any_binding_held(&self) -> bool {
        self.bindings.any_held()
    }

    pub fn enter_edge(&self) -> bool {
        self.edge(5)
    }

    pub fn esc_edge(&self) -> bool {
        self.edge(0)
    }

    pub fn delete_edge(&self) -> bool {
        self.edge(8)
    }

    /// Keyboard edge query: 1=Enter slot5, 2=Esc slot0, 3=Delete slot8.
    pub fn keyboard_query_edge(&self, mode: u8) -> bool {
        match mode {
            1 => self.edge(5),
            2 => self.edge(0),
            3 => self.edge(8),
            _ => false,
        }
    }

    pub fn handle_mouse_button(&mut self, button: MouseButton, down: bool) {
        self.mouse_event.handle_button(button, down);
    }

    pub fn handle_sdl_mouse_button(&mut self, button: u32, down: bool) {
        self.mouse_event.handle_sdl_button(button, down);
    }

    pub fn handle_mouse_move(&mut self, buttons_mask: u32, x: i32, y: i32) {
        self.mouse_event.handle_move(buttons_mask);
        self.cursor_x = x;
        self.cursor_y = y;
    }

    pub fn set_cursor(&mut self, x: i32, y: i32) {
        self.cursor_x = x;
        self.cursor_y = y;
    }

    pub fn handle_wheel(&mut self, delta: i32) {
        self.mouse_event.handle_wheel(delta);
    }

    pub fn update_mouse_snapshot(&mut self) {
        self.mouse
            .update(&mut self.mouse_event, self.cursor_x, self.cursor_y);
    }

    pub fn left_click(&self) -> bool {
        self.mouse.left_click()
    }

    pub fn right_click(&self) -> bool {
        self.mouse.right_click()
    }

    pub fn press_flag(&self, mode: u8) -> bool {
        self.mouse.press_flag(mode)
    }

    pub fn set_mouse_lock(&mut self, frames: i32) {
        self.mouse.set_lock(frames);
    }

    /// Timed-wait skip source:
    /// Enter edge, Ctrl held, snapshot left/right click, or the skip flag
    /// (bit `0x02`). Any source releases the wait early.
    pub fn wait_skip_source(&self, skip_flags: i32) -> Option<&'static str> {
        if self.enter_edge() {
            Some("enter_edge")
        } else if self.held(6) {
            Some("ctrl_held")
        } else if self.mouse.left_click() {
            Some("left_click")
        } else if self.mouse.right_click() {
            Some("right_click")
        } else if skip_flags & 0x02 != 0 {
            Some("skip_flag")
        } else {
            None
        }
    }

    pub fn wait_skip_pressed(&self, skip_flags: i32) -> bool {
        self.wait_skip_source(skip_flags).is_some()
    }

    pub fn ctrl_edge(&self) -> bool {
        self.edge(6)
    }
}

/// What a mouse click in a scene can be assigned to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClickAction {
    WindowErase,
    Save,
    Load,
    Skip,
    Auto,
}

impl ClickAction {
    pub const ALL: [Self; 5] = [
        Self::WindowErase,
        Self::Save,
        Self::Load,
        Self::Skip,
        Self::Auto,
    ];

    /// The word used on the command line.
    pub fn word(self) -> &'static str {
        match self {
            Self::WindowErase => "window-erase",
            Self::Save => "save",
            Self::Load => "load",
            Self::Skip => "skip",
            Self::Auto => "auto",
        }
    }

    /// The name used in saved states and event data.
    pub fn key(self) -> &'static str {
        match self {
            Self::WindowErase => "window_erase",
            _ => self.word(),
        }
    }
}

/// Mouse click assignments of a scene; each value is a button selector
/// (1=right, 2=left, 3=middle; other values disable).
/// Preset 1 is the default (right button = window erase).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ClickAssignments {
    pub preset: u8,
    pub preset_marker: u8,
    pub erase: u8,
    pub save: u8,
    pub load: u8,
    pub skip: u8,
    pub auto: u8,
}

impl Default for ClickAssignments {
    fn default() -> Self {
        Self::for_preset(1).expect("click preset 1 exists")
    }
}

impl ClickAssignments {
    pub fn for_preset(preset: u8) -> Option<Self> {
        let fields = crate::system::click_preset_row(preset)?;
        Some(Self {
            preset,
            preset_marker: fields[0],
            erase: fields[1],
            save: fields[2],
            load: fields[3],
            skip: fields[4],
            auto: fields[5],
        })
    }

    pub fn apply_preset(&mut self, preset: u8) -> bool {
        let Some(value) = Self::for_preset(preset) else {
            return false;
        };
        *self = value;
        true
    }

    /// No mouse button triggers a click action (right-mouse action 0 or
    /// outside 1..5).
    pub fn none() -> Self {
        Self {
            preset: 0,
            preset_marker: 0,
            erase: 0,
            save: 0,
            load: 0,
            skip: 0,
            auto: 0,
        }
    }

    pub fn get(&self, action: ClickAction) -> u8 {
        match action {
            ClickAction::WindowErase => self.erase,
            ClickAction::Save => self.save,
            ClickAction::Load => self.load,
            ClickAction::Skip => self.skip,
            ClickAction::Auto => self.auto,
        }
    }

    pub fn set(&mut self, action: ClickAction, button: u8) {
        match action {
            ClickAction::WindowErase => self.erase = button,
            ClickAction::Save => self.save = button,
            ClickAction::Load => self.load = button,
            ClickAction::Skip => self.skip = button,
            ClickAction::Auto => self.auto = button,
        }
    }

    pub fn fields(&self) -> [(ClickAction, u8); 5] {
        ClickAction::ALL.map(|action| (action, self.get(action)))
    }

    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "preset": self.preset,
            "preset_marker": self.preset_marker,
            "window_erase": self.erase,
            "save": self.save,
            "load": self.load,
            "skip": self.skip,
            "auto": self.auto,
        })
    }

    pub fn from_json(value: &serde_json::Value) -> Self {
        let field = |key: &str, default: u8| {
            value
                .get(key)
                .and_then(|v| v.as_u64())
                .map(|v| v as u8)
                .unwrap_or(default)
        };
        let preset = value
            .get("preset")
            .and_then(|v| v.as_u64())
            .map(|v| v as u8);
        if let Some(preset) = preset {
            if let Some(mut parsed) = Self::for_preset(preset) {
                parsed.erase = field("window_erase", parsed.erase);
                parsed.save = field("save", parsed.save);
                parsed.load = field("load", parsed.load);
                parsed.skip = field("skip", parsed.skip);
                parsed.auto = field("auto", parsed.auto);
                parsed.preset_marker = field("preset_marker", parsed.preset_marker);
                return parsed;
            }
        }
        let mut parsed = Self::default();
        parsed.preset_marker = field("preset_marker", parsed.preset_marker);
        parsed.erase = field("window_erase", parsed.erase);
        parsed.save = field("save", parsed.save);
        parsed.load = field("load", parsed.load);
        parsed.skip = field("skip", parsed.skip);
        parsed.auto = field("auto", parsed.auto);
        parsed
    }
}

/// Map SDL3 keycode to the Windows virtual-key code used by the table.
pub fn sdl_keycode_to_vk(key: u32) -> Option<u8> {
    let sdlk_f1 = 0x4000_003A;
    let sdlk_f12 = 0x4000_0045;
    match key {
        0x0D => Some(0x0D),
        0x1B => Some(0x1B),
        0x20 => Some(0x20),
        0x09 => Some(0x09),
        0x08 => Some(0x08),
        0x7F => Some(0x2E),
        0x4000_0052 => Some(0x26),               // Up
        0x4000_0051 => Some(0x28),               // Down
        0x4000_0050 => Some(0x25),               // Left
        0x4000_004F => Some(0x27),               // Right
        0x4000_004B => Some(0x21),               // PgUp
        0x4000_004E => Some(0x22),               // PgDn
        0x4000_0049 => Some(0x2D),               // Insert
        0x4000_004A => Some(0x24),               // Home
        0x4000_00E0 | 0x4000_00E4 => Some(0x11), // Ctrl
        0x4000_00E1 | 0x4000_00E5 => Some(0x10), // Shift
        0x4000_0059..=0x4000_0061 => {
            // SDL keypad 1..9 -> VK_NUMPAD1..9
            let digit = (key - 0x4000_0059) as u8 + 1;
            Some(0x60 + digit)
        }
        0x4000_0062 => Some(0x60), // KP_0
        k if (sdlk_f1..=sdlk_f12).contains(&k) => Some(0x70 + (k - sdlk_f1) as u8),
        k if (0x30..=0x39).contains(&k) => Some(k as u8),
        k if (0x61..=0x7A).contains(&k) => Some((k as u8) - 0x20),
        k if (0x41..=0x5A).contains(&k) => Some(k as u8),
        _ => None,
    }
}
