#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::collections::BTreeMap;

use common::*;
use kaguya_native::render::{FrameBuffer, RenderHooks, choice_effect_spec, compose_scene_with_hooks};
use kaguya_native::text::{
    DisplayItem, EffectSpec, GlyphBitmap, GlyphWidthClass, OutlineSpec,
    ShadowSpec, SyntheticGlyphProvider, TextGlyphProvider, TextLayoutStyle, center_x,
    compose_layers, compose_over_surface, coverage_from_enlarged, draw_display_items,
    fallback_cell_metrics, layout_at, layout_display, lower_alpha_mode23, parse_display_bytes,
    parse_display_string, place_centered_in_rect, render_mode1_cell, render_mode23_cell,
    render_mode23_cell_from_coverage,
};
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use kaguya_native::ui::{UITheme, extract_ui_theme, parse_rgb};
use serde_json::json;

struct MetricsOnly;

impl TextGlyphProvider for MetricsOnly {
    fn cell_metrics(
        &mut self,
        _ch: char,
        height: i32,
        weight: i32,
        class: GlyphWidthClass,
    ) -> kaguya_native::text::CellMetrics {
        fallback_cell_metrics(height, weight, class)
    }

    fn glyph_bitmap(
        &mut self,
        _ch: char,
        _raster_height: i32,
        _weight: i32,
        cell_width: i32,
        cell_height: i32,
        _factor: i32,
        _missing: bool,
    ) -> GlyphBitmap {
        GlyphBitmap::new(cell_width, cell_height)
    }
}

struct SolidProvider;

impl TextGlyphProvider for SolidProvider {
    fn cell_metrics(
        &mut self,
        _ch: char,
        height: i32,
        weight: i32,
        class: GlyphWidthClass,
    ) -> kaguya_native::text::CellMetrics {
        fallback_cell_metrics(height, weight, class)
    }

    fn glyph_bitmap(
        &mut self,
        _ch: char,
        _raster_height: i32,
        _weight: i32,
        cell_width: i32,
        cell_height: i32,
        _factor: i32,
        _missing: bool,
    ) -> GlyphBitmap {
        let mut bitmap = GlyphBitmap::new(cell_width, cell_height);
        for y in 0..cell_height {
            for x in 0..cell_width {
                bitmap.set(x, y, true);
            }
        }
        bitmap
    }
}

fn pixel(rgba: &[u8], width: i32, x: i32, y: i32) -> [u8; 4] {
    let o = ((y * width + x) as usize) * 4;
    [rgba[o], rgba[o + 1], rgba[o + 2], rgba[o + 3]]
}

fn main_white() -> [u8; 3] {
    [255, 255, 255]
}

#[test]
fn body_encoding_cells_and_draw_rect() {
    let items = parse_display_bytes(&[0x41, 0x62, 0x0D, 0x0A, 0x82, 0xA0], "", "", &[]);
    assert_eq!(items.len(), 4);
    let style = TextLayoutStyle::horizontal(26, 700, 0, 18);
    let layout = layout_at(&items, &mut MetricsOnly, &style, 260, 562);
    assert_eq!(layout.glyphs.len(), 3);
    let cells: Vec<_> = layout
        .glyphs
        .iter()
        .map(|g| (g.cell_x, g.cell_y, g.cell_x + g.cell_w, g.cell_y + g.cell_h))
        .collect();
    assert_eq!(
        cells,
        vec![
            (260, 562, 274, 588),
            (274, 562, 288, 588),
            (260, 606, 287, 632)
        ]
    );
    let rect = layout.draw_rect.unwrap();
    assert_eq!((rect.left, rect.top, rect.right, rect.bottom), (260, 562, 288, 632));
}

#[test]
fn trailing_newline_draws_one_cell() {
    let items = parse_display_string("A\n");
    let style = TextLayoutStyle::horizontal(26, 700, 0, 18);
    let layout = layout_display(&items, &mut MetricsOnly, &style);
    assert_eq!(layout.glyphs.len(), 1);
    assert_eq!((layout.width(), layout.height()), (14, 26));
    let rect = layout.draw_rect.unwrap();
    assert_eq!((rect.width(), rect.height()), (14, 26));
}

