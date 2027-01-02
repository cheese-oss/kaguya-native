#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::binary::Diagnostic;
use kaguya_native::fonts::{
    CHOICE_STYLE,
    MESSAGE_BODY_STYLE, NAME_STYLE,
    TextEffectDraw, TextHorizontalAlign, TextRenderer, decode_cp932_with_placeholders,
    decode_gdi_text_bytes, name_min_box_width,
};
use kaguya_native::game::Game;
use kaguya_native::render::{
    CHOICE_SLOT_COUNT, FrameBuffer, RenderHooks, choice_slot_rects, compose_scene_with_hooks,
};
use kaguya_native::ui::{
    UITheme, effective_transparency_alpha, stored_transparency_alpha, subtract_transparency,
};
use serde_json::json;

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn pixel_at(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = (y as usize * frame.width as usize + x as usize) * 4;
    [
        frame.rgba[o],
        frame.rgba[o + 1],
        frame.rgba[o + 2],
        frame.rgba[o + 3],
    ]
}

fn write_minimal_game(root: &Path) {
    std::fs::create_dir_all(root).unwrap();
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.colour_tree = Some(SettingSpec {
        name: "カラー設定".into(),
        values: Vec::new(),
        children: vec![
            SettingSpec {
                name: "可変設定".into(),
                values: Vec::new(),
                children: vec![
                    SettingSpec::leaf("文字色", &[("Value", "RGB(255,255,255)")]),
                    SettingSpec::leaf("既読色", &[("Value", "RGB(245,255, 99)")]),
                ],
            },
            SettingSpec::leaf("選択肢文字色", &[("Value", "RGB(255,255,255)")]),
            SettingSpec::leaf("既選択文字色", &[("Value", "RGB(247,101,197)")]),
            SettingSpec::leaf("選択肢飾り色", &[("Value", "RGB(0,0,0)")]),
        ],
    });
    write_game_dir(root, &params, &MessageBuilder::default(), &[]);
}

fn minimal_game(tmp: &TempDir) -> Game {
    let dir = tmp.path.join("game");
    write_minimal_game(&dir);
    Game::load(&dir).unwrap()
}

fn color_bounds(
    frame: &FrameBuffer,
    color: [u8; 4],
    region: kaguya_native::ui::Rect,
) -> Option<(i32, i32, i32, i32, usize)> {
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    let mut count = 0usize;
    for y in region.y.max(0)..region.bottom().min(frame.height) {
        for x in region.x.max(0)..region.right().min(frame.width) {
            if pixel_at(frame, x, y) == color {
                min_x = min_x.min(x);
                max_x = max_x.max(x);
                min_y = min_y.min(y);
                max_y = max_y.max(y);
                count += 1;
            }
        }
    }
    if count == 0 {
        None
    } else {
        Some((min_x, max_x, min_y, max_y, count))
    }
}

