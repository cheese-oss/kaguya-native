//! Host-font metric derivation and layout regression tests using made-up data.
use kaguya_native::fonts::{
    HostGlyphMeasurement, TextRenderer, derive_host_glyph_cell,
    fit_host_glyph_cell_for_enlarged,
};
use kaguya_native::render::FrameBuffer;
use std::path::PathBuf;

fn fixture_font(name: &str) -> String {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/fonts")
        .join(name)
        .to_string_lossy()
        .into_owned()
}
use kaguya_native::text::{
    EffectSpec, GlyphBitmap, GlyphWidthClass, SyntheticGlyphProvider, TextGlyphProvider,
    TextLayoutStyle, center_x, draw_display_items, layout_at, parse_display_string,
};

#[test]
fn derived_host_cells_fit_wide_tall_glyphs_and_preserve_proportional_advances() {
    // Made-up host font measurements: taller baseline than style height and
    // glyphs wider/taller than the default half-width fallback cell (14x26).
    let baseline = 27;
    let wide = derive_host_glyph_cell(
        26,
        700,
        baseline,
        HostGlyphMeasurement {
            advance_width: 21.4,
            xmin: 1,
            ymin: -4,
            width: 19,
            height: 31,
        },
    );
    assert_eq!(wide.cell_width, 22); // ceil(advance), not fallback 14
    assert_eq!(wide.cell_height, 31); // contains full 31px tall ink, not fallback 26
    assert_eq!(wide.glyph_x, 1);
    assert_eq!(wide.glyph_y, 0);
    assert_eq!(wide.bold_spread, 1);
    assert!(wide.glyph_x + 19 + wide.bold_spread <= wide.cell_width);
    assert!(wide.glyph_y + 31 <= wide.cell_height);

    let narrow = derive_host_glyph_cell(
        26,
        700,
        24,
        HostGlyphMeasurement {
            advance_width: 5.2,
            xmin: 1,
            ymin: 0,
            width: 1,
            height: 13,
        },
    );
    let space = derive_host_glyph_cell(
        26,
        700,
        24,
        HostGlyphMeasurement {
            advance_width: 4.6,
            xmin: 0,
            ymin: 0,
            width: 0,
            height: 0,
        },
    );
    assert_eq!(narrow.cell_width, 6);
    assert_eq!(space.cell_width, 5);
    assert!(space.cell_width < narrow.cell_width);
    assert!(narrow.cell_width < wide.cell_width);
    assert!(narrow.cell_width < 14, "narrow glyph must not use fallback width");

    // Feed the derived made-up cells/bitmaps through the actual layout and
    // drawing pipeline. Bitmaps touch every cell edge so any cell clipping is
    // visible at the draw rectangle corners.
    let mut provider = SyntheticGlyphProvider::new();
    for (ch, cell) in [('W', wide), ('i', narrow), (' ', space)] {
        provider.set_metrics(ch, 26, cell.cell_width, cell.cell_height);
        let mut bitmap = GlyphBitmap::new(cell.cell_width, cell.cell_height);
        for y in 0..cell.cell_height {
            for x in 0..cell.cell_width {
                bitmap.set(x, y, true);
            }
        }
        provider.set_bitmap(ch, 26, bitmap);
    }
    let items = parse_display_string("Wi ");
    let style = TextLayoutStyle::horizontal(26, 700, 0, 0);
    let layout = layout_at(&items, &mut provider, &style, 10, 20);
    let rect = layout.draw_rect.unwrap();
    assert_eq!(layout.glyphs[0].cell_w, wide.cell_width);
    assert_eq!(layout.glyphs[1].cell_w, narrow.cell_width);
    assert_eq!(layout.glyphs[2].cell_w, space.cell_width);
    assert_eq!(layout.glyphs[1].cell_x, 10 + wide.cell_width);
    assert_eq!(
        layout.glyphs[2].cell_x,
        10 + wide.cell_width + narrow.cell_width
    );
    assert_eq!(rect.width(), wide.cell_width + narrow.cell_width + space.cell_width);
    assert_eq!(rect.height(), 31);
    assert_eq!(center_x(128, rect.width()), 128 - rect.width().div_euclid(2));

    let mut frame = FrameBuffer::new(80, 80).unwrap();
    draw_display_items(
        &mut provider,
        &mut frame,
        &items,
        10,
        20,
        &style,
        &EffectSpec::plain([255, 255, 255]),
    );
    let pixel_alpha = |x: i32, y: i32| -> u8 {
        frame.rgba[((y * frame.width + x) as usize) * 4 + 3]
    };
    // First wide cell spans x=10..31, y=20..50; all corners including the
    // bottom-right pixel survive the cell crop.
    assert_eq!(pixel_alpha(10, 20), 255);
    assert_eq!(pixel_alpha(31, 20), 255);
    assert_eq!(pixel_alpha(10, 50), 255);
    assert_eq!(pixel_alpha(31, 50), 255);
    assert_eq!(pixel_alpha(32, 50), 0, "no bleed into the proportional next cell");
}

