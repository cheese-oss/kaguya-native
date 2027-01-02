#[path = "common/mod.rs"]
mod common;

use std::path::Path;
use std::rc::Rc;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::fonts::TextRenderer;
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::selection::*;
use kaguya_native::ui::Rect;
use kaguya_native::ui_labels::*;
use serde_json::json;

const BAKED: [u8; 4] = [210, 30, 190, 255];
const BAKED_ALT: [u8; 4] = [40, 220, 70, 255];

fn empty_image(w: i32, h: i32, ox: i32, oy: i32) -> Image {
    Image {
        format: "AP-2".into(),
        width: w as usize,
        height: h as usize,
        rgba: vec![0; (w * h * 4) as usize],
        offset_x: ox,
        offset_y: oy,
        positioned: true,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(24),
        diagnostics: Vec::new(),
    }
}

fn px(img: &Image, x: i32, y: i32) -> [u8; 4] {
    let o = ((y * img.width as i32 + x) * 4) as usize;
    [
        img.rgba[o],
        img.rgba[o + 1],
        img.rgba[o + 2],
        img.rgba[o + 3],
    ]
}

fn set_px(img: &mut Image, x: i32, y: i32, c: [u8; 4]) {
    if x < 0 || y < 0 || x >= img.width as i32 || y >= img.height as i32 {
        return;
    }
    let o = ((y * img.width as i32 + x) * 4) as usize;
    img.rgba[o..o + 4].copy_from_slice(&c);
}

fn fill_rect(img: &mut Image, r: Rect, c: [u8; 4]) {
    for y in r.y..r.y + r.height {
        for x in r.x..r.x + r.width {
            set_px(img, x, y, c);
        }
    }
}

fn in_rect(r: Rect, x: i32, y: i32) -> bool {
    x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
}

fn frame_px(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = ((y * frame.width + x) * 4) as usize;
    [
        frame.rgba[o],
        frame.rgba[o + 1],
        frame.rgba[o + 2],
        frame.rgba[o + 3],
    ]
}

fn image_rows(img: &Image) -> Rows {
    (0..img.height)
        .map(|y| {
            (0..img.width)
                .map(|x| px(img, x as i32, y as i32))
                .collect()
        })
        .collect()
}

fn assert_outside_unchanged(orig: &Image, cleaned: &Image, allowed: Rect) {
    assert_eq!(orig.width, cleaned.width);
    assert_eq!(orig.height, cleaned.height);
    for y in 0..orig.height as i32 {
        for x in 0..orig.width as i32 {
            if !in_rect(allowed, x, y) {
                assert_eq!(
                    px(orig, x, y),
                    px(cleaned, x, y),
                    "pixel ({x},{y}) outside clean box changed"
                );
            }
        }
    }
}

