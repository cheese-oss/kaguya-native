//! UI geometry constants, theme colors and settings extraction.

use std::collections::{BTreeMap, HashSet};

use crate::params::{ParamsFile, SettingsNode};

pub type Rgb = [u8; 3];
pub type Rgba = [u8; 4];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, width: i32, height: i32) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }
    pub fn right(&self) -> i32 {
        self.x + self.width
    }
    pub fn bottom(&self) -> i32 {
        self.y + self.height
    }
    pub(crate) fn contains_point(&self, x: f32, y: f32) -> bool {
        x >= self.x as f32
            && x < self.right() as f32
            && y >= self.y as f32
            && y < self.bottom() as f32
    }
}

pub const MESSAGE_WINDOW: Rect = Rect::new(0, 475, 1280, 245);
pub const CHOICE_STRIP: Rect = Rect::new(0, 0, 962, 68);
pub const MENU_BAR: Rect = Rect::new(446, 0, 834, 59);
pub const MENU_BUTTON: Rect = Rect::new(468, 5, 205, 42);
pub const FULLSCREEN_BASE: Rect = Rect::new(0, 0, 1280, 720);
pub const TRANSPARENCY_POPUP: Rect = Rect::new(778, 652, 282, 68);
/// Horizontal slider rectangle relative to the popup.
pub const TRANSPARENCY_POPUP_SLIDER_LOCAL: Rect = Rect::new(67, 9, 164, 19);
/// Logical screen slider rect (popup origin + local slider rect).
pub const TRANSPARENCY_POPUP_SLIDER: Rect = Rect::new(845, 661, 164, 19);
/// Shared slider cursor sprite size and popup-local top-left y.
pub const TRANSPARENCY_POPUP_CURSOR_SIZE: (i32, i32) = (12, 19);
pub const TRANSPARENCY_POPUP_CURSOR_Y: i32 = 9;
/// Horizontal cursor travel inside the track (track right 229 - cursor width 12 - left 67).
pub const TRANSPARENCY_POPUP_CURSOR_TRAVEL: i32 = 150;

/// Popup-local cursor rectangle for a raw `0..255` transparency value.
pub fn transparency_popup_cursor_local_rect(raw: i32) -> Rect {
    let raw = raw.clamp(0, 255);
    let local_x = TRANSPARENCY_POPUP_SLIDER_LOCAL.x
        + ((raw as f64 / 255.0) * TRANSPARENCY_POPUP_CURSOR_TRAVEL as f64).round() as i32;
    Rect::new(
        local_x,
        TRANSPARENCY_POPUP_CURSOR_Y,
        TRANSPARENCY_POPUP_CURSOR_SIZE.0,
        TRANSPARENCY_POPUP_CURSOR_SIZE.1,
    )
}

/// Popup-local pointer anchor x (cursor sprite horizontal center) for a raw value.
pub fn transparency_popup_cursor_anchor_local_x(raw: i32) -> i32 {
    let rect = transparency_popup_cursor_local_rect(raw);
    rect.x + TRANSPARENCY_POPUP_CURSOR_SIZE.0 / 2
}

/// Reverse mapping from a popup-local pointer anchor x to a raw `0..255` value.
pub fn transparency_popup_raw_from_local_x(local_x: i32) -> i32 {
    let start = TRANSPARENCY_POPUP_SLIDER_LOCAL.x + TRANSPARENCY_POPUP_CURSOR_SIZE.0 / 2;
    let span = TRANSPARENCY_POPUP_CURSOR_TRAVEL.max(1);
    let value = (local_x - start) as f64 * 255.0 / span as f64;
    (value + 0.5).floor().clamp(0.0, 255.0) as i32
}