#[test]
fn no_wrapping_and_pixel_clipping() {
    let text = "あ".repeat(100);
    let items = parse_display_string(&text);
    let style = TextLayoutStyle::horizontal(26, 700, 0, 18);
    let layout = layout_at(&items, &mut MetricsOnly, &style, 260, 562);
    assert_eq!(layout.glyphs.len(), 100);
    for (n, glyph) in layout.glyphs.iter().enumerate() {
        assert_eq!(glyph.cell_x, (260 + 27 * n as i32));
        assert_eq!(glyph.cell_y, 562);
    }
    // Draw at the logical 1280-wide screen; glyph 37 crosses the right edge
    // and must be cut at the pixel, not dropped whole.
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    draw_display_items(
        &mut SolidProvider,
        &mut frame,
        &items,
        260,
        562,
        &style,
        &EffectSpec::plain([255, 255, 255]),
    );
    // Glyph 37 starts at 260 + 27*37 = 1259; visible part reaches x=1279.
    assert_eq!(frame.rgba[((562 * 1280 + 1279) as usize) * 4 + 3], 255);
    // Glyph 38 starts at 1286, completely clipped; no out-of-bounds damage.
    assert_eq!(frame.rgba.len(), 1280 * 720 * 4);
}

#[test]
fn letter_spacing_cell_advance() {
    let items = parse_display_string("Aあ");
    let style = TextLayoutStyle::horizontal(26, 700, 3, 18);
    let layout = layout_display(&items, &mut MetricsOnly, &style);
    assert_eq!(layout.glyphs[0].cell_w, 14);
    assert_eq!(layout.glyphs[1].cell_w, 27);
    assert_eq!(layout.glyphs[1].cell_x, layout.glyphs[0].cell_x + 17);
    assert_eq!(layout.draw_rect.unwrap().width(), 44);
}

#[test]
fn name_code_expansion() {
    let items = parse_display_bytes(&[0xF0, 0x40], "Zed", "", &[]);
    let style = TextLayoutStyle::horizontal(26, 700, 0, 18);
    let layout = layout_display(&items, &mut MetricsOnly, &style);
    assert_eq!(layout.glyphs.len(), 3);
    assert!(layout
        .glyphs
        .iter()
        .all(|g| g.glyph.width_class == GlyphWidthClass::Half && g.cell_w == 14));
    assert_eq!(layout.width(), 42);

    let empty = parse_display_bytes(&[0xF0, 0x40], "", "", &[]);
    let layout_empty = layout_display(&empty, &mut MetricsOnly, &style);
    assert!(layout_empty.glyphs.is_empty());
    assert!(layout_empty.draw_rect.is_none());
    assert_eq!(layout_empty.width(), 0);
}

#[test]
fn name_containing_newline_does_not_break_line() {
    let items = parse_display_bytes(&[0xF0, 0x40], "A\nB", "", &[]);
    assert!(!items.iter().any(|item| matches!(item, DisplayItem::Newline)));
    let style = TextLayoutStyle::horizontal(26, 700, 0, 18);
    let layout = layout_display(&items, &mut MetricsOnly, &style);
    assert_eq!(layout.glyphs.len(), 2);
    assert_eq!(layout.glyphs[0].cell_y, layout.glyphs[1].cell_y);
    assert_eq!(layout.glyphs[1].cell_x, layout.glyphs[0].cell_x + 14);
}

#[test]
fn name_center_and_choice_placement() {
    let items = parse_display_string("Abc");
    let name_style = TextLayoutStyle::horizontal(28, 700, 0, 0);
    let layout = layout_display(&items, &mut MetricsOnly, &name_style);
    assert_eq!(layout.width(), 45);
    assert_eq!(center_x(128, layout.width()), 106);

    let choice = parse_display_string("ABC");
    let choice_style = TextLayoutStyle::horizontal(24, 700, 0, 20);
    let layout_choice = layout_display(&choice, &mut MetricsOnly, &choice_style);
    assert_eq!((layout_choice.width(), layout_choice.height()), (39, 24));
    assert_eq!(
        place_centered_in_rect(100, 200, 961, 68, layout_choice.width(), layout_choice.height()),
        (561, 222)
    );
    assert_eq!(place_centered_in_rect(0, 200, 40, 68, 45, 24).0, -3);
}

