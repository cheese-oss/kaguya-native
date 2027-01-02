use super::*;

/// Scale content into target preserving aspect ratio; return `(x, y, w, h)`.
pub fn letterbox_rect(
    content_width: i32,
    content_height: i32,
    target_width: i32,
    target_height: i32,
) -> (i32, i32, i32, i32) {
    if content_width <= 0 || content_height <= 0 || target_width <= 0 || target_height <= 0 {
        return (0, 0, 0, 0);
    }
    let scale = (target_width as f64 / content_width as f64)
        .min(target_height as f64 / content_height as f64);
    let width = ((content_width as f64 * scale).round_ties_even() as i32).clamp(1, target_width);
    let height = ((content_height as f64 * scale).round_ties_even() as i32).clamp(1, target_height);
    let x = (target_width - width) / 2;
    let y = (target_height - height) / 2;
    (x, y, width, height)
}

/// Return pause-box rect, selectable option regions and text scale.
pub fn pause_overlay_layout(
    width: i32,
    height: i32,
    options: &[String],
) -> (Rect, Vec<MenuHitRegion>, i32) {
    let width = width.max(1);
    let height = height.max(1);
    let (box_w, box_h) = if width >= 160 && height >= 120 {
        (
            (width - 8).min(200.max((width as f64 * 0.36) as i32)),
            (height - 8).min(120.max((height as f64 * 0.34) as i32)),
        )
    } else {
        (width, height)
    };
    let box_ = Rect::new((width - box_w) / 2, (height - box_h) / 2, box_w, box_h);
    let scale = if width.min(height) < 64 {
        1
    } else {
        (width / 320).min(height / 180).min(2).max(1)
    };
    let title_scale = scale.max(1);
    let mut line_height = 10.max(9 * title_scale);
    let option_top = box_.y + (18 * title_scale).max(box_.height / 2);
    let max_rows_height = (box_.bottom() - option_top).max(1);
    if line_height * options.len() as i32 > max_rows_height {
        line_height = (max_rows_height / options.len().max(1) as i32).max(1);
    }
    let mut regions = Vec::new();
    for (index, option) in options.iter().enumerate() {
        regions.push(MenuHitRegion {
            index: index as i32,
            label: option.clone(),
            rect: Rect::new(
                box_.x + (box_.width / 8).max(1),
                option_top + index as i32 * line_height,
                (box_.width * 3 / 4).max(1),
                line_height,
            ),
        });
    }
    (box_, regions, title_scale)
}

/// Layout for the system/backlog/config menu with scrolling.
pub fn system_overlay_layout(
    width: i32,
    height: i32,
    options: &[String],
    selected: usize,
    scroll: usize,
) -> (Rect, Vec<MenuHitRegion>, i32, usize) {
    let width = width.max(1);
    let height = height.max(1);
    let scale = if width.min(height) < 64 {
        1
    } else {
        (width / 320).min(height / 180).min(2).max(1)
    };
    let margin_x = (width / 16).max(4);
    let margin_y = (height / 12).max(4);
    let box_ = Rect::new(
        margin_x,
        margin_y,
        (width - margin_x * 2).max(1),
        (height - margin_y * 2).max(1),
    );
    let title_height = 18 * scale;
    let line_height = (11 * scale).max(10).min((box_.height / 8).max(10));
    let option_top = box_.y + title_height;
    let footer_reserve = (26 * scale).min(box_.height / 3);
    let visible_rows =
        (((box_.bottom() - option_top - footer_reserve - 4) / line_height).max(1)) as usize;
    let mut start = scroll.min(options.len().saturating_sub(visible_rows));
    if options.is_empty() {
        return (box_, Vec::new(), scale, 0);
    }
    let selected = selected.min(options.len() - 1);
    if selected < start {
        start = selected;
    } else if selected >= start + visible_rows {
        start = selected + 1 - visible_rows;
    }
    if options.len() > visible_rows {
        start = start.min(options.len() - visible_rows);
    } else {
        start = 0;
    }
    let mut regions = Vec::new();
    for (visible_index, option_index) in
        (start..options.len().min(start + visible_rows)).enumerate()
    {
        regions.push(MenuHitRegion {
            index: option_index as i32,
            label: options[option_index].clone(),
            rect: Rect::new(
                box_.x + (box_.width / 10).max(2),
                option_top + visible_index as i32 * line_height,
                (box_.width * 4 / 5).max(1),
                line_height,
            ),
        });
    }
    (box_, regions, scale, start)
}

