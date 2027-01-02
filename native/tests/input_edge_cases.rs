//! Degenerate images and malformed pack values, using synthetic data only.

use std::sync::mpsc;
use std::thread;
use std::time::Duration;

use kaguya_native::alp::Image;
use kaguya_native::backlog::{BacklogLayout, parse_backlog_pack};
use kaguya_native::selection::SelectionPack;
use kaguya_native::title::TitlePack;
use kaguya_native::ui::Rect;
use kaguya_native::ui_labels::*;
use serde_json::{Value, json};

const TITLE_ROLES: [&str; 6] = ["start", "continue", "cg", "scene", "music", "exit"];
const EMPTY_SIZES: [(usize, usize); 3] = [(0, 0), (300, 0), (0, 50)];

fn empty_image(width: usize, height: usize) -> Image {
    Image {
        format: "synthetic".into(),
        width,
        height,
        rgba: Vec::new(),
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(32),
        diagnostics: Vec::new(),
    }
}

/// Run `work` on its own thread so that a hang fails the test instead of
/// blocking the suite.
fn within_time_limit(work: impl FnOnce() + Send + 'static) {
    let (done, finished) = mpsc::channel();
    let worker = thread::spawn(move || {
        work();
        let _ = done.send(());
    });
    if let Err(mpsc::RecvTimeoutError::Timeout) = finished.recv_timeout(Duration::from_secs(5)) {
        panic!("did not return within 5 seconds");
    }
    if let Err(payload) = worker.join() {
        std::panic::resume_unwind(payload);
    }
}

#[test]
fn title_stripe_of_an_empty_image_is_the_default() {
    within_time_limit(|| {
        for (width, height) in EMPTY_SIZES {
            for role in TITLE_ROLES {
                assert_eq!(
                    detect_title_stripe_top(&empty_image(width, height), role),
                    title_role_default_stripe_top(role),
                    "{role} {width}x{height}"
                );
            }
        }
    });
}

/// Pack overrides for the given roles, so that cleaners skip geometry checks
/// and reach their own handling of the image size.
fn overrides(roles: &[&str]) -> std::collections::BTreeMap<String, Rect> {
    roles
        .iter()
        .map(|role| (role.to_string(), Rect::new(0, 0, 40, 20)))
        .collect()
}

#[test]
fn label_cleaning_and_sampling_leave_empty_images_alone() {
    within_time_limit(|| {
        let name_roles = [
            "heading", "family", "given", "show_next", "yes", "no", "reset", "confirm", "close",
        ];
        let overridden = UiLabelBoxes {
            name_dialog: overrides(&name_roles),
            save_load: overrides(&["page_display", "tab_normal", "title_button"]),
            opacity_popup: overrides(&["title", "min", "max"]),
            confirm: overrides(&["yes", "no", "title"]),
            gallery_common: overrides(&["page_unit", "page_prev", "page_next", "switch_cg"]),
            gallery_cg: overrides(&["recovery", "group_name"]),
            gallery_detail: overrides(&["back"]),
            selection_cards: Box::new(overrides(&["top_0"])),
            selection_action_roles: Box::new(overrides(&["explore", "skip"])),
            selection_branch_buttons: Box::new(overrides(&["info_gather"])),
            ..UiLabelBoxes::default()
        };
        for boxes in [UiLabelBoxes::default(), overridden] {
            for (width, height) in EMPTY_SIZES {
                let image = empty_image(width, height);
                let rect = Rect::new(0, 0, 40, 20);
                assert_eq!(sample_text_colors_opt(&image, rect), None);
                for role in TITLE_ROLES {
                    assert_eq!(clean_title_button_image(&image, role, None), image);
                    assert_eq!(clean_title_button_image(&image, role, Some(rect)), image);
                    assert_eq!(sample_title_role_colors(&image, role, None), None);
                }
                assert_eq!(clean_name_base_image(&image, &name_roles, &boxes), image);
                assert_eq!(clean_name_strip_image(&image, &name_roles, &boxes), image);
                for role in name_roles {
                    assert_eq!(clean_name_radio_image(&image, role, &boxes), image);
                    assert_eq!(clean_name_button_image(&image, role, &boxes), image);
                    assert_eq!(sample_name_base_role_colors(&image, role, &boxes), None);
                    assert_eq!(sample_name_strip_role_colors(&image, role, &boxes), None);
                    assert_eq!(sample_name_button_role_colors(&image, role, &boxes), None);
                }

                // Cleaners that report problems may refuse an empty image, but
                // must not hand back a different one.
                let unchanged = |result: Result<Image, String>| {
                    if let Ok(out) = result {
                        assert_eq!(out, image);
                    }
                };
                for (key, role) in [
                    ("title.save.normal", "page_display"),
                    ("title.save.normal", "title_button"),
                ] {
                    unchanged(clean_save_load_asset_image(
                        &image,
                        key,
                        "normal",
                        &[role],
                        &boxes,
                    ));
                    save_load_state_palette(role, key, "normal", Some(&image));
                }
                for state in ["on", "off", "target", "click", "range"] {
                    for role in ["quick_load", "auto", "hide"] {
                        unchanged(clean_command_strip_asset_image(&image, role, state, &boxes));
                    }
                }
                unchanged(clean_opacity_popup_asset_image(
                    &image,
                    &["title", "min", "max"],
                    &boxes,
                ));
                unchanged(clean_confirm_prompt_image(&image, "title", &boxes));
                for role in ["yes", "no"] {
                    unchanged(clean_confirm_button_image(&image, role, "normal", &boxes));
                }
                for state in ["on", "target", "click", "lock"] {
                    unchanged(clean_selection_card_image(&image, "top_0", state, &boxes));
                    for role in ["explore", "skip"] {
                        unchanged(clean_selection_action_image(&image, role, state, &boxes));
                    }
                    for role in ["info_gather", "close"] {
                        unchanged(clean_selection_branch_button_image(
                            &image, role, state, &boxes,
                        ));
                    }
                }
                assert_eq!(clean_music_title_overlay_image(&image, &[0, 1], &boxes), image);
                unchanged(clean_gallery_switch_button_image(&image, "cg", "normal", &boxes));
                unchanged(clean_gallery_base_bmp_image(&image, "cg", true, true, &boxes));
                unchanged(clean_gallery_page_unit_image(&image, &boxes));
                unchanged(clean_gallery_page_arrow_image(&image, "prev", &boxes));
                unchanged(clean_gallery_detail_back_image(&image, "normal", &boxes));
            }
        }
    });
}

