//! Synthetic-fixture coverage for the likability/status visual parity contract.
//! All assets/names/characters here are neutral synthetic fixtures.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::game::Game;
use kaguya_native::likability::{
    resolve_likability_assets, GaugeValue, LikabilityAssets, LikabilityPack, LikabilityScreen,
    DETAIL_CARD_GEOMETRY, LIKABILITY_DETAIL_CARD_COUNTS, OTHER_CARD_GEOMETRY,
};
use kaguya_native::title::resolve_ui_pack_overlay;
use kaguya_native::ui_labels::{ResolvedUiLabelOverlay, UiLabelRuntimeSources};
use kaguya_native::variables::VariableStore;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, Sdl, SyntheticSDL3, SDLK_DOWN, SDLK_ESCAPE,
    SDLK_HOME, SDLK_LEFT, SDLK_RETURN, SDLK_RIGHT, SDLK_UP,
};
use kaguya_native::ui::LIKABILITY_GEOMETRY;
use kaguya_native::ui_pack::UiPack;
use serde_json::json;

fn rows_solid(width: u32, height: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; width as usize]; height as usize]
}

fn text_rows(width: u32, height: u32, color: [u8; 4]) -> Rows {
    let mut rows = rows_solid(width, height, [0, 0, 0, 0]);
    for y in 1..height.saturating_sub(1) {
        for x in 1..width.saturating_sub(1) {
            rows[y as usize][x as usize] = color;
        }
    }
    rows
}

fn solid_ap2(rect: kaguya_native::ui::Rect, color: [u8; 4]) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &rows_solid(rect.width as u32, rect.height as u32, color),
        32,
        b"",
    )
}

fn text_ap2(rect: kaguya_native::ui::Rect, color: [u8; 4]) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &text_rows(rect.width as u32, rect.height as u32, color),
        32,
        b"",
    )
}

fn solid_bmp(width: i32, height: i32, color: [u8; 4]) -> Vec<u8> {
    build_bmp(
        width,
        height,
        &rows_solid(width as u32, height as u32, color),
        24,
        false,
        None,
        0,
        b"",
    )
}

fn state_color(role: usize, state: &str) -> [u8; 4] {
    let offset = match state {
        "off" => 0u8,
        "on" => 1,
        "target" => 2,
        "click" => 3,
        _ => 4,
    };
    [
        60u8.wrapping_add(role as u8 * 13).wrapping_add(offset * 20),
        80u8.wrapping_add(offset * 35),
        100u8.wrapping_add(role as u8 * 5),
        255,
    ]
}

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

struct Fixture {
    dir: PathBuf,
    save_dir: PathBuf,
}

fn add_family_assets(assets: &mut Vec<AssetSpec>, include_decoys: bool) {
    // Full-screen opaque base + decoy BMPs.
    assets.push(AssetSpec::new(
        "vrm",
        "syn_screen_base.bmp",
        &solid_bmp(1280, 720, [208, 192, 176, 255]),
    ));
    if include_decoys {
        for name in [
            "decoy_title_base.bmp",
            "decoy_save_base.bmp",
            "decoy_gallery_base.bmp",
        ] {
            assets.push(AssetSpec::new(
                "vrm",
                name,
                &solid_bmp(1280, 720, [32, 40, 48, 255]),
            ));
        }
        // Legacy 49x55 selection digit decoys and unrelated 32x38-complete? no,
        // keep decoy digits at the selection size so the 32x38 anchor rejects them.
        for digit in 0..10u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("decoy_sel_{digit}.alp"),
                &build_ap(49, 55, &rows_solid(49, 55, [30, 40, 50, 255]), 24, b""),
            ));
        }
        // Unrelated small AP-2 text-like decoys at unrelated geometry.
        assets.push(AssetSpec::new(
            "vrm",
            "decoy_label_0.ap2",
            &text_ap2(kaguya_native::ui::Rect::new(12, 12, 34, 13), [20, 20, 20, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "decoy_card_0.ap2",
            &solid_ap2(
                kaguya_native::ui::Rect::new(400, 200, 145, 238),
                [80, 100, 120, 255],
            ),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "decoy_tab_large.ap2",
            &solid_ap2(
                kaguya_native::ui::Rect::new(10, 120, 119, 85),
                [90, 90, 110, 255],
            ),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            "decoy_item_elsewhere.ap2",
            &solid_ap2(
                kaguya_native::ui::Rect::new(50, 300, 69, 83),
                [200, 80, 120, 255],
            ),
        ));
    }

    // Three complete legacy AP 32x38 gauge-digit families x digits 0..9.
    for family in 0..3usize {
        for digit in 0..10u8 {
            let color = [
                40 + family as u8 * 50 + digit * 8,
                30 + digit * 12,
                70 + family as u8 * 30,
                255,
            ];
            assets.push(AssetSpec::new(
                "vrm",
                &format!("syn_metric{family}_{digit}.alp"),
                &build_ap(32, 38, &rows_solid(32, 38, color), 24, b""),
            ));
        }
    }

    // Page overlays/bases. The overview carries two synthetic dark markers:
    // one inside the local heading-plaque box (for overlay cleaning tests) and
    // one outside any supplied box (must always remain untouched).
    let overview_rect = LIKABILITY_GEOMETRY.overview_overlay;
    let mut overview_rows = rows_solid(
        overview_rect.width as u32,
        overview_rect.height as u32,
        [240, 240, 224, 255],
    );
    for y in 18..29usize {
        for x in 540..710usize {
            if y < overview_rows.len() && x < overview_rows[y].len() {
                overview_rows[y][x] = [20, 20, 20, 255];
            }
        }
    }
    for y in 80..90usize {
        for x in 70..85usize {
            if y < overview_rows.len() && x < overview_rows[y].len() {
                overview_rows[y][x] = [10, 200, 10, 255];
            }
        }
    }
    assets.push(AssetSpec::new(
        "vrm",
        "syn_overview_base.ap2",
        &build_ap2(
            overview_rect.x,
            overview_rect.y,
            overview_rect.width as u32,
            overview_rect.height as u32,
            &overview_rows,
            32,
            b"",
        ),
    ));
    for page in 0..4usize {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_detail_tab{page}_base.ap2"),
            &solid_ap2(
                LIKABILITY_GEOMETRY.detail_bases[page],
                [236 - page as u8 * 8, 228, 212, 255],
            ),
        ));
    }
    // Other-page pair: same geometry/alpha, pre-unlock has more dark pixels and
    // lower mean luminance.
    let other_rect = LIKABILITY_GEOMETRY.other_base;
    let other_w = other_rect.width as u32;
    let other_h = other_rect.height as u32;
    let mut unlocked_rows = rows_solid(other_w, other_h, [200, 198, 196, 255]);
    let mut pre_rows = rows_solid(other_w, other_h, [190, 188, 186, 255]);
    for y in 0..other_h as usize {
        for x in 0..other_w as usize {
            // Same shared alpha mask; RGB differs in dark silhouette region.
            let in_silhouette = x > (other_w as usize * 2 / 3) && y > 40;
            if in_silhouette {
                unlocked_rows[y][x] = [170, 168, 166, 255];
                pre_rows[y][x] = [16, 16, 16, 255];
            }
        }
    }
    assets.push(AssetSpec::new(
        "vrm",
        "syn_other_unlocked_base.ap2",
        &build_ap2(
            other_rect.x,
            other_rect.y,
            other_w,
            other_h,
            &unlocked_rows,
            32,
            b"",
        ),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "syn_other_pre_unlock_base.ap2",
        &build_ap2(
            other_rect.x,
            other_rect.y,
            other_w,
            other_h,
            &pre_rows,
            32,
            b"",
        ),
    ));

    // Memo tabs (five rects; last has unlocked+pre-unlock state sets).
    for (index, rect) in LIKABILITY_GEOMETRY.memo_tabs.iter().enumerate() {
        for state in ["off", "on", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("syn_tab{index}_{state}.ap2"),
                &solid_ap2(*rect, state_color(index, state)),
            ));
            if index == 4 {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("syn_tab4_pre_unlock_{state}.ap2"),
                    &solid_ap2(
                        *rect,
                        [state_color(index, state)[0] / 2, 120, 110, 255],
                    ),
                ));
            }
        }
    }
    for state in ["on", "target", "click"] {
        let offset = match state {
            "on" => 0,
            "target" => 1,
            _ => 2,
        };
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_return_{state}.ap2"),
            &solid_ap2(
                LIKABILITY_GEOMETRY.return_button,
                [170 + offset * 15, 160 + offset * 12, 150, 255],
            ),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_close_{state}.ap2"),
            &solid_ap2(
                LIKABILITY_GEOMETRY.close_button,
                [170 + offset * 15, 90 + offset * 14, 110, 255],
            ),
        ));
    }
    assets.push(AssetSpec::new(
        "vrm",
        "syn_item_icon.ap2",
        &text_ap2(LIKABILITY_GEOMETRY.item_icon, [208, 48, 112, 255]),
    ));

    // Important-info unlocked rows / paired pre-unlock labels.
    for row in 0..4usize {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_important_{row}_unlocked.ap2"),
            &text_ap2(LIKABILITY_GEOMETRY.important_rows[row], [48, 32, 16, 255]),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_important_{row}_pre.ap2"),
            &text_ap2(
                LIKABILITY_GEOMETRY.important_labels[row],
                [20, 20, 180, 255],
            ),
        ));
    }

    // Collection card overlays/labels for detail pages and other page.
    for page in 0..4usize {
        for (slot_index, geo) in DETAIL_CARD_GEOMETRY[page]
            .iter()
            .take(LIKABILITY_DETAIL_CARD_COUNTS[page])
            .enumerate()
        {
            if geo.base_baked {
                continue;
            }
            let card = slot_index + 1;
            if let Some(rect) = geo.unlocked {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("syn_page{page}_card{card}_unlocked.ap2"),
                    &text_ap2(rect, [32, 16, 16, 255]),
                ));
            }
            if let Some(rect) = geo.pre_unlock {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("syn_page{page}_card{card}_locked.ap2"),
                    &text_ap2(rect, [20, 20, 180, 255]),
                ));
            }
        }
    }
    for (slot_index, geo) in OTHER_CARD_GEOMETRY.iter().enumerate() {
        if geo.base_baked {
            continue;
        }
        let card = slot_index + 1;
        if let Some(rect) = geo.unlocked {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("syn_other_card{card}_unlocked.ap2"),
                &text_ap2(rect, [32, 16, 16, 255]),
            ));
        }
        if let Some(rect) = geo.pre_unlock {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("syn_other_card{card}_locked.ap2"),
                &text_ap2(rect, [20, 20, 180, 255]),
            ));
        }
    }
}

