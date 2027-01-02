#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::ui::{MESSAGE_WINDOW, scaled_rect};

fn instruction_set(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn frame_with_top_fade(top_transparent: usize, width: i32, height: i32) -> Vec<u8> {
    let mut rows: Vec<Vec<[u8; 4]>> = Vec::with_capacity(height as usize);
    for y in 0..height as usize {
        let pixel = if y < top_transparent {
            [0, 0, 0, 0]
        } else {
            [10, 20, 30, 255]
        };
        rows.push(vec![pixel; width as usize]);
    }
    build_ap2(0, 475, width as u32, height as u32, &rows, 24, b"")
}

fn solid_bmp(width: i32, height: i32, color: [u8; 4]) -> Vec<u8> {
    let rows: Vec<Vec<[u8; 4]>> = (0..height)
        .map(|_| vec![color; width as usize])
        .collect();
    build_bmp(width, height, &rows, 24, false, None, 0, b"")
}

fn write_game(root: &Path) -> PathBuf {
    let script = build_script(
        &[
            instruction(0x06, &[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0]),
            instruction(0x07, &text_payload(0, 1)),
            instruction_set(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (320, 240);
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("bg.base".into()),
    ];
    params.layer_group_table = vec![vec![1]];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("base.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &script),
        AssetSpec::new("base", "bg.bmp", &solid_bmp(320, 240, [255, 255, 0, 255])),
        AssetSpec::new(
            "vrm",
            "メッセ枠.alp",
            &frame_with_top_fade(120, 1280, 245),
        ),
        AssetSpec::new(
            "vrm",
            "メッセ枠2.alp",
            &frame_with_top_fade(160, 1280, 245),
        ),
    ];
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Hello")];
    message.commands = vec![(0, vec![0])];
    write_game_dir(root, &params, &message, &assets);
    root.to_path_buf()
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

fn pixel_at(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = (y as usize * frame.width as usize + x as usize) * 4;
    [
        frame.rgba[o],
        frame.rgba[o + 1],
        frame.rgba[o + 2],
        frame.rgba[o + 3],
    ]
}

fn white_pixel_bounds(frame: &FrameBuffer, rect: kaguya_native::ui::Rect) -> Option<(i32, i32, i32, i32, usize)> {
    let mut min_x = i32::MAX;
    let mut max_x = i32::MIN;
    let mut min_y = i32::MAX;
    let mut max_y = i32::MIN;
    let mut count = 0usize;
    for y in 0..frame.height {
        for x in 0..frame.width {
            if pixel_at(frame, x, y) != [255, 255, 255, 255] {
                continue;
            }
            if x < rect.x || x >= rect.right() || y < rect.y || y >= rect.bottom() {
                continue;
            }
            min_x = min_x.min(x);
            max_x = max_x.max(x);
            min_y = min_y.min(y);
            max_y = max_y.max(y);
            count += 1;
        }
    }
    if count == 0 {
        None
    } else {
        Some((min_x, max_x, min_y, max_y, count))
    }
}

#[test]
fn default_text_inset_follows_frame_alpha_profile_and_override_is_preserved() {
    let tmp = TempDir::new("r19_inset");
    let dir = write_game(&tmp.path.join("game"));
    let mut runtime = runtime_for(&dir);
    assert!(runtime.ui_assets.contains_key("message_frame"));
    assert!(runtime.ui_assets.contains_key("message_frame_alt"));
    assert_eq!(runtime.run(2, None).unwrap().reason, "step_budget");
    assert!(runtime.vm.current_text.is_some());
    let message_rect = scaled_rect(MESSAGE_WINDOW, 320, 240);
    assert_eq!(message_rect, kaguya_native::ui::Rect::new(0, 158, 320, 82));

    // Normal frame: 120 transparent rows -> inset round(120*82/245) = 40.
    let (frame, diags) = runtime.render_frame(true, None).unwrap();
    let normal_body_start = message_rect.y + 40;
    let (_, _, min_y, _, count) =
        white_pixel_bounds(&frame, message_rect).expect("white text pixels");
    assert!(count > 0);
    assert!(
        min_y >= normal_body_start,
        "text starts at y={min_y}, above opaque body y={normal_body_start}"
    );
    assert!(diags.iter().any(|d| d.code == "render.message_frame_alpha_inset"));
    // Transparent top rows leave the scene visible; lower body blends over it.
    assert_eq!(pixel_at(&frame, 316, message_rect.y + 2), [255, 255, 0, 255]);
    let body_pixel = pixel_at(&frame, 316, normal_body_start + 2);
    assert_ne!(body_pixel, [255, 255, 0, 255]);
    assert_ne!(body_pixel[3], 0);

    // Alternate frame: 160 transparent rows -> inset round(160*82/245) = 54.
    runtime.vm.set_variable(ScriptVariable::WindowStyle, 1).unwrap();
    let (alt_frame, alt_diags) = runtime.render_frame(true, None).unwrap();
    let alt_body_start = message_rect.y + 54;
    let (_, _, alt_min_y, _, alt_count) =
        white_pixel_bounds(&alt_frame, message_rect).expect("alt white text pixels");
    assert!(alt_count > 0);
    assert!(
        alt_min_y >= alt_body_start,
        "alt text starts at y={alt_min_y}, above opaque body y={alt_body_start}"
    );
    assert!(alt_diags
        .iter()
        .any(|d| d.code == "render.message_frame_alpha_inset"));
    assert_eq!(
        pixel_at(&alt_frame, 316, message_rect.y + 44),
        [255, 255, 0, 255]
    );
    assert_ne!(
        pixel_at(&alt_frame, 316, alt_body_start + 2),
        [255, 255, 0, 255]
    );

    // Explicit nonzero free_text_y override bypasses the derived default inset.
    runtime.vm.set_variable(ScriptVariable::WindowStyle, 0).unwrap();
    runtime.vm.set_variable(ScriptVariable::FreeTextY, 5).unwrap();
    let (override_frame, _) = runtime.render_frame(true, None).unwrap();
    let (_, _, override_min_y, override_max_y, override_count) =
        white_pixel_bounds(&override_frame, kaguya_native::ui::Rect::new(0, 0, 320, 240))
            .expect("override text pixels");
    assert!(override_count > 0);
    assert!(
        override_min_y >= 5 && override_max_y <= 20,
        "bounds y={override_min_y}..{override_max_y} count={override_count}"
    );
    assert!(override_max_y < normal_body_start);
}
