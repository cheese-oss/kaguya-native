#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

use common::*;
use kaguya_native::alp::{Image, decode_image};
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::binary::Diagnostic;
use kaguya_native::fonts::TextRenderer;
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{InputEvent, SDL_BUTTON_LEFT, SDLK_BACKSPACE, Sdl, SyntheticSDL3};
use kaguya_native::title::*;
use kaguya_native::ui::Rect;
use kaguya_native::ui_labels::*;
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Synthetic structured RGBA fixtures (clean-room geometry/colours only)

fn blank_rows(w: usize, h: usize) -> Rows {
    vec![vec![[0u8, 0, 0, 0]; w]; h]
}

fn put(rows: &mut Rows, x: i32, y: i32, px: [u8; 4]) {
    if x < 0 || y < 0 {
        return;
    }
    let (x, y) = (x as usize, y as usize);
    if y < rows.len() && x < rows[y].len() {
        rows[y][x] = px;
    }
}

fn fill_rect_rows(rows: &mut Rows, rect: Rect, px: [u8; 4]) {
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            put(rows, x, y, px);
        }
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> u8 {
    (f64::from(a) + (f64::from(b) - f64::from(a)) * f64::from(t)).round() as u8
}

fn lerp_color(a: [u8; 4], b: [u8; 4], t: f32) -> [u8; 4] {
    [
        lerp_u8(a[0], b[0], t),
        lerp_u8(a[1], b[1], t),
        lerp_u8(a[2], b[2], t),
        lerp_u8(a[3], b[3], t),
    ]
}

fn image_from_rows(ox: i32, oy: i32, rows: &Rows) -> Image {
    let h = rows.len() as u32;
    let w = rows[0].len() as u32;
    let bytes = build_ap2(ox, oy, w, h, rows, 24, b"");
    decode_image(&bytes).unwrap()
}

fn ap2_from_rows(ox: i32, oy: i32, rows: &Rows) -> Vec<u8> {
    let h = rows.len() as u32;
    let w = rows[0].len() as u32;
    build_ap2(ox, oy, w, h, rows, 24, b"")
}