fn write_likability_game_with(
    dir: &Path,
    include_decoys: bool,
    mutate: impl FnOnce(&mut Vec<AssetSpec>),
) -> Fixture {
    let mut assets = Vec::new();
    add_family_assets(&mut assets, include_decoys);
    mutate(&mut assets);
    let script = build_script(
        &[
            set_inst(105, 42),
            instruction(0x07, &text_payload(0, 1)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        3,
        Some(vec![]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    assets.push(AssetSpec::new("scr", "main.scr", &script));
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Synthetic Name")];
    message.messages = vec![MessageItem::text("Synthetic line")];
    message.commands = vec![(0, vec![0])];
    write_game_dir(dir, &params, &message, &assets);
    Fixture {
        dir: dir.to_path_buf(),
        save_dir: dir.join("saves"),
    }
}

fn write_likability_game(dir: &Path, include_decoys: bool) -> Fixture {
    write_likability_game_with(dir, include_decoys, |_| {})
}

fn pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let offset = ((y * frame.width + x) * 4) as usize;
    [
        frame.rgba[offset],
        frame.rgba[offset + 1],
        frame.rgba[offset + 2],
        frame.rgba[offset + 3],
    ]
}

fn set_var(app: &mut InteractiveApp, index: i32, value: i32) {
    app.runtime.vm.vars.set(i64::from(index), i64::from(value)).unwrap();
}

fn digit_color(family: usize, digit: usize) -> [u8; 4] {
    [
        40 + family as u8 * 50 + digit as u8 * 8,
        30 + digit as u8 * 12,
        70 + family as u8 * 30,
        255,
    ]
}

fn app_for_fixture(fixture: &Fixture, ui_pack: Option<UiPack>) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        &fixture.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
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
            save_dir: Some(fixture.save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            ui_pack,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    app
}

fn dynamic_pack_value() -> serde_json::Value {
    json!({
        "schema_version": 1,
        "engine_family": "v5.8-new",
        "variables": {
            "likability": {
                "display_page": 57,
                "appearance_flag": 73,
                "item": 66,
                "important_mask": 67,
                "other_mask": 72,
                "pages": [
                    {"gauges": [58, 59], "collection_mask": 68},
                    {"gauges": [60, 61], "collection_mask": 69},
                    {"gauges": [64, 65], "collection_mask": 71},
                    {"gauges": [62, 63], "collection_mask": 70}
                ]
            }
        },
        "assets": {
            "likability": {
                "overview": {
                    "gauge_digits": [
                        ["syn_metric0_0.alp","syn_metric0_1.alp","syn_metric0_2.alp","syn_metric0_3.alp","syn_metric0_4.alp","syn_metric0_5.alp","syn_metric0_6.alp","syn_metric0_7.alp","syn_metric0_8.alp","syn_metric0_9.alp"],
                        ["syn_metric1_0.alp","syn_metric1_1.alp","syn_metric1_2.alp","syn_metric1_3.alp","syn_metric1_4.alp","syn_metric1_5.alp","syn_metric1_6.alp","syn_metric1_7.alp","syn_metric1_8.alp","syn_metric1_9.alp"],
                        ["syn_metric2_0.alp","syn_metric2_1.alp","syn_metric2_2.alp","syn_metric2_3.alp","syn_metric2_4.alp","syn_metric2_5.alp","syn_metric2_6.alp","syn_metric2_7.alp","syn_metric2_8.alp","syn_metric2_9.alp"]
                    ],
                    "gauges": [
                        {"page": 0, "gauge": 0, "digit_family": 0, "coord_set": 0},
                        {"page": 0, "gauge": 1, "digit_family": 1, "coord_set": 3},
                        {"page": 1, "gauge": 0, "digit_family": 0, "coord_set": 6},
                        {"page": 1, "gauge": 1, "digit_family": 1, "coord_set": 9},
                        {"page": 2, "gauge": 0, "digit_family": 0, "coord_set": 12},
                        {"page": 2, "gauge": 1, "digit_family": 2, "coord_set": 15},
                        {"page": 3, "gauge": 0, "digit_family": 0, "coord_set": 18},
                        {"page": 3, "gauge": 1, "digit_family": 2, "coord_set": 21}
                    ]
                }
            }
        }
    })
}

fn dynamic_pack() -> UiPack {
    UiPack::from_value(&dynamic_pack_value()).unwrap()
}

fn pack_with_overlay(overlay: serde_json::Value) -> UiPack {
    let mut value = dynamic_pack_value();
    value
        .as_object_mut()
        .unwrap()
        .insert("ui_label_overlay".into(), overlay);
    UiPack::from_value(&value).unwrap()
}

fn build_direct_screen(
    game: &Game,
    pack: &LikabilityPack,
    overlay: &ResolvedUiLabelOverlay,
    sets: &[(i32, i32)],
    page: usize,
) -> (LikabilityScreen, FrameBuffer, Vec<kaguya_native::binary::Diagnostic>) {
    let assets = Rc::new(resolve_likability_assets(game, Some(pack)));
    let mut vars = VariableStore::new("new_cd", Some(1024)).unwrap();
    for &(index, value) in sets {
        vars.set(i64::from(index), i64::from(value)).unwrap();
    }
    let names = vec![
        "One".to_string(),
        "Two".to_string(),
        "Three".to_string(),
        "Four".to_string(),
        "Five".to_string(),
    ];
    let mut screen = LikabilityScreen::build(assets, pack, overlay, names.clone(), &mut vars);
    if page != 0 {
        screen.switch_page(page, true);
    }
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&mut frame, None, &names);
    let diagnostics = screen.drain_diagnostics();
    (screen, frame, diagnostics)
}

fn build_screen_from_assets(
    assets: Rc<LikabilityAssets>,
    pack: &LikabilityPack,
    overlay: &ResolvedUiLabelOverlay,
    sets: &[(i32, i32)],
    page: usize,
) -> (LikabilityScreen, FrameBuffer, Vec<kaguya_native::binary::Diagnostic>) {
    let mut vars = VariableStore::new("new_cd", Some(1024)).unwrap();
    for &(index, value) in sets {
        vars.set(i64::from(index), i64::from(value)).unwrap();
    }
    let names = vec![
        "One".to_string(),
        "Two".to_string(),
        "Three".to_string(),
        "Four".to_string(),
        "Five".to_string(),
    ];
    let mut screen = LikabilityScreen::build(assets, pack, overlay, names.clone(), &mut vars);
    if page != 0 {
        screen.switch_page(page, true);
    }
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&mut frame, None, &names);
    let diagnostics = screen.drain_diagnostics();
    (screen, frame, diagnostics)
}

fn assert_color(actual: [u8; 4], expected: [u8; 4], what: &str) {
    assert_eq!(actual, expected, "{what}: got {actual:?}, expected {expected:?}");
}

#[test]
fn render_order_geometry_hits_controls_and_states() {
    let tmp = TempDir::new("likability_render");
    let fixture = write_likability_game(&tmp.path.join("game"), true);
    let game = Game::load(&fixture.dir).unwrap();
    let pack = dynamic_pack().likability.unwrap();
    let overlay = ResolvedUiLabelOverlay::default();
    // Page 0 overview, item hidden, important mask 0 (locked), appearance 0.
    let (mut screen, frame, _diags) = build_direct_screen(
        &game,
        &pack,
        &overlay,
        &[(57, 0), (66, 0), (67, 0), (73, 0)],
        0,
    );
    // Base -> overview overlay exact origin.
    assert_color(pixel(&frame, 0, 0), [208, 192, 176, 255], "base BMP corner");
    assert_color(pixel(&frame, 27, 15), [240, 240, 224, 255], "overview origin");
    // Unboxed marker outside heading preserved.
    assert_color(pixel(&frame, 27 + 75, 15 + 85), [10, 200, 10, 255], "overview marker");
    // Page 0 hit list: IDs 2..7 only (return hidden).
    let hits = screen.hit_regions(1280, 720, &screen.names);
    assert_eq!(
        hits.iter().map(|h| h.index).collect::<Vec<_>>(),
        vec![2, 3, 4, 5, 6, 7]
    );
    assert_eq!(
        hits[0].rect,
        LIKABILITY_GEOMETRY.memo_tabs[0]
    );
    assert_eq!(hits[5].rect, LIKABILITY_GEOMETRY.close_button);
    // Controls drawn last over overlays; page0 tabs are off; tab4 uses pre-unlock art when appearance=0.
    assert_color(
        pixel(&frame, 1047 + 10, 330 + 10),
        state_color(0, "off"),
        "tab0 off",
    );
    assert_color(
        pixel(&frame, 1047 + 10, 542 + 10),
        [state_color(4, "off")[0] / 2, 120, 110, 255],
        "tab4 pre-unlock off",
    );
    assert_color(
        pixel(&frame, 1095 + 10, 619 + 10),
        [170, 90, 110, 255],
        "close on",
    );
    // Return control hidden on page 0: its area is overview background.
    assert_color(
        pixel(&frame, 1056 + 10, 146 + 10),
        [240, 240, 224, 255],
        "return hidden on page0",
    );
    // No item icon when flag 0.
    assert_color(
        pixel(&frame, 1119 + 34, 153 + 41),
        [240, 240, 224, 255],
        "item hidden",
    );
    // Locked important label is blue at row 1 pre label center.
    let label = LIKABILITY_GEOMETRY.important_labels[0];
    assert_color(
        pixel(&frame, label.x + label.width / 2, label.y + label.height / 2),
        [20, 20, 180, 255],
        "important locked label",
    );

    // Hover / press states.
    screen.set_hover(Some(3));
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let names = screen.names.clone();
    let _ = screen.render(&mut frame, None, &names);
    assert_eq!(screen.control_state(3), Some("target"));
    assert_color(
        pixel(&frame, 1047 + 10, 383 + 10),
        state_color(1, "target"),
        "tab1 hover target",
    );
    screen.set_pressed(Some(7));
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let names = screen.names.clone();
    let _ = screen.render(&mut frame, None, &names);
    assert_eq!(screen.control_state(7), Some("click"));
    assert_color(
        pixel(&frame, 1095 + 10, 619 + 10),
        [200, 118, 110, 255],
        "close pressed click",
    );
    screen.clear_pressed();
    screen.set_hover(None);

    // Page 1 detail: return visible, active tab on, base at AP-2 origin.
    assert!(screen.switch_page(1, true));
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let names = screen.names.clone();
    let hits = screen.render(&mut frame, None, &names);
    assert_eq!(
        hits.iter().map(|h| h.index).collect::<Vec<_>>(),
        vec![1, 2, 3, 4, 5, 6, 7]
    );
    assert_eq!(hits[0].rect, LIKABILITY_GEOMETRY.return_button);
    assert_color(
        pixel(&frame, 1056 + 10, 146 + 10),
        [170, 160, 150, 255],
        "return on page1",
    );
    assert_color(
        pixel(&frame, 1047 + 10, 330 + 10),
        state_color(0, "on"),
        "tab0 active on",
    );
    assert_color(
        pixel(&frame, 1047 + 10, 383 + 10),
        state_color(1, "off"),
        "tab1 inactive off",
    );
    // Detail page 1 base drawn at (0,36); sample inside far-left panel corner.
    assert_color(
        pixel(&frame, 30, 420),
        [236, 228, 212, 255],
        "detail page1 base",
    );
    // Active tab click is a no-op; return returns to overview.
    assert_eq!(screen.activate_hit(2), kaguya_native::likability::LikabilityHitAction::None);
    assert_eq!(screen.page(), 1);
    screen.activate_hit(1);
    assert_eq!(screen.page(), 0);

    // Page 5 appearance variant switches base + tab4 art only.
    screen.switch_page(5, true);
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let names = screen.names.clone();
    let _ = screen.render(&mut frame, None, &names);
    let silhouette_x = 4 + (1251 * 4 / 5);
    let silhouette_y = 100;
    assert_color(
        pixel(&frame, silhouette_x, silhouette_y),
        [16, 16, 16, 255],
        "other pre-unlock base silhouette",
    );
    assert_color(
        pixel(&frame, 1047 + 10, 542 + 10),
        [state_color(4, "on")[0] / 2, 120, 110, 255],
        "tab4 pre-unlock active on",
    );
    // Appearance flag nonzero -> unlocked base + unlocked tab art.
    let (_screen_on, frame_on, _) = build_direct_screen(
        &game,
        &pack,
        &overlay,
        &[(57, 5), (73, 1)],
        5,
    );
    assert_color(
        pixel(&frame_on, silhouette_x, silhouette_y),
        [170, 168, 166, 255],
        "other unlocked base silhouette",
    );
    assert_color(
        pixel(&frame_on, 1047 + 10, 542 + 10),
        state_color(4, "on"),
        "tab4 unlocked active on",
    );
}

#[test]
fn gauge_decomposition_clamping_positions_families_and_missing_placeholder() {
    let tmp = TempDir::new("likability_gauges");
    let fixture = write_likability_game(&tmp.path.join("game"), true);
    let game = Game::load(&fixture.dir).unwrap();
    let pack = dynamic_pack().likability.unwrap();
    let overlay = ResolvedUiLabelOverlay::default();
    let bg = [240, 240, 224, 255];
    let sets = [
        (57, 0),
        (58, 0),
        (59, 5),
        (60, 10),
        (61, 99),
        (64, 100),
        (65, 105),
        (62, 999),
        (63, -5),
    ];
    let (screen, frame, diagnostics) = build_direct_screen(&game, &pack, &overlay, &sets, 0);
    let check = |x: i32, y: i32, family: usize, digit: usize, what: &str| {
        assert_color(pixel(&frame, x + 2, y + 2), digit_color(family, digit), what);
    };
    // record 0: 0 -> blank/blank/0
    assert_color(pixel(&frame, 556 + 2, 102 + 2), bg, "value0 hundreds blank");
    assert_color(pixel(&frame, 586 + 2, 102 + 2), bg, "value0 tens blank");
    check(616, 102, 0, 0, "value0 ones 0");
    // record 1: 5 -> blank/blank/5 (family 1)
    assert_color(pixel(&frame, 556 + 2, 163 + 2), bg, "value5 hundreds blank");
    assert_color(pixel(&frame, 586 + 2, 163 + 2), bg, "value5 tens blank");
    check(616, 163, 1, 5, "value5 ones 5");
    // record 2: 10 -> blank/1/0
    assert_color(pixel(&frame, 556 + 2, 238 + 2), bg, "value10 hundreds blank");
    check(586, 238, 0, 1, "value10 tens 1");
    check(616, 238, 0, 0, "value10 ones 0");
    // record 3: 99 -> blank/9/9 (family 1)
    assert_color(pixel(&frame, 556 + 2, 299 + 2), bg, "value99 hundreds blank");
    check(586, 299, 1, 9, "value99 tens 9");
    check(616, 299, 1, 9, "value99 ones 9");
    // record 4: 100 -> 1/0/0 right column (family 0)
    check(899, 102, 0, 1, "value100 hundreds 1");
    check(929, 102, 0, 0, "value100 tens 0");
    check(959, 102, 0, 0, "value100 ones 0");
    // record 5: 105 -> 1/0/5 right column (family 2)
    check(899, 163, 2, 1, "value105 hundreds 1");
    check(929, 163, 2, 0, "value105 tens 0");
    check(959, 163, 2, 5, "value105 ones 5");
    // record 6: 999 -> 9/9/9 right column (family 0)
    check(899, 238, 0, 9, "value999 hundreds 9");
    check(929, 238, 0, 9, "value999 tens 9");
    check(959, 238, 0, 9, "value999 ones 9");
    // record 7: -5 clamped to 0 -> blank/blank/0 right column (family 2)
    assert_color(pixel(&frame, 899 + 2, 299 + 2), bg, "negative hundreds blank");
    assert_color(pixel(&frame, 929 + 2, 299 + 2), bg, "negative tens blank");
    check(959, 299, 2, 0, "negative clamped ones 0");
    assert_eq!(
        screen.snapshot.pages[3].gauges[1],
        GaugeValue::Value {
            raw: -5,
            clamped: 0,
            digits: [None, None, Some(0)]
        }
    );
    assert!(diagnostics
        .iter()
        .any(|d| d.code == "likability.gauge_out_of_range"));

    // Missing gauge variable -> placeholder glyph, no fabricated 0 digit.
    let partial_pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "variables": {"likability": {
            "display_page": 57,
            "item": 66,
            "important_mask": 67,
            "other_mask": 72,
            "pages": [
                {"gauges": [null, null], "collection_mask": 68},
                {"gauges": [null, null], "collection_mask": 69},
                {"gauges": [null, null], "collection_mask": 71},
                {"gauges": [null, null], "collection_mask": 70}
            ]
        }}
    }))
    .unwrap();
    let partial = partial_pack.likability.unwrap();
    let (screen, frame, diagnostics) = build_direct_screen(
        &game,
        &partial,
        &overlay,
        &[(57, 0)],
        0,
    );
    assert_color(pixel(&frame, 616 + 2, 102 + 2), bg, "missing gauge no digit");
    assert_color(pixel(&frame, 556 + 2, 102 + 2), bg, "missing gauge hundreds");
    assert!(
        screen
            .text_regions
            .iter()
            .any(|r| r.role.starts_with("gauge_") && r.text == "--"),
        "placeholder text region expected: {:?}",
        screen.text_regions
    );
    assert!(diagnostics
        .iter()
        .any(|d| d.code == "likability.gauge_variable_missing"));
}