fn assert_no_color_in_rect(img: &Image, rect: Rect, color: [u8; 4], label: &str) {
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            if in_rect(rect, x, y) {
                assert_ne!(px(img, x, y), color, "{label}: old pixel at ({x},{y})");
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Card footer fixtures

fn card_is_top(role: &str) -> bool {
    matches!(role, "top_0" | "top_1" | "top_3" | "top_4")
}

fn card_footer_start(role: &str) -> i32 {
    if card_is_top(role) {
        205
    } else {
        128
    }
}

fn card_stripe_rows(role: &str) -> Option<(i32, i32)> {
    match role {
        "top_0" | "top_1" => Some((223, 229)),
        "top_3" | "top_4" => Some((222, 229)),
        _ => None,
    }
}

fn card_stripe_color(role: &str) -> [u8; 4] {
    match role {
        "top_0" => [248, 219, 236, 255],
        "top_1" => [221, 237, 219, 255],
        "top_3" => [250, 238, 207, 255],
        "top_4" => [214, 235, 248, 255],
        _ => [255, 255, 255, 255],
    }
}

fn card_row_bg(role: &str, state: &str, y: i32) -> [u8; 4] {
    let lock = state == "lock";
    if let Some((y0, y1)) = card_stripe_rows(role) {
        if y >= y0 && y <= y1 {
            if lock {
                return if role == "top_3" {
                    [212, 212, 212, 255]
                } else {
                    [205, 205, 205, 255]
                };
            }
            return card_stripe_color(role);
        }
    }
    if lock {
        [225, 225, 225, 255]
    } else {
        [255, 255, 255, 255]
    }
}

fn card_edge_alphas(role: &str) -> (u8, u8, u8) {
    match role {
        "top_0" => (255, 255, 17),
        "top_1" => (30, 240, 17),
        "top_3" => (75, 195, 136),
        "top_4" => (90, 180, 136),
        "bottom_left" => (75, 195, 187),
        "bottom_middle_pre_unlock" | "bottom_middle_unlocked" => (45, 210, 187),
        "bottom_right" => (45, 210, 187),
        _ => (255, 255, 255),
    }
}

fn synth_card(role: &str, state: &str) -> Image {
    let g = selection_expected_geometry(SelectionLabelFamily::Card, role, state).unwrap();
    let w = g.width;
    let h = g.height;
    let mut img = empty_image(w, h, g.origin_x, g.origin_y);
    let footer_start = card_footer_start(role);
    // Interior card art above the separator row.
    fill_rect(&mut img, Rect::new(0, 0, w, footer_start - 1), [40, 80, 120, 255]);
    // Separator/frame row above the footer.
    for x in 0..w {
        set_px(&mut img, x, footer_start - 1, [110, 80, 60, 255]);
    }
    // Footer rows: constant across x per row.
    for y in footer_start..=h - 2 {
        let bg = card_row_bg(role, state, y);
        for x in 0..w {
            set_px(&mut img, x, y, bg);
        }
    }
    // Translucent bottom edge row.
    let (left_a, right_a, bottom_a) = card_edge_alphas(role);
    for x in 0..w {
        set_px(&mut img, x, h - 1, [255, 255, 255, bottom_a]);
    }
    // Edge-alpha columns preserve original alpha; RGB differs from footer.
    for y in 0..h {
        let p = px(&img, 0, y);
        set_px(&mut img, 0, y, [p[0], p[1], p[2], left_a]);
        let p = px(&img, w - 1, y);
        set_px(&mut img, w - 1, y, [p[0], p[1], p[2], right_a]);
    }
    // Synthetic baked text block + white halo/AA inside the state effect box.
    let effect = selection_effect_box(SelectionLabelFamily::Card, role, state).unwrap();
    fill_rect(&mut img, effect, [255, 255, 255, 255]);
    let inner = Rect::new(effect.x + 2, effect.y + 2, effect.width - 4, effect.height - 4);
    fill_rect(&mut img, inner, BAKED);
    let core = Rect::new(effect.x + 4, effect.y + 4, effect.width - 8, effect.height - 8);
    fill_rect(&mut img, core, BAKED_ALT);
    img
}

#[test]
fn selection_card_footer_cleaning_exact_rows_preserves_edges_and_drift() {
    let roles = [
        "top_0",
        "top_1",
        "top_3",
        "top_4",
        "bottom_left",
        "bottom_middle_pre_unlock",
        "bottom_middle_unlocked",
        "bottom_right",
    ];
    for role in roles {
        for state in ["on", "lock", "target", "click"] {
            let raw = synth_card(role, state);
            let clean = selection_clean_box(SelectionLabelFamily::Card, role, &UiLabelBoxes::default()).unwrap();
            let cleaned = clean_selection_card_image(&raw, role, state, &UiLabelBoxes::default())
                .unwrap_or_else(|e| panic!("{role}/{state}: {e}"));
            assert_outside_unchanged(&raw, &cleaned, clean);
            assert_no_color_in_rect(&cleaned, clean, BAKED, &format!("{role}/{state}"));
            assert_no_color_in_rect(&cleaned, clean, BAKED_ALT, &format!("{role}/{state}"));
            // Every clean-box row is reconstructed to the exact row background
            // (white/pastel stripe or lock greyscale).
            for y in clean.y..clean.y + clean.height {
                let expected = card_row_bg(role, state, y);
                for x in clean.x..clean.x + clean.width {
                    assert_eq!(
                        px(&cleaned, x, y),
                        expected,
                        "{role}/{state} ({x},{y}) row background"
                    );
                }
            }
        }
    }

    // State drift: top target/click wider, bottom click == on, pre invariant.
    let on_w = selection_effect_box(SelectionLabelFamily::Card, "top_3", "on").unwrap().width;
    assert!(selection_effect_box(SelectionLabelFamily::Card, "top_3", "target").unwrap().width > on_w);
    assert!(selection_effect_box(SelectionLabelFamily::Card, "top_3", "click").unwrap().width > on_w);
    assert_eq!(
        selection_effect_box(SelectionLabelFamily::Card, "bottom_left", "click"),
        selection_effect_box(SelectionLabelFamily::Card, "bottom_left", "on")
    );
    assert!(
        selection_effect_box(SelectionLabelFamily::Card, "bottom_left", "target").unwrap().width
            > selection_effect_box(SelectionLabelFamily::Card, "bottom_left", "on").unwrap().width
    );
    for state in ["on", "lock", "target", "click"] {
        assert_eq!(
            selection_effect_box(SelectionLabelFamily::Card, "bottom_middle_pre_unlock", state),
            selection_effect_box(SelectionLabelFamily::Card, "bottom_middle_pre_unlock", "on")
        );
    }
    // Default geometry matches the clean boxes.
    assert_eq!(
        selection_default_clean_box(SelectionLabelFamily::Card, "top_0"),
        Some(Rect::new(2, 205, 141, 32))
    );
    assert_eq!(
        selection_default_clean_box(SelectionLabelFamily::Card, "bottom_left"),
        Some(Rect::new(2, 128, 138, 26))
    );
    // Skill-affecting lock grey stripe differs for top_3 and palette is sampled.
    let raw_lock = synth_card("top_3", "lock");
    let cleaned_lock =
        clean_selection_card_image(&raw_lock, "top_3", "lock", &UiLabelBoxes::default()).unwrap();
    let lock_clean = selection_default_clean_box(SelectionLabelFamily::Card, "top_3").unwrap();
    assert_eq!(
        px(
            &cleaned_lock,
            lock_clean.x + 4,
            card_stripe_rows("top_3").unwrap().0
        ),
        [212, 212, 212, 255]
    );
    assert_eq!(px(&cleaned_lock, lock_clean.x + 4, 205), [225, 225, 225, 255]);
}

#[test]
fn selection_top2_noop_and_custom_box_override() {
    let g = selection_expected_geometry(SelectionLabelFamily::Card, "top_2", "on").unwrap();
    let mut raw = empty_image(g.width, g.height, g.origin_x, g.origin_y);
    fill_rect(&mut raw, Rect::new(0, 0, g.width, g.height), [70, 100, 140, 255]);
    fill_rect(&mut raw, Rect::new(60, 80, 56, 56), [230, 180, 90, 255]);
    for state in ["on", "lock", "target", "click"] {
        let cleaned = clean_selection_card_image(&raw, "top_2", state, &UiLabelBoxes::default())
            .unwrap();
        assert_eq!(cleaned.rgba, raw.rgba, "top_2 art must be untouched");
        assert_eq!(selection_default_clean_box(SelectionLabelFamily::Card, "top_2"), None);
        assert_eq!(selection_default_safe_box(SelectionLabelFamily::Card, "top_2", "on"), None);
    }
    let mut boxes = UiLabelBoxes::default();
    boxes
        .selection_cards
        .insert("top_2".into(), Rect::new(20, 150, 120, 40));
    assert_eq!(
        selection_safe_box(SelectionLabelFamily::Card, "top_2", "on", &boxes),
        Some(Rect::new(20, 150, 120, 40))
    );
    assert_eq!(
        selection_safe_box(SelectionLabelFamily::Card, "top_2", "on", &UiLabelBoxes::default()),
        None
    );
}

// ---------------------------------------------------------------------------
// Action fixtures

fn synth_explore(state: &str) -> Image {
    let g = selection_expected_geometry(SelectionLabelFamily::Action, "explore", state).unwrap();
    let mut img = empty_image(g.width, g.height, g.origin_x, g.origin_y);
    // Patterned pink gradient banner.
    for y in 0..g.height {
        for x in 0..g.width {
            let base = if state == "lock" {
                [
                    170 + ((x + y) % 24) as u8,
                    170 + ((x + y) % 24) as u8,
                    170 + ((x + y) % 24) as u8,
                    255,
                ]
            } else {
                [
                    232 + ((x / 16 + y / 5) % 12) as u8,
                    150 + ((y / 7) % 20) as u8,
                    180 + ((x / 11) % 16) as u8,
                    255,
                ]
            };
            set_px(&mut img, x, y, base);
        }
    }
    // Magnifier icon above y=81 and gold/beige frame below y=107.
    fill_rect(&mut img, Rect::new(140, 30, 48, 50), [70, 70, 200, 255]);
    fill_rect(&mut img, Rect::new(0, 108, g.width, g.height - 108), [190, 150, 60, 255]);
    // Art/swirl pixel outside the effect box.
    set_px(&mut img, 50, 95, [250, 240, 120, 255]);
    let effect = selection_effect_box(SelectionLabelFamily::Action, "explore", state).unwrap();
    let y0 = effect.y.max(81);
    fill_rect(
        &mut img,
        Rect::new(effect.x, y0, effect.width, effect.y + effect.height - y0),
        BAKED,
    );
    set_px(&mut img, 60, 50, [246, 127, 147, 255]);
    set_px(&mut img, 163, 75, [136, 129, 153, 255]);
    set_px(&mut img, 280, 100, [207, 77, 109, 255]);
    img
}

fn synth_skip(state: &str) -> Image {
    let g = selection_expected_geometry(SelectionLabelFamily::Action, "skip", state).unwrap();
    let mut img = empty_image(g.width, g.height, g.origin_x, g.origin_y);
    // Transparent outside the rounded pill.
    let pill = Rect::new(10, 5, 107, 53);
    let lock = state == "lock";
    let upper = if lock {
        [200, 200, 200, 255]
    } else {
        [198, 239, 241, 255]
    };
    let lower = if lock {
        [160, 160, 160, 255]
    } else {
        [166, 224, 227, 255]
    };
    fill_rect(&mut img, pill, [255, 255, 255, 255]);
    fill_rect(&mut img, Rect::new(13, 8, 101, 47), upper);
    for y in 39..=54 {
        for x in 13..114 {
            set_px(&mut img, x, y, lower);
        }
    }
    // Curved transition rows 36..38: horizontal gradient between bands.
    for y in 36..=38 {
        for x in 13..=113 {
            let t = (x - 13) as f32 / 100.0;
            let mix = |a: u8, b: u8| -> u8 {
                (a as f32 + (b as f32 - a as f32) * t).round() as u8
            };
            set_px(
                &mut img,
                x,
                y,
                [
                    mix(upper[0], lower[0]),
                    mix(upper[1], lower[1]),
                    mix(upper[2], lower[2]),
                    255,
                ],
            );
        }
    }
    // Play icon occupies x=30..98, y=9..33 (must remain byte-identical).
    fill_rect(&mut img, Rect::new(30, 9, 69, 25), [250, 220, 30, 255]);
    let effect = selection_effect_box(SelectionLabelFamily::Action, "skip", state).unwrap();
    fill_rect(&mut img, effect, BAKED);
    set_px(&mut img, 40, 22, [255, 255, 255, 255]);
    set_px(&mut img, 91, 22, [255, 255, 255, 255]);
    set_px(&mut img, 15, 45, [166, 224, 227, 255]);
    img
}

#[test]
fn selection_action_explore_and_skip_cleanup_preserves_art() {
    for state in ["on", "lock", "target", "click"] {
        for role in ["explore", "skip"] {
            let raw = if role == "explore" {
                synth_explore(state)
            } else {
                synth_skip(state)
            };
            let cleaned =
                clean_selection_action_image(&raw, role, state, &UiLabelBoxes::default())
                    .unwrap_or_else(|e| panic!("{role}/{state}: {e}"));
            let bold = state == "target" || state == "click";
            // Explore's bold states have a larger region, row 108 included.
            let clean = if role == "explore" && bold {
                Rect::new(77, 76, 173, 33)
            } else {
                selection_default_clean_box(SelectionLabelFamily::Action, role).unwrap()
            };
            assert_outside_unchanged(&raw, &cleaned, clean);
            let effect = selection_effect_box(SelectionLabelFamily::Action, role, state).unwrap();
            // Row 108 is only restored in columns 83..235.
            let check = if role == "explore" && bold {
                Rect::new(effect.x, effect.y, effect.width, 108 - effect.y)
            } else {
                effect
            };
            assert_no_color_in_rect(&cleaned, check, BAKED, &format!("{role}/{state}"));
            if role == "skip" {
                // Reconstructed bands beside the icon.
                assert_eq!(px(&cleaned, 100, 35), if state == "lock" { [200, 200, 200, 255] } else { [198, 239, 241, 255] });
                assert_eq!(px(&cleaned, 100, 45), if state == "lock" { [160, 160, 160, 255] } else { [166, 224, 227, 255] });
            } else {
                // Swirl art outside the clean region untouched.
                assert_eq!(px(&cleaned, 50, 95), [250, 240, 120, 255]);
            }
        }
    }
    let on_w = selection_effect_box(SelectionLabelFamily::Action, "explore", "on").unwrap().width;
    assert!(selection_effect_box(SelectionLabelFamily::Action, "explore", "target").unwrap().width > on_w);
    assert!(selection_effect_box(SelectionLabelFamily::Action, "skip", "click").unwrap().width > selection_effect_box(SelectionLabelFamily::Action, "skip", "on").unwrap().width);
}

// ---------------------------------------------------------------------------
// Branch fixtures

fn synth_branch(role: &str, state: &str) -> Image {
    let g = selection_expected_geometry(SelectionLabelFamily::Branch, role, state).unwrap();
    let mut img = empty_image(g.width, g.height, g.origin_x, g.origin_y);
    fill_rect(&mut img, Rect::new(0, 0, g.width, g.height), [0, 0, 0, 0]);
    let (upper, lower, outline) = match (role, state) {
        ("info_gather", "target") => ([210, 232, 255, 255], [185, 220, 255, 255], [102, 166, 245, 255]),
        ("info_gather", "click") => ([230, 240, 255, 255], [210, 232, 255, 255], [161, 202, 249, 255]),
        ("info_gather", _) => ([193, 221, 253, 255], [160, 203, 246, 255], [94, 135, 202, 255]),
        ("meeting", "target") => ([252, 210, 230, 255], [250, 195, 222, 255], [243, 107, 171, 255]),
        ("meeting", "click") => ([254, 225, 240, 255], [252, 210, 230, 255], [247, 166, 205, 255]),
        ("meeting", _) => ([246, 180, 210, 255], [248, 157, 202, 255], [210, 77, 140, 255]),
        _ => ([255, 255, 255, 255], [255, 255, 255, 255], [120, 120, 120, 255]),
    };
    // Outer white rounded border ring + colored interior bands.
    let pill = Rect::new(18, 28, g.width - 36, g.height - 40);
    fill_rect(&mut img, pill, [255, 255, 255, 255]);
    let interior = Rect::new(pill.x + 4, pill.y + 4, pill.width - 8, pill.height - 8);
    fill_rect(&mut img, interior, lower);
    fill_rect(
        &mut img,
        Rect::new(interior.x, interior.y, interior.width, interior.height / 2),
        upper,
    );
    // Outline band near the label region (sampled fill/outline source).
    if let Some(effect) = selection_effect_box(SelectionLabelFamily::Branch, role, "on") {
        fill_rect(&mut img, Rect::new(effect.x, effect.y - 1, effect.width, 2), outline);
    }
    // Icon above the label zone and decorative dots outside clean box.
    if role == "info_gather" {
        fill_rect(&mut img, Rect::new(80, 45, 32, 42), [245, 240, 220, 255]);
        set_px(&mut img, 30, 100, [255, 255, 255, 255]);
        set_px(&mut img, 165, 105, [255, 255, 255, 255]);
    } else {
        fill_rect(&mut img, Rect::new(82, 55, 28, 38), [250, 210, 225, 255]);
        set_px(&mut img, 30, 100, [255, 255, 255, 255]);
        set_px(&mut img, 165, 105, [255, 255, 255, 255]);
    }
    if role != "close" {
        let effect = selection_effect_box(SelectionLabelFamily::Branch, role, "on").unwrap();
        let (upper_rows, corner_rows) = (effect.height - 4, 4);
        fill_rect(&mut img, Rect::new(effect.x, effect.y, effect.width, upper_rows), BAKED);
        fill_rect(
            &mut img,
            Rect::new(effect.x + 10, effect.y + upper_rows, effect.width - 20, corner_rows),
            BAKED,
        );
        fill_rect(
            &mut img,
            Rect::new(effect.x + 2, effect.y + 2, effect.width - 4, effect.height - 8),
            [255, 255, 255, 255],
        );
        let checks = if role == "info_gather" {
            [(100, 21, [117, 115, 132]), (100, 45, [255, 255, 255]), (30, 60, [193, 221, 253])]
        } else {
            [(115, 70, [246, 111, 155]), (80, 75, [230, 97, 131]), (30, 40, [246, 180, 210])]
        };
        for (x, y, [r, g, b]) in checks {
            set_px(&mut img, x, y, [r, g, b, 255]);
        }
    }
    img
}

#[test]
fn selection_branch_cleaning_preserves_palettes_icons_and_close_noop() {
    for role in ["info_gather", "meeting"] {
        for state in ["on", "target", "click"] {
            let raw = synth_branch(role, state);
            let clean = selection_default_clean_box(SelectionLabelFamily::Branch, role).unwrap();
            let cleaned =
                clean_selection_branch_button_image(&raw, role, state, &UiLabelBoxes::default())
                    .unwrap();
            assert_outside_unchanged(&raw, &cleaned, clean);
            assert_no_color_in_rect(&cleaned, clean, BAKED, &format!("{role}/{state}"));
            // Icon pixels above the solid effect box are byte-identical.
            let solid = selection_effect_box(SelectionLabelFamily::Branch, role, "on").unwrap();
            for y in 0..solid.y {
                for x in 0..raw.width as i32 {
                    assert_eq!(px(&raw, x, y), px(&cleaned, x, y));
                }
            }
            // Dots outside clean box stay intact.
            assert_eq!(px(&cleaned, 30, 100), [255, 255, 255, 255]);
            assert_eq!(px(&cleaned, 165, 105), [255, 255, 255, 255]);
        }
    }
    // State palette differs in sampled cleaned bands.
    let on = clean_selection_branch_button_image(
        &synth_branch("meeting", "on"),
        "meeting",
        "on",
        &UiLabelBoxes::default(),
    )
    .unwrap();
    let click = clean_selection_branch_button_image(
        &synth_branch("meeting", "click"),
        "meeting",
        "click",
        &UiLabelBoxes::default(),
    )
    .unwrap();
    let clean = selection_default_clean_box(SelectionLabelFamily::Branch, "meeting").unwrap();
    assert_ne!(
        px(&on, clean.x + 4, clean.y + 2),
        px(&click, clean.x + 4, clean.y + 2)
    );

    // Close has no text box and is always untouched.
    let close = synth_branch("close", "on");
    for state in ["on", "target", "click"] {
        assert_eq!(clean_selection_branch_button_image(&close, "close", state, &UiLabelBoxes::default()).unwrap().rgba, close.rgba);
        assert_eq!(selection_default_clean_box(SelectionLabelFamily::Branch, "close"), None);
        assert_eq!(selection_default_safe_box(SelectionLabelFamily::Branch, "close", state), None);
    }
}

// ---------------------------------------------------------------------------
// Schema, precedence, opt-out and defaults

fn resolved_pack(
    pack_value: serde_json::Value,
    sources: &UiLabelRuntimeSources,
) -> (ResolvedUiLabelOverlay, Vec<kaguya_native::binary::Diagnostic>) {
    let pack = SelectionPack::from_value(&pack_value).unwrap();
    let mut diagnostics = Vec::new();
    let overlay = resolve_selection_pack_overlay(&pack, sources, &mut diagnostics);
    (overlay, diagnostics)
}

#[test]
fn selection_overlay_precedence_opt_out_defaults_and_diagnostics() {
    let tmp = TempDir::new("r49_labels");
    let labels_path = tmp.path.join("labels.json");
    std::fs::write(
        &labels_path,
        json!({
            "selection": {
                "card_roles": {
                    "top_0": "External Top0",
                    "bottom_left": ""
                },
                "action_roles": {
                    "skip": ""
                },
                "branch_buttons": {
                    "meeting": "External Meeting"
                }
            },
            "selection.card_roles.top_2": "External Top2",
            "selection.action_roles.explore": "External Explore"
        })
        .to_string(),
    )
    .unwrap();
    let sources = UiLabelRuntimeSources {
        cli_labels_path: Some(labels_path.to_string_lossy().into_owned()),
        ..UiLabelRuntimeSources::default()
    };
    let pack = json!({
        "display_labels": {
            "card_roles": {
                "top_0": "Legacy Top0",
                "top_1": "Legacy Top1",
                "bottom_left": "Legacy Left",
                "top_2": "Legacy Top2",
                "bottom_middle": "Legacy Mid"
            },
            "action_roles": {
                "explore": "Legacy Explore",
                "skip": "Legacy Skip"
            },
            "branch_buttons": {
                "info_gather": "Legacy Info",
                "meeting": "Legacy Meet",
                "close": "Legacy Close"
            }
        },
        "ui_label_overlay": {
            "mode": "on",
            "built_in_defaults": true,
            "selection": {
                "card_roles": {
                    "top_0": "Pack Top0",
                    "top_1": "Pack Top1",
                    "bottom_left": "Pack Left",
                    "bottom_middle_pre_unlock": "Pack Pre",
                    "bottom_middle_unlocked": ""
                },
                "action_roles": {
                    "explore": "Pack Explore"
                },
                "branch_buttons": {
                    "info_gather": "Pack Info",
                    "meeting": "Pack Meeting",
                    "close": "Pack Close"
                },
                "style": {
                    "card_footer": {
                        "font_height": 18,
                        "fill": "#FF00FFFF",
                        "outline": "#11223344",
                        "outline_px": 2,
                        "max_width": 100
                    },
                    "action_explore": {"font_height": 20, "max_width": 150},
                    "action_skip": {"font_height": 14},
                    "branch_button": {"font_height": 23}
                },
                "boxes": {
                    "cards": {"top_1": [6, 205, 110, 30]},
                    "action_roles": {"explore": [70, 80, 180, 25]},
                    "branch_buttons": {"info_gather": [40, 88, 110, 30]}
                }
            }
        }
    });
    let (overlay, diagnostics) = resolved_pack(pack.clone(), &sources);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    // external > pack > legacy > built-in
    assert_eq!(overlay.selection_card_label("top_0"), Some("External Top0"));
    assert_eq!(overlay.selection_card_label("top_1"), Some("Pack Top1"));
    assert_eq!(overlay.selection_card_label("top_2"), Some("External Top2"));
    assert_eq!(overlay.selection_card_label("bottom_left"), None); // explicit external ""
    assert_eq!(
        overlay.selection_card_label("bottom_middle_pre_unlock"),
        Some("Pack Pre")
    );
    // Pack explicit "" stops legacy bottom_middle fallback for unlocked.
    assert_eq!(overlay.selection_card_label("bottom_middle_unlocked"), None);
    assert_eq!(
        overlay.selection_action_label("explore"),
        Some("External Explore")
    );
    assert_eq!(overlay.selection_action_label("skip"), None); // external ""
    assert_eq!(overlay.selection_branch_label("info_gather"), Some("Pack Info"));
    assert_eq!(
        overlay.selection_branch_label("meeting"),
        Some("External Meeting")
    );
    assert_eq!(overlay.selection_branch_label("close"), Some("Pack Close"));
    assert_eq!(
        overlay.styles.selection_card_footer.fill,
        Some([255, 0, 255, 255])
    );
    assert_eq!(overlay.styles.selection_card_footer.outline_px, Some(2));
    assert_eq!(
        overlay.boxes.selection_cards.get("top_1").copied(),
        Some(Rect::new(6, 205, 110, 30))
    );

    // Missing external dotted+object key falls through; empty legacy opts out
    // both paired roles; missing keys fall through to legacy; no card defaults.
    let pack2 = json!({
        "display_labels": {
            "card_roles": {
                "top_3": "",
                "bottom_middle": "",
                "bottom_left": ""
            },
            "action_roles": {"explore": ""},
            "branch_buttons": {}
        },
        "ui_label_overlay": {
            "mode": "on",
            "built_in_defaults": true,
            "selection": {
                "card_roles": {"top_4": "Pack Top4"}
            }
        }
    });
    let (overlay2, _) = resolved_pack(pack2, &UiLabelRuntimeSources::default());
    assert_eq!(overlay2.selection_card_label("top_0"), None); // no card builtin
    assert_eq!(overlay2.selection_card_label("top_1"), None);
    assert_eq!(overlay2.selection_card_label("top_3"), None); // explicit legacy ""
    assert_eq!(overlay2.selection_card_label("top_4"), Some("Pack Top4"));
    assert_eq!(overlay2.selection_card_label("bottom_left"), None);
    assert_eq!(overlay2.selection_card_label("bottom_middle_pre_unlock"), None);
    assert_eq!(overlay2.selection_card_label("bottom_middle_unlocked"), None);
    // Explicit empty legacy explore opts out instead of using built-in default.
    assert_eq!(overlay2.selection_action_label("explore"), None);
    assert_eq!(overlay2.selection_action_label("skip"), Some("Skip"));
    assert_eq!(overlay2.selection_branch_label("info_gather"), Some("Gather Info"));
    assert_eq!(overlay2.selection_branch_label("meeting"), Some("Meeting"));
    assert_eq!(overlay2.selection_branch_label("close"), Some("Close"));

    // Legacy bottom_middle maps to both paired roles when split keys absent.
    let pack3 = json!({
        "display_labels": {"card_roles": {"bottom_middle": "Legacy Mid"}},
        "ui_label_overlay": {"mode": "overrides"}
    });
    let (overlay3, _) = resolved_pack(pack3, &UiLabelRuntimeSources::default());
    assert_eq!(
        overlay3.selection_card_label("bottom_middle_pre_unlock"),
        Some("Legacy Mid")
    );
    assert_eq!(
        overlay3.selection_card_label("bottom_middle_unlocked"),
        Some("Legacy Mid")
    );
    assert_eq!(overlay3.selection_action_label("explore"), None);

    // New split keys override independently over legacy bottom_middle.
    let pack4 = json!({
        "display_labels": {"card_roles": {"bottom_middle": "Legacy Mid"}},
        "ui_label_overlay": {
            "mode": "overrides",
            "selection": {
                "card_roles": {
                    "bottom_middle_pre_unlock": "Pre Only",
                    "bottom_middle_unlocked": ""
                }
            }
        }
    });
    let (overlay4, _) = resolved_pack(pack4, &UiLabelRuntimeSources::default());
    assert_eq!(
        overlay4.selection_card_label("bottom_middle_pre_unlock"),
        Some("Pre Only")
    );
    assert_eq!(overlay4.selection_card_label("bottom_middle_unlocked"), None);

    // built_in_defaults:false suppresses action/branch defaults.
    let pack5 = json!({
        "ui_label_overlay": {"mode": "on", "built_in_defaults": false}
    });
    let (overlay5, _) = resolved_pack(pack5, &UiLabelRuntimeSources::default());
    for role in ["top_0", "top_1", "top_2", "top_3", "top_4", "bottom_left", "bottom_middle_pre_unlock", "bottom_middle_unlocked", "bottom_right"] {
        assert_eq!(overlay5.selection_card_label(role), None, "card default for {role}");
    }
    assert_eq!(overlay5.selection_action_label("explore"), None);
    assert_eq!(overlay5.selection_action_label("skip"), None);
    assert_eq!(overlay5.selection_branch_label("close"), None);

    // Mode off: zero resolved labels even with supplied strings/legacy.
    let pack_off = json!({
        "display_labels": {"card_roles": {"top_0": "Legacy Top0"}},
        "ui_label_overlay": {
            "mode": "off",
            "selection": {"card_roles": {"top_0": "Pack Top0"}}
        }
    });
    let (overlay_off, _) = resolved_pack(pack_off.clone(), &UiLabelRuntimeSources::default());
    assert!(!overlay_off.is_enabled());
    assert_eq!(overlay_off.selection_card_label("top_0"), None);

    // Mode auto = overrides + diagnostic.
    let pack_auto = json!({
        "ui_label_overlay": {
            "mode": "auto",
            "selection": {
                "card_roles": {"top_0": "Auto Top0"},
                "action_roles": {"explore": "Auto Explore"}
            }
        }
    });
    let (overlay_auto, diags) = resolved_pack(pack_auto, &UiLabelRuntimeSources::default());
    assert_eq!(overlay_auto.mode, UiLabelOverlayMode::Auto);
    assert_eq!(overlay_auto.effective_mode, UiLabelOverlayMode::Overrides);
    assert_eq!(overlay_auto.selection_card_label("top_0"), Some("Auto Top0"));
    assert_eq!(overlay_auto.selection_action_label("explore"), Some("Auto Explore"));
    assert_eq!(overlay_auto.selection_action_label("skip"), None);
    assert!(diags.iter().any(|d| d.code == "ui_label_overlay.auto_reserved"));

    // Malformed role/box/style values are ignored with pack diagnostics.
    let malformed = json!({
        "ui_label_overlay": {
            "mode": "on",
            "selection": {
                "card_roles": {"bogus": "x", "top_0": 7},
                "action_roles": {"skip": "Skip"},
                "style": {
                    "card_footer": {"fill": "not-a-color", "font_height": 900},
                    "bogus": {"font_height": 10}
                },
                "boxes": {
                    "cards": {"top_0": [1, 2, 3]},
                    "bogus": {"top_0": [1, 2, 3, 4]}
                }
            }
        }
    });
    let parsed_malformed = SelectionPack::from_value(&malformed).unwrap();
    assert!(
        parsed_malformed.warnings.iter().any(|w| w.contains("bogus")),
        "{:?}",
        parsed_malformed.warnings
    );
    assert!(parsed_malformed.warnings.iter().any(|w| w.contains("fill")));
    assert!(parsed_malformed.warnings.iter().any(|w| w.contains("font_height")));
    let mut malformed_diags = Vec::new();
    let malformed_overlay = resolve_selection_pack_overlay(
        &parsed_malformed,
        &UiLabelRuntimeSources::default(),
        &mut malformed_diags,
    );
    assert_eq!(malformed_overlay.selection_action_label("skip"), Some("Skip"));
    assert_eq!(malformed_overlay.selection_card_label("top_0"), None);
    assert!(malformed_diags.iter().any(|d| d.code.contains("pack_warning")));

    // External malformed file produces diagnostic and falls back to pack.
    let bad_path = tmp.path.join("bad.json");
    std::fs::write(&bad_path, "{not json").unwrap();
    let bad_sources = UiLabelRuntimeSources {
        cli_labels_path: Some(bad_path.to_string_lossy().into_owned()),
        ..UiLabelRuntimeSources::default()
    };
    let (bad_overlay, bad_diags) = resolved_pack(
        json!({
            "ui_label_overlay": {
                "mode": "overrides",
                "selection": {"card_roles": {"top_0": "Pack Top0"}}
            }
        }),
        &bad_sources,
    );
    assert_eq!(bad_overlay.selection_card_label("top_0"), Some("Pack Top0"));
    assert!(bad_diags.iter().any(|d| d.code == "ui_label_overlay.labels_file_error"));
}

#[test]
fn selection_legacy_absent_and_screen_title_accessibility_behavior() {
    // Empty display_labels maps are "no label supplied", not an
    // opt-out blocking lower-precedence built-ins or explicit overlay labels.
    let pack = SelectionPack::from_value(&json!({
        "display_labels": {
            "screen_title": "Synthetic Selection",
            "card_roles": {}, "action_roles": {}, "branch_buttons": {}
        },
        "ui_label_overlay": {
            "mode": "on", "built_in_defaults": true,
            "selection": {"card_roles": {"top_0": "Explicit Name"}}
        }
    }))
    .unwrap();
    assert_eq!(pack.display_labels.screen_title.as_deref(), Some("Synthetic Selection"));
    let mut diags = Vec::new();
    let overlay = resolve_selection_pack_overlay(&pack, &UiLabelRuntimeSources::default(), &mut diags);
    assert_eq!(overlay.selection_card_label("top_0"), Some("Explicit Name"));
    assert_eq!(overlay.selection_action_label("explore"), Some("Explore"));
    assert_eq!(overlay.selection_branch_label("meeting"), Some("Meeting"));

    // Existing legacy card/action/branch map keys remain available for
    // accessibility/fallback use.
    let legacy = SelectionPack::from_value(&json!({
        "display_labels": {
            "card_roles": {"top_0": "Old Name", "bottom_middle": "Old Mid"},
            "action_roles": {"explore": "Old Explore"},
            "branch_buttons": {"info_gather": "Old Info"}
        }
    }))
    .unwrap();
    assert_eq!(legacy.display_labels.card_roles.get("top_0").map(String::as_str), Some("Old Name"));
    assert_eq!(legacy.display_labels.action_roles.get("explore").map(String::as_str), Some("Old Explore"));
    assert_eq!(legacy.display_labels.branch_buttons.get("info_gather").map(String::as_str), Some("Old Info"));
}

// ---------------------------------------------------------------------------
// Drawing / fitting

fn overlay_with_style(mode: &str) -> ResolvedUiLabelOverlay {
    let pack = SelectionPack::from_value(&json!({
        "ui_label_overlay": {
            "mode": mode,
            "built_in_defaults": false,
            "selection": {
                "card_roles": {"top_0": "A", "top_1": "Very Long Translated Character Name That Must Ellipsize"},
                "action_roles": {"explore": "Explore Long Label", "skip": "S"},
                "branch_buttons": {"info_gather": "Gather Information Long", "meeting": "Meeting"},
                "style": {
                    "card_footer": {"font_height": 19, "fill": "#FF00FFFF", "outline": "#000000FF", "outline_px": 1, "max_width": 0},
                    "action_explore": {"font_height": 21, "fill": "#00FFFFFF", "outline": "#000000FF", "outline_px": 1, "max_width": 190},
                    "action_skip": {"font_height": 15, "fill": "#FFFF00FF", "outline": "#000000FF", "outline_px": 1, "max_width": 70},
                    "branch_button": {"font_height": 24, "fill": "#00FF00FF", "outline": "#000000FF", "outline_px": 2, "max_width": 117}
                },
                "boxes": {
                    "cards": {"top_1": [6, 205, 60, 32]},
                    "action_roles": {"skip": [30, 34, 40, 20]},
                    "branch_buttons": {"meeting": [50, 95, 50, 25]}
                }
            }
        }
    }))
    .unwrap();
    resolve_selection_pack_overlay(&pack, &UiLabelRuntimeSources::default(), &mut Vec::new())
}

fn count_color_in_rect(frame: &FrameBuffer, rect: Rect, color: [u8; 4]) -> usize {
    let mut count = 0;
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            if x >= 0 && y >= 0 && x < frame.width && y < frame.height && frame_px(frame, x, y) == color {
                count += 1;
            }
        }
    }
    count
}