#[test]
fn mode1_shadow() {
    let bitmap = GlyphBitmap::from_rows(&["##.", "..#", ".#.", "..."]);
    let effect = EffectSpec {
        mode: 1,
        main: main_white(),
        shadow: Some(ShadowSpec {
            color: [0, 0, 0],
            offset_x: 1,
            offset_y: 2,
        }),
        outline: None,
    };
    let cell = render_mode1_cell(&bitmap, 3, 4, &effect);
    let main_positions = [(0, 0), (1, 0), (2, 1), (1, 2)];
    for y in 0..4 {
        for x in 0..3 {
            let p = pixel(&cell, 3, x, y);
            if main_positions.contains(&(x, y)) {
                assert_eq!(p, [255, 255, 255, 255], "main at ({x},{y})");
            } else if (x, y) == (2, 2) {
                assert_eq!(p, [0, 0, 0, 255], "shadow at (2,2)");
            } else {
                assert_eq!(p[3], 0, "transparent at ({x},{y})");
            }
        }
    }
}

#[test]
fn mode1_outline() {
    let bitmap = GlyphBitmap::from_rows(&["...", ".#.", "..."]);
    let effect = EffectSpec {
        mode: 1,
        main: main_white(),
        shadow: None,
        outline: Some(OutlineSpec {
            color: [0, 0, 0],
            radius: 1,
        }),
    };
    let cell = render_mode1_cell(&bitmap, 3, 3, &effect);
    assert_eq!(pixel(&cell, 3, 1, 1), [255, 255, 255, 255]);
    for (x, y) in [(0, 1), (2, 1), (1, 0), (1, 2)] {
        assert_eq!(pixel(&cell, 3, x, y), [0, 0, 0, 255]);
    }
    for (x, y) in [(0, 0), (2, 0), (0, 2), (2, 2)] {
        assert_eq!(pixel(&cell, 3, x, y)[3], 0);
    }
}

#[test]
fn mode23_coverage() {
    let enlarged = GlyphBitmap::from_rows(&["##.#..", "#.....", "####..", "##...#"]);
    let coverage = coverage_from_enlarged(&enlarged, 3, 2, 2);
    assert_eq!(coverage, vec![191, 63, 0, 255, 127, 63]);

    let effect = EffectSpec {
        mode: 2,
        main: main_white(),
        shadow: Some(ShadowSpec {
            color: [0, 0, 0],
            offset_x: 1,
            offset_y: 1,
        }),
        outline: None,
    };
    let cell = render_mode23_cell(&enlarged, 3, 2, 2, &effect);
    assert_eq!(pixel(&cell, 3, 0, 0), [255, 255, 255, 191]);
    assert_eq!(pixel(&cell, 3, 1, 0), [255, 255, 255, 63]);
    assert_eq!(pixel(&cell, 3, 2, 0)[3], 0);
    assert_eq!(pixel(&cell, 3, 0, 1), [255, 255, 255, 255]);
    assert_eq!(pixel(&cell, 3, 1, 1), [145, 145, 145, 222]);
    assert_eq!(pixel(&cell, 3, 2, 1), [146, 146, 146, 110]);

    let mut five = GlyphBitmap::new(4, 4);
    for (x, y) in [(0, 0), (1, 0), (2, 1), (0, 2), (3, 3)] {
        five.set(x, y, true);
    }
    assert_eq!(coverage_from_enlarged(&five, 1, 1, 4), vec![79]);
}

#[test]
fn mode23_outline_and_zero_radius() {
    let coverage = [0u8, 127, 0, 191, 0, 63, 0, 255, 0];
    let effect = EffectSpec {
        mode: 2,
        main: main_white(),
        shadow: None,
        outline: Some(OutlineSpec {
            color: [200, 0, 0],
            radius: 1,
        }),
    };
    let lower = lower_alpha_mode23(&coverage, 3, 3, &effect).unwrap();
    assert_eq!(lower, vec![191, 0, 63, 0, 255, 0, 255, 0, 255]);
    let cell = render_mode23_cell_from_coverage(&coverage, 3, 3, &effect);
    assert_eq!(pixel(&cell, 3, 0, 0), [200, 0, 0, 191]);
    assert_eq!(pixel(&cell, 3, 1, 0), [255, 255, 255, 127]);
    assert_eq!(pixel(&cell, 3, 2, 0), [200, 0, 0, 63]);
    assert_eq!(pixel(&cell, 3, 0, 1), [255, 255, 255, 191]);
    assert_eq!(pixel(&cell, 3, 1, 1), [200, 0, 0, 255]);
    assert_eq!(pixel(&cell, 3, 2, 1), [255, 255, 255, 63]);
    assert_eq!(pixel(&cell, 3, 0, 2), [200, 0, 0, 255]);
    assert_eq!(pixel(&cell, 3, 1, 2), [255, 255, 255, 255]);
    assert_eq!(pixel(&cell, 3, 2, 2), [200, 0, 0, 255]);

    let zero_radius = EffectSpec {
        mode: 2,
        main: main_white(),
        shadow: None,
        outline: Some(OutlineSpec {
            color: [200, 0, 0],
            radius: 0,
        }),
    };
    assert_eq!(
        lower_alpha_mode23(&coverage, 3, 3, &zero_radius).unwrap(),
        coverage.to_vec()
    );
}

