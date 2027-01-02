#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::binary::Diagnostic;
use kaguya_native::render::{
    FrameBuffer, RenderHooks, compose_scene_with_hooks, compute_menu_hit_regions,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use kaguya_native::ui::{MESSAGE_WINDOW, scaled_rect};
use serde_json::json;

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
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

fn solid_ap2(ox: i32, oy: i32, width: i32, height: i32, color: [u8; 4]) -> Vec<u8> {
    let rows: Vec<Vec<[u8; 4]>> = (0..height)
        .map(|_| vec![color; width as usize])
        .collect();
    build_ap2(ox, oy, width as u32, height as u32, &rows, 24, b"")
}

fn solid_bmp(width: i32, height: i32, color: [u8; 4]) -> Vec<u8> {
    let rows: Vec<Vec<[u8; 4]>> = (0..height)
        .map(|_| vec![color; width as usize])
        .collect();
    build_bmp(width, height, &rows, 24, false, None, 0, b"")
}

fn write_ui_game(root: &Path, with_vrm: bool) -> PathBuf {
    let script = build_script(
        &[
            instruction(0x06, &[0, 0, 0, 0, 0xFF, 0xFF, 0xFF, 0xFF, 0]),
            instruction(0x07, &text_payload(0, 1)),
            set_inst(7, 1),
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
    ];
    let mut assets = vec![
        AssetSpec::new("scr", "main.scr", &script),
        AssetSpec::new("base", "bg.bmp", &solid_bmp(320, 240, [255, 255, 0, 255])),
    ];
    if with_vrm {
        params.archives.push(("vrm.arc".into(), "DVD-ROM".into()));
        assets.push(AssetSpec::new(
            "vrm",
            "メッセ枠.alp",
            &solid_ap2(0, 475, 1280, 245, [12, 34, 56, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "メッセ枠2.alp",
            &solid_ap2(0, 475, 1280, 245, [200, 80, 120, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "選択肢.alp",
            &solid_ap2(0, 0, 962, 68, [30, 30, 30, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "メニュー枠.alp",
            &solid_ap2(446, 0, 834, 59, [40, 44, 52, 240]),
        ));
    }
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

fn count_white_text_pixels(frame: &FrameBuffer, rect: kaguya_native::ui::Rect) -> usize {
    let mut count = 0;
    for y in rect.y..rect.bottom() {
        for x in rect.x..rect.right() {
            if x < 0 || y < 0 || x >= frame.width || y >= frame.height {
                continue;
            }
            if pixel_at(frame, x, y) == [255, 255, 255, 255] {
                count += 1;
            }
        }
    }
    count
}

#[test]
fn message_frame_assets_loaded_and_drawn_behind_text_with_alternate_style() {
    let tmp = TempDir::new("r15_ui");
    let dir = tmp.path.join("game");
    write_ui_game(&dir, true);
    let mut runtime = runtime_for(&dir);
    assert!(runtime.ui_assets.contains_key("message_frame"));
    assert!(runtime.ui_assets.contains_key("message_frame_alt"));
    assert!(runtime.ui_assets.contains_key("choice_strip"));
    assert!(runtime.ui_assets.contains_key("menu_bar"));
    assert!(diag_codes(runtime.diagnostics()).contains(&"runtime.ui_assets_loaded"));
    assert!(
        runtime
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("メッセ枠.vrm"))
    );

    assert_eq!(runtime.run(2, None).unwrap().reason, "step_budget");
    assert!(runtime.vm.current_text.is_some());
    let (frame, diags) = runtime.render_frame(true, None).unwrap();
    let message_rect = scaled_rect(MESSAGE_WINDOW, 320, 240);
    let bg = pixel_at(
        &frame,
        message_rect.x + message_rect.width - 4,
        message_rect.y + message_rect.height - 4,
    );
    // Normal frame [12,34,56,255] with transparency 65 -> stored 166
    // subtracted from source alpha -> effective alpha 89 over base yellow.
    assert_eq!(
        bg,
        [170, 177, 19, 255],
        "normal message frame is translucent over the scene, not opaque/white fill"
    );
    assert!(
        count_white_text_pixels(&frame, message_rect) > 0,
        "text is still drawn over the frame"
    );
    assert!(!diag_codes(&diags).contains(&"render.transparency_scale_unknown"));
    // Top system-menu bar asset is loaded but must not paint over dialogue.
    assert_eq!(pixel_at(&frame, 200, 5), [255, 255, 0, 255]);

    // window_style != 0 selects resolved alternate art with a diagnostic.
    runtime.vm.set_variable(ScriptVariable::WindowStyle, 1).unwrap();
    let (alt_frame, alt_diags) = runtime.render_frame(true, None).unwrap();
    let alt_bg = pixel_at(
        &alt_frame,
        message_rect.x + message_rect.width - 4,
        message_rect.y + message_rect.height - 4,
    );
    // Alternate frame [200,80,120,255] with transparency 40 -> stored 102
    // subtracted from source alpha -> effective alpha 153 over base yellow.
    assert_eq!(alt_bg, [222, 150, 72, 255]);
    assert!(!diag_codes(&alt_diags).contains(&"render.window_style_variant_unknown"));
    assert!(!diag_codes(&alt_diags).contains(&"render.transparency_scale_unknown"));
    assert!(count_white_text_pixels(&alt_frame, message_rect) > 0);
    assert_eq!(pixel_at(&alt_frame, 200, 5), [255, 255, 0, 255]);

    // Interactive app path uses the same loaded runtime UI assets.
    let runtime = runtime_for(&dir);
    let synthetic = SyntheticSDL3::new((320, 240));
    let sdl = Sdl::new(synthetic);
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((320, 240)),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    assert!(app.waiting_text);
    let frame = app.present_frame().unwrap();
    // The clean-room command strip now covers the bottom-right strip area;
    // sample the message frame near its top-right corner instead.
    let bg = pixel_at(
        &frame,
        message_rect.x + message_rect.width - 4,
        message_rect.y + 4,
    );
    assert_eq!(bg, [170, 177, 19, 255]);
    assert_eq!(pixel_at(&frame, 200, 5), [255, 255, 0, 255]);
    app.close();
}

#[test]
fn choice_strip_uses_choice_transparency_and_does_not_overwrite_scene() {
    let tmp = TempDir::new("r15_choice");
    let dir = tmp.path.join("game");
    write_ui_game(&dir, true);
    let mut runtime = runtime_for(&dir);
    assert_eq!(runtime.run(2, None).unwrap().reason, "step_budget");
    let game = runtime.vm.game.clone();
    let layers = runtime.vm.layer_state.clone();
    let options = vec!["Yes".to_string(), "No".to_string()];
    let hits = compute_menu_hit_regions(320, 240, &options);
    assert_eq!(hits.len(), 2);
    let menu_state = json!({
        "options": options,
        "selected_index": 0,
    });
    let layout = BTreeMap::new();
    let ui_assets = runtime.ui_assets.clone();
    let theme = runtime.ui_theme.clone();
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
    // Choice strip [30,30,30,255] with transparency 60 -> stored 153
    // subtracted from source alpha -> effective alpha 102 over yellow base.
    let strip_probe = pixel_at(&frame, 276, 156);
    assert_eq!(strip_probe, [165, 165, 12, 255]);
    // Scene outside the strip (and top system-menu area) remains visible.
    assert_eq!(pixel_at(&frame, 200, 5), [255, 255, 0, 255]);
    assert_eq!(pixel_at(&frame, 10, 100), [255, 255, 0, 255]);
    assert!(!diag_codes(&diags).contains(&"render.transparency_scale_unknown"));
}

#[test]
fn message_frame_falls_back_to_fill_without_vrm_assets() {
    let tmp = TempDir::new("r15_fallback");
    let dir = tmp.path.join("game");
    write_ui_game(&dir, false);
    let mut runtime = runtime_for(&dir);
    assert!(!runtime.ui_assets.contains_key("message_frame"));
    assert!(diag_codes(runtime.diagnostics()).contains(&"runtime.ui_assets_unavailable"));
    assert_eq!(runtime.run(2, None).unwrap().reason, "step_budget");
    let (frame, _) = runtime.render_frame(true, None).unwrap();
    let message_rect = scaled_rect(MESSAGE_WINDOW, 320, 240);
    let bg = pixel_at(
        &frame,
        message_rect.x + message_rect.width - 4,
        message_rect.y + message_rect.height - 4,
    );
    // Fallback fill blends white background with transparency 65 -> effective
    // alpha 89 over the yellow base scene; text remains on top.
    assert_eq!(bg, [255, 255, 89, 255]);
    assert!(count_white_text_pixels(&frame, message_rect) > 0);
}