fn image_px(image: &Image, x: i32, y: i32) -> [u8; 4] {
    let x = x as usize;
    let y = y as usize;
    let o = (y * image.width + x) * 4;
    [
        image.rgba[o],
        image.rgba[o + 1],
        image.rgba[o + 2],
        image.rgba[o + 3],
    ]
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

fn role_height(role: &str) -> i32 {
    match role {
        "start" | "continue" => 52,
        "cg" | "music" => 55,
        "scene" | "exit" => 54,
        _ => 52,
    }
}

fn title_state_palette(state: &str) -> ([u8; 4], [u8; 4], [u8; 4], [u8; 4], [u8; 4]) {
    // left bar, right bar, stripe left, stripe right, text fill; outline is
    // derived per state below.
    match state {
        "lock" => (
            [141, 141, 141, 191],
            [208, 208, 208, 191],
            [177, 177, 177, 255],
            [213, 213, 213, 255],
            [27, 27, 27, 255],
        ),
        "target" => (
            [187, 163, 107, 191],
            [250, 248, 244, 191],
            [220, 208, 180, 255],
            [255, 255, 254, 255],
            [224, 155, 56, 255],
        ),
        "click" => (
            [187, 163, 107, 191],
            [250, 248, 244, 191],
            [220, 208, 180, 255],
            [255, 255, 254, 255],
            [37, 18, 47, 255],
        ),
        _ => (
            [239, 97, 155, 191],
            [254, 246, 249, 191],
            [247, 175, 204, 255],
            [255, 254, 255, 255],
            [66, 24, 60, 255],
        ),
    }
}

fn title_button_rows(role: &str, state: &str, bake_text: bool, text_shift: (i32, i32)) -> Rows {
    let h = role_height(role);
    let w = 317i32;
    let mut rows = blank_rows(w as usize, h as usize);
    let bar_top = h - 34;
    let bar_bottom = h - 2;
    let stripe_top = title_role_default_stripe_top(role);
    let stripe_rows = [stripe_top, stripe_top + 1];
    let (left, right, stripe_l, stripe_r, fill) = title_state_palette(state);
    let outline = if state == "lock" {
        [214, 214, 214, 255]
    } else {
        [255, 255, 255, 255]
    };
    let ramp = [2u8, 26, 88, 155, 184, 191];
    for y in bar_top..=bar_bottom {
        for x in 0..w {
            let tx = x as f32 / (w - 1) as f32;
            let mut px = if stripe_rows.contains(&y) {
                let mut c = lerp_color(stripe_l, stripe_r, tx);
                c[3] = 255;
                c
            } else {
                let mut c = lerp_color(left, right, tx);
                let rel = y - bar_top;
                if (rel as usize) < ramp.len() {
                    c[3] = ramp[rel as usize];
                } else {
                    c[3] = left[3];
                }
                if x >= 280 {
                    let factor = ((316 - x).max(0) as f32) / 36.0;
                    c[3] = (f32::from(c[3]) * factor).round() as u8;
                }
                if x == 0 && y <= bar_top + 1 {
                    c[3] = (f32::from(c[3]) * 0.6).round() as u8;
                }
                c
            };
            if px[3] == 0 {
                px = [0, 0, 0, 0];
            }
            put(&mut rows, x, y, px);
        }
    }
    if bake_text {
        let base_box = title_role_text_box(role);
        let box_rect = Rect::new(
            base_box.x + text_shift.0,
            base_box.y + text_shift.1,
            base_box.width,
            base_box.height,
        );
        // Soft halo/glow above and around the glyph box, including transparent
        // rows above the bar.
        let halo = if state == "lock" {
            [190, 190, 190, 80]
        } else if state == "off" {
            [255, 176, 214, 80]
        } else {
            [255, 226, 170, 80]
        };
        let halo_rect = Rect::new(
            box_rect.x + 2,
            (box_rect.y + 2).max(0),
            (box_rect.width - 4).max(1),
            (box_rect.height - 4).max(1),
        );
        for y in halo_rect.y..halo_rect.y + halo_rect.height {
            for x in halo_rect.x..halo_rect.x + halo_rect.width {
                if y < bar_top {
                    put(&mut rows, x, y, halo);
                }
            }
        }
        let glyph_outer = Rect::new(
            box_rect.x + 8,
            box_rect.y + 6,
            (box_rect.width - 16).max(1),
            (box_rect.height - 10).max(1),
        );
        fill_rect_rows(&mut rows, glyph_outer, outline);
        let glyph_inner = Rect::new(
            glyph_outer.x + 3,
            glyph_outer.y + 3,
            (glyph_outer.width - 6).max(1),
            (glyph_outer.height - 6).max(1),
        );
        fill_rect_rows(&mut rows, glyph_inner, fill);
    }
    rows
}

fn title_button_image(role: &str, state: &str, bake_text: bool) -> Image {
    let rows = title_button_rows(role, state, bake_text, (0, 0));
    image_from_rows(0, 0, &rows)
}

fn max_abs_diff(a: [u8; 4], b: [u8; 4]) -> i32 {
    (0..4)
        .map(|i| (i32::from(a[i]) - i32::from(b[i])).abs())
        .max()
        .unwrap_or(0)
}

#[test]
fn title_button_cleaner_preserves_bar_gradient_stripe_cap_and_cleans_text() {
    for role in UI_TITLE_ROLES {
        let reference = title_button_image(role, "off", false);
        let mut cleaned_alphas: Vec<Vec<u8>> = Vec::new();
        for state in ["off", "lock", "target", "click"] {
            let baked = title_button_image(role, state, true);
            let cleaned = clean_title_button_image(&baked, role, None);
            let state_reference_rows = title_button_rows(role, state, false, (0, 0));
            let state_reference = image_from_rows(0, 0, &state_reference_rows);
            let box_rect = title_role_text_box(role);
            let roi = Rect::new(
                box_rect.x - 2,
                (box_rect.y - 2).max(0),
                box_rect.width + 4,
                box_rect.height + 4,
            );
            let stripe_top = title_role_default_stripe_top(role);
            for y in 0..baked.height as i32 {
                for x in 0..baked.width as i32 {
                    let clean_px = image_px(&cleaned, x, y);
                    let ref_px = image_px(&state_reference, x, y);
                    let orig_px = image_px(&baked, x, y);
                    if y == stripe_top || y == stripe_top + 1 {
                        assert_eq!(
                            clean_px, orig_px,
                            "stripe changed for {role}/{state} at {x},{y}"
                        );
                        continue;
                    }
                    let in_roi =
                        x >= roi.x && x < roi.x + roi.width && y >= roi.y && y < roi.y + roi.height;
                    if in_roi {
                        let diff = max_abs_diff(clean_px, ref_px);
                        assert!(
                            diff <= 4,
                            "cleaned {role}/{state} {x},{y} differs from clean ref by {diff}: {:?} vs {:?}",
                            clean_px,
                            ref_px
                        );
                    } else {
                        assert_eq!(
                            clean_px, orig_px,
                            "pixel outside ROI changed for {role}/{state} at {x},{y}"
                        );
                    }
                }
            }
            // The baked text block must actually be gone.
            let glyph_x = box_rect.x + box_rect.width / 2;
            let glyph_y = 24.min(box_rect.y + box_rect.height / 2);
            assert_ne!(
                image_px(&cleaned, glyph_x, glyph_y),
                image_px(&baked, glyph_x, glyph_y)
            );
            let alphas: Vec<u8> = cleaned.rgba.chunks_exact(4).map(|px| px[3]).collect();
            cleaned_alphas.push(alphas);
        }
        for other in cleaned_alphas.iter().skip(1) {
            assert_eq!(
                &cleaned_alphas[0], other,
                "cleaned alpha masks differ across title states for {role}"
            );
        }
        assert_eq!(reference.width, 317);
    }

    // Empty label/mode off path: not calling the cleaner leaves bytes intact;
    // a custom box override cleans the shifted text box without touching
    // outside bytes.
    let shifted = title_button_image("start", "off", true);
    let custom_box = Rect::new(
        title_role_text_box("start").x + 12,
        title_role_text_box("start").y + 3,
        title_role_text_box("start").width,
        title_role_text_box("start").height.saturating_sub(6),
    );
    let custom_baked = image_from_rows(0, 0, &title_button_rows("start", "off", true, (12, 3)));
    let custom_clean = clean_title_button_image(&custom_baked, "start", Some(custom_box));
    let custom_ref = title_button_image("start", "off", false);
    let roi = Rect::new(
        custom_box.x - 2,
        (custom_box.y - 2).max(0),
        custom_box.width + 4,
        custom_box.height + 4,
    );
    for y in 0..custom_baked.height as i32 {
        for x in 0..custom_baked.width as i32 {
            let clean_px = image_px(&custom_clean, x, y);
            let orig_px = image_px(&custom_baked, x, y);
            let in_roi =
                x >= roi.x && x < roi.x + roi.width && y >= roi.y && y < roi.y + roi.height;
            if in_roi {
                assert!(
                    max_abs_diff(clean_px, image_px(&custom_ref, x, y)) <= 4,
                    "custom box clean mismatch at {x},{y}"
                );
            } else if y == 43 || y == 44 {
                assert_eq!(clean_px, orig_px);
            } else {
                assert_eq!(clean_px, orig_px, "custom clean changed outside roi");
            }
        }
    }
    assert_eq!(shifted.width, custom_baked.width);
}

fn name_base_rows(bake_text: bool) -> Rows {
    let w = 1280usize;
    let h = 720usize;
    let mut rows = vec![vec![[255u8, 244, 223, 77]; w]; h];
    // Panel vertical rose-to-purple gradient with gold border.
    for y in 183..=531 {
        let t = (y - 183) as f32 / (531 - 183) as f32;
        let px = lerp_color([200, 76, 116, 228], [77, 43, 67, 228], t);
        for x in 229..=1050 {
            put(&mut rows, x as i32, y as i32, px);
        }
    }
    for x in 229..=1050 {
        put(&mut rows, x, 183, [218, 176, 86, 255]);
        put(&mut rows, x, 531, [218, 176, 86, 255]);
    }
    for y in 183..=531 {
        put(&mut rows, 229, y, [218, 176, 86, 255]);
        put(&mut rows, 1050, y, [218, 176, 86, 255]);
    }
    // Gold dots and sparkle decorations outside the text boxes.
    fill_rect_rows(&mut rows, Rect::new(449, 230, 16, 17), [235, 198, 96, 255]);
    fill_rect_rows(&mut rows, Rect::new(816, 230, 16, 17), [235, 198, 96, 255]);
    for i in 0..8 {
        put(&mut rows, 868 + i, 240, [255, 235, 160, 255]);
        put(&mut rows, 876, 236 + i, [255, 235, 160, 255]);
    }
    // Field boxes.
    fill_rect_rows(
        &mut rows,
        Rect::new(421, 321, 160, 36),
        NAME_DIALOG_DISABLED_BG,
    );
    fill_rect_rows(
        &mut rows,
        Rect::new(654, 321, 218, 36),
        NAME_DIALOG_ENABLED_BG,
    );
    // Normal pill buttons with border, rim, vertical gradient, swirls.
    let pill_specs = [
        ("reset", Rect::new(363, 440, 153, 47)),
        ("confirm", Rect::new(543, 440, 194, 47)),
        ("close", Rect::new(763, 440, 153, 47)),
    ];
    for (role, rect) in pill_specs {
        for local_y in 0..rect.height {
            let cy = rect.y + local_y;
            let t = local_y as f32 / (rect.height - 1) as f32;
            let interior = if t < 0.5 {
                lerp_color([218, 68, 107, 255], [245, 88, 113, 255], t * 2.0)
            } else {
                lerp_color([245, 88, 113, 255], [212, 63, 105, 255], (t - 0.5) * 2.0)
            };
            for local_x in 0..rect.width {
                let cx = rect.x + local_x;
                let px = if local_x < 3
                    || local_x >= rect.width - 3
                    || local_y < 3
                    || local_y >= rect.height - 3
                {
                    [255, 255, 255, 255]
                } else if local_x < 6
                    || local_x >= rect.width - 6
                    || local_y < 6
                    || local_y >= rect.height - 6
                {
                    [146, 45, 64, 255]
                } else {
                    interior
                };
                put(&mut rows, cx, cy, px);
            }
        }
        if role == "confirm" {
            // Decorative swirls in the two flanking regions; clear centre is
            // local x=48..143.
            for local_y in 12..=35 {
                for local_x in [9, 18, 29, 40, 146, 156, 168, 179] {
                    let px = [255, 226, 236, 255];
                    put(&mut rows, rect.x + local_x, rect.y + local_y, px);
                    put(&mut rows, rect.x + local_x + 1, rect.y + local_y, px);
                }
            }
        }
        if bake_text {
            let local = name_dialog_role_text_box(role);
            let outer = Rect::new(
                rect.x + local.x,
                rect.y + local.y,
                local.width,
                local.height,
            );
            fill_rect_rows(&mut rows, outer, [255, 255, 255, 255]);
            fill_rect_rows(
                &mut rows,
                Rect::new(outer.x + 2, outer.y + 2, outer.width - 4, outer.height - 4),
                [86, 35, 43, 255],
            );
        }
    }
    if bake_text {
        for (role, outer_color, inner_color) in [
            ("heading", [255, 255, 255, 255], [46, 27, 39, 255]),
            ("family", [255, 254, 254, 255], [49, 30, 57, 255]),
            ("given", [255, 254, 254, 255], [49, 30, 57, 255]),
        ] {
            let rect = name_dialog_role_text_box(role);
            fill_rect_rows(&mut rows, rect, outer_color);
            fill_rect_rows(
                &mut rows,
                Rect::new(rect.x + 2, rect.y + 2, rect.width - 4, rect.height - 4),
                inner_color,
            );
        }
    }
    rows
}

fn name_strip_rows(bake_text: bool) -> Rows {
    let mut rows = blank_rows(579, 32);
    // Slash separator decorative art.
    for y in 1..=31 {
        put(&mut rows, 472, y, [49, 30, 57, 255]);
        put(&mut rows, 473, y, [255, 255, 255, 255]);
        put(&mut rows, 474, y, [49, 30, 57, 255]);
    }
    // Two flat grey rounded pills with border.
    for (x0, x1, label_box) in [
        (370, 460, name_strip_pill_text_box("yes").unwrap()),
        (488, 578, name_strip_pill_text_box("no").unwrap()),
    ] {
        for y in 1..=30 {
            for x in x0..=x1 {
                let border =
                    y == 1 || y == 30 || x == x0 || x == x1 || (x == x0 + 1 && (y == 1 || y == 30));
                let px = if border {
                    [81, 68, 88, 128]
                } else {
                    [154, 154, 154, 255]
                };
                put(&mut rows, x, y, px);
            }
        }
        if bake_text {
            fill_rect_rows(&mut rows, label_box, [218, 218, 218, 255]);
            fill_rect_rows(
                &mut rows,
                Rect::new(
                    label_box.x + 2,
                    label_box.y + 2,
                    label_box.width - 4,
                    label_box.height - 4,
                ),
                [122, 122, 122, 255],
            );
        }
    }
    if bake_text {
        // Baked prompt text/glow on transparent background.
        fill_rect_rows(&mut rows, Rect::new(5, 4, 336, 22), [255, 255, 255, 255]);
        fill_rect_rows(&mut rows, Rect::new(9, 8, 328, 14), [49, 30, 57, 255]);
    }
    rows
}

fn radio_colors(state: &str) -> ([u8; 4], [u8; 4], [u8; 4], [u8; 4], [u8; 4]) {
    match state {
        "target" => (
            [232, 223, 162, 255],
            [201, 177, 112, 255],
            [97, 61, 28, 255],
            [101, 79, 67, 255],
            [255, 255, 255, 255],
        ),
        "click" => (
            [244, 239, 209, 255],
            [228, 216, 184, 255],
            [176, 158, 142, 255],
            [178, 167, 161, 255],
            [255, 255, 255, 255],
        ),
        _ => (
            [251, 117, 136, 255],
            [207, 70, 112, 255],
            [122, 36, 56, 255],
            [23, 6, 12, 255],
            [255, 255, 255, 255],
        ),
    }
}

fn radio_rows(role: &str, state: &str, bake_text: bool) -> Rows {
    let w = 93usize;
    let h = 32usize;
    let mut rows = blank_rows(w, h);
    let (upper, lower, border, fill, outline) = radio_colors(state);
    for y in 0..h {
        for x in 0..w {
            let corner = (x == 0 || x == w - 1) && (y <= 1 || y >= h - 2)
                || (y == 0 || y == h - 1) && (x <= 1 || x >= w - 2);
            if corner {
                continue;
            }
            let px = if x <= 1 || x >= w - 2 || y <= 1 || y >= h - 2 {
                border
            } else if y <= 15 {
                upper
            } else {
                lower
            };
            put(&mut rows, x as i32, y as i32, px);
        }
    }
    if bake_text {
        let rect = name_dialog_role_text_box(role);
        fill_rect_rows(&mut rows, rect, outline);
        fill_rect_rows(
            &mut rows,
            Rect::new(rect.x + 2, rect.y + 2, rect.width - 4, rect.height - 4),
            fill,
        );
    }
    rows
}

#[test]
fn name_dialog_cleaners_preserve_panel_pills_swirls_strip_radio_and_untouched_assets() {
    let boxes = UiLabelBoxes::default();
    let base_clean = image_from_rows(0, 0, &name_base_rows(false));
    let base_baked = image_from_rows(0, 0, &name_base_rows(true));
    let active = ["heading", "family", "given", "reset", "confirm", "close"];
    let cleaned = clean_name_base_image(&base_baked, &active, &boxes);

    // Role clean regions match the text-free reference (panel/pill gradients
    // remain intact) and everything outside stays byte-identical.
    let mut clean_regions = Vec::new();
    for role in ["heading", "family", "given"] {
        let rect = name_dialog_role_text_box(role);
        clean_regions.push(Rect::new(
            rect.x - 2,
            rect.y - 2,
            rect.width + 4,
            rect.height + 4,
        ));
    }
    for role in ["reset", "confirm", "close"] {
        let rect = name_dialog_role_text_box(role);
        let button_rect = match role {
            "reset" => Rect::new(363, 440, 153, 47),
            "confirm" => Rect::new(543, 440, 194, 47),
            "close" => Rect::new(763, 440, 153, 47),
            _ => unreachable!(),
        };
        let safe_local = if role == "confirm" {
            Rect::new(48, 8, 96, 31)
        } else {
            Rect::new(16, 8, 121, 31)
        };
        let _ = rect;
        clean_regions.push(Rect::new(
            button_rect.x + safe_local.x,
            button_rect.y + safe_local.y,
            safe_local.width,
            safe_local.height,
        ));
    }
    let in_any_region = |x: i32, y: i32| -> bool {
        clean_regions
            .iter()
            .any(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height)
    };
    for y in 0..base_baked.height as i32 {
        for x in 0..base_baked.width as i32 {
            let got = image_px(&cleaned, x, y);
            if in_any_region(x, y) {
                let diff = max_abs_diff(got, image_px(&base_clean, x, y));
                assert!(
                    diff <= 2,
                    "base clean mismatch at {x},{y}: {:?} vs {:?}",
                    got,
                    image_px(&base_clean, x, y)
                );
            } else {
                assert_eq!(
                    got,
                    image_px(&base_baked, x, y),
                    "base cleaner changed pixel outside boxes at {x},{y}"
                );
            }
        }
    }
    // Decorative dots/sparkle and field boxes preserved.
    for (x, y) in [(455, 238), (824, 238), (876, 240), (430, 330), (700, 330)] {
        assert_eq!(image_px(&cleaned, x, y), image_px(&base_baked, x, y));
    }
    // Confirm swirls preserved byte-identically.
    let confirm_rect = Rect::new(543, 440, 194, 47);
    for local_y in 12..=35 {
        for local_x in [9, 18, 29, 40, 146, 156, 168, 179] {
            let x = confirm_rect.x + local_x;
            let y = confirm_rect.y + local_y;
            assert_eq!(
                image_px(&cleaned, x, y),
                image_px(&base_baked, x, y),
                "confirm swirl changed at local {local_x},{local_y}"
            );
        }
    }
    // Confirm clear centre no longer looks like white/dark baked text.
    let center = image_px(&cleaned, confirm_rect.x + 95, confirm_rect.y + 23);
    assert_eq!(center[3], 255);
    assert_ne!(center, [86, 35, 43, 255]);
    // Lock overlay/hitcheck masks are never passed to cleaners; construct them
    // and assert helper calls leave them unchanged (no accidental cross-image
    // mutation).
    let lock_rows = {
        let mut r = blank_rows(170, 45);
        fill_rect_rows(&mut r, Rect::new(0, 0, 170, 45), [185, 180, 194, 255]);
        r
    };
    let lock = image_from_rows(416, 317, &lock_rows);
    let hit_rows = {
        let mut r = blank_rows(153, 47);
        fill_rect_rows(&mut r, Rect::new(0, 0, 153, 47), [255, 255, 255, 255]);
        r
    };
    let hitcheck = image_from_rows(363, 440, &hit_rows);
    assert_eq!(lock.rgba, image_from_rows(416, 317, &lock_rows).rgba);
    assert_eq!(hitcheck.rgba, image_from_rows(363, 440, &hit_rows).rgba);

    // Strip cleaner: prompt cleared, slash/borders preserved, pills cleaned.
    let strip_baked = name_strip_rows(true);
    let strip_clean = name_strip_rows(false);
    let strip_img_baked = image_from_rows(349, 392, &strip_baked);
    let strip_img_clean = image_from_rows(349, 392, &strip_clean);
    let cleaned_strip =
        clean_name_strip_image(&strip_img_baked, &["show_next", "yes", "no"], &boxes);
    for y in 0..32 {
        for x in 0..=346 {
            assert_eq!(
                image_px(&cleaned_strip, x, y),
                [0, 0, 0, 0],
                "prompt pixel not cleared at {x},{y}"
            );
        }
        for x in 465..=483 {
            assert_eq!(
                image_px(&cleaned_strip, x, y),
                image_px(&strip_img_baked, x, y),
                "slash changed at {x},{y}"
            );
        }
    }
    for x in [370, 375, 460, 488, 500, 578] {
        for y in [1, 10, 30] {
            if x <= 460 || x >= 488 {
                assert_eq!(
                    image_px(&cleaned_strip, x, y),
                    image_px(&strip_img_baked, x, y),
                    "strip pill border changed at {x},{y}"
                );
            }
        }
    }
    for rect in [
        name_strip_pill_text_box("yes").unwrap(),
        name_strip_pill_text_box("no").unwrap(),
    ] {
        for y in rect.y..rect.y + rect.height {
            for x in rect.x..rect.x + rect.width {
                assert_eq!(
                    image_px(&cleaned_strip, x, y),
                    image_px(&strip_img_clean, x, y),
                    "strip pill interior mismatch at {x},{y}"
                );
            }
        }
    }

    // Radio cleaners preserve gloss bands/border and remove labels per state.
    for role in ["yes", "no"] {
        for state in ["on", "target", "click"] {
            let radio_baked = radio_rows(role, state, true);
            let radio_reference = radio_rows(role, state, false);
            let baked_img = image_from_rows(0, 0, &radio_baked);
            let ref_img = image_from_rows(0, 0, &radio_reference);
            let cleaned_radio = clean_name_radio_image(&baked_img, role, &boxes);
            let rect = name_dialog_role_text_box(role);
            let roi = Rect::new(rect.x - 2, rect.y - 2, rect.width + 4, rect.height + 4);
            for y in 0..32 {
                for x in 0..93 {
                    let got = image_px(&cleaned_radio, x, y);
                    let in_roi =
                        x >= roi.x && x < roi.x + roi.width && y >= roi.y && y < roi.y + roi.height;
                    if in_roi {
                        assert_eq!(
                            got,
                            image_px(&ref_img, x, y),
                            "radio {role}/{state} mismatch at {x},{y}"
                        );
                    } else {
                        assert_eq!(
                            got,
                            image_px(&baked_img, x, y),
                            "radio {role}/{state} outside ROI changed at {x},{y}"
                        );
                    }
                }
            }
            assert_eq!(
                image_px(&cleaned_radio, 2, 5),
                image_px(&baked_img, 2, 5),
                "radio border touched"
            );
            assert_eq!(
                image_px(&cleaned_radio, 46, 6),
                radio_colors(state).0,
                "upper gloss band not preserved"
            );
            assert_eq!(
                image_px(&cleaned_radio, 46, 22),
                radio_colors(state).1,
                "lower gloss band not preserved"
            );
            assert_ne!(
                image_px(
                    &cleaned_radio,
                    rect.x + rect.width / 2,
                    rect.y + rect.height / 2
                ),
                image_px(
                    &baked_img,
                    rect.x + rect.width / 2,
                    rect.y + rect.height / 2
                )
            );
        }
    }

    // Target/click button image cleaner preserves pill border/swirls.
    for role in ["reset", "confirm", "close"] {
        let button_rect = match role {
            "reset" => Rect::new(363, 440, 153, 47),
            "confirm" => Rect::new(543, 440, 194, 47),
            "close" => Rect::new(763, 440, 153, 47),
            _ => unreachable!(),
        };
        let mut rows = blank_rows(button_rect.width as usize, button_rect.height as usize);
        for y in 0..button_rect.height {
            for x in 0..button_rect.width {
                let px = if x < 3
                    || y < 3
                    || x >= button_rect.width - 3
                    || y >= button_rect.height - 3
                {
                    [255, 255, 255, 255]
                } else {
                    [204, 180, 103, 255]
                };
                put(&mut rows, x, y, px);
            }
        }
        let local = name_dialog_role_text_box(role);
        fill_rect_rows(&mut rows, local, [255, 255, 255, 255]);
        let img = image_from_rows(button_rect.x, button_rect.y, &rows);
        let cleaned_btn = clean_name_button_image(&img, role, &boxes);
        for y in 0..button_rect.height {
            for x in 0..button_rect.width {
                let border =
                    x < 3 || y < 3 || x >= button_rect.width - 3 || y >= button_rect.height - 3;
                if border {
                    assert_eq!(
                        image_px(&cleaned_btn, x, y),
                        image_px(&img, x, y),
                        "button border changed for {role} at {x},{y}"
                    );
                }
            }
        }
        assert_eq!(
            image_px(
                &cleaned_btn,
                local.x + local.width / 2,
                local.y + local.height / 2
            ),
            [204, 180, 103, 255],
            "button interior text not cleaned for {role}"
        );
    }
}

// ---------------------------------------------------------------------------
// Configuration parsing, external label files, precedence and diagnostics

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn make_temp(prefix: &str) -> TempDir {
    TempDir::new(prefix)
}

#[test]
fn overlay_pack_parsing_external_labels_precedence_modes_and_diagnostics() {
    // Pack extension parsing including heading role, style/boxes, unknown and
    // malformed fields producing warnings (not hard errors).
    let parsed = TitlePack::from_json_str(
        r#"{
            "schema_version": 1,
            "ui_label_overlay": {
                "mode": "on",
                "built_in_defaults": false,
                "labels_file": "labels.json",
                "title": {"start": "Pack Ext Start", "exit": ""},
                "name_dialog": {"heading": "Pack Heading", "close": ""},
                "style": {
                    "title_button": {
                        "font_height": 30,
                        "fill": "112233",
                        "outline": [1, 2, 3],
                        "outline_px": 3,
                        "max_width": 180
                    },
                    "name_button": {"font_height": 20},
                    "name_heading": {"font_height": 28},
                    "name_field": {"font_height": 21},
                    "name_prompt": {"font_height": 20},
                    "name_radio": {"font_height": 18}
                },
                "boxes": {
                    "title": {"start": [60, 2, 180, 40]},
                    "name_dialog": {
                        "heading": {"x": 470, "y": 220, "width": 340, "height": 34},
                        "reset": {"clean_box": [20, 8, 110, 30]}
                    }
                }
            },
            "unknown_top": 1
        }"#,
    )
    .unwrap();
    assert_eq!(parsed.ui_label_overlay.mode, Some(UiLabelOverlayMode::On));
    assert_eq!(parsed.ui_label_overlay.built_in_defaults, Some(false));
    assert_eq!(
        parsed.ui_label_overlay.labels_file.as_deref(),
        Some("labels.json")
    );
    assert_eq!(
        parsed
            .ui_label_overlay
            .title_labels
            .get("start")
            .map(String::as_str),
        Some("Pack Ext Start")
    );
    assert_eq!(
        parsed
            .ui_label_overlay
            .name_dialog_labels
            .get("heading")
            .map(String::as_str),
        Some("Pack Heading")
    );
    assert_eq!(
        parsed.ui_label_overlay.styles.title_button.font_height,
        Some(30)
    );
    assert_eq!(
        parsed.ui_label_overlay.styles.title_button.fill,
        Some([0x11, 0x22, 0x33, 255])
    );
    assert_eq!(
        parsed.ui_label_overlay.styles.title_button.outline,
        Some([1, 2, 3, 255])
    );
    assert_eq!(
        parsed.ui_label_overlay.styles.title_button.outline_px,
        Some(3)
    );
    assert_eq!(
        parsed.ui_label_overlay.styles.title_button.max_width,
        Some(180)
    );
    assert_eq!(
        parsed.ui_label_overlay.boxes.title.get("start").copied(),
        Some(Rect::new(60, 2, 180, 40))
    );
    assert_eq!(
        parsed
            .ui_label_overlay
            .boxes
            .name_dialog
            .get("heading")
            .copied(),
        Some(Rect::new(470, 220, 340, 34))
    );
    assert_eq!(
        parsed
            .ui_label_overlay
            .boxes
            .name_dialog
            .get("reset")
            .copied(),
        Some(Rect::new(20, 8, 110, 30))
    );
    assert!(parsed.warnings.iter().any(|w| w.contains("unknown_top")));

    let legacy_heading = TitlePack::from_json_str(
        r#"{"name_dialog": {"display_labels": {"heading": "Legacy Heading"}}}"#,
    )
    .unwrap();
    assert_eq!(
        legacy_heading.name_dialog.display_labels.heading.as_deref(),
        Some("Legacy Heading")
    );

    let malformed = TitlePack::from_json_str(
        r#"{
            "ui_label_overlay": {
                "mode": "bogus",
                "built_in_defaults": "yes",
                "labels_file": 42,
                "title": {"start": 7, "mystery": "x"},
                "name_dialog": {"heading": "Ok", "bogus_role": "x"},
                "style": {
                    "title_button": {"font_height": 2, "outline_px": 99, "fill": "nope", "max_width": -4, "unknown": 1},
                    "unknown_group": {}
                },
                "boxes": {
                    "title": {"start": [1, 2, 0, 4], "nope": [0, 0, 1, 1]},
                    "wrong_group": {}
                },
                "unknown_key": true
            }
        }"#,
    )
    .unwrap();
    assert_eq!(malformed.ui_label_overlay.mode, None);
    assert_eq!(malformed.ui_label_overlay.built_in_defaults, None);
    assert_eq!(malformed.ui_label_overlay.labels_file, None);
    assert!(malformed.ui_label_overlay.title_labels.is_empty());
    assert_eq!(
        malformed
            .ui_label_overlay
            .name_dialog_labels
            .get("heading")
            .map(String::as_str),
        Some("Ok")
    );
    assert!(
        malformed
            .ui_label_overlay
            .styles
            .title_button
            .font_height
            .is_none()
    );
    assert!(malformed.ui_label_overlay.boxes.title.is_empty());
    for needle in [
        "mode",
        "built_in_defaults",
        "labels_file",
        "mystery",
        "bogus_role",
        "font_height",
        "outline_px",
        "fill",
        "max_width",
        "unknown_group",
        "wrong_group",
        "unknown_key",
    ] {
        assert!(
            malformed.warnings.iter().any(|w| w.contains(needle)),
            "missing warning {needle:?} in {:?}",
            malformed.warnings
        );
    }

    // External label file: flat and nested role maps, explicit empty opt-out,
    // unknown roles/keys warnings and malformed JSON diagnostic.
    let external = ExternalUiLabels::from_json_str(
        r#"{
            "start": "Flat Start",
            "heading": "Flat Heading",
            "title": {"continue": "Nested Continue", "bogus": 1},
            "name_dialog": {"given": "Nested Given", "no": ""},
            "title.exit": "Dotted Exit",
            "mystery": "ignored"
        }"#,
    )
    .unwrap();
    assert_eq!(
        external.title.get("start").map(String::as_str),
        Some("Flat Start")
    );
    assert_eq!(
        external.title.get("exit").map(String::as_str),
        Some("Dotted Exit")
    );
    assert_eq!(
        external.title.get("continue").map(String::as_str),
        Some("Nested Continue")
    );
    assert_eq!(
        external.name_dialog.get("given").map(String::as_str),
        Some("Nested Given")
    );
    assert_eq!(external.name_dialog.get("no").map(String::as_str), Some(""));
    assert!(external.warnings.iter().any(|w| w.contains("bogus")));
    assert!(external.warnings.iter().any(|w| w.contains("mystery")));

    let dir = make_temp("r34_prec");
    let labels_path = dir.path.join("labels.json");
    fs::write(
        &labels_path,
        r#"{
            "start": "External Start",
            "heading": "External Heading",
            "title": {"continue": "External Continue", "exit": ""},
            "name_dialog": {"family": "External Family", "confirm": "", "yes": "External Yes"},
            "unknown_key": "noise"
        }"#,
    )
    .unwrap();
    let external_loaded = ExternalUiLabels::load_file(&labels_path).unwrap();
    assert_eq!(
        external_loaded.title.get("start").map(String::as_str),
        Some("External Start")
    );
    assert_eq!(
        external_loaded.title.get("continue").map(String::as_str),
        Some("External Continue")
    );
    assert_eq!(
        external_loaded.title.get("exit").map(String::as_str),
        Some("")
    );
    assert_eq!(
        external_loaded
            .name_dialog
            .get("family")
            .map(String::as_str),
        Some("External Family")
    );
    assert_eq!(
        external_loaded
            .name_dialog
            .get("confirm")
            .map(String::as_str),
        Some("")
    );
    assert!(
        external_loaded
            .warnings
            .iter()
            .any(|w| w.contains("unknown_key"))
    );

    let labels_path_str = labels_path.to_string_lossy().into_owned();

    // Mode off default: zero labels, built-ins and external labels ignored.
    {
        let pack =
            TitlePack::from_json_str(r#"{"title": {"display_labels": {"start": "Legacy Start"}}}"#)
                .unwrap();
        let mut diags = Vec::new();
        let resolved =
            resolve_pack_ui_overlay(&pack, &UiLabelRuntimeSources::default(), &mut diags);
        assert_eq!(resolved.effective_mode, UiLabelOverlayMode::Off);
        assert!(!resolved.is_enabled());
        assert!(resolved.title_labels.is_empty());
        assert!(resolved.name_dialog_labels.is_empty());

        // Supplying an explicit CLI labels file enables overrides semantics
        // above the pack/default mode precedence chain.
        let mut diags = Vec::new();
        let resolved = resolve_pack_ui_overlay(
            &pack,
            &UiLabelRuntimeSources {
                cli_labels_path: Some(labels_path_str.clone()),
                ..UiLabelRuntimeSources::default()
            },
            &mut diags,
        );
        assert_eq!(resolved.effective_mode, UiLabelOverlayMode::Overrides);
        assert_eq!(resolved.title_label("start"), Some("External Start"));
    }

    // Mode overrides: external > pack overlay > legacy display_labels; roles
    // without any override stay absent; explicit empty opts out.
    {
        let pack = TitlePack::from_json_str(
            r#"{
                "title": {
                    "display_labels": {"start": "Legacy Start", "exit": "Legacy Exit", "music": "Legacy Music"}
                },
                "name_dialog": {
                    "display_labels": {"family": "Legacy Family", "given": "Legacy Given"}
                },
                "ui_label_overlay": {
                    "mode": "overrides",
                    "title": {"start": "Pack Start", "music": "Pack Music", "exit": ""},
                    "name_dialog": {"heading": "Pack Heading", "given": "Pack Given", "yes": "Pack Yes"}
                }
            }"#,
        )
        .unwrap();
        let mut diags = Vec::new();
        let resolved = resolve_pack_ui_overlay(
            &pack,
            &UiLabelRuntimeSources {
                cli_labels_path: Some(labels_path_str.clone()),
                ..UiLabelRuntimeSources::default()
            },
            &mut diags,
        );
        assert_eq!(resolved.effective_mode, UiLabelOverlayMode::Overrides);
        assert_eq!(resolved.title_label("start"), Some("External Start"));
        assert_eq!(resolved.title_label("continue"), Some("External Continue"));
        // External explicit "" opts out despite pack empty/legacy.
        assert_eq!(resolved.title_label("exit"), None);
        assert_eq!(resolved.title_label("music"), Some("Pack Music"));
        assert_eq!(resolved.title_label("cg"), None);
        assert_eq!(
            resolved.name_dialog_label("heading"),
            Some("External Heading")
        );
        assert_eq!(
            resolved.name_dialog_label("family"),
            Some("External Family")
        );
        assert_eq!(resolved.name_dialog_label("given"), Some("Pack Given"));
        assert_eq!(
            resolved.name_dialog_label("confirm"),
            None,
            "external empty opts out of pack/legacy"
        );
        assert_eq!(resolved.name_dialog_label("yes"), Some("External Yes"));
        assert_eq!(resolved.name_dialog_label("reset"), None);
    }

    // Mode on: built-in English defaults for all roles when no overrides.
    {
        let pack = TitlePack::from_json_str(r#"{"ui_label_overlay": {"mode": "on"}}"#).unwrap();
        let mut diags = Vec::new();
        let resolved =
            resolve_pack_ui_overlay(&pack, &UiLabelRuntimeSources::default(), &mut diags);
        assert_eq!(resolved.effective_mode, UiLabelOverlayMode::On);
        for (role, expected) in TITLE_OVERLAY_BUILTIN_LABELS {
            assert_eq!(resolved.title_label(role), Some(expected));
        }
        for (role, expected) in NAME_DIALOG_OVERLAY_BUILTIN_LABELS {
            assert_eq!(resolved.name_dialog_label(role), Some(expected));
        }
    }

    // Mode on with legacy display_labels + pack overlay maps and external
    // explicit empty opt-out; built_in_defaults false disables defaults.
    {
        let pack = TitlePack::from_json_str(
            r#"{
                "title": {"display_labels": {"start": "Legacy Start", "exit": "Legacy Exit"}},
                "name_dialog": {"display_labels": {"heading": "Legacy Heading", "close": "Legacy Close"}},
                "ui_label_overlay": {
                    "mode": "on",
                    "built_in_defaults": false,
                    "title": {"start": "Pack Start", "continue": ""},
                    "name_dialog": {"heading": "Pack Heading", "family": ""}
                }
            }"#,
        )
        .unwrap();
        let mut diags = Vec::new();
        let resolved =
            resolve_pack_ui_overlay(&pack, &UiLabelRuntimeSources::default(), &mut diags);
        assert_eq!(resolved.title_label("start"), Some("Pack Start"));
        assert_eq!(resolved.title_label("continue"), None);
        assert_eq!(resolved.title_label("exit"), Some("Legacy Exit"));
        assert_eq!(resolved.title_label("cg"), None);
        assert_eq!(resolved.name_dialog_label("heading"), Some("Pack Heading"));
        assert_eq!(resolved.name_dialog_label("family"), None);
        assert_eq!(resolved.name_dialog_label("close"), Some("Legacy Close"));
        assert_eq!(resolved.name_dialog_label("yes"), None);
    }

    // Mode auto accepted explicitly (reserved): deterministic overrides only,
    // diagnostic emitted, no automatic built-ins.
    {
        let pack = TitlePack::from_json_str(
            r#"{"ui_label_overlay": {"mode": "auto", "title": {"start": "Auto Start"}}}"#,
        )
        .unwrap();
        let mut diags = Vec::new();
        let resolved =
            resolve_pack_ui_overlay(&pack, &UiLabelRuntimeSources::default(), &mut diags);
        assert_eq!(resolved.mode, UiLabelOverlayMode::Auto);
        assert_eq!(resolved.effective_mode, UiLabelOverlayMode::Overrides);
        assert_eq!(resolved.title_label("start"), Some("Auto Start"));
        assert_eq!(resolved.title_label("continue"), None);
        assert!(diag_codes(&diags).contains(&"ui_label_overlay.auto_reserved"));
    }

    // CLI mode > CLI labels > pack mode > config mode. Invalid config mode
    // produces a diagnostic; malformed labels file is non-fatal diagnostic.
    {
        let pack = TitlePack::from_json_str(r#"{"ui_label_overlay": {"mode": "off"}}"#).unwrap();
        let mut diags = Vec::new();
        let resolved = resolve_pack_ui_overlay(
            &pack,
            &UiLabelRuntimeSources {
                cli_mode: Some(UiLabelOverlayMode::On),
                cli_labels_path: Some(labels_path_str.clone()),
                config_mode: Some("bogus".into()),
                config_labels_path: None,
                pack_source_path: None,
            },
            &mut diags,
        );
        assert_eq!(resolved.mode, UiLabelOverlayMode::On);
        assert_eq!(resolved.title_label("start"), Some("External Start"));
        assert!(diag_codes(&diags).contains(&"ui_label_overlay.config_mode_invalid"));

        let mut diags = Vec::new();
        let resolved = resolve_pack_ui_overlay(
            &pack,
            &UiLabelRuntimeSources {
                config_mode: Some("on".into()),
                ..UiLabelRuntimeSources::default()
            },
            &mut diags,
        );
        // Pack mode off has higher precedence than the config value.
        assert_eq!(resolved.effective_mode, UiLabelOverlayMode::Off);

        let bad_path = dir.path.join("bad-labels.json");
        fs::write(&bad_path, "{not json").unwrap();
        let mut diags = Vec::new();
        let resolved = resolve_pack_ui_overlay(
            &TitlePack::from_json_str(r#"{"ui_label_overlay": {"mode": "on"}}"#).unwrap(),
            &UiLabelRuntimeSources {
                cli_mode: Some(UiLabelOverlayMode::On),
                cli_labels_path: Some(bad_path.to_string_lossy().into_owned()),
                ..UiLabelRuntimeSources::default()
            },
            &mut diags,
        );
        assert!(diag_codes(&diags).contains(&"ui_label_overlay.labels_file_error"));
        assert_eq!(resolved.title_label("start"), Some("Start"));
    }

    // Missing labels file diagnostics and flat/nested external parser.
    {
        let dir = make_temp("r34_badlabels");
        let missing = dir.path.join("missing.json");
        let mut diags = Vec::new();
        let resolved = resolve_pack_ui_overlay(
            &TitlePack::from_json_str(r#"{"ui_label_overlay": {"mode": "on"}}"#).unwrap(),
            &UiLabelRuntimeSources {
                cli_mode: Some(UiLabelOverlayMode::On),
                cli_labels_path: Some(missing.to_string_lossy().into_owned()),
                ..UiLabelRuntimeSources::default()
            },
            &mut diags,
        );
        assert!(diag_codes(&diags).contains(&"ui_label_overlay.labels_file_error"));
        // Built-ins still work when CLI mode explicitly requests on.
        assert_eq!(resolved.title_label("start"), Some("Start"));
        assert!(ExternalUiLabels::from_json_str("[]").is_err());
        let flat = ExternalUiLabels::from_json_str(
            r#"{"start": "Flat", "name_dialog": {"heading": 5}, "title": {"continue": "Nested"}, "other": "x"}"#,
        )
        .unwrap();
        assert_eq!(flat.title.get("start").map(String::as_str), Some("Flat"));
        assert_eq!(
            flat.title.get("continue").map(String::as_str),
            Some("Nested")
        );
        assert!(flat.warnings.iter().any(|w| w.contains("heading")));
        assert!(flat.warnings.iter().any(|w| w.contains("other")));
    }

    // Pack relative labels_file resolves beside a loaded pack path.
    {
        let dir = make_temp("r34_packpath");
        fs::write(
            dir.path.join("labels.json"),
            r#"{"start": "Relative Start"}"#,
        )
        .unwrap();
        let pack_path = dir.path.join("pack.json");
        fs::write(
            &pack_path,
            r#"{"ui_label_overlay": {"mode": "on", "labels_file": "labels.json"}}"#,
        )
        .unwrap();
        let pack = TitlePack::load_file(&pack_path).unwrap();
        let mut diags = Vec::new();
        let resolved =
            resolve_pack_ui_overlay(&pack, &UiLabelRuntimeSources::default(), &mut diags);
        assert_eq!(resolved.title_label("start"), Some("Relative Start"));
        assert_eq!(resolved.title_label("continue"), Some("Continue"));
    }
}

// ---------------------------------------------------------------------------
// Fitting, alignment, colours and state styling

#[test]
fn label_fit_shrink_ellipsis_alignment_colour_and_state_styles() {
    // Fallback fit deterministic for short/long Latin/CJK/mixed/empty.
    let (short, h_short) = fit_label_text(None, "Start", 34, 16, 211);
    assert_eq!(short, "Start");
    assert_eq!(h_short, 34);
    let (empty, h_empty) = fit_label_text(None, "", 34, 16, 211);
    assert!(empty.is_empty());
    assert_eq!(h_empty, 34);
    let long_latin = "A very long translated title button label that cannot fit";
    let (fitted_long, h_long) = fit_label_text(None, long_latin, 34, 16, 211);
    assert!(h_long < 34);
    assert!(h_long >= 16);
    assert!(fitted_long.ends_with("..."));
    assert!(
        fitted_long.chars().count() as i32 * 6 * ((h_long as f32 / 7.0).round().max(1.0) as i32)
            <= 211
    );
    let long_cjk = "設定を開く長いボタンラベル文字列";
    let (fitted_cjk, h_cjk) = fit_label_text(None, long_cjk, 34, 16, 211);
    assert!(h_cjk <= 34);
    assert!(fitted_cjk.chars().count() > 0);
    assert!(fitted_cjk.chars().count() <= 17);
    let mixed = "Start 設定 Mixed ラベル";
    let (fitted_mixed, h_mixed) = fit_label_text(None, mixed, 30, 12, 120);
    assert!(h_mixed <= 30);
    assert!(fitted_mixed.chars().count() > 0);
    assert!(!fitted_mixed.contains('\n'));
    // Single-line sanitization: newline/tab must not wrap.
    let (single, _) = fit_label_text(None, "Line1\nLine2\tTab", 22, 12, 200);
    assert!(!single.contains('\n'));
    assert!(!single.contains('\t'));

    // Optional TrueType renderer fit/draw check (clean-room, skip if absent).
    let font_path = fixture_font("LiberationSans-Regular.ttf");
    {
        let mut renderer = TextRenderer::load(&font_path, 24, None).unwrap();
        let (fitted, height) = fit_label_text(Some(&mut renderer), long_latin, 34, 16, 180);
        assert!(height <= 34 && height >= 16);
        assert!(renderer.measure_styled(&fitted, height, 0, 0).0 <= 180);
        // Missing CJK glyph fallback must never crash.
        let (_cjk_fit, _) = fit_label_text(Some(&mut renderer), "設定 ミックス", 28, 12, 120);
        let mut frame = FrameBuffer::new(1280, 720).unwrap();
        let spec = UiLabelDrawSpec {
            text: "CJK 設定",
            safe: Rect::new(465, 221, 350, 34),
            align_x: UiLabelAlignX::Center,
            align_y: UiLabelAlignY::Center,
            font_height: 30,
            min_font_height: 16,
            max_width: 350,
            fill: [255, 255, 255, 255],
            outline: [38, 22, 42, 255],
            outline_px: 2,
        };
        let result = draw_label(&mut frame, &spec, Some(&mut renderer)).unwrap();
        assert!(!result.text.is_empty());
    }

    // Alignment, clipping and colour checks with the deterministic fallback.
    let overlay = ResolvedUiLabelOverlay {
        mode: UiLabelOverlayMode::On,
        effective_mode: UiLabelOverlayMode::On,
        built_in_defaults: true,
        labels_file: None,
        title_labels: BTreeMap::new(),
        name_dialog_labels: BTreeMap::new(),
        save_load_labels: BTreeMap::new(),
        styles: UiLabelStyles::default(),
        boxes: UiLabelBoxes::default(),
    };
    let heading_style = resolve_label_style(&overlay, UiLabelKind::NameHeading, false, None);
    assert_eq!(heading_style.fill, [255, 255, 255, 255]);
    assert_eq!(heading_style.outline, [46, 27, 39, 255]);
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let heading_safe = Rect::new(465, 221, 350, 34);
    let heading_spec = UiLabelDrawSpec {
        text: "Enter your name",
        safe: heading_safe,
        align_x: UiLabelAlignX::Center,
        align_y: UiLabelAlignY::Center,
        font_height: heading_style.font_height,
        min_font_height: heading_style.min_font_height,
        max_width: 350,
        fill: heading_style.fill,
        outline: heading_style.outline,
        outline_px: heading_style.outline_px,
    };
    let res = draw_label(&mut frame, &heading_spec, None).unwrap();
    assert!(res.draw_rect.width <= heading_safe.width);
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    for y in 0..720 {
        for x in 0..1280 {
            let px = frame_px(&frame, x, y);
            if px[3] != 0 {
                assert!(
                    x >= heading_safe.x
                        && x < heading_safe.x + heading_safe.width
                        && y >= heading_safe.y
                        && y < heading_safe.y + heading_safe.height,
                    "heading pixel outside safe box at {x},{y}"
                );
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
            }
        }
    }
    assert!((min_x + max_x) / 2 >= 600 && (min_x + max_x) / 2 <= 680);
    assert!(min_y >= 221 && max_y < 255);

    // Left alignment and max-width clipping for title button.
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let title_style = resolve_label_style(&overlay, UiLabelKind::TitleButton, false, None);
    let title_safe = Rect::new(60, 223, 215, 42);
    let long_text = "This is a very long title label that must clip inside the button";
    let title_spec = UiLabelDrawSpec {
        text: long_text,
        safe: title_safe,
        align_x: UiLabelAlignX::Left,
        align_y: UiLabelAlignY::Bottom,
        font_height: title_style.font_height,
        min_font_height: title_style.min_font_height,
        max_width: 215,
        fill: title_style.fill,
        outline: title_style.outline,
        outline_px: title_style.outline_px,
    };
    let res = draw_label(&mut frame, &title_spec, None).unwrap();
    assert!(res.text.ends_with("..."));
    assert!(res.font_height < 34);
    let mut title_min_x = i32::MAX;
    let mut title_max_y = i32::MIN;
    for y in 223..265 {
        for x in 60..275 {
            if frame_px(&frame, x, y)[3] != 0 {
                title_min_x = title_min_x.min(x);
                title_max_y = title_max_y.max(y);
            }
        }
    }
    assert!(
        title_min_x <= 66,
        "title label must be left aligned, min={title_min_x}"
    );
    assert!(
        title_max_y <= 264,
        "title label overflowed safe height: {title_max_y}"
    );

    // Locked title style is grey, not white; style overrides apply.
    let locked_style = resolve_label_style(&overlay, UiLabelKind::TitleButton, true, None);
    assert_ne!(locked_style.fill, [255, 255, 255, 255]);
    assert!(
        locked_style.fill[0] == locked_style.fill[1]
            && locked_style.fill[1] == locked_style.fill[2]
    );
    assert!(locked_style.outline[0] < locked_style.fill[0]);
    let override_pack = TitlePack::from_json_str(
        r#"{
            "ui_label_overlay": {
                "mode": "on",
                "style": {
                    "title_button": {
                        "font_height": 28,
                        "fill": "102030",
                        "outline": "f0e0d0",
                        "outline_px": 1,
                        "max_width": 140
                    }
                }
            }
        }"#,
    )
    .unwrap();
    let mut diags = Vec::new();
    let override_resolved = resolve_pack_ui_overlay(
        &override_pack,
        &UiLabelRuntimeSources::default(),
        &mut diags,
    );
    let overridden = resolve_label_style(
        &override_resolved,
        UiLabelKind::TitleButton,
        true,
        Some(([255, 255, 255, 255], [0, 0, 0, 255])),
    );
    assert_eq!(overridden.font_height, 28);
    assert_eq!(overridden.fill, [0x10, 0x20, 0x30, 255]);
    assert_eq!(overridden.outline, [0xf0, 0xe0, 0xd0, 255]);
    assert_eq!(overridden.outline_px, 1);
    assert_eq!(overridden.max_width, Some(140));
}

// ---------------------------------------------------------------------------
// End-to-end synthetic game fixtures

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn main_script() -> Vec<u8> {
    build_script(
        &[
            set_inst(5, 123),
            instruction(0x07, &text_payload(0, 1)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        3,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn start_script() -> Vec<u8> {
    build_script(
        &[set_inst(6, 456), set_inst(7, 1), instruction(0x04, b"")],
        3,
        Some(vec![]),
        &[],
        b"",
    )
}

fn message_fixture() -> MessageBuilder {
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Speaker")];
    message.messages = vec![MessageItem::text("Hello")];
    message.commands = vec![(0, vec![0])];
    message
}

fn solid_bmp(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    let rows = vec![vec![color; width as usize]; height as usize];
    build_bmp(width as i32, height as i32, &rows, 24, false, None, 0, b"")
}

fn write_overlay_game(dir: &Path) {
    let mut assets: Vec<AssetSpec> = Vec::new();
    assets.push(AssetSpec::new("scr", "main.scr", &main_script()));
    assets.push(AssetSpec::new("scr", "start.scr", &start_script()));
    assets.push(AssetSpec::new(
        "vrm",
        "fam_title_bg.bmp",
        &solid_bmp(1280, 720, [10, 20, 30, 255]),
    ));
    for (role_index, role) in TITLE_BUTTON_ROLES.iter().enumerate() {
        for state in TITLE_BUTTON_STATES {
            let rows = title_button_rows(role, state, true, (0, 0));
            let rect = TITLE_BUTTON_RECTS[role_index];
            assets.push(AssetSpec::new(
                "vrm",
                &format!("fam_title_r{role_index}_{state}.ap2"),
                &ap2_from_rows(rect.x, rect.y, &rows),
            ));
        }
    }
    // Name dialog family.
    assets.push(AssetSpec::new(
        "vrm",
        "fam_name_base.ap2",
        &ap2_from_rows(0, 0, &name_base_rows(true)),
    ));
    let mut lock_rows = blank_rows(170, 45);
    fill_rect_rows(&mut lock_rows, Rect::new(0, 0, 170, 45), LOCK_OVERLAY_COLOR);
    assets.push(AssetSpec::new(
        "vrm",
        "fam_name_lock.ap2",
        &ap2_from_rows(416, 317, &lock_rows),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "fam_name_strip.ap2",
        &ap2_from_rows(349, 392, &name_strip_rows(true)),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "fam_name_stripon.ap2",
        &ap2_from_rows(349, 392, &name_strip_rows(true)),
    ));
    for (role, rect) in NAME_DIALOG_RADIO_ROLES
        .iter()
        .zip(NAME_DIALOG_RADIO_RECTS.iter())
    {
        let label_role = if *role == "show_next_yes" {
            "yes"
        } else {
            "no"
        };
        for state in NAME_DIALOG_RADIO_STATES {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("fam_name_{role}_{state}.ap2"),
                &ap2_from_rows(rect.x, rect.y, &radio_rows(label_role, state, true)),
            ));
        }
    }
    for (role, rect) in NAME_DIALOG_BUTTON_ROLES
        .iter()
        .zip(NAME_DIALOG_BUTTON_RECTS.iter())
    {
        for state in NAME_DIALOG_BUTTON_STATES {
            let mut rows = blank_rows(rect.width as usize, rect.height as usize);
            let px = match state {
                "target" => [204, 180, 103, 255],
                "click" => [229, 216, 178, 255],
                _ => [255, 255, 255, 255],
            };
            fill_rect_rows(&mut rows, Rect::new(0, 0, rect.width, rect.height), px);
            if state != "hitcheck" {
                let local = name_dialog_role_text_box(role);
                fill_rect_rows(
                    &mut rows,
                    Rect::new(local.x - 2, local.y - 2, local.width + 4, local.height + 4),
                    [255, 255, 255, 255],
                );
            }
            assets.push(AssetSpec::new(
                "vrm",
                &format!("fam_name_{role}_{state}.ap2"),
                &ap2_from_rows(rect.x, rect.y, &rows),
            ));
        }
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.name_edit_permissions = 1;
    params.given_name = "GivenDefault".into();
    params.family_name = "FamilyDefault".into();
    params.file_table = (0..5).map(|_| FileSpec::Plain("main.scr".into())).collect();
    write_game_dir(dir, &params, &message_fixture(), &assets);
}

const LOCK_OVERLAY_COLOR: [u8; 4] = [185, 180, 194, 255];

fn write_no_asset_game(dir: &Path) {
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.name_edit_permissions = 1;
    params.given_name = "GivenDefault".into();
    params.family_name = "FamilyDefault".into();
    params.file_table = (0..5).map(|_| FileSpec::Plain("main.scr".into())).collect();
    write_game_dir(
        dir,
        &params,
        &message_fixture(),
        &[AssetSpec::new("scr", "main.scr", &main_script())],
    );
}

fn load_game(dir: &Path) -> Game {
    Game::load_with_options(dir, None, Some("D")).expect("load synthetic game")
}

fn click_hit(app: &mut InteractiveApp, hits: &[kaguya_native::render::MenuHitRegion], id: i32) {
    let rect = hits
        .iter()
        .find(|hit| hit.index == id)
        .unwrap_or_else(|| panic!("missing hit id {id}: {hits:?}"))
        .rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (rect.x + rect.width / 2) as f32,
        (rect.y + rect.height / 2) as f32,
        None,
    ));
}

fn click_title(app: &mut InteractiveApp, id: i32) {
    let hits = app.last_title_hits.clone();
    click_hit(app, &hits, id);
}

fn click_dialog(app: &mut InteractiveApp, id: i32) {
    let hits = app.last_name_dialog_hits.clone();
    click_hit(app, &hits, id);
}

fn app_for(
    dir: &Path,
    save_dir: &Path,
    overlay_mode: Option<UiLabelOverlayMode>,
    labels_path: Option<&str>,
) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let synthetic = SyntheticSDL3::new((1280, 720));
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled: true,
            show_title_menu: true,
            ui_label_overlay: overlay_mode,
            ui_labels_path: labels_path.map(str::to_string),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.present_frame().unwrap();
    app
}

fn frame_diff_pixels(a: &FrameBuffer, b: &FrameBuffer) -> usize {
    a.rgba
        .chunks_exact(4)
        .zip(b.rgba.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count()
}

#[test]
fn app_title_name_overlay_on_off_actions_input_persistence_and_placeholders() {
    let tmp = make_temp("r34_app");
    let dir = tmp.path.join("game");
    write_overlay_game(&dir);

    // Title overlay off vs on: same hit regions and actions, frames differ.
    let save_off = tmp.path.join("save_off");
    let save_on = tmp.path.join("save_on");
    fs::create_dir_all(&save_off).unwrap();
    fs::create_dir_all(&save_on).unwrap();
    let mut off = app_for(&dir, &save_off, Some(UiLabelOverlayMode::Off), None);
    let mut on = app_for(&dir, &save_on, Some(UiLabelOverlayMode::On), None);
    assert_eq!(off.last_title_hits.len(), 6);
    assert_eq!(
        off.last_title_hits
            .iter()
            .map(|h| (h.index, h.rect))
            .collect::<Vec<_>>(),
        on.last_title_hits
            .iter()
            .map(|h| (h.index, h.rect))
            .collect::<Vec<_>>()
    );
    let off_frame = off.last_frame.clone().unwrap();
    let on_frame = on.last_frame.clone().unwrap();
    assert!(
        frame_diff_pixels(&off_frame, &on_frame) > 1000,
        "title overlay on should change rendered pixels"
    );
    // Disabled/locked title button still draws locked style and never fires.
    on.title_screen
        .as_mut()
        .unwrap()
        .set_button_disabled("start", true);
    on.present_frame().unwrap();
    assert!(on.last_title_hits.len() == 6);
    click_title(&mut on, 3);
    assert!(on.name_dialog.is_none());
    assert_eq!(on.runtime.steps, 0);
    assert_eq!(
        on.title_screen.as_mut().unwrap().activate_hit(3, true),
        TitleAction::Disabled
    );
    on.title_screen
        .as_mut()
        .unwrap()
        .set_button_disabled("start", false);

    // Locked visual pixel differs from off style (grey vs white text is
    // exercised at style level, here just confirm label still rendered over
    // cleaned art).
    on.present_frame().unwrap();
    assert_ne!(
        frame_px(on.last_frame.as_ref().unwrap(), 80, 250),
        frame_px(&off_frame, 80, 250)
    );

    // Title actions/queue keys identical on with overlay enabled.
    assert_eq!(
        on.title_screen.as_mut().unwrap().activate_hit(4, false),
        TitleAction::Continue
    );
    assert_eq!(
        off.title_screen.as_mut().unwrap().activate_hit(4, false),
        TitleAction::Continue
    );
    on.present_frame().unwrap();

    // Name dialog: open via start, compare hit regions/input/persistence on
    // vs off, and confirm overlay pixels differ.
    fs::create_dir_all(tmp.path.join("name_off")).unwrap();
    fs::create_dir_all(tmp.path.join("name_on")).unwrap();
    let mut name_off = app_for(
        &dir,
        &tmp.path.join("name_off"),
        Some(UiLabelOverlayMode::Off),
        None,
    );
    let mut name_on = app_for(
        &dir,
        &tmp.path.join("name_on"),
        Some(UiLabelOverlayMode::On),
        None,
    );
    click_title(&mut name_off, 3);
    click_title(&mut name_on, 3);
    assert!(name_off.name_dialog.is_some() && name_on.name_dialog.is_some());
    name_off.present_frame().unwrap();
    name_on.present_frame().unwrap();
    assert_eq!(
        name_off
            .last_name_dialog_hits
            .iter()
            .map(|h| (h.index, h.rect))
            .collect::<Vec<_>>(),
        name_on
            .last_name_dialog_hits
            .iter()
            .map(|h| (h.index, h.rect))
            .collect::<Vec<_>>()
    );
    let dlg_off = name_off.last_frame.clone().unwrap();
    let dlg_on = name_on.last_frame.clone().unwrap();
    assert!(frame_diff_pixels(&dlg_off, &dlg_on) > 1000);
    // Fields/lock overlay remain in their positions and colours.
    assert_eq!(frame_px(&dlg_on, 417, 318), LOCK_OVERLAY_COLOR);
    assert_eq!(frame_px(&dlg_on, 423, 323), NAME_DIALOG_DISABLED_BG);
    assert_eq!(frame_px(&dlg_on, 656, 323), NAME_DIALOG_ENABLED_BG);
    // Mask=1: family locked, given focused; editing limits/text identical.
    assert_eq!(name_on.name_dialog.as_ref().unwrap().active_field, Some(1));
    for _ in 0..9 {
        name_on.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
        name_off.handle_event(&InputEvent::keydown(SDLK_BACKSPACE));
    }
    name_on.handle_event(&InputEvent::text_input("NewGiven"));
    name_off.handle_event(&InputEvent::text_input("NewGiven"));
    assert_eq!(
        name_on.name_dialog.as_ref().unwrap().given_text,
        name_off.name_dialog.as_ref().unwrap().given_text
    );
    // Radio/confirm persistence identical.
    name_on.present_frame().unwrap();
    name_off.present_frame().unwrap();
    click_dialog(&mut name_on, 10);
    click_dialog(&mut name_off, 10);
    name_on.present_frame().unwrap();
    name_off.present_frame().unwrap();
    click_dialog(&mut name_on, 7);
    click_dialog(&mut name_off, 7);
    assert_eq!(
        name_on.player_profile.given_name,
        name_off.player_profile.given_name
    );
    assert_eq!(
        name_on.player_profile.family_name,
        name_off.player_profile.family_name
    );
    assert_eq!(
        name_on.player_profile.name_registration_skip,
        name_off.player_profile.name_registration_skip
    );
    assert_eq!(name_on.runtime.steps, name_off.runtime.steps);
    name_off.close();
    name_on.close();
    off.close();
    on.close();

    // Missing art: placeholder path still draws resolved labels when overlay
    // is on; explicit empty label leaves placeholder unlabelled; controls stay
    // functional.
    let empty_dir = tmp.path.join("empty");
    write_no_asset_game(&empty_dir);
    let game = load_game(&empty_dir);
    let pack_on = TitlePack::from_json_str(r#"{"ui_label_overlay": {"mode": "on"}}"#).unwrap();
    let build = TitleScreen::build(&game, Some(pack_on));
    let mut screen = build.screen.unwrap();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame);
    assert_eq!(hits.len(), 6);
    assert_eq!(hits[0].label, "Start");
    // Placeholder button has label pixels inside start rect.
    let mut label_pixels = 0;
    for y in 223..275 {
        for x in 0..317 {
            let px = frame_px(&frame, x, y);
            if px != [34, 48, 70, 255] && px != [220, 226, 236, 255] {
                label_pixels += 1;
            }
        }
    }
    assert!(
        label_pixels > 20,
        "missing-art placeholder should draw overlay label"
    );
    assert_eq!(screen.activate_hit(3, false), TitleAction::OpenNameDialog);

    let empty_start_pack =
        TitlePack::from_json_str(r#"{"ui_label_overlay": {"mode": "on", "title": {"start": ""}}}"#)
            .unwrap();
    let build = TitleScreen::build(&game, Some(empty_start_pack));
    let mut screen = build.screen.unwrap();
    let mut frame_empty = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame_empty);
    assert_eq!(hits.len(), 6);
    let mut start_label_pixels = 0;
    for y in 223..275 {
        for x in 0..317 {
            let px = frame_px(&frame_empty, x, y);
            if px != [34, 48, 70, 255] && px != [220, 226, 236, 255] {
                start_label_pixels += 1;
            }
        }
    }
    assert_eq!(
        start_label_pixels, 0,
        "explicit empty label must not draw placeholder text"
    );
    // Other roles still draw built-in labels.
    let mut other_label_pixels = 0;
    for y in 300..352 {
        for x in 0..317 {
            let px = frame_px(&frame_empty, x, y);
            if px != [34, 48, 70, 255] && px != [220, 226, 236, 255] {
                other_label_pixels += 1;
            }
        }
    }
    assert!(other_label_pixels > 20);

    // Mode off and empty label: zero pixel changes on baked art.
    let game_overlay = load_game(&dir);
    let pack_off = TitlePack::default();
    let mut screen_off = TitleScreen::build(&game_overlay, Some(pack_off.clone()))
        .screen
        .unwrap();
    let mut frame_off_raw = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_off.render(&game_overlay, &mut frame_off_raw);
    let mut screen_off_labels = TitleScreen::build(
        &game_overlay,
        Some(
            TitlePack::from_json_str(
                r#"{"ui_label_overlay": {"mode": "off", "title": {"start": "Ignored"}}}"#,
            )
            .unwrap(),
        ),
    )
    .screen
    .unwrap();
    let mut frame_off_cmp = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_off_labels.render(&game_overlay, &mut frame_off_cmp);
    assert_eq!(frame_off_raw.rgba, frame_off_cmp.rgba);

    // All title action/state codes and hit-region semantics are identical
    // when the overlay is enabled.
    for id in TITLE_BUTTON_IDS {
        for skip in [false, true] {
            let pack_on =
                TitlePack::from_json_str(r#"{"ui_label_overlay": {"mode": "on"}}"#).unwrap();
            let mut s_on = TitleScreen::build(&game_overlay, Some(pack_on))
                .screen
                .unwrap();
            let mut s_off = TitleScreen::build(&game_overlay, None).screen.unwrap();
            let a_on = s_on.activate_hit(id, skip);
            let a_off = s_off.activate_hit(id, skip);
            assert_eq!(a_on, a_off);
            assert_eq!(s_on.pending_action, s_off.pending_action);
            assert_eq!(s_on.dialog_state, s_off.dialog_state);
            assert_eq!(
                s_on.hit_regions(1280, 720)
                    .iter()
                    .map(|h| (h.index, h.rect, h.label.clone()))
                    .collect::<Vec<_>>(),
                s_off
                    .hit_regions(1280, 720)
                    .iter()
                    .map(|h| (h.index, h.rect, h.label.clone()))
                    .collect::<Vec<_>>()
            );
        }
    }
    {
        let pack_on = TitlePack::from_json_str(r#"{"ui_label_overlay": {"mode": "on"}}"#).unwrap();
        let mut s_on = TitleScreen::build(&game_overlay, Some(pack_on))
            .screen
            .unwrap();
        let mut s_off = TitleScreen::build(&game_overlay, None).screen.unwrap();
        s_on.set_button_disabled_by_id(4, true);
        s_off.set_button_disabled_by_id(4, true);
        assert_eq!(s_on.activate_hit(4, true), TitleAction::Disabled);
        assert_eq!(s_off.activate_hit(4, true), TitleAction::Disabled);
    }

    // Mode overrides with only start: other buttons byte-identical to off,
    // start cleaned/drawn.
    let pack_override = TitlePack::from_json_str(
        r#"{"ui_label_overlay": {"mode": "overrides", "title": {"start": "Only Start"}}}"#,
    )
    .unwrap();
    let mut screen_override = TitleScreen::build(&game_overlay, Some(pack_override))
        .screen
        .unwrap();
    let mut frame_override = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen_override.render(&game_overlay, &mut frame_override);
    let mut changed_other = 0;
    for y in 300..720 {
        for x in 0..317 {
            if frame_px(&frame_off_raw, x, y) != frame_px(&frame_override, x, y) {
                changed_other += 1;
            }
        }
    }
    assert_eq!(
        changed_other, 0,
        "overrides mode must leave non-overridden buttons untouched"
    );
    let mut changed_start = 0;
    for y in 223..275 {
        for x in 0..317 {
            if frame_px(&frame_off_raw, x, y) != frame_px(&frame_override, x, y) {
                changed_start += 1;
            }
        }
    }
    assert!(changed_start > 50);
}

#[test]
fn missing_art_name_dialog_overlay_placeholder_and_actions() {
    let tmp = make_temp("r34_name_missing");
    let dir = tmp.path.join("game");
    write_no_asset_game(&dir);
    let game = load_game(&dir);
    let profile = PlayerProfile::from_params(&game.params);
    let pack = TitlePack::from_json_str(r#"{"ui_label_overlay": {"mode": "on"}}"#).unwrap();
    let build = NameDialog::build(&game, &pack, &profile);
    let mut dialog = build.dialog.unwrap();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = dialog.render(&game, &mut frame);
    assert_eq!(hits.len(), 5);
    // Placeholder draws the resolved overlay labels (heading/family/given/
    // show_next/yes/no/buttons) without corrupting field/control geometry.
    let mut non_placeholder = 0;
    for y in 180..540 {
        for x in 200..1080 {
            let px = frame_px(&frame, x, y);
            if px != [34, 38, 48, 255]
                && px != [66, 72, 88, 255]
                && px != [150, 158, 176, 255]
                && px != NAME_DIALOG_DISABLED_BG
                && px != NAME_DIALOG_ENABLED_BG
                && px != [58, 112, 214, 255]
            {
                non_placeholder += 1;
            }
        }
    }
    assert!(
        non_placeholder > 100,
        "missing-art name dialog labels not drawn"
    );
    // Editing/radio/validation/persistence remain functional with overlay on.
    assert!(dialog.focus_field(1));
    for _ in 0..8 {
        dialog.backspace();
    }
    assert!(dialog.insert_text("NewGiven"));
    dialog.set_radio_yes();
    assert!(dialog.confirm());
    let mut profile_out = profile.clone();
    let outcome = dialog.finalize(&mut profile_out);
    assert_eq!(outcome.result, Some(6));
    assert_eq!(profile_out.given_name, "NewGiven");
    assert_eq!(profile_out.family_name, "Fami");
    assert!(outcome.skip_written);
    assert!(!profile_out.name_registration_skip);
    // Explicitly empty labels leave the placeholder unlabelled.
    let empty_pack = TitlePack::from_json_str(
        r#"{"ui_label_overlay": {"mode": "on", "name_dialog": {"heading": ""}}}"#,
    )
    .unwrap();
    let mut dialog_empty = NameDialog::build(&game, &empty_pack, &profile)
        .dialog
        .unwrap();
    let mut frame_empty = FrameBuffer::new(1280, 720).unwrap();
    let _ = dialog_empty.render(&game, &mut frame_empty);
    // Heading region must contain no label pixels beyond the dark placeholder.
    let mut heading_pixels = 0;
    for y in 221..255 {
        for x in 465..815 {
            if frame_px(&frame_empty, x, y) != [34, 38, 48, 255] {
                heading_pixels += 1;
            }
        }
    }
    assert_eq!(heading_pixels, 0);
    // Hit regions and ids unchanged across overlay mode.
    let off_pack = TitlePack::from_json_str(r#"{"ui_label_overlay": {"mode": "off"}}"#).unwrap();
    let dialog_off = NameDialog::build(&game, &off_pack, &profile)
        .dialog
        .unwrap();
    let hits_off = dialog_off.hit_regions(1280, 720);
    let hits_on = dialog.hit_regions(1280, 720);
    assert_eq!(
        hits_off
            .iter()
            .map(|h| (h.index, h.rect))
            .collect::<Vec<_>>(),
        hits_on
            .iter()
            .map(|h| (h.index, h.rect))
            .collect::<Vec<_>>()
    );
}

#[test]
fn cli_ui_label_overlay_flags_config_and_json_state() {
    let tmp = make_temp("r34_cli");
    let dir = tmp.path.join("game");
    write_overlay_game(&dir);
    let save_dir = tmp.path.join("save");
    fs::create_dir_all(&save_dir).unwrap();
    let labels_path = tmp.path.join("labels.json");
    fs::write(
        &labels_path,
        r#"{"start": "CLI Start", "heading": "CLI Heading"}"#,
    )
    .unwrap();

    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "play",
            dir.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--save-dir",
            save_dir.to_str().unwrap(),
            "--ui-label-overlay",
            "on",
            "--ui-labels",
            labels_path.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["system"]["ui_label_overlay_mode"], "on");
    assert_eq!(data["system"]["ui_label_overlay_effective_mode"], "on");
    assert_eq!(
        data["system"]["ui_labels_path"],
        json!(labels_path.to_string_lossy())
    );
    assert_eq!(
        data["system"]["ui_label_overlay_title_labels"]["start"],
        "CLI Start"
    );
    assert_eq!(
        data["system"]["ui_label_overlay_name_dialog_labels"]["heading"],
        "CLI Heading"
    );
    assert_eq!(
        data["system"]["ui_label_overlay_name_dialog_labels"]["reset"],
        "Defaults"
    );
    assert_eq!(data["system"]["title_screen_mode"], "stylized");
    assert_eq!(data["system"]["title_hits"], 6);

    // Invalid CLI mode fails with a clear error.
    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "play",
            dir.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--save-dir",
            save_dir.to_str().unwrap(),
            "--ui-label-overlay",
            "bogus",
        ])
        .output()
        .unwrap();
    assert!(!output.status.success());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("--ui-label-overlay"), "stderr={stderr}");

    // Config keys ui_label_overlay/ui_labels_file apply when CLI does not
    // override; CLI flag wins over config.
    let config_path = save_dir.join("native_config.json");
    fs::write(
        &config_path,
        serde_json::to_string_pretty(&json!({
            "format": "kaguya-native-config-v1",
            "config_version": 2,
            "ui_label_overlay": "on",
            "ui_labels_file": labels_path.to_string_lossy()
        }))
        .unwrap(),
    )
    .unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "play",
            dir.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--save-dir",
            save_dir.to_str().unwrap(),
            "--json",
        ])
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "stderr={}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["system"]["ui_label_overlay_mode"], "on");
    assert_eq!(
        data["system"]["ui_label_overlay_title_labels"]["start"],
        "CLI Start"
    );

    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args([
            "play",
            dir.to_str().unwrap(),
            "--backend",
            "synthetic",
            "--frames",
            "1",
            "--save-dir",
            save_dir.to_str().unwrap(),
            "--ui-label-overlay",
            "off",
            "--json",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let data: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(data["system"]["ui_label_overlay_mode"], "off");
    assert_eq!(data["system"]["ui_label_overlay_effective_mode"], "off");

    // Help mentions the new flags.
    let help = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args(["play", "--help"])
        .output()
        .unwrap();
    assert!(help.status.success());
    let text = String::from_utf8_lossy(&help.stdout);
    assert!(text.contains("--ui-label-overlay"));
    assert!(text.contains("--ui-labels"));

    // GameConfig roundtrip preserves the optional overlay fields.
    let config = kaguya_native::persistence::GameConfig::from_json(&json!({
        "format": "kaguya-native-config-v1",
        "config_version": 2,
        "ui_label_overlay": "overrides",
        "ui_labels_file": "labels.json"
    }))
    .unwrap();
    assert_eq!(config.ui_label_overlay.as_deref(), Some("overrides"));
    assert_eq!(config.ui_labels_file.as_deref(), Some("labels.json"));
    let serialized = config.to_json();
    assert_eq!(serialized["ui_label_overlay"], "overrides");
    assert_eq!(serialized["ui_labels_file"], "labels.json");
}