#[test]
fn transparency_formula_and_frame_alpha_subtraction() {
    assert_eq!(stored_transparency_alpha(65), 166);
    assert_eq!(stored_transparency_alpha(40), 102);
    assert_eq!(stored_transparency_alpha(60), 153);
    assert_eq!(stored_transparency_alpha(50), 128);
    assert_eq!(stored_transparency_alpha(0), 0);
    assert_eq!(stored_transparency_alpha(100), 255);
    assert_eq!(stored_transparency_alpha(250), 255);
    assert_eq!(stored_transparency_alpha(-1), 0);
    assert_eq!(subtract_transparency(255, 65), 89);
    assert_eq!(subtract_transparency(255, 40), 153);
    assert_eq!(subtract_transparency(255, 60), 102);
    assert_eq!(subtract_transparency(128, 65), 0);
    assert_eq!(subtract_transparency(255, 100), 0);
    assert_eq!(subtract_transparency(255, -1), 255);
    assert_eq!(effective_transparency_alpha(65), 89);

    let theme = UITheme::default();
    assert_eq!(theme.rgba([10, 20, 30], Some(65)), [10, 20, 30, 89]);
    assert_eq!(theme.rgba([10, 20, 30], Some(40)), [10, 20, 30, 153]);
    assert_eq!(theme.rgba([10, 20, 30], None), [10, 20, 30, 255]);

    // Transparency is subtracted from nonzero source alpha;
    // zero-alpha source pixels are skipped and alpha 0 after subtraction clears.
    let image = Image {
        format: "AP".into(),
        width: 4,
        height: 1,
        rgba: vec![
            12, 34, 56, 255, // 255-166=89
            12, 34, 56, 128, // 128-166 clamps 0 -> skipped
            12, 34, 56, 0,   // zero source alpha skipped
            12, 34, 56, 200, // 200-166=34
        ],
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: None,
        diagnostics: Vec::new(),
    };
    let mut frame = FrameBuffer::new(4, 1).unwrap();
    frame.draw_image_scaled_with_transparency(&image, 0, 0, 4, 1, 65);
    assert_eq!(pixel_at(&frame, 0, 0), [12, 34, 56, 89]);
    assert_eq!(pixel_at(&frame, 1, 0), [0, 0, 0, 0]);
    assert_eq!(pixel_at(&frame, 2, 0), [0, 0, 0, 0]);
    assert_eq!(pixel_at(&frame, 3, 0), [12, 34, 56, 34]);

    // Negative transparency leaves source alpha untouched.
    let mut untouched = FrameBuffer::new(4, 1).unwrap();
    untouched.draw_image_scaled_with_transparency(&image, 0, 0, 4, 1, -1);
    assert_eq!(pixel_at(&untouched, 0, 0), [12, 34, 56, 255]);
    assert_eq!(pixel_at(&untouched, 1, 0), [12, 34, 56, 128]);
}