#[test]
fn layer_composition() {
    assert_eq!(compose_layers([255, 255, 255], 127, [0, 0, 0], 255), [127, 127, 127, 255]);
    assert_eq!(
        compose_layers([245, 255, 99], 63, [10, 20, 30], 191),
        [81, 91, 51, 206]
    );
    assert_eq!(compose_layers([255, 255, 255], 0, [0, 0, 0], 127), [0, 0, 0, 127]);
    assert_eq!(compose_layers([255, 255, 255], 127, [0, 0, 0], 0), [255, 255, 255, 127]);
    assert_eq!(
        compose_layers([255, 255, 255], 191, [255, 0, 0], 1),
        [255, 255, 255, 191]
    );
}

#[test]
fn surface_composition() {
    assert_eq!(
        compose_over_surface([255, 255, 255, 127], [100, 200, 40, 255]),
        [177, 227, 147, 255]
    );
    assert_eq!(
        compose_over_surface([0, 0, 0, 63], [255, 255, 255, 255]),
        [192, 192, 192, 255]
    );
}

fn minimal_game_for_text() -> (TempDir, kaguya_native::game::Game) {
    let tmp = TempDir::new("text_integration");
    let dir = tmp.path.join("game");
    std::fs::create_dir_all(&dir).unwrap();
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    let mut msg = MessageBuilder::default();
    msg.messages = vec![MessageItem::text("Hello")];
    msg.commands = vec![(-1, vec![0])];
    write_game_dir(&dir, &params, &msg, &[]);
    let game = kaguya_native::game::Game::load(&dir).unwrap();
    (tmp, game)
}

#[test]
fn anti_alias_and_shadow_off_plain_body_and_name() {
    let (_tmp, game) = minimal_game_for_text();
    let mut theme = UITheme::default();
    theme.text_color = [255, 255, 255];
    theme.read_text_color = [255, 255, 255];
    theme.window_background_color = [0, 0, 0];
    theme.alternate_window_background_color = [0, 0, 0];
    theme.main_transparency = 0;
    theme.second_transparency = 0;
    theme.text_shadow = false;
    theme.text_anti_aliasing = false;
    theme.choice_decoration_present = false;
    let state = json!({"speaker": "Nm", "text": "Ab"});
    let (frame, _) = compose_scene_with_hooks(
        &game,
        &BTreeMap::new(),
        1280,
        720,
        Some(&state),
        None,
        true,
        Some(&theme),
        &BTreeMap::new(),
        &BTreeMap::new(),
        0,
        None,
        None,
        RenderHooks::default(),
    )
    .unwrap();
    let mut saw_white = false;
    for px in frame.rgba.chunks_exact(4) {
        let p = [px[0], px[1], px[2], px[3]];
        assert!(
            p == [0, 0, 0, 255] || p == [255, 255, 255, 255],
            "anti-aliased/shadowed pixel appeared: {p:?}"
        );
        if p == [255, 255, 255, 255] {
            saw_white = true;
        }
    }
    assert!(saw_white, "body/name should draw opaque main-colour pixels");
}

fn color_tree() -> SettingSpec {
    SettingSpec {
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
            SettingSpec::leaf("ウィンドウ背景色", &[("Value", "RGB(255,255,255)")]),
        ],
    }
}