#[test]
fn initial_display_page_values_and_invalid_fallback() {
    let tmp = TempDir::new("likability_initial_page");
    let fixture = write_likability_game(&tmp.path.join("game"), true);
    let game = Game::load(&fixture.dir).unwrap();
    let pack = dynamic_pack().likability.unwrap();
    let overlay = ResolvedUiLabelOverlay::default();
    for page in 0..6i32 {
        let (screen, _frame, _diags) =
            build_direct_screen(&game, &pack, &overlay, &[(57, page)], 0);
        assert_eq!(screen.page(), page as usize, "display_page {page}");
    }
    for invalid in [-1, 6, 999] {
        let (screen, _frame, diagnostics) =
            build_direct_screen(&game, &pack, &overlay, &[(57, invalid)], 0);
        assert_eq!(screen.page(), 0, "invalid display_page {invalid} falls back");
        assert!(
            diagnostics
                .iter()
                .any(|d| d.code == "likability.display_page_fallback"),
            "fallback diagnostic for display_page {invalid}"
        );
    }
}

#[test]
fn cached_variables_stay_fixed_until_reopen() {
    let tmp = TempDir::new("likability_cache_vars");
    let fixture = write_likability_game(&tmp.path.join("game"), true);
    let game = Game::load(&fixture.dir).unwrap();
    let pack = dynamic_pack().likability.unwrap();
    let overlay = ResolvedUiLabelOverlay::default();
    let assets = Rc::new(resolve_likability_assets(&game, Some(&pack)));
    let mut vars = VariableStore::new("new_cd", Some(1024)).unwrap();
    vars.set(57, 0).unwrap();
    vars.set(58, 0).unwrap();
    let names = vec!["A".into(), "B".into(), "C".into(), "D".into(), "E".into()];
    let mut screen =
        LikabilityScreen::build(assets.clone(), &pack, &overlay, names.clone(), &mut vars);
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&mut frame, None, &names);
    assert_color(pixel(&frame, 618, 104), digit_color(0, 0), "initial cached gauge 0");
    // Mutate variable while open: snapshot must not change.
    vars.set(58, 999).unwrap();
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(&mut frame, None, &names);
    assert_color(pixel(&frame, 618, 104), digit_color(0, 0), "cached gauge unchanged");
    assert_color(pixel(&frame, 558, 104), [240, 240, 224, 255], "cached hundreds blank");
    // Reopen (new screen) reads new value.
    let mut reopened =
        LikabilityScreen::build(assets, &pack, &overlay, names.clone(), &mut vars);
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = reopened.render(&mut frame, None, &names);
    for (x, expected_digit) in [(558, 999 / 100), (588, (999 / 10) % 10), (618, 999 % 10)] {
        assert_color(
            pixel(&frame, x, 104),
            digit_color(0, expected_digit),
            "reopened gauge 999",
        );
    }
}