fn color_pixel_bounds_in_rect(
    frame: &FrameBuffer,
    rect: Rect,
    color: [u8; 4],
) -> Option<(i32, i32, i32, i32)> {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            if x >= 0 && y >= 0 && x < frame.width && y < frame.height && frame_px(frame, x, y) == color {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if min_x > max_x {
        None
    } else {
        Some((min_x, min_y, max_x, max_y))
    }
}

#[test]
fn selection_label_draw_fit_alignment_clipping_and_empty() {
    let overlay = overlay_with_style("on");
    let mut frame = FrameBuffer::new(1280, 720).unwrap();

    // Card: right-aligned in footer safe box, clipped, deterministic ellipsis.
    let g0 = selection_expected_geometry(SelectionLabelFamily::Card, "top_0", "on").unwrap();
    let safe0 = selection_safe_box(SelectionLabelFamily::Card, "top_0", "on", &overlay.boxes).unwrap();
    let logical0 = Rect::new(g0.origin_x + safe0.x, g0.origin_y + safe0.y, safe0.width, safe0.height);
    let res0 = draw_selection_label(
        &mut frame,
        &overlay,
        SelectionLabelFamily::Card,
        "top_0",
        "on",
        "A",
        g0.origin_x,
        g0.origin_y,
        None,
        None,
    )
    .unwrap();
    assert!(!res0.lines[0].is_empty());
    let bounds = color_pixel_bounds_in_rect(&frame, logical0, [255, 0, 255, 255]).unwrap();
    assert!(bounds.0 >= logical0.x && bounds.2 < logical0.x + logical0.width);
    assert!(bounds.1 >= logical0.y && bounds.3 < logical0.y + logical0.height);
    // Right aligned: right edge sits near the safe box right edge.
    assert!(bounds.2 >= logical0.x + logical0.width - 4);

    // Long label with narrow override box shrinks then ellipsizes; no pixels
    // escape the safe box and original baked region stays clean.
    let mut frame_long = FrameBuffer::new(1280, 720).unwrap();
    let g1 = selection_expected_geometry(SelectionLabelFamily::Card, "top_1", "on").unwrap();
    let safe1 = selection_safe_box(SelectionLabelFamily::Card, "top_1", "on", &overlay.boxes).unwrap();
    let logical1 = Rect::new(g1.origin_x + safe1.x, g1.origin_y + safe1.y, safe1.width, safe1.height);
    let res1 = draw_selection_label(
        &mut frame_long,
        &overlay,
        SelectionLabelFamily::Card,
        "top_1",
        "on",
        "Very Long Translated Character Name That Must Ellipsize",
        g1.origin_x,
        g1.origin_y,
        None,
        None,
    )
    .unwrap();
    assert!(res1.lines[0].ends_with("..."), "{:?}", res1.lines);
    assert!(count_color_in_rect(&frame_long, logical1, [255, 0, 255, 255]) > 0);
    // No magenta outside logical box anywhere in frame.
    for y in 0..frame_long.height {
        for x in 0..frame_long.width {
            if !in_rect(logical1, x, y) {
                assert_ne!(frame_px(&frame_long, x, y), [255, 0, 255, 255]);
            }
        }
    }

    // Action and branch labels are centered in their safe boxes and clip.
    let mut frame_actions = FrameBuffer::new(1280, 720).unwrap();
    let gexp = selection_expected_geometry(SelectionLabelFamily::Action, "explore", "on").unwrap();
    let sexp = selection_safe_box(SelectionLabelFamily::Action, "explore", "on", &overlay.boxes).unwrap();
    let lexp = Rect::new(gexp.origin_x + sexp.x, gexp.origin_y + sexp.y, sexp.width, sexp.height);
    let res_exp = draw_selection_label(
        &mut frame_actions,
        &overlay,
        SelectionLabelFamily::Action,
        "explore",
        "on",
        "Explore Long Label",
        gexp.origin_x,
        gexp.origin_y,
        None,
        None,
    )
    .unwrap();
    // The style's width limit, outlines included, applies.
    assert!(res_exp.draw_rect.width <= 190);
    let bounds = color_pixel_bounds_in_rect(&frame_actions, lexp, [0, 255, 255, 255]).unwrap();
    let center_x2 = bounds.0 + bounds.2;
    let box_center_x2 = lexp.x * 2 + lexp.width - 1;
    assert!((center_x2 - box_center_x2).abs() <= 4, "{bounds:?} {lexp:?}");

    let gskip = selection_expected_geometry(SelectionLabelFamily::Action, "skip", "on").unwrap();
    let sskip = selection_safe_box(SelectionLabelFamily::Action, "skip", "on", &overlay.boxes).unwrap();
    let lskip = Rect::new(gskip.origin_x + sskip.x, gskip.origin_y + sskip.y, sskip.width, sskip.height);
    let res_skip = draw_selection_label(
        &mut frame_actions,
        &overlay,
        SelectionLabelFamily::Action,
        "skip",
        "on",
        "S",
        gskip.origin_x,
        gskip.origin_y,
        None,
        None,
    )
    .unwrap();
    assert!(!res_skip.lines[0].is_empty());
    assert!(count_color_in_rect(&frame_actions, lskip, [255, 255, 0, 255]) > 0);

    let mut frame_branch = FrameBuffer::new(1280, 720).unwrap();
    let gmeet = selection_expected_geometry(SelectionLabelFamily::Branch, "meeting", "on").unwrap();
    let smeet = selection_safe_box(SelectionLabelFamily::Branch, "meeting", "on", &overlay.boxes).unwrap();
    let lmeet = Rect::new(gmeet.origin_x + smeet.x, gmeet.origin_y + smeet.y, smeet.width, smeet.height);
    let res_meet = draw_selection_label(
        &mut frame_branch,
        &overlay,
        SelectionLabelFamily::Branch,
        "meeting",
        "on",
        "Meeting",
        gmeet.origin_x,
        gmeet.origin_y,
        None,
        None,
    )
    .unwrap();
    assert!(res_meet.draw_rect.width <= lmeet.width);
    let bounds = color_pixel_bounds_in_rect(&frame_branch, lmeet, [0, 255, 0, 255]).unwrap();
    let center_x2 = bounds.0 + bounds.2;
    let box_center_x2 = lmeet.x * 2 + lmeet.width - 1;
    assert!((center_x2 - box_center_x2).abs() <= 4);
    // Outline contrast present around green fill.
    assert!(count_color_in_rect(&frame_branch, lmeet, [0, 0, 0, 255]) > 0);

    // Empty label draws nothing and returns None.
    let before = frame_branch.rgba.clone();
    assert!(draw_selection_label(
        &mut frame_branch,
        &overlay,
        SelectionLabelFamily::Branch,
        "meeting",
        "on",
        "",
        gmeet.origin_x,
        gmeet.origin_y,
        None,
        None,
    )
    .is_none());
    assert_eq!(frame_branch.rgba, before);

    // Default style (no pack override) samples from pre-clean state image.
    let raw = synth_branch("info_gather", "on");
    let style = resolve_selection_branch_label_style(
        &ResolvedUiLabelOverlay::default(),
        "info_gather",
        "on",
        Some(&raw),
    );
    assert!(style.font_height == 28 && style.min_font_height == 13);
    assert!(style.fill != style.outline || style.outline_px == 0);

    // top_2/close default draw calls have no safe box (no-op).
    assert!(draw_selection_label(
        &mut frame,
        &overlay,
        SelectionLabelFamily::Card,
        "top_2",
        "on",
        "Extra",
        553,
        215,
        None,
        None,
    )
    .is_none());
    assert!(draw_selection_label(
        &mut frame,
        &overlay,
        SelectionLabelFamily::Branch,
        "close",
        "on",
        "Close",
        901,
        156,
        None,
        None,
    )
    .is_none());
}

// ---------------------------------------------------------------------------
// Cache and render/fallback integration

fn synth_selection_game(dir: &Path, include_cards: bool) {
    let mut assets = vec![AssetSpec::new(
        "scr",
        "main.scr",
        &build_script(&[instruction(0x04, b"")], 3, Some(vec![]), &[], b""),
    )];
    assets.push(AssetSpec::new(
        "vrm",
        "fam_base.bmp",
        &build_bmp(
            1280,
            720,
            &vec![vec![[20, 30, 40, 255]; 1280]; 720],
            24,
            false,
            None,
            0,
            b"",
        ),
    ));
    if include_cards {
        for state in ["on", "lock", "target", "click"] {
            let img = synth_card("top_0", state);
            let g = selection_expected_geometry(SelectionLabelFamily::Card, "top_0", state).unwrap();
            assets.push(AssetSpec::new(
                "vrm",
                &format!("fam_top0_{state}.ap2"),
                &build_ap2(g.origin_x, g.origin_y, g.width as u32, g.height as u32, &image_rows(&img), 24, b""),
            ));
            let img = synth_action("explore", state);
            let g = selection_expected_geometry(SelectionLabelFamily::Action, "explore", state).unwrap();
            assets.push(AssetSpec::new(
                "vrm",
                &format!("fam_explore_{state}.ap2"),
                &build_ap2(g.origin_x, g.origin_y, g.width as u32, g.height as u32, &image_rows(&img), 24, b""),
            ));
            let img = synth_action("skip", state);
            let g = selection_expected_geometry(SelectionLabelFamily::Action, "skip", state).unwrap();
            assets.push(AssetSpec::new(
                "vrm",
                &format!("fam_skip_{state}.ap2"),
                &build_ap2(g.origin_x, g.origin_y, g.width as u32, g.height as u32, &image_rows(&img), 24, b""),
            ));
        }
        for (role, prefix) in [("info_gather", "fam_info"), ("meeting", "fam_meeting"), ("close", "fam_close")] {
            for state in ["on", "target", "click"] {
                let img = synth_branch(role, state);
                let g = selection_expected_geometry(SelectionLabelFamily::Branch, role, state).unwrap();
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("{prefix}_{state}.ap2"),
                    &build_ap2(g.origin_x, g.origin_y, g.width as u32, g.height as u32, &image_rows(&img), 24, b""),
                ));
            }
        }
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(dir, &params, &MessageBuilder::default(), &assets);
}