#[test]
fn choice_always_mode2_with_decoration_shadow() {
    let mut params_spec = ParamsSpec::new((5, 8));
    params_spec.colour_tree = Some(color_tree());
    let parsed = kaguya_native::params::parse_params(&params_spec.build()).unwrap();
    let mut theme = extract_ui_theme(&parsed);
    theme.text_anti_aliasing = false;
    theme.text_shadow = false;
    theme.window_background_color = [10, 20, 30];
    theme.choice_transparency = 0;
    assert!(theme.choice_decoration_present);
    let effect = choice_effect_spec(&theme, 1, 2);
    assert_eq!(effect.mode, 2);
    assert_eq!(
        effect.shadow,
        Some(ShadowSpec {
            color: [0, 0, 0],
            offset_x: 1,
            offset_y: 2
        })
    );

    let tmp = TempDir::new("text_choice");
    let dir = tmp.path.join("game");
    std::fs::create_dir_all(&dir).unwrap();
    let mut msg = MessageBuilder::default();
    msg.choices = vec![vec![b'A']];
    write_game_dir(&dir, &params_spec, &msg, &[]);
    let game = kaguya_native::game::Game::load(&dir).unwrap();
    let menu = json!({"options": ["A"], "selected_index": -1, "highlighted": [false]});
    let (frame, _) = compose_scene_with_hooks(
        &game,
        &BTreeMap::new(),
        1280,
        720,
        None,
        Some(&menu),
        true,
        Some(&theme),
        &BTreeMap::new(),
        &BTreeMap::new(),
        0,
        None,
        None,
        RenderHooks::default(),
    )
    .unwrap();
    // Shadow is drawn even with both global settings off; fallback mode2 keeps
    // opaque black shadow / white main pixels.
    assert!(frame
        .rgba
        .chunks_exact(4)
        .any(|p| p == [0, 0, 0, 255]));
    assert!(frame
        .rgba
        .chunks_exact(4)
        .any(|p| p == [255, 255, 255, 255]));
    // No shadow when the decoration colour node is absent.
    theme.choice_decoration_present = false;
    assert_eq!(choice_effect_spec(&theme, 1, 2).shadow, None);
}

#[test]
fn params_rgb_with_spaces() {
    let mut params_spec = ParamsSpec::new((5, 8));
    params_spec.colour_tree = Some(SettingSpec {
        name: "カラー設定".into(),
        values: Vec::new(),
        children: vec![SettingSpec {
            name: "可変設定".into(),
            values: Vec::new(),
            children: vec![SettingSpec::leaf("文字色", &[("Value", "RGB(245,255, 99)")])],
        }],
    });
    let parsed = kaguya_native::params::parse_params(&params_spec.build()).unwrap();
    let theme = extract_ui_theme(&parsed);
    assert_eq!(theme.text_color, [245, 255, 99]);
}

#[test]
fn colour_settings_lookup_is_exact_path_direct_children_and_first_match() {
    let colour = |name, value| SettingSpec::leaf(name, &[("Value", value)]);
    let mut spec = ParamsSpec::new((5, 8));
    spec.colour_tree = Some(SettingSpec {
        name: "カラー設定".into(),
        values: Vec::new(),
        children: vec![
            // Wrong path: 文字色 directly under the root is not 可変設定 / 文字色.
            colour("文字色", "RGB(1,1,1)"),
            // Duplicate direct children: the first exact match wins.
            colour("選択肢文字色", "RGB(10,20,30)"),
            colour("選択肢文字色", "RGB(40,50,60)"),
            // Names are not trimmed before matching.
            colour(" 選択肢飾り色", "RGB(7,8,9)"),
            colour("ウィンドウ背景色 ", "RGB(11,12,13)"),
            // Nested look-alikes outside the documented direct path are ignored.
            SettingSpec {
                name: "入れ物".into(),
                values: Vec::new(),
                children: vec![
                    colour("既読色", "RGB(9,9,9)"),
                    colour("選択肢文字色2", "RGB(1,2,3)"),
                ],
            },
            // First 可変設定 wins over a later duplicate.
            SettingSpec {
                name: "可変設定".into(),
                values: Vec::new(),
                children: vec![
                    colour("文字色", "RGB(2,3,4)"),
                    colour("既読色", "RGB(245,255,99)"),
                ],
            },
            SettingSpec {
                name: "可変設定".into(),
                values: Vec::new(),
                children: vec![colour("文字色", "RGB(99,98,97)")],
            },
            // The colour node uses its key `Value` exactly; lowercase is ignored.
            SettingSpec::leaf("選択肢文字色2", &[("value", "RGB(55,66,77)")]),
        ],
    });
    let parsed = kaguya_native::params::parse_params(&spec.build()).unwrap();
    let theme = extract_ui_theme(&parsed);
    assert_eq!(theme.text_color, [2, 3, 4]);
    assert_eq!(theme.read_text_color, [245, 255, 99]);
    assert_eq!(theme.choice_text_color, [10, 20, 30]);
    // No exact 既選択文字色 node: fallback follows the documented choice rule.
    assert_eq!(theme.selected_choice_color, [10, 20, 30]);
    assert!(!theme.choice_decoration_present);
    assert_eq!(theme.choice_decoration_color, [0, 0, 0]);
    assert_eq!(theme.window_background_color, [255, 255, 255]);
    assert_eq!(theme.choice_text2_color, Some([0, 0, 0]));
    assert!(theme.colors_from_settings);
}

