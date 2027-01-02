#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::binary::Diagnostic;
use kaguya_native::render::{
    FrameBuffer, RenderHooks, compose_scene_with_hooks, compute_menu_hit_regions,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::ui::{MESSAGE_WINDOW, Rect};
use serde_json::json;

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn write_minimal_game(root: &Path) {
    let script = build_script(
        &[set_inst(7, 1), instruction(0x04, b"")],
        3,
        Some(vec![]),
        &[],
        b"",
    );
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (320, 240);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![("scr.arc".into(), "DVD-ROM".into())];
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
    write_game_dir(
        root,
        &params,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
}

fn runtime_for(dir: &Path) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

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

fn count_color_in_rect(
    frame: &FrameBuffer,
    rect: Rect,
    color: [u8; 4],
    inset: i32,
) -> usize {
    let mut count = 0;
    for y in (rect.y + inset)..(rect.bottom() - inset) {
        for x in (rect.x + inset)..(rect.right() - inset) {
            if x < 0 || y < 0 || x >= frame.width || y >= frame.height {
                continue;
            }
            if pixel_at(frame, x, y) == color {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn choice_rows_are_stacked_962x68_strips_with_per_row_hit_regions() {
    let options: Vec<String> = vec![
        "First line\nSecond line".into(),
        "Choice two".into(),
        "Choice three".into(),
    ];
    let hits = compute_menu_hit_regions(1280, 720, &options);
    assert_eq!(hits.len(), 3);
    for (index, hit) in hits.iter().enumerate() {
        assert_eq!(hit.index, index as i32);
        assert_eq!(hit.rect.x, (1280 - 962) / 2);
        assert_eq!(hit.rect.width, 962);
        assert_eq!(hit.rect.height, 68);
        assert!(hit.rect.bottom() <= MESSAGE_WINDOW.y);
        if index > 0 {
            assert!(hits[index - 1].rect.bottom() <= hit.rect.y);
        }
    }
    assert_ne!(hits[0].rect.y, hits[1].rect.y);
    assert_ne!(hits[1].rect.y, hits[2].rect.y);
}

#[test]
fn choice_text_and_v58_shadow_draw_inside_their_rows_without_overlap() {
    let tmp = TempDir::new("r16_choices");
    let dir = tmp.path.join("game");
    write_minimal_game(&dir);
    let runtime = runtime_for(&dir);
    let game = runtime.vm.game.clone();
    let theme = runtime.ui_theme.clone();
    assert_eq!(theme.choice_text2_color, Some([0, 0, 0]));
    assert_eq!(theme.selected_choice2_color, Some([247, 130, 88]));

    let mut ui_assets = BTreeMap::new();
    ui_assets.insert(
        "choice_strip".to_string(),
        Image {
            format: "AP".into(),
            width: 2,
            height: 1,
            rgba: vec![20, 30, 60, 255, 20, 30, 60, 255],
            offset_x: 0,
            offset_y: 0,
            positioned: false,
            bits_per_pixel: Some(32),
            header_bits_per_pixel: None,
            diagnostics: Vec::new(),
        },
    );
    let options = vec!["Alpha\nBeta".to_string(), "No".to_string()];
    let hits = compute_menu_hit_regions(320, 240, &options);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].rect.height, 23);
    assert_eq!(hits[1].rect.height, 23);
    assert!(hits[0].rect.bottom() <= hits[1].rect.y);
    assert_eq!(hits[1].rect.y - hits[0].rect.bottom(), 1);
    let menu_state = json!({
        "options": options,
        "selected_index": 0,
        // Row 0 has been chosen before: only that uses the read colour.
        "highlighted": [true, false],
    });
    let layers = BTreeMap::new();
    let layout = BTreeMap::new();
    let (frame, diags) = compose_scene_with_hooks(
        &game,
        &layers,
        320,
        240,
        None,
        Some(&menu_state),
        true,
        Some(&theme),
        &layout,
        &ui_assets,
        0,
        None,
        None,
        RenderHooks::default(),
    )
    .unwrap();
    assert!(diag_codes(&diags).contains(&"render.choice_slot_geometry_note"));
    assert!(diag_codes(&diags).contains(&"render.choice_extra_colors_unused"));
    assert!(diag_codes(&diags).contains(&"render.text_effect_mode23_approximated"));

    let row0 = hits[0].rect;
    let row1 = hits[1].rect;
    // Selected row 0: pink main text and black decoration-color shadow at (1,2).
    assert!(count_color_in_rect(&frame, row0, [247, 101, 197, 255], 2) > 0);
    assert!(count_color_in_rect(&frame, row0, [0, 0, 0, 255], 2) > 0);
    // Normal row 1: white main text and black decoration-color shadow.
    assert!(count_color_in_rect(&frame, row1, [255, 255, 255, 255], 2) > 0);
    assert!(count_color_in_rect(&frame, row1, [0, 0, 0, 255], 2) > 0);
    // Extra v5.8 paired choice-2 colors are not used for choice rendering.
    assert_eq!(count_color_in_rect(&frame, row0, [247, 130, 88, 255], 0), 0);
    // No text/shadow pixels bleed into the 1px inter-row gap or the opposite row.
    for x in 0..frame.width {
        let gap_pixel = pixel_at(&frame, x, row0.bottom());
        assert_ne!(gap_pixel, [255, 255, 255, 255]);
        // Black is the empty screen itself, so shadow bleed cannot be told apart.
        assert_ne!(gap_pixel, [247, 101, 197, 255]);
        assert_ne!(gap_pixel, [247, 130, 88, 255]);
    }
    assert_eq!(count_color_in_rect(&frame, row0, [255, 255, 255, 255], 0), 0);
}