fn synth_action(role: &str, state: &str) -> Image {
    if role == "explore" {
        synth_explore(state)
    } else {
        synth_skip(state)
    }
}

fn selection_overlay_pack(mode: &str) -> SelectionPack {
    SelectionPack::from_value(&json!({
        "display_labels": {"screen_title": "Synthetic Selection"},
        "assets": {
            "selection": {
                "base": "fam_base.bmp",
                "cards": {
                    "top_0": {"states": {
                        "on": "fam_top0_on.ap2", "lock": "fam_top0_lock.ap2",
                        "target": "fam_top0_target.ap2", "click": "fam_top0_click.ap2"
                    }},
                    "action_explore": {"states": {
                        "on": "fam_explore_on.ap2", "lock": "fam_explore_lock.ap2",
                        "target": "fam_explore_target.ap2", "click": "fam_explore_click.ap2"
                    }},
                    "action_skip": {"states": {
                        "on": "fam_skip_on.ap2", "lock": "fam_skip_lock.ap2",
                        "target": "fam_skip_target.ap2", "click": "fam_skip_click.ap2"
                    }}
                },
                "branch_buttons": {
                    "info_gather": {"states": {
                        "on": "fam_info_on.ap2", "target": "fam_info_target.ap2",
                        "click": "fam_info_click.ap2"
                    }},
                    "meeting": {"states": {
                        "on": "fam_meeting_on.ap2", "target": "fam_meeting_target.ap2",
                        "click": "fam_meeting_click.ap2"
                    }},
                    "close": {"states": {
                        "on": "fam_close_on.ap2", "target": "fam_close_target.ap2",
                        "click": "fam_close_click.ap2"
                    }}
                }
            }
        },
        "ui_label_overlay": {
            "mode": mode,
            "built_in_defaults": false,
            "selection": {
                "card_roles": {"top_0": "Translated Name"},
                "action_roles": {"explore": "Go", "skip": "Skip!"},
                "branch_buttons": {"info_gather": "Info", "meeting": "Meet", "close": "Close"},
                "style": {
                    "card_footer": {"fill": "#FF00FFFF", "outline": "#FF00FF00", "outline_px": 0, "font_height": 18},
                    "action_explore": {"fill": "#00FFFFFF", "outline": "#000000FF", "outline_px": 1, "font_height": 20, "max_width": 190},
                    "action_skip": {"fill": "#FFFF00FF", "outline": "#000000FF", "outline_px": 1, "font_height": 14, "max_width": 70},
                    "branch_button": {"fill": "#00FF00FF", "outline": "#000000FF", "outline_px": 1, "font_height": 22, "max_width": 117}
                }
            }
        }
    }))
    .unwrap()
}