/// Layout for the confirmation modal using the save/overwrite
/// frame (`556x416 @ (377,113)`) and accept/cancel button (`208x53`) geometry.
pub fn save_confirm_overlay_layout(
    width: i32,
    height: i32,
    version: (u8, u8),
    options: &[String],
    selected: usize,
) -> (Rect, Vec<MenuHitRegion>, i32) {
    let width = width.max(1);
    let height = height.max(1);
    let scale = if width.min(height) < 64 {
        1
    } else {
        (width / 320).min(height / 180).min(2).max(1)
    };
    let geometry = ui_geometry_for_version(version);
    let frame = scaled_rect(geometry.save_load.save_confirm, width, height);
    let buttons = [
        scaled_rect(geometry.save_load.accept_button, width, height),
        scaled_rect(geometry.save_load.cancel_button, width, height),
    ];
    let mut regions = Vec::new();
    for (index, option) in options.iter().enumerate() {
        let rect = buttons.get(index).copied().unwrap_or_else(|| {
            let w = (frame.width * 2 / 5).max(1);
            let h = (frame.height / 5).max(1);
            let x = frame.x + (frame.width * (index as i32 % 2)) / 2 + (frame.width - w) / 4;
            Rect::new(x, frame.bottom() - h - 2, w, h)
        });
        regions.push(MenuHitRegion {
            index: index as i32,
            label: option.clone(),
            rect,
        });
    }
    let _ = selected;
    (frame, regions, scale)
}

/// Generic Yes/No confirmation layout (small frame, role prompt
/// strip, pink/blue yes/no buttons). Used by title-return, selection-exit and
/// legacy generic confirmation prompts; never the 556x413 save family.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GenericConfirmLayout {
    pub frame: Rect,
    pub prompt: Option<Rect>,
    pub yes: Rect,
    pub no: Rect,
}

pub const GENERIC_CONFIRM_SMALL_FRAME: Rect = Rect::new(399, 298, 491, 122);
pub const GENERIC_CONFIRM_LARGE_FRAME: Rect = Rect::new(289, 253, 701, 173);
pub const GENERIC_CONFIRM_YES_RECT: Rect = Rect::new(473, 360, 153, 48);
pub const GENERIC_CONFIRM_NO_RECT: Rect = Rect::new(654, 360, 153, 48);

pub fn generic_confirm_overlay_layout(
    width: i32,
    height: i32,
    prompt_role: Option<&str>,
    large: bool,
) -> GenericConfirmLayout {
    let width = width.max(1);
    let height = height.max(1);
    let frame = scaled_rect(
        if large {
            GENERIC_CONFIRM_LARGE_FRAME
        } else {
            GENERIC_CONFIRM_SMALL_FRAME
        },
        width,
        height,
    );
    let prompt = prompt_role
        .and_then(crate::ui_labels::confirm_prompt_expected_geometry)
        .map(|g| {
            scaled_rect(
                Rect::new(g.origin_x, g.origin_y, g.width, g.height),
                width,
                height,
            )
        });
    GenericConfirmLayout {
        frame,
        prompt,
        yes: scaled_rect(GENERIC_CONFIRM_YES_RECT, width, height),
        no: scaled_rect(GENERIC_CONFIRM_NO_RECT, width, height),
    }
}

pub fn generic_confirm_hits(
    width: i32,
    height: i32,
    prompt_role: Option<&str>,
    options: &[String],
    _selected: usize,
) -> (GenericConfirmLayout, Vec<MenuHitRegion>) {
    let layout = generic_confirm_overlay_layout(width, height, prompt_role, false);
    let mut regions = Vec::new();
    if let Some(label) = options.first() {
        regions.push(MenuHitRegion {
            index: 0,
            label: label.clone(),
            rect: layout.yes,
        });
    }
    if let Some(label) = options.get(1) {
        regions.push(MenuHitRegion {
            index: 1,
            label: label.clone(),
            rect: layout.no,
        });
    }
    (layout, regions)
}