/// Consistent inverse from a raw `0..255` subtraction byte to the native percent field.
pub fn transparency_percent_from_raw(raw: i32) -> i32 {
    ((raw.clamp(0, 255) as f64) * 100.0 / 256.0).round() as i32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MenuButtonSpec {
    pub name: &'static str,
    pub rect: Rect,
}

pub const TOP_MENU_BUTTONS: [MenuButtonSpec; 4] = [
    MenuButtonSpec {
        name: "window",
        rect: Rect::new(468, 5, 205, 42),
    },
    MenuButtonSpec {
        name: "fullscreen",
        rect: Rect::new(704, 5, 263, 42),
    },
    MenuButtonSpec {
        name: "settings",
        rect: Rect::new(977, 5, 133, 42),
    },
    MenuButtonSpec {
        name: "game_exit",
        rect: Rect::new(1122, 5, 147, 42),
    },
];

/// Command-strip buttons lie at y=690..719 in the 1280x720 design space.
pub const COMMAND_STRIP_BOUNDS: Rect = Rect::new(37, 690, 1232, 30);
pub const COMMAND_BUTTONS: [MenuButtonSpec; 11] = [
    MenuButtonSpec {
        name: "quick_load",
        rect: Rect::new(37, 690, 111, 30),
    },
    MenuButtonSpec {
        name: "quick_save",
        rect: Rect::new(154, 690, 104, 30),
    },
    MenuButtonSpec {
        name: "load",
        rect: Rect::new(263, 690, 108, 30),
    },
    MenuButtonSpec {
        name: "save",
        rect: Rect::new(376, 690, 110, 30),
    },
    MenuButtonSpec {
        name: "auto",
        rect: Rect::new(491, 690, 121, 30),
    },
    MenuButtonSpec {
        name: "skip",
        rect: Rect::new(614, 690, 128, 30),
    },
    MenuButtonSpec {
        name: "voice",
        rect: Rect::new(746, 690, 112, 30),
    },
    MenuButtonSpec {
        name: "transparency",
        rect: Rect::new(870, 690, 108, 30),
    },
    MenuButtonSpec {
        name: "likability",
        rect: Rect::new(994, 690, 126, 30),
    },
    MenuButtonSpec {
        name: "stop_title",
        rect: Rect::new(1125, 690, 87, 30),
    },
    MenuButtonSpec {
        name: "hide",
        rect: Rect::new(1241, 690, 28, 30),
    },
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaveLoadGeometry {
    pub base: Rect,
    pub normal_tab: Rect,
    pub quick_tab: Option<Rect>,
    pub auto_tab: Rect,
    pub switch_button: Rect,
    pub delete_all: Option<Rect>,
    pub save_confirm: Rect,
    pub load_confirm: Rect,
    pub accept_button: Rect,
    pub cancel_button: Rect,
}

pub const SAVE_LOAD_V57: SaveLoadGeometry = SaveLoadGeometry {
    base: FULLSCREEN_BASE,
    normal_tab: Rect::new(16, 128, 125, 125),
    quick_tab: Some(Rect::new(16, 278, 125, 125)),
    auto_tab: Rect::new(16, 428, 125, 125),
    switch_button: Rect::new(7, 567, 140, 140),
    delete_all: Some(Rect::new(1131, 98, 140, 140)),
    save_confirm: Rect::new(377, 113, 556, 416),
    load_confirm: Rect::new(377, 115, 556, 414),
    accept_button: Rect::new(429, 455, 208, 53),
    cancel_button: Rect::new(663, 455, 208, 53),
};

pub const SAVE_LOAD_V58: SaveLoadGeometry = SaveLoadGeometry {
    base: FULLSCREEN_BASE,
    normal_tab: Rect::new(0, 166, 131, 105),
    quick_tab: None,
    auto_tab: Rect::new(0, 412, 131, 105),
    switch_button: Rect::new(12, 634, 263, 77),
    delete_all: None,
    save_confirm: Rect::new(377, 113, 556, 416),
    load_confirm: Rect::new(377, 115, 556, 414),
    accept_button: Rect::new(429, 455, 208, 53),
    cancel_button: Rect::new(663, 455, 208, 53),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ConfirmationGeometry {
    pub dim: Rect,
    pub small_prompt: Rect,
    pub large_prompt: Rect,
    pub prompt_strip_approx: Rect,
    pub yes_button: Rect,
    pub no_button: Rect,
    pub yes_cursor: Rect,
    pub no_cursor: Rect,
    pub ok_button: Rect,
    pub ok_cursor: Rect,
    pub separator: Rect,
}

pub const CONFIRMATION_FULL_V57: ConfirmationGeometry = ConfirmationGeometry {
    dim: FULLSCREEN_BASE,
    small_prompt: Rect::new(407, 316, 475, 105),
    large_prompt: Rect::new(289, 264, 711, 157),
    prompt_strip_approx: Rect::new(494, 327, 315, 27),
    yes_button: Rect::new(524, 365, 63, 29),
    no_button: Rect::new(684, 364, 94, 30),
    yes_cursor: Rect::new(485, 355, 141, 48),
    no_cursor: Rect::new(663, 355, 141, 48),
    ok_button: Rect::new(579, 369, 131, 38),
    ok_cursor: Rect::new(574, 364, 141, 48),
    separator: Rect::new(626, 364, 17, 31),
};

pub const CONFIRMATION_FULL_V58: ConfirmationGeometry = ConfirmationGeometry {
    dim: FULLSCREEN_BASE,
    small_prompt: Rect::new(399, 298, 491, 122),
    large_prompt: Rect::new(289, 253, 701, 173),
    prompt_strip_approx: Rect::new(509, 328, 290, 26),
    yes_button: Rect::new(473, 360, 153, 48),
    no_button: Rect::new(654, 360, 153, 48),
    yes_cursor: Rect::new(473, 360, 153, 48),
    no_cursor: Rect::new(654, 360, 153, 48),
    ok_button: Rect::new(579, 369, 131, 38),
    ok_cursor: Rect::new(574, 364, 141, 48),
    separator: Rect::new(626, 364, 17, 31),
};

pub const CONFIRMATION_V57: (Rect, Rect) = (
    CONFIRMATION_FULL_V57.small_prompt,
    CONFIRMATION_FULL_V57.large_prompt,
);
pub const CONFIRMATION_V58: (Rect, Rect) = (
    CONFIRMATION_FULL_V58.small_prompt,
    CONFIRMATION_FULL_V58.large_prompt,
);

pub fn is_v58_family(version: (u8, u8)) -> bool {
    version >= (5, 8)
}

pub fn geometry_for_version(version: (u8, u8)) -> (Rect, Rect) {
    if is_v58_family(version) {
        CONFIRMATION_V58
    } else {
        CONFIRMATION_V57
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SettingsGeometry {
    pub backdrop: Rect,
    pub top_tabs: [Rect; 4],
    pub exit_button: Rect,
    pub page1: Rect,
    pub page2: Rect,
    pub page3: Rect,
    pub reset_button: Rect,
    pub reset_target: Rect,
    pub page1_toggle_left: Rect,
    pub page1_toggle_right: Rect,
    pub page1_preview: Rect,
    pub page2_top_toggles: [Rect; 4],
    pub page2_second_toggle: Rect,
    pub page2_bottom_toggles: [Rect; 2],
    pub page3_drawing_toggle: Rect,
    pub page3_status_strips: [Rect; 2],
    pub cancel_button: Rect,
    pub cancel_target: Rect,
}

pub const SETTINGS_GEOMETRY_V57: SettingsGeometry = SettingsGeometry {
    backdrop: FULLSCREEN_BASE,
    top_tabs: [
        Rect::new(313, 10, 135, 60),
        Rect::new(460, 10, 135, 60),
        Rect::new(607, 10, 135, 60),
        Rect::new(755, 10, 135, 60),
    ],
    exit_button: Rect::new(1013, 7, 260, 54),
    page1: Rect::new(65, 126, 1149, 520),
    page2: Rect::new(68, 125, 1191, 502),
    page3: Rect::new(65, 165, 1187, 484),
    reset_button: Rect::new(1029, 71, 249, 102),
    reset_target: Rect::new(1029, 71, 235, 89),
    page1_toggle_left: Rect::new(929, 377, 116, 27),
    page1_toggle_right: Rect::new(1065, 377, 116, 27),
    page1_preview: Rect::new(738, 451, 448, 183),
    page2_top_toggles: [
        Rect::new(570, 193, 126, 31),
        Rect::new(702, 193, 126, 31),
        Rect::new(835, 193, 211, 31),
        Rect::new(1055, 193, 190, 31),
    ],
    page2_second_toggle: Rect::new(570, 233, 300, 31),
    page2_bottom_toggles: [Rect::new(577, 562, 155, 34), Rect::new(772, 562, 211, 34)],
    page3_drawing_toggle: Rect::new(283, 276, 288, 30),
    page3_status_strips: [Rect::new(0, 0, 560, 37), Rect::new(0, 0, 559, 86)],
    cancel_button: Rect::new(1075, 653, 202, 64),
    cancel_target: Rect::new(1072, 651, 207, 68),
};

pub const SETTINGS_GEOMETRY_V58: SettingsGeometry = SettingsGeometry {
    page2: Rect::new(67, 125, 1192, 502),
    ..SETTINGS_GEOMETRY_V57
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogGeometry {
    pub base: Rect,
    pub text_frame: Rect,
    pub scroll_up: Rect,
    pub scroll_down: Rect,
    pub scroll_cursor_size: (i32, i32),
    /// Four runtime row frame instances: `(225,42)+i*(0,161)`, `831x151`.
    pub row_frames: [Rect; 4],
    /// Four runtime row text surfaces: `(285,62)+i*(0,161)`, `716x112`.
    pub row_text_surfaces: [Rect; 4],
    /// Four runtime per-row voice replay buttons: `(246,56)+i*(0,161)`, `40x32`.
    pub voice_buttons: [Rect; 4],
    /// Baked scrollbar track rectangle `(1133,99,20,520)`.
    pub scroll_track: Rect,
    /// Cursor vertical travel on the track (`520 - 65 = 455`).
    pub scroll_cursor_travel: i32,
}

pub const LOG_GEOMETRY: LogGeometry = LogGeometry {
    base: FULLSCREEN_BASE,
    text_frame: Rect::new(0, 0, 831, 151),
    scroll_up: Rect::new(1120, 38, 45, 38),
    scroll_down: Rect::new(1120, 642, 45, 38),
    scroll_cursor_size: (20, 65),
    row_frames: [
        Rect::new(225, 42, 831, 151),
        Rect::new(225, 203, 831, 151),
        Rect::new(225, 364, 831, 151),
        Rect::new(225, 525, 831, 151),
    ],
    row_text_surfaces: [
        Rect::new(285, 62, 716, 112),
        Rect::new(285, 223, 716, 112),
        Rect::new(285, 384, 716, 112),
        Rect::new(285, 545, 716, 112),
    ],
    voice_buttons: [
        Rect::new(246, 56, 40, 32),
        Rect::new(246, 217, 40, 32),
        Rect::new(246, 378, 40, 32),
        Rect::new(246, 539, 40, 32),
    ],
    scroll_track: Rect::new(1133, 99, 20, 520),
    scroll_cursor_travel: 455,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TitleGeometry {
    pub menu_buttons: [Rect; 6],
    pub initial_settings_panel: Rect,
    pub initial_settings_fields_approx: Rect,
}

pub const TITLE_GEOMETRY: TitleGeometry = TitleGeometry {
    menu_buttons: [
        Rect::new(0, 262, 277, 59),
        Rect::new(0, 325, 277, 59),
        Rect::new(0, 394, 277, 62),
        Rect::new(0, 463, 277, 63),
        Rect::new(0, 534, 277, 65),
        Rect::new(0, 602, 277, 66),
    ],
    initial_settings_panel: Rect::new(260, 212, 748, 291),
    initial_settings_fields_approx: Rect::new(346, 386, 487, 55),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GalleryGeometry {
    pub music_title_panel: Rect,
    pub music_list_frame_size: (i32, i32),
    pub music_playback_toggle: Rect,
    pub cg_side_frame: Rect,
    pub cg_page_step_approx: Rect,
}

pub const GALLERY_GEOMETRY: GalleryGeometry = GalleryGeometry {
    music_title_panel: Rect::new(111, 156, 794, 441),
    music_list_frame_size: (504, 48),
    music_playback_toggle: Rect::new(409, 10, 33, 27),
    cg_side_frame: Rect::new(1011, 107, 238, 533),
    cg_page_step_approx: Rect::new(1073, 574, 64, 10),
};

/// Build-D likability/status screen geometry (1280x720 logical
/// canvas). Page indices: 0 overview, 1..4 character detail, 5 other/group.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LikabilityGeometry {
    pub base: Rect,
    pub overview_overlay: Rect,
    pub detail_bases: [Rect; 4],
    pub other_base: Rect,
    pub memo_tabs: [Rect; 5],
    pub return_button: Rect,
    pub close_button: Rect,
    pub item_icon: Rect,
    pub important_rows: [Rect; 4],
    pub important_labels: [Rect; 4],
    pub gauge_digit_size: (i32, i32),
}

pub const LIKABILITY_GEOMETRY: LikabilityGeometry = LikabilityGeometry {
    base: FULLSCREEN_BASE,
    overview_overlay: Rect::new(27, 15, 1228, 705),
    detail_bases: [
        Rect::new(0, 36, 1255, 684),
        Rect::new(12, 36, 1243, 684),
        Rect::new(5, 36, 1250, 684),
        Rect::new(12, 16, 1243, 704),
    ],
    other_base: Rect::new(4, 25, 1251, 695),
    memo_tabs: [
        Rect::new(1047, 330, 213, 53),
        Rect::new(1047, 383, 213, 53),
        Rect::new(1047, 436, 213, 53),
        Rect::new(1047, 489, 213, 53),
        Rect::new(1047, 542, 213, 53),
    ],
    return_button: Rect::new(1056, 146, 194, 109),
    close_button: Rect::new(1095, 619, 122, 45),
    item_icon: Rect::new(1119, 153, 69, 83),
    important_rows: [
        Rect::new(475, 439, 426, 22),
        Rect::new(475, 489, 506, 22),
        Rect::new(474, 537, 362, 45),
        Rect::new(475, 599, 400, 45),
    ],
    important_labels: [
        Rect::new(669, 441, 47, 20),
        Rect::new(669, 491, 47, 20),
        Rect::new(669, 550, 47, 20),
        Rect::new(669, 612, 47, 20),
    ],
    gauge_digit_size: (32, 38),
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UiGeometry {
    pub version_family: &'static str,
    pub message_window: Rect,
    pub choice_strip: Rect,
    pub menu_bar: Rect,
    pub command_strip: Rect,
    pub transparency_popup: Rect,
    pub save_load: SaveLoadGeometry,
    pub confirmation: ConfirmationGeometry,
    pub settings: SettingsGeometry,
    pub log: LogGeometry,
    pub title: TitleGeometry,
    pub gallery: GalleryGeometry,
    pub likability: LikabilityGeometry,
}

pub const UI_GEOMETRY_V57: UiGeometry = UiGeometry {
    version_family: "A/B v5.7",
    message_window: MESSAGE_WINDOW,
    choice_strip: CHOICE_STRIP,
    menu_bar: MENU_BAR,
    command_strip: COMMAND_STRIP_BOUNDS,
    transparency_popup: TRANSPARENCY_POPUP,
    save_load: SAVE_LOAD_V57,
    confirmation: CONFIRMATION_FULL_V57,
    settings: SETTINGS_GEOMETRY_V57,
    log: LOG_GEOMETRY,
    title: TITLE_GEOMETRY,
    gallery: GALLERY_GEOMETRY,
    likability: LIKABILITY_GEOMETRY,
};

pub const UI_GEOMETRY_V58: UiGeometry = UiGeometry {
    version_family: "C/D v5.8",
    message_window: MESSAGE_WINDOW,
    choice_strip: CHOICE_STRIP,
    menu_bar: MENU_BAR,
    command_strip: COMMAND_STRIP_BOUNDS,
    transparency_popup: TRANSPARENCY_POPUP,
    save_load: SAVE_LOAD_V58,
    confirmation: CONFIRMATION_FULL_V58,
    settings: SETTINGS_GEOMETRY_V58,
    log: LOG_GEOMETRY,
    title: TITLE_GEOMETRY,
    gallery: GALLERY_GEOMETRY,
    likability: LIKABILITY_GEOMETRY,
};

pub fn ui_geometry_for_version(version: (u8, u8)) -> UiGeometry {
    if is_v58_family(version) {
        UI_GEOMETRY_V58
    } else {
        UI_GEOMETRY_V57
    }
}

pub fn ui_geometry_map_for_version(version: (u8, u8)) -> BTreeMap<&'static str, Rect> {
    let geometry = ui_geometry_for_version(version);
    let mut map = BTreeMap::new();
    map.insert("message_window", geometry.message_window);
    map.insert("choice_strip", geometry.choice_strip);
    map.insert("menu_bar", geometry.menu_bar);
    map.insert("command_strip", geometry.command_strip);
    map.insert("transparency_popup", geometry.transparency_popup);
    map.insert("save_load_base", geometry.save_load.base);
    map.insert("save_load_normal_tab", geometry.save_load.normal_tab);
    map.insert("save_load_auto_tab", geometry.save_load.auto_tab);
    map.insert("save_load_switch", geometry.save_load.switch_button);
    map.insert("confirmation_small", geometry.confirmation.small_prompt);
    map.insert("confirmation_large", geometry.confirmation.large_prompt);
    map.insert("confirmation_yes", geometry.confirmation.yes_button);
    map.insert("confirmation_no", geometry.confirmation.no_button);
    map.insert("settings_backdrop", geometry.settings.backdrop);
    map.insert("settings_page1", geometry.settings.page1);
    map.insert("settings_page2", geometry.settings.page2);
    map.insert("settings_page3", geometry.settings.page3);
    map.insert("log_base", geometry.log.base);
    map.insert("log_text_frame", geometry.log.text_frame);
    map.insert("title_panel", geometry.title.initial_settings_panel);
    map.insert("music_title_panel", geometry.gallery.music_title_panel);
    map.insert("cg_side_frame", geometry.gallery.cg_side_frame);
    map.insert("likability_base", geometry.likability.base);
    map.insert("confirmation_ok", geometry.confirmation.ok_button);
    map.insert("confirmation_separator", geometry.confirmation.separator);
    map.insert("save_load_accept", geometry.save_load.accept_button);
    map.insert("save_load_cancel", geometry.save_load.cancel_button);
    map.insert("log_scroll_up", geometry.log.scroll_up);
    map.insert("log_scroll_down", geometry.log.scroll_down);
    map.insert("log_scroll_track", geometry.log.scroll_track);
    map.insert("log_row_frame_0", geometry.log.row_frames[0]);
    map.insert("log_row_text_0", geometry.log.row_text_surfaces[0]);
    map.insert("log_voice_button_0", geometry.log.voice_buttons[0]);
    for button in COMMAND_BUTTONS {
        map.insert(button.name, button.rect);
    }
    map
}

pub fn ui_geometry() -> BTreeMap<&'static str, Rect> {
    ui_geometry_map_for_version((5, 7))
}

fn py_round(value: f64) -> i32 {
    value.round_ties_even() as i32
}

pub fn scaled_rect(rect: Rect, width: i32, height: i32) -> Rect {
    let x = py_round(rect.x as f64 * width as f64 / 1280.0);
    let y = py_round(rect.y as f64 * height as f64 / 720.0);
    let w = py_round(rect.width as f64 * width as f64 / 1280.0).max(0);
    let h = py_round(rect.height as f64 * height as f64 / 720.0).max(0);
    Rect::new(x, y, w, h)
}

/// The amount to subtract from alpha for a transparency percentage:
/// `floor(value * 256 / 100)`, kept within 0..255.
pub fn stored_transparency_alpha(value: i32) -> i32 {
    if value < 0 {
        return 0;
    }
    (((i64::from(value) * 256) / 100).clamp(0, 255)) as i32
}

/// `透過率` is a percentage of transparency: the amount above is subtracted
/// from the source alpha, stopping at 0. A negative value changes nothing.
pub fn subtract_transparency(src_alpha: u8, transparency: i32) -> u8 {
    if transparency < 0 {
        return src_alpha;
    }
    let stored = stored_transparency_alpha(transparency) as u8;
    src_alpha.saturating_sub(stored)
}

/// Effective opacity for an opaque source pixel at the given transparency
/// percentage (65 -> stored 166 -> alpha 89; 40 -> stored 102 -> 153;
/// 60 -> stored 153 -> 102).
pub fn effective_transparency_alpha(transparency: i32) -> u8 {
    subtract_transparency(255, transparency)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UITheme {
    pub text_color: Rgb,
    pub read_text_color: Rgb,
    pub name_text_color: Rgb,
    pub name_decoration_color: Option<Rgb>,
    pub choice_text_color: Rgb,
    pub selected_choice_color: Rgb,
    pub choice_decoration_color: Rgb,
    pub choice_decoration_present: bool,
    pub window_background_color: Rgb,
    pub alternate_window_background_color: Rgb,
    pub text_shadow: bool,
    pub text_anti_aliasing: bool,
    pub choice_text2_color: Option<Rgb>,
    pub selected_choice2_color: Option<Rgb>,
    pub main_transparency: i32,
    pub second_transparency: i32,
    /// Optional exact raw stored subtraction bytes retained while the popup
    /// is being dragged (or applied from config), so rendering does not lose
    /// a step to the percent round-trip.
    pub main_transparency_stored: Option<i32>,
    pub second_transparency_stored: Option<i32>,
    pub choice_transparency: i32,
    pub colors_from_settings: bool,
    pub transparencies_from_settings: bool,
}

impl Default for UITheme {
    fn default() -> Self {
        Self {
            text_color: [255, 255, 255],
            read_text_color: [245, 255, 99],
            name_text_color: [255, 255, 255],
            name_decoration_color: None,
            choice_text_color: [255, 255, 255],
            selected_choice_color: [247, 101, 197],
            choice_decoration_color: [0, 0, 0],
            choice_decoration_present: true,
            window_background_color: [255, 255, 255],
            alternate_window_background_color: [255, 255, 255],
            text_shadow: true,
            text_anti_aliasing: true,
            choice_text2_color: None,
            selected_choice2_color: None,
            main_transparency: 65,
            second_transparency: 40,
            main_transparency_stored: None,
            second_transparency_stored: None,
            choice_transparency: 60,
            colors_from_settings: false,
            transparencies_from_settings: false,
        }
    }
}

impl UITheme {
    /// Effective alpha for an opaque source after subtracting the stored
    /// transparency amount (see `stored_transparency_alpha`).
    pub fn scale_by_alpha(&self, transparency: i32) -> u8 {
        effective_transparency_alpha(transparency)
    }

    pub fn rgba(&self, color: Rgb, transparency: Option<i32>) -> Rgba {
        let alpha = match transparency {
            None => 255,
            Some(value) => effective_transparency_alpha(value),
        };
        [color[0], color[1], color[2], alpha]
    }

    /// Exact stored subtraction byte for the primary/secondary message window.
    pub fn message_window_stored_transparency(&self, secondary: bool) -> i32 {
        if secondary {
            self.second_transparency_stored
                .unwrap_or_else(|| stored_transparency_alpha(self.second_transparency))
                .clamp(0, 255)
        } else {
            self.main_transparency_stored
                .unwrap_or_else(|| stored_transparency_alpha(self.main_transparency))
                .clamp(0, 255)
        }
    }

    pub fn set_message_window_raw_transparency(&mut self, secondary: bool, raw: i32) {
        let raw = raw.clamp(0, 255);
        let percent = transparency_percent_from_raw(raw);
        if secondary {
            self.second_transparency_stored = Some(raw);
            self.second_transparency = percent;
        } else {
            self.main_transparency_stored = Some(raw);
            self.main_transparency = percent;
        }
    }
}

fn iter_setting_values(tag: Option<&SettingsNode>) -> Vec<(String, String)> {
    fn collect(tag: &SettingsNode, out: &mut Vec<(String, String)>) {
        for (k, v) in &tag.values {
            out.push((k.clone(), v.clone()));
        }
        for child in &tag.children {
            collect(child, out);
        }
    }
    let mut out = Vec::new();
    if let Some(tag) = tag {
        collect(tag, &mut out);
    }
    out
}

pub fn parse_rgb(value: &str) -> Option<Rgb> {
    let text = value.trim();
    let lower = text.to_ascii_lowercase();
    if !lower.starts_with("rgb(") || !lower.ends_with(')') {
        return None;
    }
    let inner = &text[4..text.len() - 1];
    let parts: Vec<&str> = inner.split(',').collect();
    if parts.len() != 3 {
        return None;
    }
    let mut out = [0u8; 3];
    for (i, part) in parts.iter().enumerate() {
        let number: i32 = part.trim().parse().ok()?;
        if !(0..=255).contains(&number) {
            return None;
        }
        out[i] = number as u8;
    }
    Some(out)
}

fn direct_child<'a>(node: &'a SettingsNode, name: &str) -> Option<&'a SettingsNode> {
    node.children.iter().find(|child| child.name == name)
}

fn colour_at_path(root: &SettingsNode, path: &[&str]) -> Option<Rgb> {
    let mut node = root;
    for name in path {
        node = direct_child(node, name)?;
    }
    let value = node
        .values
        .iter()
        .find(|(key, _)| key == "Value")
        .map(|(_, value)| value.as_str())?;
    parse_rgb(value)
}

fn transparency_role_from_key(key: &str) -> Option<&'static str> {
    let lowered = key.to_lowercase();
    if lowered.contains("choice") {
        return Some("choice_transparency");
    }
    if lowered.contains("second") || lowered.contains("sub") || lowered.contains("name") {
        return Some("second_transparency");
    }
    if lowered.contains("main") || lowered.contains("window") || lowered.contains("message") {
        return Some("main_transparency");
    }
    if lowered.contains("trans") || lowered.contains("alpha") {
        return Some("main_transparency");
    }
    None
}

fn set_color_role(theme: &mut UITheme, role: &str, color: Rgb) {
    match role {
        "text_color" => theme.text_color = color,
        "read_text_color" => theme.read_text_color = color,
        "name_text_color" => theme.name_text_color = color,
        "name_decoration_color" => theme.name_decoration_color = Some(color),
        "choice_text_color" => theme.choice_text_color = color,
        "selected_choice_color" => theme.selected_choice_color = color,
        "choice_decoration_color" => theme.choice_decoration_color = color,
        "window_background_color" => theme.window_background_color = color,
        "choice_text2_color" => theme.choice_text2_color = Some(color),
        "selected_choice2_color" => theme.selected_choice2_color = Some(color),
        _ => {}
    }
}

fn set_transparency_role(theme: &mut UITheme, role: &str, value: i32) {
    match role {
        "main_transparency" => theme.main_transparency = value,
        "second_transparency" => theme.second_transparency = value,
        "choice_transparency" => theme.choice_transparency = value,
        _ => {}
    }
}

pub fn extract_ui_theme(params: &ParamsFile) -> UITheme {
    let mut theme = UITheme::default();
    if params.version >= (5, 8) {
        theme.choice_text2_color = Some([0, 0, 0]);
        theme.selected_choice2_color = Some([247, 130, 88]);
    }
    let mut assigned_roles: HashSet<&'static str> = HashSet::new();
    let mut choice_text_present = false;
    let mut selected_choice_present = false;
    // A params file without a 選択肢飾り色 colour node has no choice shadow.
    theme.choice_decoration_present = false;
    if let Some(root) = params.colour_tree.as_ref().filter(|node| node.name == "カラー設定") {
        let mut assign = |path: &[&str], role: &'static str| {
            let Some(color) = colour_at_path(root, path) else {
                return;
            };
            if !assigned_roles.insert(role) {
                return;
            }
            set_color_role(&mut theme, role, color);
            if role == "choice_text_color" {
                choice_text_present = true;
            }
            if role == "selected_choice_color" {
                selected_choice_present = true;
            }
            if role == "choice_decoration_color" {
                theme.choice_decoration_present = true;
            }
        };
        assign(&["可変設定", "文字色"], "text_color");
        assign(&["可変設定", "既読色"], "read_text_color");
        assign(&["選択肢文字色"], "choice_text_color");
        assign(&["既選択文字色"], "selected_choice_color");
        assign(&["選択肢飾り色"], "choice_decoration_color");
        assign(&["ウィンドウ背景色"], "window_background_color");
        assign(&["選択肢文字色2"], "choice_text2_color");
        assign(&["既選択文字色2"], "selected_choice2_color");
    }
    if !choice_text_present && !selected_choice_present {
        theme.choice_text_color = [255, 255, 255];
        theme.selected_choice_color = [255, 255, 255];
    } else if !choice_text_present {
        theme.choice_text_color = theme.selected_choice_color;
    } else if !selected_choice_present {
        theme.selected_choice_color = theme.choice_text_color;
    }
    theme.colors_from_settings = !assigned_roles.is_empty();

    let mut assigned_transparency: HashSet<&'static str> = HashSet::new();
    let mut unused_transparency: Vec<i32> = Vec::new();
    for (key, value) in iter_setting_values(params.window_tree.as_ref()) {
        let text = value.trim();
        if text.is_empty() || !text.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        let Ok(number) = text.parse::<i32>() else {
            continue;
        };
        match transparency_role_from_key(&key) {
            Some(role) if !assigned_transparency.contains(role) => {
                set_transparency_role(&mut theme, role, number);
                assigned_transparency.insert(role);
            }
            _ => unused_transparency.push(number),
        }
    }
    let transparency_order = [
        "main_transparency",
        "second_transparency",
        "choice_transparency",
    ];
    let mut transparency_index = 0usize;
    for role in transparency_order {
        if assigned_transparency.contains(role) {
            continue;
        }
        if transparency_index < unused_transparency.len() {
            set_transparency_role(&mut theme, role, unused_transparency[transparency_index]);
            assigned_transparency.insert(role);
            transparency_index += 1;
        }
    }
    theme.transparencies_from_settings = !assigned_transparency.is_empty();
    theme
}