fn enabled_values() -> SelectionValues {
    SelectionValues {
        branch_main_event: [0; 4],
        branch_char_event: [0; 4],
        extra_card: 0,
        bottom_left: 0,
        bottom_middle: 0,
        bottom_right: 0,
        explore: 0,
        appearance_flag: 0,
        ..SelectionValues::default()
    }
}

#[test]
fn selection_cache_immutable_dedupe_and_mode_off() {
    let raw = synth_card("top_0", "on");
    let overlay = overlay_with_style("on");
    let mut cache = CommandStripOverlayCache::default();
    let a = cache
        .clean_selection(
            SelectionLabelFamily::Card,
            "fam_top0_on.ap2",
            &raw,
            "top_0",
            "on",
            "A",
            &overlay,
            &overlay.boxes,
        )
        .unwrap();
    let b = cache
        .clean_selection(
            SelectionLabelFamily::Card,
            "fam_top0_on.ap2",
            &raw,
            "top_0",
            "on",
            "A",
            &overlay,
            &overlay.boxes,
        )
        .unwrap();
    assert!(Rc::ptr_eq(&a, &b));
    assert_eq!(cache.build_count(), 1);
    assert_eq!(cache.len(), 1);
    // Original decoded asset is never mutated.
    assert_eq!(raw.rgba, synth_card("top_0", "on").rgba);
    // Different asset key / label / style invalidates cache entry.
    let c = cache
        .clean_selection(
            SelectionLabelFamily::Card,
            "fam_top0_target.ap2",
            &raw,
            "top_0",
            "on",
            "A",
            &overlay,
            &overlay.boxes,
        )
        .unwrap();
    assert!(!Rc::ptr_eq(&a, &c));
    assert_eq!(cache.build_count(), 2);
    let mut changed_boxes = overlay.clone();
    changed_boxes.boxes.selection_cards.insert("top_0".into(), Rect::new(5, 205, 100, 30));
    let d = cache
        .clean_selection(
            SelectionLabelFamily::Card,
            "fam_top0_on.ap2",
            &raw,
            "top_0",
            "on",
            "A",
            &overlay,
            &changed_boxes.boxes,
        )
        .unwrap();
    assert!(!Rc::ptr_eq(&a, &d));
    assert_eq!(cache.build_count(), 3);
    cache.clear();
    assert!(cache.is_empty());

    // Mode off rendering produces no cleaned copies and leaves baked art.
    let tmp = TempDir::new("r49_cache");
    let dir = tmp.path.join("game");
    synth_selection_game(&dir, true);
    let game = Game::load_with_options(&dir, None, Some("D")).unwrap();
    let off_pack = selection_overlay_pack("off");
    let mut screen_off = SelectionScreen::build(&game, off_pack.clone()).screen.unwrap();
    let values = enabled_values();
    let mut frame_off = FrameBuffer::new(1280, 720).unwrap();
    let hits_off = screen_off.render(&game, &mut frame_off, &values);
    assert_eq!(screen_off.clean_build_count(), 0);
    assert_eq!(screen_off.cleaned_cache_len(), 0);
    assert_eq!(
        frame_px(&frame_off, SELECTION_CARD_RECTS[0].x + 80, SELECTION_CARD_RECTS[0].y + 210),
        card_row_bg("top_0", "on", 210)
    );
    assert!(frame_off.rgba.chunks_exact(4).any(|c| c == BAKED));

    // Overlay on: cleaned images cached and reused across frames; render is
    // deterministic and hit regions identical to mode off.
    let on_pack = selection_overlay_pack("on");
    let mut screen_on = SelectionScreen::build(&game, on_pack.clone()).screen.unwrap();
    let mut frame_on = FrameBuffer::new(1280, 720).unwrap();
    let hits_on = screen_on.render(&game, &mut frame_on, &values);
    assert!(screen_on.clean_build_count() > 0);
    assert_eq!(
        hits_on.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        hits_off.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>()
    );
    // top_0 footer cleaned to row background and translated label in magenta.
    let g = selection_expected_geometry(SelectionLabelFamily::Card, "top_0", "on").unwrap();
    let clean = selection_default_clean_box(SelectionLabelFamily::Card, "top_0").unwrap();
    let clean_logical = Rect::new(g.origin_x + clean.x, g.origin_y + clean.y, clean.width, clean.height);
    assert_eq!(count_color_in_rect(&frame_on, clean_logical, BAKED), 0);
    // Magenta label appears somewhere in the cleaned footer band.
    let safe = selection_default_safe_box(SelectionLabelFamily::Card, "top_0", "on").unwrap();
    let safe_logical = Rect::new(g.origin_x + safe.x, g.origin_y + safe.y, safe.width, safe.height);
    assert!(count_color_in_rect(&frame_on, safe_logical, [255, 0, 255, 255]) > 0);
    let builds = screen_on.clean_build_count();
    let mut frame_on2 = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_on.render(&game, &mut frame_on2, &values);
    assert_eq!(screen_on.clean_build_count(), builds);
    assert_eq!(frame_on.rgba, frame_on2.rgba);
    // Original asset decoded from game remains unchanged.
    let resolved = game.resolve_name("vrm:fam_top0_on.ap2", None);
    let original = game.get_image(&resolved, &mut Vec::new()).unwrap();
    assert_eq!(original.rgba, synth_card("top_0", "on").rgba);
}

