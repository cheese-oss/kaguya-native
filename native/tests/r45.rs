#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::path::Path;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::app::{
    InteractiveApp, PlayOptions, SystemPage, generic_confirm_overlay_layout,
};
use kaguya_native::fonts::TextRenderer;
use kaguya_native::persistence::GameConfig;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_DOWN, SDLK_ESCAPE, SDLK_LEFT, SDLK_RETURN,
    SDLK_RIGHT, SDLK_UP, Sdl, SyntheticSDL3,
};
use kaguya_native::selection::{
    SelectionPack, SelectionScreen, SelectionValues, classify_confirm_button_state,
    discover_confirm_overlay_assets, discover_opacity_popup_assets, resolve_command_strip_assets_for_game,
};
use kaguya_native::ui::{
    Rect, TRANSPARENCY_POPUP, TRANSPARENCY_POPUP_SLIDER_LOCAL, scaled_rect,
    transparency_popup_cursor_anchor_local_x, transparency_popup_cursor_local_rect,
};
use kaguya_native::ui_labels::*;
use kaguya_native::ui_pack::UiPack;

const BASE: [u8; 4] = [20, 30, 40, 255];
const UNDERLAY: [u8; 4] = [40, 50, 60, 255];

fn rows_solid(w: u32, h: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; w as usize]; h as usize]
}

fn ap2(rect: Rect, color: [u8; 4]) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &rows_solid(rect.width as u32, rect.height as u32, color),
        24,
        b"",
    )
}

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

fn set_px(img: &mut Image, x: i32, y: i32, color: [u8; 4]) {
    if x < 0 || y < 0 || x >= img.width as i32 || y >= img.height as i32 {
        return;
    }
    let o = ((y * img.width as i32 + x) * 4) as usize;
    img.rgba[o..o + 4].copy_from_slice(&color);
}

fn fill_rect(img: &mut Image, r: Rect, color: [u8; 4]) {
    for y in r.y..r.y + r.height {
        for x in r.x..r.x + r.width {
            set_px(img, x, y, color);
        }
    }
}

fn image_rows(img: &Image) -> Rows {
    (0..img.height)
        .map(|y| {
            (0..img.width)
                .map(|x| {
                    let o = ((y * img.width + x) * 4) as usize;
                    [
                        img.rgba[o],
                        img.rgba[o + 1],
                        img.rgba[o + 2],
                        img.rgba[o + 3],
                    ]
                })
                .collect()
        })
        .collect()
}

fn image_ap2(ox: i32, oy: i32, img: &Image) -> Vec<u8> {
    build_ap2(
        ox,
        oy,
        img.width as u32,
        img.height as u32,
        &image_rows(img),
        24,
        b"",
    )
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

fn frame_pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = ((y * frame.width + x) * 4) as usize;
    [
        frame.rgba[o],
        frame.rgba[o + 1],
        frame.rgba[o + 2],
        frame.rgba[o + 3],
    ]
}

fn synth_popup() -> Image {
    let mut img = empty_image(282, 68, 778, 652);
    fill_rect(&mut img, Rect::new(29, 0, 253, 68), [228, 239, 251, 246]);
    fill_rect(&mut img, Rect::new(29, 0, 253, 2), [255, 255, 255, 243]);
    fill_rect(&mut img, Rect::new(29, 2, 253, 2), [103, 164, 233, 255]);
    fill_rect(&mut img, Rect::new(29, 64, 176, 4), [103, 164, 233, 255]);
    for y in 15..=22 {
        for x in 67..=229 {
            let c = if y == 15 || y == 22 {
                [157, 247, 255, 255]
            } else {
                [40 + (x - 67) as u8, 140, 220, 255]
            };
            set_px(&mut img, x, y, c);
        }
    }
    for x in 0..=70 {
        set_px(&mut img, x, 38, [189, 227, 242, 10]);
    }
    // Baked sentinel glyph blocks inside the current baked boxes.
    fill_rect(&mut img, Rect::new(106, 39, 85, 17), [200, 20, 60, 255]);
    fill_rect(&mut img, Rect::new(46, 12, 16, 14), [20, 60, 220, 255]);
    fill_rect(&mut img, Rect::new(236, 12, 33, 14), [30, 90, 180, 255]);
    img
}

fn synth_cursor(on: bool) -> Image {
    let mut img = empty_image(12, 19, 275, 117);
    let core = if on {
        [255, 255, 255, 255]
    } else {
        [136, 130, 127, 255]
    };
    let interior = if on {
        [82, 211, 136, 255]
    } else {
        [98, 99, 49, 255]
    };
    fill_rect(&mut img, Rect::new(1, 1, 10, 17), core);
    fill_rect(&mut img, Rect::new(3, 4, 6, 11), interior);
    img
}

fn synth_command_state(role: &str, state: &str) -> Image {
    let g = command_strip_expected_geometry(role, state).unwrap();
    let mut img = empty_image(g.width, g.height, g.origin_x, g.origin_y);
    let color = match (role, state) {
        (_, "range") => [255, 255, 255, 255],
        ("hide", "on") => [213, 214, 216, 255],
        ("hide", "off") => [118, 120, 122, 255],
        ("hide", "target") => [152, 223, 255, 255],
        ("hide", "click") => [255, 255, 255, 255],
        (_, "on") => [228, 231, 232, 255],
        (_, "off") => [120, 122, 123, 255],
        (_, "target") => [152, 223, 255, 255],
        (_, "click") => [250, 250, 250, 255],
        (_, "play" | "on2" | "click2") => [200, 235, 255, 255],
        (_, "play_off") => [112, 107, 106, 255],
        _ => [180, 180, 180, 255],
    };
    fill_rect(&mut img, Rect::new(0, 0, g.width, g.height), color);
    img
}