#[test]
fn rgb_out_of_range_is_a_warning_and_keeps_the_default_colour() {
    let colour = |name, value| SettingSpec::leaf(name, &[("Value", value)]);
    let mut spec = ParamsSpec::new((5, 8));
    spec.colour_tree = Some(SettingSpec {
        name: "カラー設定".into(),
        values: Vec::new(),
        children: vec![
            SettingSpec {
                name: "可変設定".into(),
                values: Vec::new(),
                children: vec![
                    colour("文字色", "RGB(255,255,255)"),
                    colour("既読色", "RGB(999,-5,0)"),
                ],
            },
            colour("ウィンドウ背景色", "RGB(999,-5,0)"),
            colour("選択肢飾り色", "RGB(300,0,0)"),
        ],
    });
    let parsed = kaguya_native::params::parse_params(&spec.build()).unwrap();
    let malformed = parsed
        .diagnostics
        .iter()
        .filter(|d| d.code == "params.malformed_setting")
        .count();
    assert_eq!(malformed, 3);
    let theme = extract_ui_theme(&parsed);
    // Neither RGB(999,-5,0) nor RGB(300,0,0) is clamped into red.
    assert_eq!(theme.read_text_color, [245, 255, 99]);
    assert_eq!(theme.window_background_color, [255, 255, 255]);
    assert!(!theme.choice_decoration_present);
    assert_eq!(theme.choice_decoration_color, [0, 0, 0]);
    assert_eq!(parse_rgb("RGB(999,-5,0)"), None);
    assert_eq!(parse_rgb("RGB(300,0,0)"), None);
}

#[test]
fn cp932_controls_name_codes_sjis_ext_and_nul_rules() {
    // Literal braces/angle/backslash are ordinary glyphs; CR skipped; LF newline.
    let items = parse_display_bytes(b"{X}<Y>\\\r\nZ", "", "", &[]);
    assert_eq!(items.len(), 9);
    assert!(matches!(items[7], DisplayItem::Newline));

    // NUL terminates.
    let items = parse_display_bytes(b"AB\0CD", "", "", &[]);
    assert_eq!(items.len(), 2);

    // Other F0 xx pairs are ordinary two-byte glyphs; unknown pair decodes.
    let items = parse_display_bytes(&[0xF0, 0x42], "", "", &[]);
    assert!(matches!(&items[0], DisplayItem::Glyph(g) if g.width_class == GlyphWidthClass::Full));

    // Control bytes below 20 are zero-width and never draw.
    let items = parse_display_bytes(&[0x01, 0x41], "", "", &[]);
    let style = TextLayoutStyle::horizontal(26, 700, 0, 18);
    let layout = layout_display(&items, &mut MetricsOnly, &style);
    assert_eq!(layout.glyphs.len(), 1);
    assert_eq!(layout.glyphs[0].cell_x, 0);
    assert_eq!(layout.width(), 14);

    // Empty name code disappears.
    let items = parse_display_bytes(&[0x41, 0xF0, 0x40, 0x42], "", "", &[]);
    assert_eq!(items.len(), 2);

    // sjis_ext maps 81 01.. to UTF-16LE entries; unmapped invalid pair is one
    // U+FFFD glyph and a trailing lead byte is the forced missing box.
    let ext = [0x2014u16, 0x2015u16];
    let items = parse_display_bytes(&[0x81, 0x01, 0x81, 0x02, 0x81, 0x06, 0x81], "", "", &ext);
    assert_eq!(items.len(), 4);
    assert!(matches!(&items[0], DisplayItem::Glyph(g) if g.ch == '\u{2014}'));
    assert!(matches!(&items[1], DisplayItem::Glyph(g) if g.ch == '\u{2015}'));
    assert!(matches!(&items[2], DisplayItem::Glyph(g) if g.ch == '\u{FFFD}'));
    assert!(matches!(&items[3], DisplayItem::Glyph(g) if g.forced_missing_box));
}