#[test]
fn important_mask_item_flag_and_collection_masks_select_art() {
    let tmp = TempDir::new("likability_masks");
    let fixture = write_likability_game(&tmp.path.join("game"), true);
    let game = Game::load(&fixture.dir).unwrap();
    let pack = dynamic_pack().likability.unwrap();
    let overlay = ResolvedUiLabelOverlay::default();
    let assets = Rc::new(resolve_likability_assets(&game, Some(&pack)));
    let important_unlocked_c = [48, 32, 16, 255];
    let card_unlocked_c = [32, 16, 16, 255];
    let locked_c = [20, 20, 180, 255];
    let bg = [240, 240, 224, 255];

    // Important masks:
    for mask in [0i32, 1, 2, 4, 8, 15, 0xF0, -1] {
        let (_screen, frame, _diags) = build_screen_from_assets(
            assets.clone(),
            &pack,
            &overlay,
            &[(57, 0), (66, 0), (67, mask), (73, 0)],
            0,
        );
        for row in 0..4usize {
            let rect = LIKABILITY_GEOMETRY.important_labels[row];
            let expected = if mask >= 0 && ((mask >> row) & 1 != 0) {
                important_unlocked_c
            } else {
                locked_c
            };
            assert_color(
                pixel(&frame, rect.x + rect.width / 2, rect.y + rect.height / 2),
                expected,
                &format!("important mask {mask} row {row}"),
            );
        }
    }
    // Item flag zero/nonzero, page 0 only.
    let (_screen, frame, _diags) = build_screen_from_assets(
        assets.clone(),
        &pack,
        &overlay,
        &[(57, 0), (66, 0), (67, 0), (73, 0)],
        0,
    );
    assert_color(pixel(&frame, 1119 + 34, 153 + 41), bg, "item flag 0");
    let (_screen, frame, _diags) = build_screen_from_assets(
        assets.clone(),
        &pack,
        &overlay,
        &[(57, 0), (66, 1), (67, 0), (73, 0)],
        0,
    );
    assert_color(
        pixel(&frame, 1119 + 34, 153 + 41),
        [208, 48, 112, 255],
        "item flag nonzero",
    );
    // Item variable nonzero does not draw item on detail pages.
    let (_screen, frame, _diags) = build_screen_from_assets(
        assets.clone(),
        &pack,
        &overlay,
        &[(57, 1), (66, 1), (67, 0), (73, 0), (68, 0)],
        1,
    );
    assert_ne!(
        pixel(&frame, 1119 + 34, 153 + 41),
        [208, 48, 112, 255],
        "item not drawn on detail page",
    );

    // Detail page 1: all 6 bits dynamic.
    let slots = &assets.detail_cards[0];
    for mask in [0i32, 0x3F, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, -1] {
        let (_screen, frame, _diags) = build_screen_from_assets(
            assets.clone(),
            &pack,
            &overlay,
            &[(57, 1), (68, mask), (73, 0)],
            1,
        );
        for slot in slots {
            let rect = slot.pre_unlock_rect.unwrap();
            let expected = if mask >= 0 && ((mask >> slot.bit) & 1 != 0) {
                card_unlocked_c
            } else {
                locked_c
            };
            assert_color(
                pixel(&frame, rect.x + rect.width / 2, rect.y + rect.height / 2),
                expected,
                &format!("page1 mask {mask} card {}", slot.card),
            );
        }
    }
    // Page 2/3: slot1 base-baked; cards 2..5 dynamic bits 1..4.
    for (page_index, var_index, page) in [(1usize, 69i32, 2usize), (2usize, 71i32, 3usize)] {
        let slots = &assets.detail_cards[page_index];
        assert!(slots[0].base_baked);
        for mask in [0i32, 0x1F, -1, 0x0A] {
            let (_screen, frame, _diags) = build_screen_from_assets(
                assets.clone(),
                &pack,
                &overlay,
                &[(57, page as i32), (var_index, mask), (73, 0)],
                page,
            );
            for slot in slots.iter().skip(1) {
                let rect = slot.pre_unlock_rect.unwrap();
                let expected = if mask >= 0 && ((mask >> slot.bit) & 1 != 0) {
                    card_unlocked_c
                } else {
                    locked_c
                };
                assert_color(
                    pixel(&frame, rect.x + rect.width / 2, rect.y + rect.height / 2),
                    expected,
                    &format!("page{page} mask {mask} card {}", slot.card),
                );
            }
        }
    }
    // Page 4: slots 1..2 base-baked; cards 3..5 dynamic bits 2..4.
    let slots = &assets.detail_cards[3];
    assert!(slots[0].base_baked && slots[1].base_baked);
    for mask in [0i32, 0x1F, 0x1C, -1] {
        let (_screen, frame, _diags) = build_screen_from_assets(
            assets.clone(),
            &pack,
            &overlay,
            &[(57, 4), (70, mask), (73, 0)],
            4,
        );
        for slot in slots.iter().skip(2) {
            let rect = slot.pre_unlock_rect.unwrap();
            let expected = if mask >= 0 && ((mask >> slot.bit) & 1 != 0) {
                card_unlocked_c
            } else {
                locked_c
            };
            assert_color(
                pixel(&frame, rect.x + rect.width / 2, rect.y + rect.height / 2),
                expected,
                &format!("page4 mask {mask} card {}", slot.card),
            );
        }
    }
    // Other page: card1 bit0 null/base-baked; cards 2..6 bits 1..5.
    let slots = &assets.other_cards;
    assert!(slots[0].base_baked);
    for appearance in [0i32, 1] {
        for mask in [0i32, 0x3F, 0x02, 0x04, 0x20, -1] {
            let (_screen, frame, _diags) = build_screen_from_assets(
                assets.clone(),
                &pack,
                &overlay,
                &[(57, 5), (72, mask), (73, appearance)],
                5,
            );
            for slot in slots.iter().skip(1) {
                let rect = slot.pre_unlock_rect.unwrap();
                let expected = if mask >= 0 && ((mask >> slot.bit) & 1 != 0) {
                    card_unlocked_c
                } else {
                    locked_c
                };
                assert_color(
                    pixel(&frame, rect.x + rect.width / 2, rect.y + rect.height / 2),
                    expected,
                    &format!("other appearance {appearance} mask {mask} card {}", slot.card),
                );
            }
        }
    }
}