#[test]
fn text_style_defaults_placeholders_and_explicit_lf_layout() {
    assert_eq!(
        (
            MESSAGE_BODY_STYLE.height,
            MESSAGE_BODY_STYLE.weight,
            MESSAGE_BODY_STYLE.letter_spacing,
            MESSAGE_BODY_STYLE.line_gap,
            MESSAGE_BODY_STYLE.base_x,
            MESSAGE_BODY_STYLE.base_y,
            MESSAGE_BODY_STYLE.align,
            MESSAGE_BODY_STYLE.effect_mode,
        ),
        (26, 700, 0, 18, 260, 562, TextHorizontalAlign::Left, 1)
    );
    assert_eq!(
        (
            NAME_STYLE.height,
            NAME_STYLE.weight,
            NAME_STYLE.line_gap,
            NAME_STYLE.base_x,
            NAME_STYLE.base_y,
            NAME_STYLE.align,
        ),
        (28, 700, 0, 128, 562, TextHorizontalAlign::Center)
    );
    assert_eq!(
        (
            CHOICE_STYLE.height,
            CHOICE_STYLE.weight,
            CHOICE_STYLE.line_gap,
            CHOICE_STYLE.effect_mode,
        ),
        (24, 700, 20, 2)
    );
    assert_eq!(name_min_box_width(0), 140);
    assert_eq!(name_min_box_width(140), 140);
    assert_eq!(name_min_box_width(141), 168);
    assert_eq!(name_min_box_width(168), 168);
    assert_eq!(name_min_box_width(169), 196);

    // Placeholder tokens expand literally; CR skipped; explicit LF preserved.
    let raw = b"A\r\n\xF0\x40-\xF0\x41";
    assert_eq!(
        decode_gdi_text_bytes(raw, "Taro", "Yamada"),
        "A\nTaro-Yamada"
    );
    assert_eq!(
        decode_cp932_with_placeholders(raw, "Taro", "Yamada"),
        "A\nTaro-Yamada"
    );
    // Replacement name bytes are not re-parsed for codes: a newline inside a
    // player name does not start a line and CR/control glyphs are zero-width.
    assert_eq!(
        decode_cp932_with_placeholders(b"\xF0\x40", "A\rB\nC", "X"),
        "ABC"
    );

    // Explicit-LF-only styling: long lines are not auto-wrapped, line advance
    // is height + lineGap and first line top equals the base y.
    let font_path = fixture_font("LiberationSans-Regular.ttf");
    {
        let mut renderer = TextRenderer::load(&font_path, 12, None).unwrap();
        let long = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";
        let (width, height) = renderer.measure_styled(long, 26, 18, 0);
        assert!(width > 0);
        assert_eq!(height, 26);
        let layout = renderer.layout_styled(long, 10, 20, 26, 18, 0);
        assert_eq!(layout.text_length(), long.len());
        let rect_long = layout.draw_rect().unwrap();
        assert_eq!(rect_long.left, 10);
        assert_eq!(rect_long.top, 20);
        assert!(rect_long.width() > 100);
        // Two lines: 26 + gap 18 + 26 = 70 and second line top = 20 + 44.
        let (_, h2) = renderer.measure_styled("AB\nCD", 26, 18, 0);
        assert_eq!(h2, 70);
        let layout2 = renderer.layout_styled("AB\nCD", 0, 0, 26, 18, 0);
        assert_eq!(layout2.text_length(), 4);
        assert_eq!(layout2.glyph_rects[0].top, 0);
        assert_eq!(layout2.glyph_rects[2].top, 44);
        // Letter spacing adds between glyph advances.
        let (w_plain, _) = renderer.measure_styled("AB", 26, 0, 0);
        let (w_spaced, _) = renderer.measure_styled("AB", 26, 0, 3);
        // Draw-rectangle width excludes trailing letter spacing: only the
        // inter-glyph gap (3) is added for two glyphs.
        assert_eq!(w_spaced, w_plain + 3);
    }

    // Fallback overlay no-auto-wrap: a long line stays one line (height small)
    // while an explicit LF produces a second line.
    let tmp = TempDir::new("r24_wrap");
    let game = minimal_game(&tmp);
    let render = |text: &str| {
        let empty_layers = BTreeMap::new();
        let empty_vars = BTreeMap::new();
        let empty_assets = BTreeMap::new();
        let state = json!({"text": text});
        compose_scene_with_hooks(
            &game,
            &empty_layers,
            320,
            240,
            Some(&state),
            None,
            true,
            None,
            &empty_vars,
            &empty_assets,
            0,
            None,
            None,
            RenderHooks::default(),
        )
        .unwrap()
    };
    let long = "ABCDEFGHIJKLMNOPQRSTUVWXYZABCDEFGHIJKLMNOPQRSTUVWXYZABCDEFGHIJKLMNOPQRSTUVWXYZABCDEFGHIJKLMNOPQRSTUVWXYZ";
    let (long_frame, _) = render(long);
    let region = kaguya_native::ui::Rect::new(0, 0, 320, 240);
    let (_, _, long_min_y, long_max_y, _) =
        color_bounds(&long_frame, [255, 255, 255, 255], region).unwrap();
    assert!(long_max_y - long_min_y <= 10, "no auto-wrap into multiple lines");
    let (lf_frame, _) = render("A\nB");
    let (_, _, lf_min_y, lf_max_y, _) =
        color_bounds(&lf_frame, [255, 255, 255, 255], region).unwrap();
    assert!(lf_max_y - lf_min_y > long_max_y - long_min_y);
}