fn synth_confirm_button(role: &str, state: &str) -> Image {
    let g = confirm_button_expected_geometry(role, state).unwrap();
    let mut img = empty_image(153, 48, g.origin_x, 360);
    let base = if role == "yes" {
        [255, 126, 196, 255]
    } else {
        [94, 163, 240, 255]
    };
    let rim = if role == "yes" {
        [251, 82, 174, 255]
    } else {
        [62, 130, 232, 255]
    };
    let (fill, border) = match state {
        "cursor" => ([255, 255, 255, 255], base),
        "click" => (base, rim),
        _ => (base, [255, 255, 255, 255]),
    };
    for y in 0..48 {
        for x in 0..153 {
            let is_border = x < 3 || x >= 150 || y < 3 || y >= 45;
            set_px(&mut img, x, y, if is_border { border } else { fill });
        }
    }
    // Baked text block in the center.
    fill_rect(&mut img, Rect::new(60, 18, 33, 12), [255, 255, 255, 255]);
    img
}

fn synth_prompt(role: &str) -> Image {
    let g = confirm_prompt_expected_geometry(role).unwrap();
    let mut img = empty_image(g.width, g.height, g.origin_x, g.origin_y);
    fill_rect(&mut img, Rect::new(2, 4, g.width - 4, g.height - 8), [250, 250, 250, 255]);
    img
}

// Local wrapper avoids needing private fields of common::AssetSpec across helper boundaries.
struct LocalAsset {
    archive: String,
    name: String,
    payload: Vec<u8>,
}

impl LocalAsset {
    fn new(archive: &str, name: &str, payload: Vec<u8>) -> Self {
        Self {
            archive: archive.into(),
            name: name.into(),
            payload,
        }
    }
}

fn write_assets(dir: &Path, version: (u8, u8), assets: &[LocalAsset]) {
    let mut all = vec![AssetSpec::new(
        "scr",
        "main.scr",
        &build_script(&[instruction(0x04, b"")], 3, Some(vec![]), &[], b""),
    )];
    all.push(AssetSpec::new(
        "vrm",
        "syn_base.bmp",
        &build_bmp(1280, 720, &rows_solid(1280, 720, BASE), 24, false, None, 0, b""),
    ));
    all.push(AssetSpec::new(
        "vrm",
        "syn_underlay.ap2",
        &ap2(Rect::new(0, 690, 1280, 30), UNDERLAY),
    ));
    for asset in assets {
        all.push(AssetSpec::new(
            &asset.archive,
            &asset.name,
            &asset.payload,
        ));
    }
    let mut params = ParamsSpec::new(version);
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(dir, &params, &MessageBuilder::default(), &all);
}

fn standard_command_assets() -> Vec<LocalAsset> {
    let mut out = Vec::new();
    for role in [
        "quick_load",
        "quick_save",
        "load",
        "save",
        "auto",
        "skip",
        "voice",
        "opacity",
        "likability",
        "title",
        "stop",
        "hide",
    ] {
        for state in command_strip_role_states(role).unwrap() {
            let img = synth_command_state(role, state);
            out.push(LocalAsset::new(
                "vrm",
                &format!("btn_{role}_{state}.ap2"),
                image_ap2(img.offset_x, img.offset_y, &img),
            ));
        }
    }
    out
}

fn standard_confirm_assets() -> Vec<LocalAsset> {
    let mut out = Vec::new();
    for role in ["quick_save", "quick_load", "title", "reset", "exit"] {
        let img = synth_prompt(role);
        let g = confirm_prompt_expected_geometry(role).unwrap();
        out.push(LocalAsset::new(
            "vrm",
            &format!("cf_prompt_{role}.ap2"),
            image_ap2(g.origin_x, g.origin_y, &img),
        ));
    }
    for role in ["yes", "no"] {
        for state in ["normal", "cursor", "click"] {
            let img = synth_confirm_button(role, state);
            let g = confirm_button_expected_geometry(role, state).unwrap();
            out.push(LocalAsset::new(
                "vrm",
                &format!("cf_{role}_{state}.ap2"),
                image_ap2(g.origin_x, 360, &img),
            ));
        }
    }
    out.push(LocalAsset::new(
        "vrm",
        "cf_small_frame.ap2",
        ap2(Rect::new(399, 298, 491, 122), [40, 44, 60, 255]),
    ));
    out
}

fn load_game(dir: &Path) -> kaguya_native::game::Game {
    kaguya_native::game::Game::load_with_options(dir, None, Some("D")).unwrap()
}