fn overlay_ground_truth(sets: &[(i32, i32)], page: usize, pack: &UiPack) -> (LikabilityScreen, FrameBuffer, Vec<kaguya_native::binary::Diagnostic>, Vec<String>) {
    let tmp_path = std::env::temp_dir().join(format!(
        "likability_overlay_ground_{}_{}",
        std::process::id(),
        page
    ));
    let _ = fs::remove_dir_all(&tmp_path);
    let fixture = write_likability_game(&tmp_path, true);
    let game = Game::load(&fixture.dir).unwrap();
    let mut resolve_diags = Vec::new();
    let overlay = resolve_ui_pack_overlay(pack, &UiLabelRuntimeSources::default(), &mut resolve_diags);
    let lik = pack.likability.clone().unwrap();
    let assets = Rc::new(resolve_likability_assets(&game, Some(&lik)));
    let (screen, frame, mut diags) =
        build_screen_from_assets(assets, &lik, &overlay, sets, page);
    diags.extend(resolve_diags);
    let _ = fs::remove_dir_all(&tmp_path);
    (screen, frame, diags, pack.warnings.clone())
}

fn overlay_with(game: &Game, pack: &LikabilityPack, overlay: &ResolvedUiLabelOverlay, sets: &[(i32, i32)], page: usize) -> (LikabilityScreen, FrameBuffer, Vec<kaguya_native::binary::Diagnostic>) {
    let assets = Rc::new(resolve_likability_assets(game, Some(pack)));
    build_screen_from_assets(assets, pack, overlay, sets, page)
}

#[test]
fn label_overlay_off_on_explicit_boxes_and_static_only_cleaning() {
    let tmp = TempDir::new("likability_overlay");
    let fixture = write_likability_game(&tmp.path.join("game"), true);
    let game = Game::load(&fixture.dir).unwrap();
    let base_pack = dynamic_pack();
    let lik_pack = base_pack.likability.clone().unwrap();
    let off_overlay = ResolvedUiLabelOverlay::default();
    let marker_local = (600, 20); // inside heading cleaning box, baked dark
    let outside_local = (75, 85); // baked green marker outside any box
    let heading_box_local = [530, 10, 280, 40];
    let heading_box_logical = kaguya_native::ui::Rect::new(
        27 + 530,
        15 + 10,
        280,
        40,
    );

    // Default/off: raw decoded art preserved byte-identically, no overlay text.
    let (screen_off, frame_off, _diags) = overlay_with(
        &game,
        &lik_pack,
        &off_overlay,
        &[(57, 0), (66, 1), (67, 0)],
        0,
    );
    assert_color(
        pixel(&frame_off, 27 + marker_local.0, 15 + marker_local.1),
        [20, 20, 20, 255],
        "off baked marker",
    );
    assert_color(
        pixel(&frame_off, 27 + outside_local.0, 15 + outside_local.1),
        [10, 200, 10, 255],
        "off outside marker",
    );
    assert!(!screen_off.text_regions.iter().any(|r| r.role.starts_with("overlay_")));
    let off_hits = screen_off.hit_regions(1280, 720, &screen_off.names);

    // Off pack with explicit label/box supplied still leaves art untouched.
    let ui_off = pack_with_overlay(json!({
        "mode": "off",
        "likability": {"overview_heading": "Ignored", "close": "Ignored"},
        "boxes": {"likability": {"overview_heading": heading_box_local, "close": [10, 8, 102, 30]}},
        "style": {"likability": {"font_height": 24, "fill": "#FF0000", "outline": "#000000", "outline_px": 0}}
    }));
    let (_s, frame_ui_off, _d, _w) =
        overlay_ground_truth(&[(57, 0), (66, 1), (67, 0)], 0, &ui_off);
    assert_eq!(frame_off.rgba, frame_ui_off.rgba, "off pack must not clean/draw");

    // On with no boxes/labels: art unchanged, diagnostic emitted.
    let ui_on_no_boxes = pack_with_overlay(json!({
        "mode": "on",
        "built_in_defaults": false
    }));
    let (screen_no_boxes, frame_no_boxes, diags_no_boxes, _w) =
        overlay_ground_truth(&[(57, 0), (66, 1), (67, 0)], 0, &ui_on_no_boxes);
    assert_eq!(frame_off.rgba, frame_no_boxes.rgba);
    assert!(diags_no_boxes
        .iter()
        .any(|d| d.code == "likability.overlay_no_explicit_boxes"));
    assert!(!screen_no_boxes.text_regions.iter().any(|r| r.role.starts_with("overlay_")));

    // On with explicit static label+box: cleans only that plaque region, draws text.
    let ui_on = pack_with_overlay(json!({
        "mode": "on",
        "built_in_defaults": false,
        "likability": {"overview_heading": "Overlay Heading", "close": "Close!"},
        "style": {"likability": {
            "font_height": 24,
            "fill": "#FF0000",
            "outline": "#000000",
            "outline_px": 0,
            "max_width": 260
        }},
        "boxes": {"likability": {
            "overview_heading": heading_box_local,
            "close": [10, 8, 102, 30]
        }}
    }));
    let (screen_on, frame_on, _diags_on, _w) =
        overlay_ground_truth(&[(57, 0), (66, 1), (67, 0)], 0, &ui_on);
    // Baked dark marker inside the box is erased.
    assert_ne!(
        pixel(&frame_on, 27 + marker_local.0, 15 + marker_local.1),
        [20, 20, 20, 255]
    );
    // No dark baked marker pixel remains inside the cleaned box.
    let mut red_count = 0usize;
    for y in heading_box_logical.y..heading_box_logical.y + heading_box_logical.height {
        for x in heading_box_logical.x..heading_box_logical.x + heading_box_logical.width {
            let c = pixel(&frame_on, x, y);
            assert_ne!(c, [20, 20, 20, 255], "baked marker pixel at ({x},{y}) was not cleaned");
            if c[0] > 200 && c[1] < 80 && c[2] < 80 {
                red_count += 1;
            }
        }
    }
    assert!(red_count > 0, "overlay text pixels not drawn in box");
    // Outside marker preserved byte-for-byte.
    assert_color(
        pixel(&frame_on, 27 + outside_local.0, 15 + outside_local.1),
        [10, 200, 10, 255],
        "outside marker preserved",
    );
    // Close button overlay text drawn inside its asset box; hit rect unchanged.
    assert!(screen_on
        .text_regions
        .iter()
        .any(|r| r.role == "overlay_close" && r.text == "Close!"));
    let close_rect = LIKABILITY_GEOMETRY.close_button;
    let mut text_in_close = 0usize;
    for y in close_rect.y..close_rect.y + close_rect.height {
        for x in close_rect.x..close_rect.x + close_rect.width {
            let c = pixel(&frame_on, x, y);
            if c[0] > 200 && c[1] < 80 && c[2] < 80 {
                text_in_close += 1;
            }
        }
    }
    assert!(text_in_close > 0, "close overlay text missing");
    let on_hits = screen_on.hit_regions(1280, 720, &screen_on.names);
    assert_eq!(
        off_hits.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>(),
        on_hits.iter().map(|h| (h.index, h.rect)).collect::<Vec<_>>()
    );
    // Dynamic art (item/important/collection/gauge) is never cleaned/modified.
    let (_, frame_off_p1, _) = overlay_with(
        &game,
        &lik_pack,
        &off_overlay,
        &[(57, 1), (66, 1), (67, 15), (68, 0x3F)],
        1,
    );
    let (screen_on_p1, frame_on_p1, _, _) = overlay_ground_truth(
        &[(57, 1), (66, 1), (67, 15), (68, 0x3F)],
        1,
        &ui_on,
    );
    // On detail page, collection/gauge regions outside the cleaned heading
    // box remain identical to raw art.
    for (x, y) in [
        (500, 100),
        (860, 350),
        (710, 80),
        (1000, 300),
    ] {
        assert_eq!(
            pixel(&frame_off_p1, x, y),
            pixel(&frame_on_p1, x, y),
            "dynamic/outside pixel changed at ({x},{y})"
        );
    }
    assert!(!screen_on_p1.text_regions.iter().any(|r| r.role.starts_with("overlay_gauge")));
    // Dynamic-role boxes are rejected by the parser and never cleaned.
    let ui_dynamic_boxes = pack_with_overlay(json!({
        "mode": "on",
        "built_in_defaults": false,
        "likability": {"overview_heading": "Heading"},
        "boxes": {"likability": {
            "overview_heading": heading_box_local,
            "gauge_digits": [0, 0, 32, 38],
            "item": [0, 0, 69, 83],
            "collection_card": [0, 0, 34, 13]
        }}
    }));
    assert!(ui_dynamic_boxes
        .warnings
        .iter()
        .any(|w| w.contains("gauge_digits") && w.contains("ignored")));
    assert!(ui_dynamic_boxes
        .warnings
        .iter()
        .any(|w| w.contains("item") && w.contains("ignored")));
    let (_s, frame_dyn, _d, _w) =
        overlay_ground_truth(&[(57, 0), (66, 1), (67, 0)], 0, &ui_dynamic_boxes);
    assert_color(
        pixel(&frame_dyn, 1119 + 34, 153 + 41),
        [208, 48, 112, 255],
        "item icon not cleaned by dynamic-role box",
    );
}