/// One on-screen likability text item and its measured content box, used by
/// layout/overlap checks to verify fitted labels stay inside their geometry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LikabilityTextRegion {
    pub role: String,
    pub text: String,
    pub bounds: Rect,
    pub content: Rect,
}

/// Layout for the music gallery using the music-gallery anchors:
/// title panel `794x441 @ (111,156)`, list selection frame size `504x48`,
/// playback toggle `33x27 @ (409,10)`. Row stacking/track routing remain
/// unknown clean-room placeholders.
pub fn music_overlay_layout(
    width: i32,
    height: i32,
    options: &[String],
    selected: usize,
) -> (Rect, Vec<MenuHitRegion>, Rect, i32) {
    let width = width.max(1);
    let height = height.max(1);
    let scale = if width.min(height) < 64 {
        1
    } else {
        (width / 320).min(height / 180).min(2).max(1)
    };
    let panel = scaled_rect(GALLERY_GEOMETRY.music_title_panel, width, height);
    let toggle = scaled_rect(GALLERY_GEOMETRY.music_playback_toggle, width, height);
    let (list_w, list_h) = GALLERY_GEOMETRY.music_list_frame_size;
    let row_w = ((list_w as i64 * width as i64) / 1280).max(1) as i32;
    let row_h = ((list_h as i64 * height as i64) / 720).max(1) as i32;
    let gap = (2 * scale).max(1);
    let rows = options.len().max(1) as i32;
    let total = rows * row_h + (rows - 1).max(0) * gap;
    let start_y = panel.y + ((panel.height - total) / 2).max((8 * scale).max(2));
    let x = panel.x + (panel.width - row_w).max(0) / 2;
    let mut regions = Vec::new();
    let selected = selected.min(options.len().saturating_sub(1));
    for (index, option) in options.iter().enumerate() {
        regions.push(MenuHitRegion {
            index: index as i32,
            label: option.clone(),
            rect: Rect::new(x, start_y + index as i32 * (row_h + gap), row_w, row_h),
        });
    }
    let _ = selected;
    (panel, regions, toggle, scale)
}

/// Title-menu button geometry roles: `(start/continue/CG/replay/music/exit)`
/// at 277x59-66, x=0, y=262/325/394/463/534/602. The extra Config entry uses
/// the system-bar settings button rect as a placement fallback.
pub const TITLE_MENU_LABELS: [&str; 7] = [
    "New Game",
    "Continue",
    "CG Gallery",
    "Scene Replay",
    "Music",
    "Exit",
    "Config",
];

/// Layout for the title/main-menu screen. The first six entries use
/// `TITLE_GEOMETRY.menu_buttons`; `Config` is an extra entry placed
/// on the system-bar settings rect.
pub fn title_overlay_layout(
    width: i32,
    height: i32,
    options: &[String],
    selected: usize,
) -> (Rect, Vec<MenuHitRegion>, i32) {
    let width = width.max(1);
    let height = height.max(1);
    let scale = if width.min(height) < 64 {
        1
    } else {
        (width / 320).min(height / 180).min(2).max(1)
    };
    let panel = scaled_rect(TITLE_GEOMETRY.initial_settings_panel, width, height);
    let mut regions = Vec::new();
    let selected = selected.min(options.len().saturating_sub(1));
    for (index, option) in options.iter().enumerate() {
        let rect = if let Some(button) = TITLE_GEOMETRY.menu_buttons.get(index) {
            scaled_rect(*button, width, height)
        } else {
            let extra = index - TITLE_GEOMETRY.menu_buttons.len();
            // First extra title entry is Config; place it on the
            // system-bar settings button rect.
            let bar_index = if extra == 0 {
                2.min(TOP_MENU_BUTTONS.len() - 1)
            } else {
                extra.min(TOP_MENU_BUTTONS.len() - 1)
            };
            scaled_rect(TOP_MENU_BUTTONS[bar_index].rect, width, height)
        };
        regions.push(MenuHitRegion {
            index: index as i32,
            label: option.clone(),
            rect,
        });
    }
    let _ = selected;
    (panel, regions, scale)
}