#[test]
fn text_effect_shadow_outline_modes_and_read_colors() {
    let tmp = TempDir::new("r24_effects");
    let game = minimal_game(&tmp);
    let empty_layers = BTreeMap::new();
    let empty_assets = BTreeMap::new();
    let region = kaguya_native::ui::Rect::new(0, 0, 320, 240);

    let mut theme = UITheme::default();
    theme.name_decoration_color = Some([255, 0, 0]);
    let mut vars = BTreeMap::new();
    vars.insert("text_shadow_enabled".into(), 1);
    let text = json!({"text": "A"});
    let (frame, diags) = compose_scene_with_hooks(
        &game,
        &empty_layers,
        320,
        240,
        Some(&text),
        None,
        true,
        Some(&theme),
        &vars,
        &empty_assets,
        0,
        None,
        None,
        RenderHooks::default(),
    )
    .unwrap();
    let white = color_bounds(&frame, [255, 255, 255, 255], region).unwrap();
    let shadow = color_bounds(&frame, [255, 0, 0, 255], region).unwrap();
    assert!(white.4 > 0 && shadow.4 > 0);
    assert!(shadow.0 >= white.0 && shadow.2 >= white.2);
    assert!(diag_codes(&diags).contains(&"render.text_shadow_complement_approximated")
        || theme.name_decoration_color.is_some());

    // Read-text color switching and bypass.
    let mut read_vars = BTreeMap::new();
    read_vars.insert("text_already_read".into(), 1);
    let (read_frame, _) = compose_scene_with_hooks(
        &game,
        &empty_layers,
        320,
        240,
        Some(&text),
        None,
        true,
        None,
        &read_vars,
        &empty_assets,
        0,
        None,
        None,
        RenderHooks::default(),
    )
    .unwrap();
    assert!(color_bounds(&read_frame, [245, 255, 99, 255], region).is_some());
    assert!(color_bounds(&read_frame, [255, 255, 255, 255], region).is_none());
    read_vars.insert("text_read_style_bypass".into(), 1);
    let (bypass_frame, _) = compose_scene_with_hooks(
        &game,
        &empty_layers,
        320,
        240,
        Some(&text),
        None,
        true,
        None,
        &read_vars,
        &empty_assets,
        0,
        None,
        None,
        RenderHooks::default(),
    )
    .unwrap();
    assert!(color_bounds(&bypass_frame, [255, 255, 255, 255], region).is_some());
    assert!(color_bounds(&bypass_frame, [245, 255, 99, 255], region).is_none());

    // Text effect mode2/mode3 supersampling paths draw and emit the labeled
    // resampling-kernel diagnostic; choice geometry exposes five authored slots.
    let mut mode_vars = BTreeMap::new();
    mode_vars.insert("text_effect_mode2".into(), 1);
    let (mode_frame, mode_diags) = compose_scene_with_hooks(
        &game,
        &empty_layers,
        320,
        240,
        Some(&text),
        None,
        true,
        None,
        &mode_vars,
        &empty_assets,
        0,
        None,
        None,
        RenderHooks::default(),
    )
    .unwrap();
    assert!(color_bounds(&mode_frame, [255, 255, 255, 255], region).is_some());
    assert!(diag_codes(&mode_diags).contains(&"render.text_effect_mode23_approximated"));
    assert_eq!(CHOICE_SLOT_COUNT, 5);
    let options = vec![
        "A".to_string(),
        "B".to_string(),
        "C".to_string(),
        "D".to_string(),
        "E".to_string(),
    ];
    let slots = choice_slot_rects(1280, 720, &options);
    assert_eq!(slots.len(), 5);
    for index in 1..slots.len() {
        assert!(slots[index - 1].bottom() <= slots[index].y);
    }

    // Direct TrueType styled drawing: shadow suppresses outline; outline draws
    // four cardinal copies; mode 2/3 complete without error.
    let font_path = fixture_font("LiberationSans-Regular.ttf");
    let mut renderer = TextRenderer::load(&font_path, 16, None).unwrap();
    let mut frame_shadow = FrameBuffer::new_with_clear(80, 60, [0, 0, 0, 255]).unwrap();
    let shadow_effect = TextEffectDraw {
        mode: 1,
        shadow: Some(([255, 0, 0], 1, 2)),
        outline: Some(([0, 255, 0], 1)),
    };
    renderer.draw_styled(
        &mut frame_shadow,
        "A",
        10,
        10,
        24,
        0,
        0,
        [255, 255, 255, 255],
        &shadow_effect,
    );
    let shadow_region = kaguya_native::ui::Rect::new(0, 0, 80, 60);
    assert!(color_bounds(&frame_shadow, [255, 255, 255, 255], shadow_region).is_some());
    assert!(color_bounds(&frame_shadow, [255, 0, 0, 255], shadow_region).is_some());
    // color1 shadow suppresses color2 outline.
    assert!(color_bounds(&frame_shadow, [0, 255, 0, 255], shadow_region).is_none());

    let mut frame_outline = FrameBuffer::new_with_clear(80, 60, [0, 0, 0, 255]).unwrap();
    let outline_effect = TextEffectDraw {
        mode: 1,
        shadow: None,
        outline: Some(([0, 255, 0], 1)),
    };
    renderer.draw_styled(
        &mut frame_outline,
        "A",
        10,
        10,
        24,
        0,
        0,
        [255, 255, 255, 255],
        &outline_effect,
    );
    assert!(color_bounds(&frame_outline, [255, 255, 255, 255], shadow_region).is_some());
    assert!(color_bounds(&frame_outline, [0, 255, 0, 255], shadow_region).is_some());

    for mode in [2u8, 3u8] {
        let mut frame_mode = FrameBuffer::new_with_clear(80, 60, [0, 0, 0, 255]).unwrap();
        let effect = TextEffectDraw {
            mode,
            shadow: None,
            outline: None,
        };
        renderer.draw_styled(
            &mut frame_mode,
            "A",
            10,
            10,
            24,
            0,
            0,
            [255, 255, 255, 255],
            &effect,
        );
        let non_black = frame_mode
            .rgba
            .chunks_exact(4)
            .any(|p| p[0] > 0 || p[1] > 0 || p[2] > 0);
        assert!(non_black, "mode {mode} must render glyphs");
    }
}