fn app_for(
    dir: &Path,
    save_dir: &Path,
    pack: Option<UiPack>,
    config_enabled: bool,
    font: bool,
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
            font,
            window_size: Some((1280, 720)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled,
            ui_pack: pack,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.command_strip_active = true;
    app.waiting_text = true;
    app
}

fn popup_cursor_center(design_value: i32) -> (f32, f32) {
    let rect = transparency_popup_cursor_local_rect(design_value);
    let anchor = transparency_popup_cursor_anchor_local_x(design_value);
    (
        (TRANSPARENCY_POPUP.x + anchor) as f32,
        (TRANSPARENCY_POPUP.y + rect.y + rect.height / 2) as f32,
    )
}

#[test]
fn opacity_popup_geometry_label_quality_cursor_and_fallback() {
    // Proposed safe/clean boxes contain baked ink and stay off the track/border.
    let boxes = UiLabelBoxes::default();
    assert_eq!(
        opacity_popup_safe_box("title", &boxes),
        Some(Rect::new(104, 37, 92, 22))
    );
    assert_eq!(
        opacity_popup_role_clean_box("min"),
        Some(Rect::new(38, 9, 27, 21))
    );
    assert_eq!(
        opacity_popup_safe_box("max", &boxes),
        Some(Rect::new(232, 9, 40, 21))
    );
    let overlay = ResolvedUiLabelOverlay::default();
    assert_eq!(
        resolve_opacity_popup_label_style(&overlay, "title", None).fill,
        [8, 73, 150, 255]
    );
    assert_eq!(
        resolve_opacity_popup_label_style(&overlay, "min", None).fill,
        [51, 89, 213, 255]
    );
    assert_eq!(
        resolve_opacity_popup_label_style(&overlay, "max", None).fill,
        [30, 59, 152, 255]
    );

    let popup = synth_popup();
    let cleaned = clean_opacity_popup_asset_image(&popup, &OPACITY_POPUP_OVERLAY_ROLES, &boxes).unwrap();
    for role in OPACITY_POPUP_OVERLAY_ROLES {
        let b = opacity_popup_role_clean_box(role).unwrap();
        for y in b.y..b.y + b.height {
            for x in b.x..b.x + b.width {
                assert_eq!(px(&cleaned, x, y), [228, 239, 251, 246], "{role} ({x},{y})");
            }
        }
    }
    for y in 15..=22 {
        for x in 67..=229 {
            assert_eq!(px(&cleaned, x, y), px(&popup, x, y));
        }
    }
    assert_eq!(px(&cleaned, 0, 38), [189, 227, 242, 10]);
    assert_eq!(px(&cleaned, 281, 20), px(&popup, 281, 20));

    // Draw labels with fallback and (if installed) TTF; full "100%" stays inside safe box.
    for use_font in [false, true] {
        let mut renderer = if use_font {
            Some(TextRenderer::load(&fixture_font("LiberationSans-Regular.ttf"), 24, None).unwrap())
        } else {
            None
        };
        let mut frame = FrameBuffer::new(1280, 720).unwrap();
        let max_safe = {
            let local = opacity_popup_safe_box("max", &overlay.boxes).unwrap();
            Rect::new(778 + local.x, 652 + local.y, local.width, local.height)
        };
        let result = draw_opacity_popup_label(
            &mut frame,
            &overlay,
            "max",
            "100%",
            778,
            652,
            None,
            renderer.as_mut(),
        )
        .unwrap();
        assert!(result.lines == vec!["100%".to_string()]);
        let mut count = 0usize;
        let mut lead = 0usize;
        for y in max_safe.y..max_safe.y + max_safe.height {
            for x in max_safe.x..max_safe.x + max_safe.width {
                if frame_pixel(&frame, x, y)[3] != 0 {
                    count += 1;
                    if x < max_safe.x + max_safe.width / 3 {
                        lead += 1;
                    }
                }
            }
        }
        assert!(count > 8, "label ink missing (font={use_font})");
        assert!(lead > 0, "leading glyph clipped (font={use_font})");
        for y in 0..720 {
            for x in 0..1280 {
                if x >= max_safe.x
                    && x < max_safe.x + max_safe.width
                    && y >= max_safe.y
                    && y < max_safe.y + max_safe.height
                {
                    continue;
                }
                assert_eq!(frame_pixel(&frame, x, y)[3], 0, "ink escaped safe box");
            }
        }
    }

    // Cursor discovery prefers palette-classified on state even with off first.
    let tmp = TempDir::new("r45_popup_cursor");
    let dir = tmp.path.join("game");
    let popup_img = synth_popup();
    let assets = vec![
        LocalAsset::new(
            "vrm",
            "a_cursor_off.ap2",
            image_ap2(275, 117, &synth_cursor(false)),
        ),
        LocalAsset::new(
            "vrm",
            "b_cursor_on.ap2",
            image_ap2(275, 117, &synth_cursor(true)),
        ),
        LocalAsset::new(
            "vrm",
            "c_popup.ap2",
            image_ap2(778, 652, &popup_img),
        ),
    ];
    write_assets(&dir, (5, 8), &assets);
    let game = load_game(&dir);
    let discovered = discover_opacity_popup_assets(&game);
    assert_eq!(discovered.cursor_on.as_ref().unwrap().label(), "b_cursor_on.ap2");
    assert_eq!(discovered.cursor_off.as_ref().unwrap().label(), "a_cursor_off.ap2");

    // Overlay off still draws original popup art and on-state green/white cursor.
    let mut app = app_for(&dir, &tmp.path.join("saves"), None, false, false);
    app.command_strip_activate(7);
    app.present_frame().unwrap();
    let frame = app.render_frame().unwrap().0;
    // Art with alpha 246 over the opaque black screen.
    assert_eq!(frame_pixel(&frame, 778 + 60, 652 + 40), [219, 230, 242, 255]);
    assert_eq!(frame_pixel(&frame, 778 + 100, 652 + 18), [40 + 33, 140, 220, 255]);
    // Cursor green interior (popup-local cursor offset computed from raw value).
    let cursor = transparency_popup_cursor_local_rect(app.transparency_popup_value);
    assert_eq!(
        frame_pixel(&frame, 778 + cursor.x + 4, 652 + cursor.y + 5),
        [82, 211, 136, 255]
    );
    assert!(app.transparency_popup_active);
    app.close();

    // Missing popup/cursor fallback remains readable, interactive and draws cursor.
    let missing_dir = tmp.path.join("missing");
    write_assets(&missing_dir, (5, 8), &[]);
    let mut missing = app_for(&missing_dir, &tmp.path.join("saves2"), None, false, false);
    missing.command_strip_activate(7);
    missing.present_frame().unwrap();
    let frame = missing.render_frame().unwrap().0;
    let rect = scaled_rect(TRANSPARENCY_POPUP, 1280, 720);
    let mut non_bg = 0usize;
    let mut green = 0usize;
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            let c = frame_pixel(&frame, x, y);
            if c != [16, 20, 28, 238] {
                non_bg += 1;
            }
            if c == [82, 211, 136, 255] {
                green += 1;
            }
        }
    }
    assert!(non_bg > 100, "fallback popup appears blank");
    assert!(green > 2, "fallback cursor/slider missing");
    assert!(missing.runtime.diagnostics().iter().any(|d| {
        d.code == "app.opacity_popup_overlay_fallback_label"
            || d.code == "app.opacity_popup_overlay_fallback_label"
    }));
    assert!(missing.transparency_popup_active);
    // Fallback remains interactive by dragging across the slider rect.
    let track_y = (TRANSPARENCY_POPUP.y + TRANSPARENCY_POPUP_SLIDER_LOCAL.y + 10) as f32;
    let start_x = (TRANSPARENCY_POPUP.x + TRANSPARENCY_POPUP_SLIDER_LOCAL.x + 80) as f32;
    missing.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        start_x,
        track_y,
        None,
    ));
    assert!(missing.transparency_popup_active);
    missing.close();
}