#[test]
fn selection_render_branch_and_missing_art_fallback_labels() {
    let tmp = TempDir::new("r49_render");
    let dir = tmp.path.join("game");
    synth_selection_game(&dir, true);
    let game = Game::load_with_options(&dir, None, Some("D")).unwrap();
    let values = enabled_values();
    let pack = selection_overlay_pack("on");
    let mut screen = SelectionScreen::build(&game, pack).screen.unwrap();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&game, &mut frame, &values);

    // Branch view: info/meeting cleaned + green labels; close has no label.
    let action = screen.activate_hit(SELECTION_HIT_MAIN_TOP_0, &values);
    assert!(matches!(action, SelectionAction::BranchOpened { .. }));
    let mut branch_frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut branch_frame, &values);
    assert!(hits.iter().any(|h| h.index == SELECTION_HIT_BRANCH_INFO));
    assert!(hits.iter().any(|h| h.index == SELECTION_HIT_BRANCH_MEETING));
    assert!(hits.iter().any(|h| h.index == SELECTION_HIT_BRANCH_CLOSE));
    for (index, role) in [(0usize, "info_gather"), (1usize, "meeting")] {
        let _ = (index, role);
        let g = selection_expected_geometry(SelectionLabelFamily::Branch, role, "on").unwrap();
        let clean = selection_default_clean_box(SelectionLabelFamily::Branch, role).unwrap();
        let clean_logical = Rect::new(g.origin_x + clean.x, g.origin_y + clean.y, clean.width, clean.height);
        assert_eq!(count_color_in_rect(&branch_frame, clean_logical, BAKED), 0, "{role}");
        assert!(branch_frame.rgba.chunks_exact(4).any(|c| c == [0, 255, 0, 255]));
    }
    // Close art untouched: no green label drawn over its tiny X button.
    let close_g = selection_expected_geometry(SelectionLabelFamily::Branch, "close", "on").unwrap();
    let close_rect = Rect::new(close_g.origin_x, close_g.origin_y, close_g.width, close_g.height);
    assert_eq!(count_color_in_rect(&branch_frame, close_rect, [0, 255, 0, 255]), 0);

    // Missing card/action/branch art: placeholder stays functional, label is
    // drawn in fallback safe box, diagnostics emitted, hit regions unchanged.
    let missing_dir = tmp.path.join("missing");
    synth_selection_game(&missing_dir, false);
    let missing_game = Game::load_with_options(&missing_dir, None, Some("D")).unwrap();
    let missing_pack = selection_overlay_pack("on");
    let mut missing = SelectionScreen::build(&missing_game, missing_pack).screen.unwrap();
    missing.drain_diagnostics();
    let mut missing_frame = FrameBuffer::new(1280, 720).unwrap();
    let missing_hits = missing.render(&missing_game, &mut missing_frame, &values);
    assert_eq!(missing_hits.len(), 20);
    let top0 = SELECTION_CARD_RECTS[0];
    assert!(
        count_color_in_rect(&missing_frame, top0, [255, 0, 255, 255]) > 0,
        "missing-art card fallback label not drawn"
    );
    let explore = SELECTION_CARD_RECTS[9];
    assert!(count_color_in_rect(&missing_frame, explore, [0, 255, 255, 255]) > 0);
    let diags = missing.drain_diagnostics();
    assert!(
        diags.iter().any(|d| d.code.contains("fallback_label")),
        "{:?}",
        diags.iter().map(|d| &d.code).collect::<Vec<_>>()
    );

    // Empty resolved label on missing art leaves placeholder unlabelled.
    let empty_pack = SelectionPack::from_value(&json!({
        "assets": {"selection": {"base": "fam_base.bmp"}},
        "ui_label_overlay": {
            "mode": "overrides",
            "selection": {
                "card_roles": {"top_0": ""},
                "style": {"card_footer": {"fill": "#FF00FFFF", "outline_px": 0}}
            }
        }
    }))
    .unwrap();
    let mut empty_screen = SelectionScreen::build(&missing_game, empty_pack).screen.unwrap();
    let mut empty_frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = empty_screen.render(&missing_game, &mut empty_frame, &values);
    assert_eq!(count_color_in_rect(&empty_frame, top0, [255, 0, 255, 255]), 0);
    assert_eq!(empty_screen.clean_build_count(), 0);
}