#[test]
fn unknown_title_pack_keys_are_named_by_their_path() {
    let pack = TitlePack::from_value(&json!({
        "mystery": 1,
        "variables": {"extra": 2},
    }))
    .unwrap();
    assert_eq!(
        pack.warnings,
        [
            "mystery: unknown key ignored",
            "variables.extra: unknown key ignored",
        ]
    );
}

/// Every place a five-card section accepts a rectangle, with the path its
/// errors must name.
fn five_card_rect_packs(rect: Value) -> [(Value, &'static str); 5] {
    [
        (json!({"time_rects": [rect]}), "five_card.time_rects[0]"),
        (
            json!({"time_overlays": [{"rect": rect}]}),
            "five_card.time_overlays[0].rect",
        ),
        (json!({"time_overlays": [rect]}), "five_card.time_overlays[0]"),
        (json!({"cards": [{"rect": rect}]}), "five_card.cards[0].rect"),
        (
            json!({"cards": [{"icon_rect": rect}]}),
            "five_card.cards[0].icon_rect",
        ),
    ]
}

fn assert_rect_rejected(rect: Value, suffix: &str) {
    for (five_card, path) in five_card_rect_packs(rect.clone()) {
        let result = SelectionPack::from_value(&json!({"five_card": five_card}));
        assert_eq!(
            result.err(),
            Some(format!("{path}{suffix}")),
            "{path} = {rect}"
        );
    }
}

#[test]
fn selection_rects_reject_numbers_outside_32_bits() {
    let too_big = i64::from(i32::MAX) + 1;
    let too_small = i64::from(i32::MIN) - 1;
    for index in 0..4 {
        for value in [too_big, too_small, (1_i64 << 32) + 5] {
            let mut rect = [1_i64, 2, 3, 4];
            rect[index] = value;
            assert_rect_rejected(
                json!(rect),
                &format!("[{index}] is outside 32-bit integer range"),
            );
        }
    }
}

#[test]
fn selection_rects_reject_empty_or_negative_sizes() {
    for rect in [[1, 2, 0, 4], [1, 2, 3, 0], [1, 2, -3, 4], [1, 2, 3, -4]] {
        assert_rect_rejected(json!(rect), " width and height must be positive");
    }
}

#[test]
fn selection_rects_keep_null_and_negative_positions() {
    let pack = SelectionPack::from_value(&json!({"five_card": {
        "time_rects": [null, [i32::MIN, -7, 1, i32::MAX]],
        "cards": [{"rect": [-5, -6, 7, 8], "icon_rect": null}],
    }}))
    .unwrap();
    let five_card = pack.five_card.unwrap();
    assert_eq!(five_card.time_rects[0], None);
    assert_eq!(
        five_card.time_rects[1],
        Some(Rect::new(i32::MIN, -7, 1, i32::MAX))
    );
    assert_eq!(five_card.cards[0].rect, Some(Rect::new(-5, -6, 7, 8)));
    assert_eq!(five_card.cards[0].icon_rect, None);
}

const BACKLOG_RECT_KEYS: [&str; 4] = ["base", "scroll_up", "scroll_down", "scroll_track"];
const BACKLOG_PAIR_KEYS: [&str; 6] = [
    "row_frame_offset",
    "row_frame_size",
    "row_text_size",
    "voice_offset",
    "voice_size",
    "scroll_cursor_size",
];

#[test]
fn backlog_layout_warns_once_about_values_that_are_not_arrays() {
    let keys = BACKLOG_RECT_KEYS
        .map(|key| (key, "[x, y, width, height]"))
        .into_iter()
        .chain(BACKLOG_PAIR_KEYS.map(|key| (key, "[a, b]")));
    for (key, shape) in keys {
        for value in [json!(5), json!("1,2"), json!(true), json!({"x": 1})] {
            let mut warnings = Vec::new();
            let pack = parse_backlog_pack(
                &json!({"layout": {key: value}}),
                "backlog",
                &mut warnings,
            );
            assert_eq!(
                warnings,
                [format!("backlog.layout.{key}: expected {shape}; using default")],
                "{key} = {value}"
            );
            assert_eq!(pack.layout, BacklogLayout::default());
        }
    }
}

#[test]
fn backlog_layout_null_values_are_silent_defaults() {
    for key in BACKLOG_RECT_KEYS.into_iter().chain(BACKLOG_PAIR_KEYS) {
        let mut warnings = Vec::new();
        let pack = parse_backlog_pack(&json!({"layout": {key: null}}), "backlog", &mut warnings);
        assert!(warnings.is_empty(), "{key}: {warnings:?}");
        assert_eq!(pack.layout, BacklogLayout::default());
    }
}