#[test]
fn opacity_popup_drag_track_close_secondary_and_persistence() {
    let tmp = TempDir::new("r45_popup_drag");
    let dir = tmp.path.join("game");
    let popup_img = synth_popup();
    let assets = vec![
        LocalAsset::new(
            "vrm",
            "popup.ap2",
            image_ap2(778, 652, &popup_img),
        ),
        LocalAsset::new(
            "vrm",
            "cursor_on.ap2",
            image_ap2(275, 117, &synth_cursor(true)),
        ),
        LocalAsset::new(
            "vrm",
            "cursor_off.ap2",
            image_ap2(275, 117, &synth_cursor(false)),
        ),
    ];
    write_assets(&dir, (5, 8), &assets);
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&dir, &save_dir, None, true, false);
    app.runtime.overlay_visible = 7;
    app.command_strip_activate(7);
    assert!(app.transparency_popup_active);
    assert_eq!(app.runtime.overlay_visible, 0);
    // main transparency 65% -> stored raw 166.
    assert_eq!(app.transparency_popup_value, 166);
    app.present_frame().unwrap();

    // Mouse-down inside popup background never closes.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (TRANSPARENCY_POPUP.x + 10) as f32,
        (TRANSPARENCY_POPUP.y + 5) as f32,
        None,
    ));
    assert!(app.transparency_popup_active);
    assert_eq!(app.transparency_popup_value, 166);

    // Press handle and drag across the full range with held motions.
    let (cx, cy) = popup_cursor_center(app.transparency_popup_value);
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, cx, cy, None));
    assert!(app.transparency_popup_active);
    assert!(app.transparency_popup_dragging);
    let grab_offset = (cx - TRANSPARENCY_POPUP.x as f32) as i32
        - transparency_popup_cursor_anchor_local_x(166);
    let y = cy;
    let left_pointer = TRANSPARENCY_POPUP.x as f32 + 67.0 - grab_offset as f32;
    let mid_pointer = TRANSPARENCY_POPUP.x as f32 + 140.0 - grab_offset as f32;
    let right_pointer = TRANSPARENCY_POPUP.x as f32 + 240.0 - grab_offset as f32;
    app.handle_event(&InputEvent::mouse_motion(left_pointer, y, 0.0, 0.0, None));
    assert!(app.transparency_popup_active);
    assert_eq!(app.transparency_popup_value, 0);
    app.handle_event(&InputEvent::mouse_motion(mid_pointer, y, 0.0, 0.0, None));
    let mid = app.transparency_popup_value;
    assert!(mid > 80 && mid < 180, "mid drag raw {mid}");
    app.handle_event(&InputEvent::mouse_motion(right_pointer, y, 0.0, 0.0, None));
    assert_eq!(app.transparency_popup_value, 255);
    assert!(app.transparency_popup_active);
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, right_pointer, y, None));
    assert!(app.transparency_popup_active);
    assert_eq!(app.transparency_popup_value, 255);
    assert_eq!(
        app.runtime
            .ui_theme
            .message_window_stored_transparency(false),
        255
    );

    // Track click outside handle jumps once and latches until release.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (TRANSPARENCY_POPUP.x + TRANSPARENCY_POPUP_SLIDER_LOCAL.x + 2) as f32,
        y,
        None,
    ));
    assert!(app.transparency_popup_active);
    assert_eq!(app.transparency_popup_value, 0);
    let latched = app.transparency_popup_value;
    app.handle_event(&InputEvent::mouse_motion(
        (TRANSPARENCY_POPUP.x + 220) as f32,
        y,
        0.0,
        0.0,
        None,
    ));
    assert_eq!(app.transparency_popup_value, latched);
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        (TRANSPARENCY_POPUP.x + 220) as f32,
        y,
        None,
    ));
    assert!(app.transparency_popup_active);

    // Drag to a non-round-trip raw value, then right-click close.
    let (cx, cy) = popup_cursor_center(app.transparency_popup_value);
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, cx, cy, None));
    let exact = 173;
    let target_x = TRANSPARENCY_POPUP.x as f32
        + transparency_popup_cursor_local_rect(exact).x as f32
        + 6.0
        - (cx - TRANSPARENCY_POPUP.x as f32 - transparency_popup_cursor_anchor_local_x(0) as f32);
    app.handle_event(&InputEvent::mouse_motion(target_x, cy, 0.0, 0.0, None));
    let raw_before_close = app.transparency_popup_value;
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, target_x, cy, None));
    app.present_frame().unwrap();
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        (TRANSPARENCY_POPUP.x + 5) as f32,
        (TRANSPARENCY_POPUP.y + 5) as f32,
        None,
    ));
    assert!(!app.transparency_popup_active);
    assert_eq!(app.runtime.overlay_visible, 7);

    // Reopen keeps the exact stored raw value (not a percent round-trip).
    app.command_strip_activate(7);
    assert_eq!(app.transparency_popup_value, raw_before_close);
    // Outside left click closes.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        10.0,
        10.0,
        None,
    ));
    assert!(!app.transparency_popup_active);

    // Secondary active slot updates the second field only.
    let main_percent = app.runtime.ui_theme.main_transparency;
    let main_raw = app.runtime.ui_theme.main_transparency_stored;
    app.runtime.vm.set_variable(ScriptVariable::WindowStyle, 1).unwrap();
    app.command_strip_activate(7);
    assert_eq!(app.transparency_popup_value, 102);
    app.handle_event(&InputEvent::mouse_motion(
        (TRANSPARENCY_POPUP.x + 67) as f32,
        (TRANSPARENCY_POPUP.y + 18) as f32,
        0.0,
        0.0,
        None,
    ));
    // No drag yet; press track to jump.
    let slider_y = (TRANSPARENCY_POPUP.y + 18) as f32;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (TRANSPARENCY_POPUP.x + 140) as f32,
        slider_y,
        None,
    ));
    let second_raw = app.transparency_popup_value;
    assert!(second_raw > 50);
    assert_eq!(
        app.runtime
            .ui_theme
            .message_window_stored_transparency(true),
        second_raw
    );
    assert_eq!(app.runtime.ui_theme.main_transparency, main_percent);
    assert_eq!(app.runtime.ui_theme.main_transparency_stored, main_raw);
    app.handle_event(&InputEvent::mouse_button(false, SDL_BUTTON_LEFT, 0.0, 0.0, None));
    // Esc closes.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.transparency_popup_active);
    assert_eq!(app.runtime.overlay_visible, 7);

    // Persisted config stores exact raw bytes and restores them on reload.
    let config_path = save_dir.join("native_config.json");
    let saved = GameConfig::load(&config_path).unwrap();
    assert_eq!(saved.second_transparency_stored, Some(second_raw));
    assert_eq!(saved.main_transparency_stored, Some(raw_before_close));
    app.close();
    let mut reloaded = app_for(&dir, &save_dir, None, true, false);
    reloaded.runtime.vm.set_variable(ScriptVariable::WindowStyle, 1).unwrap();
    reloaded.command_strip_activate(7);
    assert_eq!(reloaded.transparency_popup_value, second_raw);
    reloaded.close();
}