#[test]
fn ambiguous_families_and_pack_selectors() {
    // Duplicate tab family geometry -> state assets unbound unless pack selectors win.
    let tmp = TempDir::new("likability_ambiguous_tabs");
    let fixture = write_likability_game_with(&tmp.path.join("game"), true, |assets| {
        for (index, rect) in LIKABILITY_GEOMETRY.memo_tabs.iter().enumerate() {
            for state in ["off", "on", "target", "click"] {
                assets.push(AssetSpec::new(
                    "vrm",
                    &format!("other_tab{index}_{state}.ap2"),
                    &solid_ap2(*rect, [11, 22, 33, 255]),
                ));
            }
        }
    });
    let game = Game::load(&fixture.dir).unwrap();
    let discovered = resolve_likability_assets(&game, None);
    assert!(discovered
        .diagnostics
        .iter()
        .any(|d| d.code == "likability.control_state_ambiguous"));
    assert!(!discovered.tabs[0].has_any());
    let mut value = dynamic_pack_value();
    let tabs: Vec<serde_json::Value> = (0..5)
        .map(|index| {
            let mut states = serde_json::Map::new();
            for state in ["off", "on", "target", "click"] {
                states.insert(
                    state.to_string(),
                    json!(format!("syn_tab{index}_{state}.ap2")),
                );
            }
            json!({
                "rect": [
                    LIKABILITY_GEOMETRY.memo_tabs[index].x,
                    LIKABILITY_GEOMETRY.memo_tabs[index].y,
                    LIKABILITY_GEOMETRY.memo_tabs[index].width,
                    LIKABILITY_GEOMETRY.memo_tabs[index].height
                ],
                "states": states
            })
        })
        .collect();
    value["assets"]["likability"]["controls"] = json!({"tabs": tabs});
    let pack = UiPack::from_value(&value).unwrap().likability.unwrap();
    let overridden = resolve_likability_assets(&game, Some(&pack));
    assert_eq!(
        overridden.tabs[0].on.as_ref().unwrap().name,
        "syn_tab0_on.ap2"
    );
    assert_eq!(
        overridden.tabs[4].click.as_ref().unwrap().name,
        "syn_tab4_click.ap2"
    );

    // Fourth complete 32x38 family matching family token -> gauge family ambiguous unless pack digits.
    let tmp = TempDir::new("likability_ambiguous_digits");
    let fixture = write_likability_game_with(&tmp.path.join("game"), true, |assets| {
        for digit in 0..10u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("syn_extra{digit}.alp"),
                &build_ap(32, 38, &rows_solid(32, 38, [90, 20, 20, 255]), 24, b""),
            ));
        }
    });
    let game = Game::load(&fixture.dir).unwrap();
    let discovered = resolve_likability_assets(&game, None);
    assert!(discovered
        .diagnostics
        .iter()
        .any(|d| d.code == "likability.gauge_digits_ambiguous"));
    assert!(discovered.gauge_digits.is_empty());
    let pack = dynamic_pack().likability.unwrap();
    let with_pack = resolve_likability_assets(&game, Some(&pack));
    assert_eq!(with_pack.gauge_digits.len(), 3);
    assert_eq!(
        with_pack.gauge_digits[0][5].as_ref().unwrap().name,
        "syn_metric0_5.alp"
    );

    // Indistinguishable detail-to-page mapping: bases stay geometry order but
    // collection masks/gauges remain safely locked/placeholder without pack.
    let tmp = TempDir::new("likability_ambiguous_pages");
    let fixture = write_likability_game_with(&tmp.path.join("game"), true, |assets| {
        for asset in assets.iter_mut() {
            if asset.name.starts_with("syn_detail_tab") {
                asset.name = asset.name.replace("syn_detail_tab", "syn_detail_slot");
            }
        }
    });
    let game = Game::load(&fixture.dir).unwrap();
    let no_pack = resolve_likability_assets(&game, None);
    assert!(!no_pack.detail_page_bound);
    assert!(no_pack
        .diagnostics
        .iter()
        .any(|d| d.code == "likability.detail_page_binding_unbound"));
    let overlay = ResolvedUiLabelOverlay::default();
    let lik_pack = dynamic_pack().likability.unwrap();
    let (_screen, frame, _diags) = build_direct_screen(
        &game,
        &lik_pack,
        &overlay,
        &[(57, 1), (58, 15), (68, 0x3F)],
        0,
    );
    // Still locked label/placeholder, never unlocked/wrong-page data.
    assert_color(
        pixel(&frame, 548, 377),
        [20, 20, 180, 255],
        "unbound page keeps locked labels",
    );
    let (_screen, frame0, _diags) = build_direct_screen(
        &game,
        &lik_pack,
        &overlay,
        &[(57, 0), (58, 15)],
        0,
    );
    assert_color(
        pixel(&frame0, 618, 104),
        [240, 240, 224, 255],
        "unbound gauge placeholder no digit",
    );
    let mut value = dynamic_pack_value();
    value["assets"]["likability"]["pages"] = json!([
        {"detail_base": "syn_detail_slot0_base.ap2"},
        {"detail_base": "syn_detail_slot1_base.ap2"},
        {"detail_base": "syn_detail_slot2_base.ap2"},
        {"detail_base": "syn_detail_slot3_base.ap2"}
    ]);
    let explicit_pack = UiPack::from_value(&value).unwrap().likability.unwrap();
    let explicit_assets = resolve_likability_assets(&game, Some(&explicit_pack));
    assert!(explicit_assets.detail_page_bound);
    let (_screen, frame, _diags) = build_direct_screen(
        &game,
        &explicit_pack,
        &overlay,
        &[(57, 1), (58, 15), (68, 0x3F)],
        1,
    );
    assert_color(
        pixel(&frame, 548, 377),
        [32, 16, 16, 255],
        "pack-bound page draws unlocked overlay",
    );
    let (_screen, frame0, _diags) = build_direct_screen(
        &game,
        &explicit_pack,
        &overlay,
        &[(57, 0), (58, 15)],
        0,
    );
    assert_color(pixel(&frame0, 618, 104), digit_color(0, 5), "pack-bound gauge digit");
}

#[test]
fn dark_pixel_heuristic_pre_unlock_pair_and_pack_overrides() {
    // Other base pair already classified by dark-pixel/luminance heuristic.
    let tmp = TempDir::new("likability_palette");
    let fixture = write_likability_game(&tmp.path.join("game"), true);
    let game = Game::load(&fixture.dir).unwrap();
    let discovered = resolve_likability_assets(&game, None);
    assert_eq!(
        discovered.other_pre_unlock.as_ref().unwrap().name,
        "syn_other_pre_unlock_base.ap2"
    );
    assert_eq!(
        discovered.other_unlocked.as_ref().unwrap().name,
        "syn_other_unlocked_base.ap2"
    );
    // Other-tab pair without pre-unlock suffix marker is split by stem shape
    // and dark-pixel/luminance palette heuristic.
    let tmp2 = TempDir::new("likability_palette_tab");
    let fixture2 = write_likability_game_with(&tmp2.path.join("game"), true, |assets| {
        assets.retain(|a| !a.name.starts_with("syn_tab4_pre_unlock_"));
        for state in ["off", "on", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("syn_tab4_variant_b_{state}.ap2"),
                &solid_ap2(LIKABILITY_GEOMETRY.memo_tabs[4], [10, 10, 10, 255]),
            ));
        }
    });
    let game2 = Game::load(&fixture2.dir).unwrap();
    let discovered2 = resolve_likability_assets(&game2, None);
    assert_eq!(
        discovered2.tab_pre_unlock.on.as_ref().unwrap().name,
        "syn_tab4_variant_b_on.ap2"
    );
    assert_eq!(
        discovered2.tabs[4].on.as_ref().unwrap().name,
        "syn_tab4_on.ap2"
    );
    // Pack overrides pre-unlock tab and swapped other-base pair selectors.
    let mut value = dynamic_pack_value();
    value["assets"]["likability"]["controls"] = json!({
        "tab_pre_unlock": {
            "off": "syn_tab4_off.ap2", "on": "syn_tab4_on.ap2",
            "target": "syn_tab4_target.ap2", "click": "syn_tab4_click.ap2"
        }
    });
    value["assets"]["likability"]["other"] = json!({
        "base_unlocked": "syn_other_pre_unlock_base.ap2",
        "base_pre_unlock": "syn_other_unlocked_base.ap2"
    });
    let pack = UiPack::from_value(&value).unwrap().likability.unwrap();
    let overridden = resolve_likability_assets(&game2, Some(&pack));
    assert_eq!(
        overridden.tab_pre_unlock.on.as_ref().unwrap().name,
        "syn_tab4_on.ap2"
    );
    assert!(overridden.explicit_assets);
    assert_eq!(
        overridden.other_unlocked.as_ref().unwrap().name,
        "syn_other_pre_unlock_base.ap2"
    );
    assert_eq!(
        overridden.other_pre_unlock.as_ref().unwrap().name,
        "syn_other_unlocked_base.ap2"
    );
}