#[test]
fn enlarged_descender_metrics_expand_cell_and_preserve_bottom_rows() {
    // Made-up normal glyph: descender bottom at baseline - ymin = 27.
    let normal = HostGlyphMeasurement {
        advance_width: 8.0,
        xmin: 1,
        ymin: -3,
        width: 7,
        height: 15,
    };
    let cell = derive_host_glyph_cell(26, 700, 24, normal);
    assert_eq!(cell.cell_height, 27);
    // At 2x the enlarged metric rounds/hints one pixel lower than the scaled
    // normal cell (bottom = 48 - (-7) = 55 > 27*2 = 54), and wider by 1.
    let enlarged = HostGlyphMeasurement {
        advance_width: 16.0,
        xmin: 2,
        ymin: -7,
        width: 15,
        height: 31,
    };
    let fitted = fit_host_glyph_cell_for_enlarged(cell, 700, 2, enlarged);
    assert_eq!(fitted.cell_height, 28, "cell grows to contain bottom row 55/2");
    assert_eq!(fitted.cell_width, 10, "cell grows to contain enlarged width");
    assert_eq!(fitted.glyph_y, cell.glyph_y);
    assert_eq!(fitted.baseline, cell.baseline);

    // Feed the fitted cell and a made-up enlarged bitmap whose lowest two
    // enlarged rows are filled. Mode-2 coverage for the bottom logical row
    // must be fully present and opaque.
    let factor = 2;
    let bitmap_w = fitted.cell_width * factor;
    let bitmap_h = fitted.cell_height * factor;
    let mut enlarged_bitmap = GlyphBitmap::new(bitmap_w, bitmap_h);
    for y in (bitmap_h - 2)..bitmap_h {
        for x in 0..bitmap_w {
            enlarged_bitmap.set(x, y, true);
        }
    }
    let mut provider = SyntheticGlyphProvider::new();
    provider.set_metrics('g', 26, fitted.cell_width, fitted.cell_height);
    provider.set_bitmap('g', 26 * factor, enlarged_bitmap);
    let items = parse_display_string("g");
    let style = TextLayoutStyle::horizontal(26, 700, 0, 0);
    let mut frame = FrameBuffer::new(64, 64).unwrap();
    draw_display_items(
        &mut provider,
        &mut frame,
        &items,
        0,
        0,
        &style,
        &EffectSpec::plain([255, 255, 255]).with_mode(2),
    );
    let bottom_y = fitted.cell_height - 1;
    let bottom_row_present = (0..fitted.cell_width).any(|x| {
        let offset = ((bottom_y * frame.width + x) as usize) * 4;
        frame.rgba[offset..offset + 4] == [255, 255, 255, 255]
    });
    assert!(
        bottom_row_present,
        "bottom descender coverage row must survive mode-2 supersampling"
    );
    let below = ((fitted.cell_height * frame.width) as usize) * 4;
    assert_eq!(frame.rgba[below + 3], 0, "nothing drawn below the cell");
}

#[test]
fn host_font_cells_contain_glyph_ink_and_follow_advances() {
    let font_path = fixture_font("LiberationSans-Regular.ttf");
    let mut renderer = TextRenderer::load(&font_path, 12, None).unwrap();
    let chars = ['G', 'M', 'D', 'P', 'i', 'n', 'l', 'd', 'W', 'g', 'y', ' '];
    for height in [22, 24, 26, 28] {
        for ch in chars {
            if !renderer.has_glyph(ch) {
                continue;
            }
            let cell = renderer.cell_metrics(ch, height, 700, GlyphWidthClass::Half);
            assert!(cell.cx > 0, "{ch:?} at {height} must have a cell width");
            assert!(
                cell.cy >= height,
                "{ch:?} at {height} cell height {} below requested height",
                cell.cy
            );
            for factor in [1, 2, 3, 4] {
                let normal = renderer.glyph_bitmap(
                    ch,
                    height * factor,
                    700,
                    cell.cx * factor,
                    cell.cy * factor,
                    factor,
                    false,
                );
                assert_eq!(normal.width, cell.cx * factor);
                assert_eq!(normal.height, cell.cy * factor);
                if ch != ' ' {
                    assert!(
                        (0..normal.height).any(|y| {
                            (0..normal.width).any(|x| normal.get(x, y))
                        }),
                        "{ch:?} at {height} factor {factor} produced no ink"
                    );
                }
                // Render into a padded cell: if the measured cell clipped any
                // natural ink at 1x/2x/3x/4x, pixels would appear outside.
                let padded = renderer.glyph_bitmap(
                    ch,
                    height * factor,
                    700,
                    cell.cx * factor + 8,
                    cell.cy * factor + 8,
                    factor,
                    false,
                );
                let clipped = (0..padded.height).any(|y| {
                    (0..padded.width).any(|x| {
                        padded.get(x, y)
                            && (x >= cell.cx * factor || y >= cell.cy * factor)
                    })
                });
                assert!(
                    !clipped,
                    "{ch:?} at {height} factor {factor} has ink outside its measured {}x{} cell",
                    cell.cx, cell.cy
                );
            }
        }
    }

    let i_cell = renderer.cell_metrics('i', 26, 700, GlyphWidthClass::Half);
    let w_cell = renderer.cell_metrics('W', 26, 700, GlyphWidthClass::Half);
    let space_cell = renderer.cell_metrics(' ', 26, 700, GlyphWidthClass::Half);
    if i_cell.cx < w_cell.cx {
        assert!(
            space_cell.cx < w_cell.cx,
            "proportional space must not inherit a full letter cell"
        );
    }

    // The measured cells drive layout/draw rectangles and name centring.
    let text = "in all of a sudden, Young";
    let items = parse_display_string(text);
    let style = TextLayoutStyle::horizontal(26, 700, 0, 18);
    let layout = layout_at(&items, &mut renderer, &style, 0, 0);
    let expected_width: i32 = layout.glyphs.iter().map(|glyph| glyph.cell_w).sum();
    let rect = layout.draw_rect.unwrap();
    assert_eq!(rect.width(), expected_width);
    assert_eq!(center_x(128, rect.width()), 128 - expected_width.div_euclid(2));
}