#[test]
fn command_strip_geometry_discovery_hide_and_overlay_modes() {
    let tmp = TempDir::new("r45_command");
    let dir = tmp.path.join("game");
    let mut assets = standard_command_assets();
    // Add popup/cursor/confirm fixtures so the same game covers other bundles.
    assets.push(LocalAsset::new(
        "vrm",
        "op_popup.ap2",
        image_ap2(778, 652, &synth_popup()),
    ));
    assets.push(LocalAsset::new(
        "vrm",
        "cursor_on.ap2",
        image_ap2(275, 117, &synth_cursor(true)),
    ));
    write_assets(&dir, (5, 8), &assets);
    let game = load_game(&dir);
    // Empty pack/state tokens still resolves geometry without stem tokens.
    let pack = SelectionPack::default();
    let (resolved, diagnostics) = resolve_command_strip_assets_for_game(&game, &pack);
    assert!(
        !diagnostics
            .iter()
            .any(|d| d.code == "selection.command_strip_button_unresolved"),
        "unexpected unresolved diag: {:?}",
        diagnostics.iter().map(|d| &d.code).collect::<Vec<_>>()
    );
    for role in [
        "quick_load", "quick_save", "load", "save", "auto", "skip", "voice", "opacity",
        "likability", "title", "stop", "hide",
    ] {
        let button = resolved
            .buttons
            .get(role)
            .unwrap_or_else(|| panic!("role {role} unresolved"));
        assert!(button.on.is_some(), "{role}.on unresolved");
        assert!(button.target.is_some(), "{role}.target unresolved");
        assert!(button.click.is_some(), "{role}.click unresolved");
    }
    assert_eq!(resolved.buttons["hide"].on.as_ref().unwrap().label(), "btn_hide_on.ap2");
    assert_eq!(
        resolved.buttons["hide"].target.as_ref().unwrap().label(),
        "btn_hide_target.ap2"
    );
    assert_eq!(resolved.buttons["auto"].on2.as_ref().unwrap().label(), "btn_auto_on2.ap2");
    assert_eq!(resolved.buttons["skip"].play_off.as_ref().unwrap().label(), "btn_skip_play_off.ap2");
    assert_eq!(resolved.buttons["stop"].click.as_ref().unwrap().label(), "btn_stop_click.ap2");

    // Status-13 selection strip still has exactly 10 command hits and no hide art.
    let build = SelectionScreen::build(&game, SelectionPack::default());
    let mut screen = build.screen.unwrap();
    let values = SelectionValues::default();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let hits = screen.render(&game, &mut frame, &values);
    let command_hits: Vec<_> = hits.iter().filter(|h| h.index >= 100).collect();
    assert_eq!(command_hits.len(), 10);
    assert!(command_hits.iter().all(|h| h.rect.x < 1241));
    // Hide region shows underlay over base, not synthetic hide color.
    let hide_area = frame_pixel(&frame, 1250, 705);
    assert_ne!(hide_area, [213, 214, 216, 255]);
    assert_ne!(hide_area, [152, 223, 255, 255]);

    // In-game overlay off uses original art for all slots including hide X.
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&dir, &save_dir, None, false, false);
    let frame = app.render_frame().unwrap().0;
    assert_eq!(app.last_command_strip_hits.len(), 11);
    let g_on = command_strip_expected_geometry("quick_load", "on").unwrap();
    assert_eq!(
        frame_pixel(
            &frame,
            g_on.origin_x + g_on.width / 2,
            g_on.origin_y + g_on.height / 2
        ),
        [228, 231, 232, 255]
    );
    let hide_on = command_strip_expected_geometry("hide", "on").unwrap();
    assert_eq!(
        frame_pixel(
            &frame,
            hide_on.origin_x + hide_on.width / 2,
            hide_on.origin_y + hide_on.height / 2
        ),
        [213, 214, 216, 255]
    );
    // No dark fallback fill/outline inside a resolved button rect.
    let placeholder = [16, 20, 28, 205];
    let g_skip = command_strip_expected_geometry("skip", "off").unwrap();
    assert_eq!(
        frame_pixel(
            &frame,
            g_skip.origin_x + g_skip.width / 2,
            g_skip.origin_y + g_skip.height / 2
        ),
        [120, 122, 123, 255]
    );
    assert_ne!(
        frame_pixel(
            &frame,
            g_skip.origin_x + 1,
            g_skip.origin_y + 1
        ),
        placeholder
    );

    // Overlay on with empty labels/hide default also draws original art bytes.
    let pack_on = UiPack::from_json_str(
        r#"{"ui_label_overlay":{"mode":"on","built_in_defaults":false}}"#,
    )
    .unwrap();
    let mut app_on = app_for(&dir, &tmp.path.join("saves_on"), Some(pack_on), false, false);
    let frame_on = app_on.render_frame().unwrap().0;
    assert_eq!(
        frame_pixel(
            &frame_on,
            g_on.origin_x + g_on.width / 2,
            g_on.origin_y + g_on.height / 2
        ),
        [228, 231, 232, 255]
    );
    assert_eq!(
        frame_pixel(
            &frame_on,
            hide_on.origin_x + hide_on.width / 2,
            hide_on.origin_y + hide_on.height / 2
        ),
        [213, 214, 216, 255]
    );

    // Hover hide renders target 28x28 art; click erases message window.
    app_on.command_strip.hover(Some(10));
    let frame_hover = app_on.render_frame().unwrap().0;
    let hide_target = command_strip_expected_geometry("hide", "target").unwrap();
    assert_eq!(
        frame_pixel(
            &frame_hover,
            hide_target.origin_x + 4,
            hide_target.origin_y + 4
        ),
        [152, 223, 255, 255]
    );
    app_on.command_strip_activate(10);
    assert!(app_on.message_window_erased);
    app_on.close();

    // Missing assets: readable fallback labels for every slot including hide.
    let missing_dir = tmp.path.join("missing");
    write_assets(&missing_dir, (5, 8), &[]);
    let mut missing = app_for(&missing_dir, &tmp.path.join("saves_missing"), None, false, false);
    let frame_missing = missing.render_frame().unwrap().0;
    let hide_hit = &missing.last_command_strip_hits[10];
    let mut readable = 0usize;
    for y in hide_hit.rect.y..hide_hit.rect.y + hide_hit.rect.height {
        for x in hide_hit.rect.x..hide_hit.rect.x + hide_hit.rect.width {
            let c = frame_pixel(&frame_missing, x, y);
            if c[0] > 180 && c[1] > 180 && c[2] > 180 {
                readable += 1;
            }
        }
    }
    assert!(readable > 0, "hide fallback box is blank");
    assert!(missing.runtime.diagnostics().iter().any(|d| {
        d.code == "app.command_strip_overlay_fallback_label"
    }));
    missing.close();
}