#[test]
fn vertical_layout_columns_and_exchanged_cells() {
    let items = parse_display_string("Aあ\nB");
    let style = TextLayoutStyle {
        height: 26,
        weight: 700,
        letter_spacing: 2,
        line_gap: 18,
        vertical: true,
    };
    let layout = layout_at(&items, &mut MetricsOnly, &style, 100, 200);
    let cells: Vec<_> = layout
        .glyphs
        .iter()
        .map(|g| (g.cell_x, g.cell_y, g.cell_w, g.cell_h))
        .collect();
    assert_eq!(
        cells,
        vec![
            (74, 200, 26, 14),  // A: half width 14 -> exchanged height 14
            (74, 216, 26, 27),  // あ: full width 27 -> exchanged height 27
            (30, 200, 26, 14),  // new column moves left by h + gap = 44
        ]
    );
    let rect = layout.draw_rect.unwrap();
    assert_eq!((rect.left, rect.top, rect.right, rect.bottom), (30, 200, 100, 243));
    assert_eq!((rect.width(), rect.height()), (70, 43));
}

#[test]
fn missing_glyph_box_and_report_once() {
    let mut provider = SyntheticGlyphProvider::new();
    provider.set_missing('X');
    let items = parse_display_string("XX");
    let style = TextLayoutStyle::horizontal(26, 700, 0, 18);
    let layout = layout_display(&items, &mut provider, &style);
    assert!(layout.glyphs.iter().all(|g| g.missing));
    assert_eq!(provider.reported_missing, vec!['X']);
    let mut frame = FrameBuffer::new(64, 64).unwrap();
    draw_display_items(
        &mut provider,
        &mut frame,
        &items,
        0,
        0,
        &style,
        &EffectSpec::plain([255, 255, 255]),
    );
    // Hollow box: border opaque, center transparent.
    let mut boxed = SyntheticGlyphProvider::new();
    let cell = boxed.glyph_bitmap('X', 26, 700, 14, 26, 1, true);
    assert!(cell.get(0, 0));
    assert!(cell.get(13, 25));
    assert!(!cell.get(5, 5));
}

#[test]
fn fallback_provider_draws_caption_and_history_faces() {
    // Weight-500 caption metrics use ceil(h/2) and h.
    assert_eq!(fallback_cell_metrics(21, 500, GlyphWidthClass::Half).cx, 11);
    assert_eq!(fallback_cell_metrics(21, 500, GlyphWidthClass::Full).cx, 21);
    assert_eq!(fallback_cell_metrics(21, 500, GlyphWidthClass::Half).cy, 21);
    // Weight-700 metrics table.
    assert_eq!(fallback_cell_metrics(22, 700, GlyphWidthClass::Half).cx, 12);
    assert_eq!(fallback_cell_metrics(22, 700, GlyphWidthClass::Full).cx, 23);
    assert_eq!(fallback_cell_metrics(24, 700, GlyphWidthClass::Half).cx, 13);
    assert_eq!(fallback_cell_metrics(24, 700, GlyphWidthClass::Full).cx, 25);
    assert_eq!(fallback_cell_metrics(26, 700, GlyphWidthClass::Half).cx, 14);
    assert_eq!(fallback_cell_metrics(26, 700, GlyphWidthClass::Full).cx, 27);
    assert_eq!(fallback_cell_metrics(28, 700, GlyphWidthClass::Half).cx, 15);
    assert_eq!(fallback_cell_metrics(28, 700, GlyphWidthClass::Full).cx, 29);
}