#[test]
fn fallback_layout_empty_archive_and_partial_missing_art() {
    // Empty archive: no family anchor -> clean-room placeholder layout only.
    let tmp = TempDir::new("likability_empty");
    let fixture = write_likability_game_with(&tmp.path.join("game"), false, |assets| {
        assets.clear();
    });
    let fallback_pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "display_labels": {"likability": {
            "overview_heading": "Fallback Status",
            "item_heading": "Fallback Item",
            "memo_heading": "Fallback Memo",
            "important_heading": "Fallback Important",
            "collection_heading": "Fallback Collection",
            "other_heading": "Fallback Other",
            "return": "Fallback Return",
            "close": "Fallback Close",
            "locked_placeholder": "???",
            "gauge_placeholder": "--"
        }}
    }))
    .unwrap();
    let mut app = app_for_fixture(&fixture, Some(fallback_pack));
    app.command_strip_active = true;
    app.waiting_text = true;
    app.open_likability_screen();
    assert!(app.likability_active);
    assert!(app.runtime.events().iter().any(|e| e.kind == "likability_open"));
    assert!(app
        .runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "likability.vrm_archive_missing"));
    assert!(app
        .runtime
        .diagnostics()
        .iter()
        .any(|d| d.code == "app.likability_fallback"));
    app.present_frame().unwrap();
    assert_eq!(app.last_likability_hits.len(), 6);
    assert_eq!(
        app.last_likability_hits.iter().map(|h| h.index).collect::<Vec<_>>(),
        vec![2, 3, 4, 5, 6, 7]
    );
    assert!(app
        .last_likability_text_regions
        .iter()
        .any(|r| r.text == "Fallback Status"));
    assert!(app
        .last_likability_text_regions
        .iter()
        .any(|r| r.role == "control_7" && r.text == "Fallback Close"));
    // Fallback controls functional across all pages.
    let tab = app.last_likability_hits[0].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (tab.x + tab.width / 2) as f32,
        (tab.y + tab.height / 2) as f32,
        None,
    ));
    assert_eq!(app.likability_page, 1);
    app.present_frame().unwrap();
    assert_eq!(app.last_likability_hits.len(), 7);
    assert!(app
        .last_likability_text_regions
        .iter()
        .any(|r| r.text == "Fallback Collection"));
    let close = app.last_likability_hits[6].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (close.x + close.width / 2) as f32,
        (close.y + close.height / 2) as f32,
        None,
    ));
    assert!(!app.likability_active);

    // Partial missing art: per-role fallback without wrong locks/reveals.
    let tmp2 = TempDir::new("likability_partial");
    let partial_fixture = write_likability_game_with(&tmp2.path.join("game"), true, |assets| {
        assets.retain(|a| {
            !matches!(
                a.name.as_str(),
                "syn_item_icon.ap2"
                    | "syn_important_0_pre.ap2"
                    | "syn_page0_card1_locked.ap2"
                    | "syn_page0_card2_unlocked.ap2"
                    | "syn_detail_tab3_base.ap2"
                    | "syn_close_on.ap2"
                    | "syn_close_target.ap2"
                    | "syn_close_click.ap2"
            )
        });
    });
    let game = Game::load(&partial_fixture.dir).unwrap();
    let pack = dynamic_pack().likability.unwrap();
    let overlay = ResolvedUiLabelOverlay::default();
    let assets = resolve_likability_assets(&game, Some(&pack));
    assert!(assets.family_found);
    assert!(assets.item_icon.is_none());
    assert!(assets.important_pre[0].is_none());
    assert!(assets.detail_cards[0][0].pre_unlock.is_none());
    assert!(assets.detail_cards[0][1].unlocked.is_none());
    assert!(assets.detail_bases[3].is_none());
    assert!(!assets.close_button.has_any());
    // Page 0: item missing leaves base unchanged; locked row missing draws generic label.
    let (screen, frame, diagnostics) = build_direct_screen(
        &game,
        &pack,
        &overlay,
        &[(57, 0), (66, 1), (67, 0)],
        0,
    );
    assert_color(
        pixel(&frame, 1119 + 34, 153 + 41),
        [240, 240, 224, 255],
        "missing item leaves base unchanged",
    );
    assert!(screen
        .text_regions
        .iter()
        .any(|r| r.role == "important_row_1" && r.text == "???"));
    assert!(diagnostics
        .iter()
        .any(|d| d.code == "likability.missing_art"));
    // Page 1: missing locked label -> generic locked label; missing unlocked -> base unchanged.
    let (screen, frame, diagnostics) = build_direct_screen(
        &game,
        &pack,
        &overlay,
        &[(57, 1), (68, 0x02)],
        1,
    );
    assert!(screen
        .text_regions
        .iter()
        .any(|r| r.role == "card_lock_1_1" && r.text == "???"));
    assert_color(
        pixel(&frame, 702, 372),
        [236, 228, 212, 255],
        "missing unlocked overlay leaves base unchanged",
    );
    assert!(diagnostics
        .iter()
        .any(|d| d.code == "likability.missing_art"));
    // Page 4 missing base -> fallback panel, controls still functional; missing
    // close art falls back to labeled placeholder button.
    let (screen, frame, _diagnostics) = build_screen_from_assets(
        Rc::new(assets),
        &pack,
        &overlay,
        &[(57, 4), (70, 0)],
        4,
    );
    let _ = frame;
    assert_eq!(screen.hit_regions(1280, 720, &screen.names).len(), 7);
    assert!(screen
        .text_regions
        .iter()
        .any(|r| r.role == "detail_heading"));
    assert!(screen
        .text_regions
        .iter()
        .any(|r| r.role == "control_7" && r.text == "Close"));
    let mut screen = screen;
    assert_eq!(
        screen.activate_hit(7),
        kaguya_native::likability::LikabilityHitAction::Close
    );
}

#[test]
fn app_lifecycle_modal_flags_events_navigation_and_audio_unchanged() {
    let tmp = TempDir::new("likability_lifecycle");
    let fixture = write_likability_game(&tmp.path.join("game"), true);
    let pack = dynamic_pack();
    let mut app = app_for_fixture(&fixture, Some(pack));
    app.command_strip_active = true;
    app.waiting_text = true;
    set_var(&mut app, 57, 0);
    set_var(&mut app, 66, 1);
    set_var(&mut app, 67, 0);
    set_var(&mut app, 68, 0);
    set_var(&mut app, 58, 42);
    app.runtime.modal_flag_a = 1;
    app.runtime.modal_flag_b = 0;
    app.runtime.overlay_visible = 7;
    app.runtime.skip_flags = 5;
    app.runtime.auto_flags = 3;
    let vars_before = app.runtime.vm.vars.snapshot();
    let events_before = app.runtime.events().len();
    app.open_likability_screen();
    assert!(app.likability_active);
    assert!(app.likability_modal_flags.is_some());
    assert_eq!(app.runtime.modal_flag_a, 0);
    assert_eq!(app.runtime.modal_flag_b, 0);
    assert_eq!(app.runtime.overlay_visible, 7);
    assert!(!app.command_strip_visible());
    assert!(app.runtime.events().iter().any(|e| {
        e.kind == "likability_open"
            && e.data.get("characters").and_then(|v| v.as_array()).is_some()
    }));
    app.present_frame().unwrap();
    assert_eq!(app.last_likability_hits.len(), 6);
    assert_eq!(
        app.last_likability_hits.iter().map(|h| h.index).collect::<Vec<_>>(),
        vec![2, 3, 4, 5, 6, 7]
    );
    // Backdrop click does nothing; right-click does not close.
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        300.0,
        400.0,
        None,
    ));
    assert_eq!(app.likability_page, 0);
    assert!(app.likability_active);
    let close = app.last_likability_hits[5].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        (close.x + close.width / 2) as f32,
        (close.y + close.height / 2) as f32,
        None,
    ));
    assert!(app.likability_active);
    // Keyboard navigation / home / toggle.
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    assert_eq!(app.likability_page, 1);
    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(app.likability_page, 2);
    app.handle_event(&InputEvent::keydown(SDLK_LEFT));
    assert_eq!(app.likability_page, 1);
    app.handle_event(&InputEvent::keydown(SDLK_UP));
    assert_eq!(app.likability_page, 0);
    app.handle_event(&InputEvent::keydown(SDLK_HOME));
    assert_eq!(app.likability_page, 0);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.likability_page, 1);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert_eq!(app.likability_page, 0);
    // Hover/press state hooks.
    app.present_frame().unwrap();
    let tab2 = app.last_likability_hits[1].rect;
    app.handle_event(&InputEvent::mouse_motion(
        (tab2.x + tab2.width / 2) as f32,
        (tab2.y + tab2.height / 2) as f32,
        0.0,
        0.0,
        None,
    ));
    assert_eq!(app.likability_control_state(3), Some("target"));
    // Click active tab is no-op.
    let tab1 = app.last_likability_hits[0].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (tab1.x + tab1.width / 2) as f32,
        (tab1.y + tab1.height / 2) as f32,
        None,
    ));
    assert_eq!(app.likability_page, 1);
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (tab1.x + tab1.width / 2) as f32,
        (tab1.y + tab1.height / 2) as f32,
        None,
    ));
    assert_eq!(app.likability_page, 1);
    app.present_frame().unwrap();
    assert_eq!(app.last_likability_hits.len(), 7);
    // Close via ID7 restores modal flags, hits/text, waiting text and strip.
    let close = app.last_likability_hits[6].rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (close.x + close.width / 2) as f32,
        (close.y + close.height / 2) as f32,
        None,
    ));
    assert!(!app.likability_active);
    assert_eq!(app.runtime.modal_flag_a, 1);
    assert_eq!(app.runtime.modal_flag_b, 0);
    assert_eq!(app.runtime.overlay_visible, 7);
    assert_eq!(app.runtime.skip_flags, 5);
    assert_eq!(app.runtime.auto_flags, 3);
    assert!(app.waiting_text);
    assert!(app.command_strip_visible());
    app.present_frame().unwrap();
    assert!(app.last_likability_hits.is_empty());
    assert!(app.last_likability_text_regions.is_empty());
    assert_eq!(app.runtime.vm.vars.snapshot(), vars_before);
    assert!(app.runtime.events().iter().any(|e| e.kind == "likability_close"));
    // No audio stop/restart events while opening/switching/closing.
    for event in &app.runtime.events()[events_before..] {
        let kind = event.kind.to_ascii_lowercase();
        assert!(
            !(kind.contains("sound_stop")
                || kind.contains("bgm_stop")
                || kind == "audio_stop"
                || kind == "bgm_stop"),
            "unexpected audio event {kind}"
        );
    }
    // Esc closes as well.
    app.open_likability_screen();
    assert!(app.likability_active);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.likability_active);
    app.close();
}