#[test]
fn generic_confirm_layout_title_return_legacy_and_state_discovery() {
    let tmp = TempDir::new("r45_confirm");
    let dir = tmp.path.join("game");
    write_assets(&dir, (5, 8), &standard_confirm_assets());
    let game = load_game(&dir);

    // Palette-based state classification with arbitrary non-ASCII/localized-like stems.
    let discovered = discover_confirm_overlay_assets(&game);
    assert_eq!(discovered.yes.get("normal").unwrap().label(), "cf_yes_normal.ap2");
    assert_eq!(discovered.yes.get("cursor").unwrap().label(), "cf_yes_cursor.ap2");
    assert_eq!(discovered.yes.get("click").unwrap().label(), "cf_yes_click.ap2");
    assert_eq!(discovered.no.get("normal").unwrap().label(), "cf_no_normal.ap2");
    assert_eq!(discovered.no.get("cursor").unwrap().label(), "cf_no_cursor.ap2");
    assert_eq!(discovered.no.get("click").unwrap().label(), "cf_no_click.ap2");
    assert!(discovered.small_frame.is_some());

    // Arbitrary stems still classify by palette.
    let arbitrary_assets = vec![
        LocalAsset::new(
            "vrm",
            "zz_asset_b.ap2",
            image_ap2(473, 360, &synth_confirm_button("yes", "click")),
        ),
        LocalAsset::new(
            "vrm",
            "aa_asset_a.ap2",
            image_ap2(473, 360, &synth_confirm_button("yes", "normal")),
        ),
        LocalAsset::new(
            "vrm",
            "mm_asset_c.ap2",
            image_ap2(473, 360, &synth_confirm_button("yes", "cursor")),
        ),
    ];
    let arbitrary_dir = tmp.path.join("arbitrary");
    write_assets(&arbitrary_dir, (5, 8), &arbitrary_assets);
    let arbitrary = discover_confirm_overlay_assets(&load_game(&arbitrary_dir));
    assert_eq!(arbitrary.yes.get("normal").unwrap().label(), "aa_asset_a.ap2");
    assert_eq!(arbitrary.yes.get("cursor").unwrap().label(), "mm_asset_c.ap2");
    assert_eq!(arbitrary.yes.get("click").unwrap().label(), "zz_asset_b.ap2");

    let yes_normal = synth_confirm_button("yes", "normal");
    assert_eq!(
        classify_confirm_button_state(&yes_normal, "neutral_glyph_x"),
        "normal"
    );

    // Layout geometry at design and scaled sizes.
    let layout = generic_confirm_overlay_layout(1280, 720, Some("title"), false);
    assert_eq!(layout.frame, Rect::new(399, 298, 491, 122));
    assert_eq!(layout.prompt, Some(Rect::new(492, 316, 293, 30)));
    assert_eq!(layout.yes, Rect::new(473, 360, 153, 48));
    assert_eq!(layout.no, Rect::new(654, 360, 153, 48));
    let scaled = generic_confirm_overlay_layout(1920, 1080, Some("title"), false);
    assert_eq!(scaled.yes, scaled_rect(Rect::new(473, 360, 153, 48), 1920, 1080));
    assert_eq!(scaled.no, scaled_rect(Rect::new(654, 360, 153, 48), 1920, 1080));

    // Title-return via command strip slot 9 uses generic drawn/hit rects.
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&dir, &save_dir, None, false, false);
    app.command_strip_activate(9);
    assert!(app.title_return_confirm_active);
    app.present_frame().unwrap();
    let hits: Vec<_> = app.last_title_return_hits.clone();
    assert_eq!(hits[0].rect, Rect::new(473, 360, 153, 48));
    assert_eq!(hits[1].rect, Rect::new(654, 360, 153, 48));
    let frame = app.render_frame().unwrap().0;
    let yes_rect = hits[0].rect;
    let no_rect = hits[1].rect;
    // Selected yes uses cursor state (white fill); unselected no uses normal blue fill.
    assert_eq!(
        frame_pixel(&frame, yes_rect.x + 20, yes_rect.y + 10),
        [255, 255, 255, 255]
    );
    assert_eq!(
        frame_pixel(&frame, no_rect.x + 20, no_rect.y + 10),
        [94, 163, 240, 255]
    );
    // Hover no updates selection and swaps state art.
    app.handle_event(&InputEvent::mouse_motion(
        (no_rect.x + no_rect.width / 2) as f32,
        (no_rect.y + no_rect.height / 2) as f32,
        0.0,
        0.0,
        None,
    ));
    assert_eq!(app.title_return_confirm_selected, 1);
    let frame_hover = app.render_frame().unwrap().0;
    assert_eq!(
        frame_pixel(&frame_hover, no_rect.x + 20, no_rect.y + 10),
        [255, 255, 255, 255]
    );
    assert_eq!(
        frame_pixel(&frame_hover, yes_rect.x + 20, yes_rect.y + 10),
        [255, 126, 196, 255]
    );
    // Click old save-frame accept/cancel rects does nothing.
    for (x, y) in [(429, 455), (663, 455)] {
        app.handle_event(&InputEvent::mouse_button(
            true,
            SDL_BUTTON_LEFT,
            (x + 4) as f32,
            (y + 4) as f32,
            None,
        ));
        assert!(app.title_return_confirm_active);
    }
    // Escape cancels and keeps gameplay.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.title_return_confirm_active);
    assert!(!app.title_menu_active);
    assert!(app.waiting_text);
    // Keyboard navigation and Enter confirm returns to title.
    app.command_strip_activate(9);
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.title_return_confirm_selected, 1);
    app.handle_event(&InputEvent::keydown(SDLK_LEFT));
    assert_eq!(app.title_return_confirm_selected, 0);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.title_menu_active);
    assert!(!app.title_return_confirm_active);
    // Reopen then mouse-click Yes executes confirmed action.
    app.title_menu_active = false;
    app.waiting_text = true;
    app.command_strip_activate(9);
    app.present_frame().unwrap();
    let yes_rect = app.last_title_return_hits[0].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (yes_rect.x + yes_rect.width / 2) as f32,
        (yes_rect.y + yes_rect.height / 2) as f32,
        None,
    ));
    assert!(!app.title_return_confirm_active);
    assert!(app.title_menu_active);
    // Reopen, click No keeps game active.
    app.title_menu_active = false;
    app.waiting_text = true;
    app.command_strip_activate(9);
    app.present_frame().unwrap();
    let no_rect = app.last_title_return_hits[1].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (no_rect.x + no_rect.width / 2) as f32,
        (no_rect.y + no_rect.height / 2) as f32,
        None,
    ));
    assert!(!app.title_return_confirm_active);
    assert!(!app.title_menu_active);
    assert!(app.waiting_text);
    app.close();

    // Fallback (no confirm assets): generic small frame/buttons and readable labels.
    let missing_dir = tmp.path.join("missing");
    write_assets(&missing_dir, (5, 8), &[]);
    let mut fallback = app_for(&missing_dir, &tmp.path.join("saves_missing"), None, false, false);
    fallback.command_strip_activate(9);
    fallback.present_frame().unwrap();
    assert_eq!(fallback.last_title_return_hits[0].rect, Rect::new(473, 360, 153, 48));
    assert_eq!(fallback.last_title_return_hits[1].rect, Rect::new(654, 360, 153, 48));
    let frame = fallback.render_frame().unwrap().0;
    // Generic small frame corner pixel is panel dark (blended over dim); old
    // save-frame area remains dim only (no panel fill).
    let small = Rect::new(399, 298, 491, 122);
    let panel_px = frame_pixel(&frame, small.x + 2, small.y + 2);
    assert!(panel_px[3] > 200 && panel_px[0] < 60 && panel_px[2] < 80);
    let old_save_px = frame_pixel(&frame, 400, 150);
    assert_eq!(old_save_px, [0, 0, 0, 255]);
    // Buttons have visible fill and light text pixels.
    let mut yes_text = 0usize;
    for y in 360..408 {
        for x in 473..626 {
            let c = frame_pixel(&frame, x, y);
            if c[0] > 190 && c[1] > 190 && c[2] > 190 {
                yes_text += 1;
            }
        }
    }
    assert!(yes_text > 0, "fallback Yes button label missing");
    fallback.close();

    // Legacy generic prompt (v5.7 non-SaveLoad modal) uses the same generic layout.
    let legacy_dir = tmp.path.join("legacy");
    write_assets(&legacy_dir, (5, 7), &standard_confirm_assets());
    let mut legacy = app_for(&legacy_dir, &tmp.path.join("saves_legacy"), None, false, false);
    legacy.system_active = true;
    legacy.system_page = SystemPage::ConfirmTitle;
    legacy.system_selected_index = 0;
    legacy.present_frame().unwrap();
    assert_eq!(legacy.last_system_hits[0].rect, Rect::new(473, 360, 153, 48));
    assert_eq!(legacy.last_system_hits[1].rect, Rect::new(654, 360, 153, 48));
    legacy.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (654 + 76) as f32,
        (360 + 24) as f32,
        None,
    ));
    // Cancel returns to save/load page rather than leaving the game or title.
    assert!(!legacy.system_active || legacy.system_page != SystemPage::ConfirmTitle);
    assert!(!legacy.title_menu_active);
    legacy.close();
}

#[test]
fn generic_confirm_fallback_keyboard_and_title_exit_behavior() {
    // Keyboard semantics on title-return prompt.
    let tmp = TempDir::new("r45_confirm_keys");
    let dir = tmp.path.join("game");
    write_assets(&dir, (5, 8), &[]);
    let mut app = app_for(&dir, &tmp.path.join("saves"), None, false, false);
    app.command_strip_activate(9);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.title_return_confirm_selected, 1);
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert_eq!(app.title_return_confirm_selected, 0);
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.title_return_confirm_active);
    assert!(!app.title_menu_active);
    assert!(app.waiting_text);
    // Right-click cancels.
    app.command_strip_activate(9);
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        10.0,
        10.0,
        None,
    ));
    assert!(!app.title_return_confirm_active);
    assert!(app.waiting_text);
    app.close();
}