#[test]
fn selection_style_resolution_and_sampled_colors() {
    let overlay = ResolvedUiLabelOverlay::default();
    // Card style sampled from pre-clean footer: dark glyph fill vs light halo.
    let raw = synth_card("top_0", "on");
    let card_style = resolve_selection_card_label_style(&overlay, "top_0", "on", Some(&raw));
    assert_eq!(card_style.fill, BAKED);
    assert_eq!(card_style.outline, [255, 255, 255, 255]);
    assert_eq!(card_style.outline_px, 1);
    let target_style = resolve_selection_card_label_style(&overlay, "top_0", "target", Some(&raw));
    assert_eq!(target_style.outline_px, 2);
    // Action/branch styles use measured fallback when no image is available.
    let explore = resolve_selection_action_label_style(&overlay, "explore", "on", None);
    assert_eq!(explore.fill, [63, 46, 38, 255]);
    assert_ne!(explore.outline, explore.fill);
    let skip_on = resolve_selection_action_label_style(&overlay, "skip", "on", None);
    let skip_target = resolve_selection_action_label_style(&overlay, "skip", "target", None);
    assert_ne!(skip_on.fill, skip_target.fill);
    let info = resolve_selection_branch_label_style(&overlay, "info_gather", "on", None);
    assert_eq!(info.fill, [255, 255, 255, 255]);
    assert_eq!(info.outline_px, 4);
    // Style overrides win over sampled colors.
    let mut overlay_cfg = overlay.clone();
    overlay_cfg.styles.selection_card_footer.font_height = Some(17);
    overlay_cfg.styles.selection_card_footer.fill = Some([1, 2, 3, 255]);
    overlay_cfg.styles.selection_card_footer.outline = Some([4, 5, 6, 255]);
    overlay_cfg.styles.selection_card_footer.outline_px = Some(0);
    overlay_cfg.styles.selection_card_footer.max_width = Some(42);
    let overridden = resolve_selection_card_label_style(&overlay_cfg, "top_0", "on", Some(&raw));
    assert_eq!(overridden.font_height, 17);
    assert_eq!(overridden.fill, [1, 2, 3, 255]);
    assert_eq!(overridden.outline, [4, 5, 6, 255]);
    assert_eq!(overridden.outline_px, 0);
    assert_eq!(overridden.max_width, Some(42));
}