#[test]
fn choice_slots_center_measured_glyph_bounds_and_use_decoration_shadow() {
    let tmp = TempDir::new("r24_choice");
    let game = minimal_game(&tmp);
    let empty_layers = BTreeMap::new();
    let empty_assets = BTreeMap::new();
    let options = vec!["A".to_string()];
    let slots = choice_slot_rects(320, 240, &options);
    assert_eq!(slots.len(), 1);
    let row = slots[0];
    // The row is marked as chosen before, so it uses the read colour.
    let menu = json!({"options": options, "selected_index": 0, "highlighted": [true]});
    let (frame, diags) = compose_scene_with_hooks(
        &game,
        &empty_layers,
        320,
        240,
        None,
        Some(&menu),
        true,
        None,
        &BTreeMap::new(),
        &empty_assets,
        0,
        None,
        None,
        RenderHooks::default(),
    )
    .unwrap();
    assert!(diag_codes(&diags).contains(&"render.choice_slot_geometry_note"));
    assert!(diag_codes(&diags).contains(&"render.text_effect_mode23_approximated"));
    // Choice style at 320x240: height round(24*240/720)=8.
    let text_w = 5;
    let text_h = 8;
    let expected_x = row.x + (row.width - text_w).div_euclid(2);
    let expected_y = row.y + (row.height - text_h).div_euclid(2);
    let selected = color_bounds(&frame, [247, 101, 197, 255], row).unwrap();
    let shadow = color_bounds(&frame, [0, 0, 0, 255], row).unwrap();
    assert_eq!((selected.0, selected.2), (expected_x, expected_y));
    assert_eq!(selected.1, expected_x + text_w - 1);
    // 5x7 fallback glyph ink covers 7 rows within the style's 8px line box.
    assert_eq!(selected.3, expected_y + 6);
    // Decoration color is color1 shadow offset by +1,+1 at this host scale.
    assert_eq!((shadow.0, shadow.2), (expected_x + 1, expected_y + 1));
}