#[test]
fn discovery_finds_family_by_geometry_signature_and_rejects_decoys() {
    let tmp = TempDir::new("likability_discovery");
    let fixture = write_likability_game(&tmp.path.join("game"), true);
    let game = Game::load(&fixture.dir).unwrap();
    let assets = resolve_likability_assets(&game, None);
    assert!(assets.family_found, "family fingerprint should match: {:?}", assets.diagnostics);
    assert!(assets.detail_page_bound);
    assert!(assets.base.is_some(), "base BMP resolved");
    assert_eq!(assets.overview.as_ref().unwrap().name, "syn_overview_base.ap2");
    for page in 0..4usize {
        assert!(assets.detail_bases[page].is_some(), "detail base {page}");
        assert!(assets.tabs[page].off.is_some());
        assert!(assets.tabs[page].on.is_some());
        assert!(assets.tabs[page].target.is_some());
        assert!(assets.tabs[page].click.is_some());
    }
    assert!(assets.return_button.on.is_some());
    assert!(assets.return_button.target.is_some());
    assert!(assets.return_button.click.is_some());
    assert!(assets.close_button.on.is_some());
    assert!(assets.close_button.target.is_some());
    assert!(assets.close_button.click.is_some());
    assert!(assets.item_icon.is_some());
    assert!(assets.other_unlocked.is_some());
    assert!(assets.other_pre_unlock.is_some());
    assert_ne!(
        assets.other_unlocked.as_ref().unwrap().name,
        assets.other_pre_unlock.as_ref().unwrap().name
    );
    assert!(assets.other_pre_unlock.as_ref().unwrap().name.contains("pre_unlock"));
    for row in 0..4usize {
        assert!(assets.important_unlocked[row].is_some());
        assert!(assets.important_pre[row].is_some());
    }
    assert_eq!(assets.gauge_digits.len(), 3);
    for family in 0..3usize {
        for digit in 0..10usize {
            assert!(assets.gauge_digits[family][digit].is_some());
        }
    }
    for page in 0..4usize {
        let slots = &assets.detail_cards[page];
        assert_eq!(slots.len(), LIKABILITY_DETAIL_CARD_COUNTS[page]);
        for slot in slots {
            if slot.base_baked {
                assert!(slot.unlocked.is_none() && slot.pre_unlock.is_none());
            } else {
                assert!(slot.unlocked.is_some(), "page {page} card {}", slot.card);
                assert!(slot.pre_unlock.is_some(), "page {page} card {}", slot.card);
            }
        }
    }
    assert!(assets.other_cards[0].base_baked);
    assert!(assets.other_cards[0].unlocked.is_none());
    for slot in &assets.other_cards[1..] {
        assert!(slot.unlocked.is_some());
        assert!(slot.pre_unlock.is_some());
    }
    assert_eq!(
        assets.detail_cards[0][1].pre_unlock.as_ref().unwrap().name,
        "syn_page0_card2_locked.ap2"
    );
    // Decoy fullscreen BMP / 49x55 digits / unrelated AP-2 stems never win.
    assert_eq!(assets.base.as_ref().unwrap().name, "syn_screen_base.bmp");

    // Pack selectors override discovery.
    let pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "assets": {"likability": {
            "family_prefix": "syn",
            "base": "syn_screen_base.bmp",
            "overview": {"base": "syn_overview_base.ap2", "item": "syn_item_icon.ap2"},
            "other": {
                "base_unlocked": "syn_other_unlocked_base.ap2",
                "base_pre_unlock": "syn_other_pre_unlock_base.ap2"
            },
            "controls": {
                "return": {"states": {"on": "syn_return_on.ap2"}},
                "close": {"states": {"on": "syn_close_on.ap2"}}
            }
        }}
    }))
    .unwrap();
    let lik_pack = pack.likability.clone().expect("likability pack parsed");
    let overridden = resolve_likability_assets(&game, Some(&lik_pack));
    assert!(overridden.explicit_assets);
    assert_eq!(overridden.base.as_ref().unwrap().name, "syn_screen_base.bmp");
    assert_eq!(
        overridden.return_button.on.as_ref().unwrap().name,
        "syn_return_on.ap2"
    );
}

#[test]
fn ui_pack_parses_likability_variables_assets_labels_and_malformed_fields() {
    let pack = UiPack::from_json_str(
        &json!({
            "schema_version": 1,
            "variables": {"likability": {
                "display_page": 57,
                "appearance_flag": 73,
                "item": 66,
                "important_mask": 67,
                "other_mask": 72,
                "pages": [
                    {"gauges": [58, 59], "collection_mask": 68},
                    {"gauges": [60, 61], "collection_mask": 69},
                    {"gauges": [64, 65], "collection_mask": 71},
                    {"gauges": [62, 63], "collection_mask": 70}
                ]
            }},
            "assets": {"likability": {
                "state_tokens": {"on": "norm"},
                "controls": {"tabs": [
                    {"rect": [1047,330,213,53], "states": {"on": "a.alp"}},
                    {"rect": [1047,383,213,53], "states": {}},
                    {"rect": [1047,436,213,53], "states": {}},
                    {"rect": [1047,489,213,53], "states": {}},
                    {"rect": [1047,542,213,53], "states": {}}
                ]}
            }},
            "display_labels": {"likability": {
                "overview_heading": "Status Screen",
                "tabs": ["One", "Two", "Three", "Four", "Other"],
                "locked_placeholder": "?",
                "gauge_placeholder": "--"
            }}
        })
        .to_string(),
    )
    .unwrap();
    let lik = pack.likability.unwrap();
    assert_eq!(lik.variables.display_page, Some(57));
    assert_eq!(lik.variables.pages[2].collection_mask, Some(71));
    assert_eq!(lik.assets.state_tokens.get("on").map(String::as_str), Some("norm"));
    assert_eq!(lik.display_labels.get("overview_heading"), Some("Status Screen"));
    assert_eq!(lik.display_labels.tab_label(1), Some("Two"));
    assert_eq!(lik.display_labels.locked_placeholder_text(), "?");
    assert_eq!(lik.display_labels.gauge_placeholder_text(), "--");

    let malformed = UiPack::from_json_str(
        &json!({
            "variables": {"likability": {"display_page": -1, "pages": [1,2,3]}},
            "assets": {"likability": {
                "controls": {"tabs": [{"rect": [0, 0, -4, 2]}]},
                "overview": {"gauge_digits": [["a"]]}
            }},
            "ui_label_overlay": {"mode": "off"}
        })
        .to_string(),
    )
    .unwrap();
    assert!(malformed
        .warnings
        .iter()
        .any(|w| w.contains("display_page") || w.contains("pages")));
    assert!(malformed
        .warnings
        .iter()
        .any(|w| w.contains("gauge_digits")));

    let nested = UiPack::from_json_str(
        &json!({
            "ui_label_overlay": {
                "mode": "off",
                "likability": {
                    "mode": "on",
                    "built_in_defaults": false,
                    "labels": {"overview_heading": "Nested Heading"},
                    "boxes": {"page0": {"overview_heading": [530, 10, 280, 40]}},
                    "style": {"font_height": 20, "fill": "#FF0000"}
                }
            }
        })
        .to_string(),
    )
    .unwrap();
    assert!(!nested.warnings.iter().any(|w| w.contains("overview_heading")));
    let mut diags = Vec::new();
    let nested_overlay = resolve_ui_pack_overlay(
        &nested,
        &UiLabelRuntimeSources::default(),
        &mut diags,
    );
    assert_eq!(
        nested_overlay.likability_label("overview_heading"),
        Some("Nested Heading")
    );
    assert_eq!(
        nested_overlay.boxes.likability.get("page0.overview_heading").copied(),
        Some(kaguya_native::ui::Rect::new(530, 10, 280, 40))
    );
    assert_eq!(nested_overlay.styles.likability.font_height, Some(20));
    let legacy = UiPack::from_json_str(
        &json!({
            "display_labels": {"likability": {"overview_heading": "Legacy Heading"}},
            "ui_label_overlay": {"mode": "overrides"}
        })
        .to_string(),
    )
    .unwrap();
    let legacy_overlay = resolve_ui_pack_overlay(
        &legacy,
        &UiLabelRuntimeSources::default(),
        &mut diags,
    );
    assert_eq!(
        legacy_overlay.likability_label("overview_heading"),
        Some("Legacy Heading")
    );
}