#[test]
fn selection_pack_relative_labels_file_and_combined_resolver() {
    let tmp = TempDir::new("r49_relative");
    std::fs::write(
        tmp.path.join("labels.json"),
        json!({
            "selection": {"card_roles": {"top_0": "Relative Ext Top0"}}
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        tmp.path.join("selection.json"),
        json!({
            "ui_label_overlay": {
                "mode": "overrides",
                "labels_file": "labels.json",
                "selection": {
                    "card_roles": {"top_0": "Relative Pack Top0", "top_1": "Pack Top1"}
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    let pack = SelectionPack::load_file(tmp.path.join("selection.json")).unwrap();
    assert!(pack.source_path.is_some());
    let mut diags = Vec::new();
    let overlay = resolve_selection_pack_overlay(&pack, &UiLabelRuntimeSources::default(), &mut diags);
    assert_eq!(overlay.selection_card_label("top_0"), Some("Relative Ext Top0"));
    assert_eq!(overlay.selection_card_label("top_1"), Some("Pack Top1"));
    assert!(diags.is_empty(), "{diags:?}");

    let mut combined_diags = Vec::new();
    let combined = kaguya_native::title::resolve_combined_ui_overlay_with_selection(
        None,
        None,
        Some(&pack),
        &UiLabelRuntimeSources::default(),
        &mut combined_diags,
    );
    assert_eq!(combined.selection_card_label("top_0"), Some("Relative Ext Top0"));
    assert_eq!(combined.selection_card_label("top_1"), Some("Pack Top1"));

    // UI pack can carry ui_label_overlay.selection directly.
    let ui_pack = kaguya_native::ui_pack::UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "overrides",
                "selection": {"action_roles": {"explore": "UI Explore"}}
            }
        })
        .to_string(),
    )
    .unwrap();
    let mut ui_diags = Vec::new();
    let ui_overlay = kaguya_native::title::resolve_ui_pack_overlay(
        &ui_pack,
        &UiLabelRuntimeSources::default(),
        &mut ui_diags,
    );
    assert_eq!(ui_overlay.selection_action_label("explore"), Some("UI Explore"));
}


fn default_selection_label_overlay() -> ResolvedUiLabelOverlay {
    let pack = SelectionPack::from_value(&json!({
        "ui_label_overlay": {
            "mode": "on",
            "built_in_defaults": true,
            "selection": {
                "card_roles": {"top_0": "Slot"}
            }
        }
    }))
    .unwrap();
    resolve_selection_pack_overlay(
        &pack,
        &UiLabelRuntimeSources::default(),
        &mut Vec::new(),
    )
}

fn nonempty_alpha_bounds(frame: &FrameBuffer) -> Option<(i32, i32, i32, i32)> {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = i32::MIN;
    let mut max_y = i32::MIN;
    for y in 0..frame.height {
        for x in 0..frame.width {
            let o = ((y * frame.width + x) * 4) as usize;
            if frame.rgba[o + 3] != 0 {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    (min_x <= max_x).then_some((min_x, min_y, max_x, max_y))
}

fn nonempty_alpha_count(frame: &FrameBuffer) -> usize {
    frame
        .rgba
        .chunks_exact(4)
        .filter(|px| px[3] != 0)
        .count()
}

#[test]
fn selection_overlay_labels_clear_icons_use_palette_and_bold() {
    let overlay = default_selection_label_overlay();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();

    // Explore: safe band starts below icon rows (y<=80), expected palette.
    for state in ["on", "lock", "target", "click"] {
        frame.rgba.fill(0);
        let g = selection_expected_geometry(SelectionLabelFamily::Action, "explore", state).unwrap();
        let safe = selection_safe_box(SelectionLabelFamily::Action, "explore", state, &overlay.boxes).unwrap();
        let logical = Rect::new(g.origin_x + safe.x, g.origin_y + safe.y, safe.width, safe.height);
        draw_selection_label(
            &mut frame,
            &overlay,
            SelectionLabelFamily::Action,
            "explore",
            state,
            "Explore",
            g.origin_x,
            g.origin_y,
            None,
            None,
        )
        .unwrap();
        let b = nonempty_alpha_bounds(&frame).unwrap();
        assert!(b.0 >= logical.x && b.2 < logical.x + logical.width);
        assert!(b.1 < g.origin_y + 84, "{state}: explore label stays where the baked one was");
        let style = resolve_selection_action_label_style(&overlay, "explore", state, None);
        assert!(count_color_in_rect(&frame, logical, style.fill) > 0, "{state}: explore fill");
        assert!(count_color_in_rect(&frame, logical, style.outline) > 0, "{state}: explore outline");
        let center_y = (b.1 + b.3) as f32 / 2.0 - g.origin_y as f32;
        let expected_y = 93.0;
        assert!((center_y - expected_y).abs() <= 2.5, "{state}: explore center y {center_y}");
    }

    // Skip: label stays below play-triangle icon rows (y<=33), centered y~43.
    for state in ["on", "lock", "target", "click"] {
        frame.rgba.fill(0);
        let g = selection_expected_geometry(SelectionLabelFamily::Action, "skip", state).unwrap();
        let safe = selection_safe_box(SelectionLabelFamily::Action, "skip", state, &overlay.boxes).unwrap();
        let logical = Rect::new(g.origin_x + safe.x, g.origin_y + safe.y, safe.width, safe.height);
        draw_selection_label(
            &mut frame,
            &overlay,
            SelectionLabelFamily::Action,
            "skip",
            state,
            "Skip",
            g.origin_x,
            g.origin_y,
            None,
            None,
        )
        .unwrap();
        let b = nonempty_alpha_bounds(&frame).unwrap();
        assert!(b.0 >= logical.x && b.2 < logical.x + logical.width);
        assert!(b.1 <= g.origin_y + 36, "{state}: skip label covers the icon's lower edge");
        let style = resolve_selection_action_label_style(&overlay, "skip", state, None);
        assert!(count_color_in_rect(&frame, logical, style.fill) > 0, "{state}: skip fill");
        assert!(count_color_in_rect(&frame, logical, style.outline) > 0, "{state}: skip outline");
        let center_y = (b.1 + b.3) as f32 / 2.0 - g.origin_y as f32;
        assert!((center_y - 43.0).abs() <= 2.5, "{state}: skip center y {center_y}");
        let center_x = (b.0 + b.2) as f32 / 2.0 - g.origin_x as f32;
        assert!((center_x - 65.5).abs() <= 2.5, "{state}: skip center x {center_x}");
    }

    // Branch labels stay below phone (y<=88) and hearts (y<=93) icons.
    for (role, label, icon_bottom, expected_center_y) in [
        ("info_gather", "Gather Info", 88, 103.0f32),
        ("meeting", "Meeting", 93, 109.0f32),
    ] {
        for state in ["on", "target", "click"] {
            frame.rgba.fill(0);
            let g = selection_expected_geometry(SelectionLabelFamily::Branch, role, state).unwrap();
            let safe = selection_safe_box(SelectionLabelFamily::Branch, role, state, &overlay.boxes).unwrap();
            let logical =
                Rect::new(g.origin_x + safe.x, g.origin_y + safe.y, safe.width, safe.height);
            draw_selection_label(
                &mut frame,
                &overlay,
                SelectionLabelFamily::Branch,
                role,
                state,
                label,
                g.origin_x,
                g.origin_y,
                None,
                None,
            )
            .unwrap();
            let b = nonempty_alpha_bounds(&frame).unwrap();
            assert!(b.0 >= logical.x && b.2 < logical.x + logical.width);
            assert!(
                b.1 <= g.origin_y + icon_bottom + 8,
                "{role}/{state}: label covers the icon's lower edge"
            );
            let style = resolve_selection_branch_label_style(&overlay, role, state, None);
            assert!(count_color_in_rect(&frame, logical, style.fill) > 0);
            assert!(count_color_in_rect(&frame, logical, style.outline) > 0);
            let center_y = (b.1 + b.3) as f32 / 2.0 - g.origin_y as f32;
            assert!(
                (center_y - expected_center_y).abs() <= 2.5,
                "{role}/{state}: center y {center_y}"
            );
        }
    }

    // Card footer label uses default bold palette, centered vertically and
    // right-aligned near local x = W-22.
    for state in ["on", "lock", "target", "click"] {
        frame.rgba.fill(0);
        let g = selection_expected_geometry(SelectionLabelFamily::Card, "top_0", state).unwrap();
        let safe = selection_safe_box(SelectionLabelFamily::Card, "top_0", "on", &overlay.boxes).unwrap();
        let logical =
            Rect::new(g.origin_x + safe.x, g.origin_y + safe.y, safe.width, safe.height);
        draw_selection_label(
            &mut frame,
            &overlay,
            SelectionLabelFamily::Card,
            "top_0",
            state,
            "Slot",
            g.origin_x,
            g.origin_y,
            None,
            None,
        )
        .unwrap();
        let b = nonempty_alpha_bounds(&frame).unwrap();
        assert!(in_rect(logical, b.0, b.1) && in_rect(logical, b.2, b.3));
        assert!(
            b.2 >= logical.x + logical.width - 5,
            "{state}: card label should be right aligned near W-22"
        );
        let center_y = (b.1 + b.3) as f32 / 2.0 - g.origin_y as f32;
        assert!((center_y - 220.5).abs() <= 3.0, "{state}: card center y {center_y}");
        let style = resolve_selection_card_label_style(&overlay, "top_0", state, None);
        assert!(count_color_in_rect(&frame, logical, style.fill) > 0);
        assert!(count_color_in_rect(&frame, logical, style.outline) > 0);
    }

    // Selection labels render with bold weight 700: compare against the same
    // label drawn with the regular weight-400 path using the fallback font.
    let g = selection_expected_geometry(SelectionLabelFamily::Action, "skip", "on").unwrap();
    let safe_local = selection_safe_box(SelectionLabelFamily::Action, "skip", "on", &overlay.boxes).unwrap();
    let logical = Rect::new(
        g.origin_x + safe_local.x,
        g.origin_y + safe_local.y,
        safe_local.width,
        safe_local.height,
    );
    let style = resolve_selection_action_label_style(&overlay, "skip", "on", None);
    let spec = SaveLoadLabelDrawSpec {
        text: "Skip",
        safe: logical,
        align_x: UiLabelAlignX::Center,
        align_y: UiLabelAlignY::Center,
        font_height: style.font_height,
        min_font_height: style.min_font_height,
        max_width: style.max_width.unwrap_or(logical.width),
        max_lines: 1,
        line_pitch: None,
        fill: style.fill,
        outline: style.outline,
        outline_px: style.outline_px,
        shadow: None,
    };
    let mut regular = FrameBuffer::new(1280, 720).unwrap();
    let mut bold = FrameBuffer::new(1280, 720).unwrap();
    draw_save_load_label(&mut regular, &spec, None).unwrap();
    draw_save_load_label_weighted(&mut bold, &spec, 700, None).unwrap();
    let regular_bounds = nonempty_alpha_bounds(&regular).unwrap();
    let bold_bounds = nonempty_alpha_bounds(&bold).unwrap();
    assert!(
        nonempty_alpha_count(&bold) > nonempty_alpha_count(&regular),
        "weight 700 should fill more pixels than weight 400"
    );
    assert!(
        bold_bounds.2 >= regular_bounds.2,
        "bold spread should reach at least as far right"
    );
}

#[test]
fn selection_overlay_labels_scale_with_enlarged_frame_without_icon_drift() {
    let overlay = default_selection_label_overlay();
    let cases = [
        ("explore", "Explore", 80),
        ("skip", "Skip", 33),
        ("info_gather", "Gather Info", 88),
        ("meeting", "Meeting", 93),
    ];
    for (role, label, icon_bottom) in cases {
        let mut frame_1x = FrameBuffer::new(1280, 720).unwrap();
        let mut frame_2x = FrameBuffer::new(2560, 1440).unwrap();
        let (g, safe_local, family) = if matches!(role, "explore" | "skip") {
            let g = selection_expected_geometry(SelectionLabelFamily::Action, role, "on").unwrap();
            let safe = selection_safe_box(SelectionLabelFamily::Action, role, "on", &overlay.boxes).unwrap();
            (g, safe, SelectionLabelFamily::Action)
        } else {
            let g = selection_expected_geometry(SelectionLabelFamily::Branch, role, "on").unwrap();
            let safe = selection_safe_box(SelectionLabelFamily::Branch, role, "on", &overlay.boxes).unwrap();
            (g, safe, SelectionLabelFamily::Branch)
        };
        let origin_x = g.origin_x;
        let origin_y = g.origin_y;
        let draw = |frame: &mut FrameBuffer,
                    renderer: Option<&mut TextRenderer>| {
            if family == SelectionLabelFamily::Action {
                draw_selection_label(
                    frame, &overlay, SelectionLabelFamily::Action, role, "on", label, origin_x, origin_y, None, renderer,
                )
            } else {
                draw_selection_label(
                    frame, &overlay, SelectionLabelFamily::Branch, role, "on", label, origin_x, origin_y, None, renderer,
                )
            }
        };
        draw(&mut frame_1x, None).unwrap();
        draw(&mut frame_2x, None).unwrap();
        let b1 = nonempty_alpha_bounds(&frame_1x).unwrap();
        let b2 = nonempty_alpha_bounds(&frame_2x).unwrap();
        let logical_safe = Rect::new(
            origin_x + safe_local.x,
            origin_y + safe_local.y,
            safe_local.width,
            safe_local.height,
        );
        let scaled_safe = Rect::new(
            logical_safe.x * 2,
            logical_safe.y * 2,
            logical_safe.width * 2,
            logical_safe.height * 2,
        );
        assert!(b2.0 >= scaled_safe.x && b2.2 < scaled_safe.x + scaled_safe.width);
        assert!(
            b2.1 <= (origin_y + icon_bottom + 8) * 2,
            "{role}: enlarged label stays over the icon's edge"
        );
        let c1x = (b1.0 + b1.2) as f32;
        let c1y = (b1.1 + b1.3) as f32;
        let c2x = (b2.0 + b2.2) as f32;
        let c2y = (b2.1 + b2.3) as f32;
        assert!((c2x - c1x * 2.0).abs() <= 6.0, "{role}: x scale drift {c1x} -> {c2x}");
        assert!((c2y - c1y * 2.0).abs() <= 6.0, "{role}: y scale drift {c1y} -> {c2y}");
        let h1 = b1.3 - b1.1 + 1;
        let h2 = b2.3 - b2.1 + 1;
        assert!(h2 > h1, "{role}: enlarged label should grow");
        assert!(
            (h2 - h1 * 2).abs() <= 8,
            "{role}: label height should scale with the frame {h1} -> {h2} (5x7 fallback quantisation allowed)"
        );
    }
}

#[test]
fn selection_overlay_host_font_labels_are_bold_contained_and_crisp() {
    let font_path = fixture_font("LiberationSans-Regular.ttf");
    let mut renderer = TextRenderer::load(&font_path, 12, None).unwrap();
    let overlay = default_selection_label_overlay();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    for (role, label, icon_bottom, expected_center_y, family) in [
        ("explore", "Explore", 80, 93.0f32, SelectionLabelFamily::Action),
        ("skip", "Skip", 33, 43.0f32, SelectionLabelFamily::Action),
        ("info_gather", "Gather Info", 88, 103.0f32, SelectionLabelFamily::Branch),
        ("meeting", "Meeting", 93, 109.0f32, SelectionLabelFamily::Branch),
    ] {
        frame.rgba.fill(0);
        let (g, safe_local) = if family == SelectionLabelFamily::Action {
            (
                selection_expected_geometry(SelectionLabelFamily::Action, role, "on").unwrap(),
                selection_safe_box(SelectionLabelFamily::Action, role, "on", &overlay.boxes).unwrap(),
            )
        } else {
            (
                selection_expected_geometry(SelectionLabelFamily::Branch, role, "on").unwrap(),
                selection_safe_box(SelectionLabelFamily::Branch, role, "on", &overlay.boxes).unwrap(),
            )
        };
        let logical = Rect::new(
            g.origin_x + safe_local.x,
            g.origin_y + safe_local.y,
            safe_local.width,
            safe_local.height,
        );
        if family == SelectionLabelFamily::Action {
            draw_selection_label(
                &mut frame,
                &overlay,
                SelectionLabelFamily::Action,
                role,
                "on",
                label,
                g.origin_x,
                g.origin_y,
                None,
                Some(&mut renderer),
            )
            .unwrap();
        } else {
            draw_selection_label(
                &mut frame,
                &overlay,
                SelectionLabelFamily::Branch,
                role,
                "on",
                label,
                g.origin_x,
                g.origin_y,
                None,
                Some(&mut renderer),
            )
            .unwrap();
        }
        let b = nonempty_alpha_bounds(&frame).unwrap();
        assert!(b.0 >= logical.x && b.2 < logical.x + logical.width);
        assert!(b.1 <= g.origin_y + icon_bottom + 8);
        let center_y = (b.1 + b.3) as f32 / 2.0 - g.origin_y as f32;
        assert!((center_y - expected_center_y).abs() <= 2.5, "{role}: center {center_y}");
        let style = if family == SelectionLabelFamily::Action {
            resolve_selection_action_label_style(&overlay, role, "on", None)
        } else {
            resolve_selection_branch_label_style(&overlay, role, "on", None)
        };
        assert!(count_color_in_rect(&frame, logical, style.fill) > 0, "{role} fill");
        assert!(count_color_in_rect(&frame, logical, style.outline) > 0, "{role} outline");
    }

    // Host-font bold path fills more pixels than the regular weight path.
    let g = selection_expected_geometry(SelectionLabelFamily::Action, "skip", "on").unwrap();
    let safe_local = selection_safe_box(SelectionLabelFamily::Action, "skip", "on", &overlay.boxes).unwrap();
    let logical = Rect::new(
        g.origin_x + safe_local.x,
        g.origin_y + safe_local.y,
        safe_local.width,
        safe_local.height,
    );
    let style = resolve_selection_action_label_style(&overlay, "skip", "on", None);
    let spec = SaveLoadLabelDrawSpec {
        text: "Skip",
        safe: logical,
        align_x: UiLabelAlignX::Center,
        align_y: UiLabelAlignY::Center,
        font_height: style.font_height,
        min_font_height: style.min_font_height,
        max_width: style.max_width.unwrap_or(logical.width),
        max_lines: 1,
        line_pitch: None,
        fill: style.fill,
        outline: style.outline,
        outline_px: style.outline_px,
        shadow: None,
    };
    let mut regular = FrameBuffer::new(1280, 720).unwrap();
    let mut bold = FrameBuffer::new(1280, 720).unwrap();
    draw_save_load_label(&mut regular, &spec, Some(&mut renderer)).unwrap();
    draw_save_load_label_weighted(&mut bold, &spec, 700, Some(&mut renderer)).unwrap();
    assert!(nonempty_alpha_count(&bold) > nonempty_alpha_count(&regular));
}