#[test]
fn free_standing_text_screen_obeys_variables_and_centering() {
    let tmp = TempDir::new("text_free");
    let dir = tmp.path.join("game");
    std::fs::create_dir_all(&dir).unwrap();
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![("scr.arc".into(), "DVD-ROM".into())];
    let mut msg = MessageBuilder::default();
    msg.messages = vec![MessageItem::text("A")];
    msg.commands = vec![(-1, vec![0])];
    let script = build_script(&[instruction(0x04, b"")], 2, Some(vec![]), &[], b"");
    write_game_dir(
        &dir,
        &params,
        &msg,
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    let runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.runtime.vm.set_variable(ScriptVariable::FreeTextSelector, 0).unwrap();
    app.runtime.vm.set_variable(ScriptVariable::FreeTextX, 400).unwrap();
    app.runtime.vm.set_variable(ScriptVariable::FreeTextY, 300).unwrap();
    app.runtime.vm.set_variable(ScriptVariable::FreeTextCentered, 0).unwrap();
    app.runtime.vm.vars.set(34, 99).unwrap();
    app.runtime.vm.set_variable(ScriptVariable::FreeTextEffect, 7).unwrap();
    app.preview_controller_status(12).unwrap();
    let frame_uncentered = app.present_frame().unwrap();
    let white_bbox = |frame: &FrameBuffer| -> (i32, i32, i32, i32) {
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        for y in 0..frame.height {
            for x in 0..frame.width {
                let o = ((y * frame.width + x) as usize) * 4;
                if frame.rgba[o..o + 4] == [255, 255, 255, 255] {
                    min_x = min_x.min(x);
                    min_y = min_y.min(y);
                    max_x = max_x.max(x);
                    max_y = max_y.max(y);
                }
            }
        }
        assert!(min_x != i32::MAX, "no white free-standing text pixels");
        (min_x, min_y, max_x, max_y)
    };
    let (ux, uy, _, _) = white_bbox(&frame_uncentered);
    assert!(ux >= 400 && ux < 414, "uncentered text x at base; got {ux}");
    assert!(uy >= 300 && uy < 326, "uncentered text y at base; got {uy}");

    app.runtime.vm.set_variable(ScriptVariable::FreeTextCentered, 1).unwrap();
    let frame_centered = app.present_frame().unwrap();
    let (cx, cy, _, _) = white_bbox(&frame_centered);
    // Body cell draw rect for "A" is 14x26; centered on (400,300) -> top-left
    // (393,287); fallback glyph ink is inset from the cell edge.
    assert!(cx >= 393 && cx < ux, "centered text shifted left; got {cx}");
    assert!(cy >= 287 && cy < uy, "centered text shifted up; got {cy}");
    app.close();
}

#[test]
fn choice_colour_fallback_and_missing_decoration() {
    let make = |children: Vec<SettingSpec>| {
        let mut spec = ParamsSpec::new((5, 8));
        spec.colour_tree = Some(SettingSpec {
            name: "カラー設定".into(),
            values: Vec::new(),
            children,
        });
        let parsed = kaguya_native::params::parse_params(&spec.build()).unwrap();
        extract_ui_theme(&parsed)
    };
    // Only choice text colour: selected row falls back to it.
    let only_choice = make(vec![SettingSpec::leaf(
        "選択肢文字色",
        &[("Value", "RGB(1, 2, 3)")],
    )]);
    assert_eq!(only_choice.choice_text_color, [1, 2, 3]);
    assert_eq!(only_choice.selected_choice_color, [1, 2, 3]);
    assert!(!only_choice.choice_decoration_present);

    // Only selected colour: normal row falls back to it.
    let only_selected = make(vec![SettingSpec::leaf(
        "既選択文字色",
        &[("Value", "RGB(4,5, 6)")],
    )]);
    assert_eq!(only_selected.choice_text_color, [4, 5, 6]);
    assert_eq!(only_selected.selected_choice_color, [4, 5, 6]);

    // Neither choice colour: both fall back to white.
    let neither = make(vec![SettingSpec::leaf(
        "ウィンドウ背景色",
        &[("Value", "RGB(9,9,9)")],
    )]);
    assert_eq!(neither.choice_text_color, [255, 255, 255]);
    assert_eq!(neither.selected_choice_color, [255, 255, 255]);
    assert_eq!(neither.window_background_color, [9, 9, 9]);
}

#[test]
fn message_text_nul_termination_and_name_expansion() {
    assert_eq!(
        kaguya_native::message::decode_message_text(b"AB\0CD", "cp932", "replace", true).unwrap(),
        "AB"
    );
    let config = kaguya_native::message::TextDecodeConfig::default();
    assert_eq!(
        kaguya_native::message::decode_message_text_with_name_expansion(
            &[0xF0, 0x40, 0x2D, 0xF0, 0x41, 0x00, 0x41],
            &config,
            "Taro\nX",
            "Yamada",
        )
        .unwrap(),
        "TaroX-Yamada"
    );
}
