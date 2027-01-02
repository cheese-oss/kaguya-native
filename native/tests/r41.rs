#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::game::Game;
use kaguya_native::persistence::{SaveStore, SlotFamily, SlotMetadata};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::save_load::*;
use kaguya_native::sdl3::{InputEvent, SDL_BUTTON_LEFT, Sdl, SyntheticSDL3};
use kaguya_native::system::SaveLoadTab;
use kaguya_native::ui::Rect;
use kaguya_native::ui_pack::UiPack;
use serde_json::{Value, json};

// ---------------------------------------------------------------------------
// Synthetic confirm-dialog fixture (clean-room geometry/colour only)

const SAVE_FRAME_BODY: [u8; 4] = [248, 152, 205, 255];
const LOAD_FRAME_BODY: [u8; 4] = [164, 152, 248, 255];
const STATIC_BODY_MARKER: [u8; 4] = [123, 45, 67, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const SAVE_PLACEHOLDER: [u8; 4] = [222, 33, 44, 255];
const LOAD_PLACEHOLDER: [u8; 4] = [33, 44, 222, 255];
const QUICK_BADGE: [u8; 4] = [231, 111, 17, 255];
const AUTO_BADGE: [u8; 4] = [17, 111, 231, 255];
const BUTTON_BAKED: [u8; 4] = [200, 100, 50, 255];
const PENDING_PREVIEW: [u8; 4] = [77, 188, 99, 255];
const STORED_PREVIEW: [u8; 4] = [99, 188, 77, 255];
const OLD_PREVIEW: [u8; 4] = [188, 77, 99, 255];

fn rows_solid(w: usize, h: usize, color: [u8; 4]) -> Rows {
    vec![vec![color; w]; h]
}

fn fill_rows(rows: &mut Rows, x: usize, y: usize, w: usize, h: usize, color: [u8; 4]) {
    for row in rows.iter_mut().skip(y).take(h) {
        for px in row.iter_mut().skip(x).take(w) {
            *px = color;
        }
    }
}

fn frame_ap2(body: [u8; 4]) -> Vec<u8> {
    let mut rows = vec![vec![[0, 0, 0, 0]; 556]; 413];
    fill_rows(&mut rows, 0, 57, 556, 356, body);
    // White preview rectangle and rounded message pill (local frame coords).
    fill_rows(&mut rows, 237, 84, 294, 166, WHITE);
    fill_rows(&mut rows, 25, 268, 501, 63, WHITE);
    // Static body label marker that must survive overlay heading cleaning.
    fill_rows(&mut rows, 15, 81, 80, 20, STATIC_BODY_MARKER);
    build_ap2(378, 116, 556, 413, &rows, 24, b"")
}

fn button_ap2(x: i32) -> Vec<u8> {
    let mut rows = rows_solid(200, 47, WHITE);
    // Synthetic baked text block inside the button core/clean box.
    fill_rows(&mut rows, 60, 12, 80, 20, BUTTON_BAKED);
    build_ap2(x, 458, 200, 47, &rows, 24, b"")
}

fn glyph_ap(w: u32, h: u32, color: [u8; 4]) -> Vec<u8> {
    build_ap(w, h, &rows_solid(w as usize, h as usize, color), 32, b"")
}

fn page_color(load: bool, digit: u8) -> [u8; 4] {
    let g = 10 + digit.saturating_mul(20);
    if load {
        [250, g, 5, 255]
    } else {
        [5, g, 250, 255]
    }
}

fn date_color(load: bool, digit: u8) -> [u8; 4] {
    let g = 10 + digit.saturating_mul(20);
    if load {
        [150, g, 15, 255]
    } else {
        [15, g, 150, 255]
    }
}

fn time_color(load: bool, digit: u8) -> [u8; 4] {
    let g = 10 + digit.saturating_mul(20);
    if load {
        [100, g, 25, 255]
    } else {
        [25, g, 100, 255]
    }
}

fn index_color(load: bool, digit: u8) -> [u8; 4] {
    let g = 10 + digit.saturating_mul(20);
    if load {
        [50, g, 35, 255]
    } else {
        [35, g, 50, 255]
    }
}

fn slash_color(load: bool) -> [u8; 4] {
    if load {
        [200, 45, 200, 255]
    } else {
        [45, 200, 45, 255]
    }
}

fn colon_color(load: bool) -> [u8; 4] {
    if load {
        [220, 60, 220, 255]
    } else {
        [60, 220, 60, 255]
    }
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

fn main_script() -> Vec<u8> {
    let title = cp932("Synthetic Title");
    let title_payload = concat(&[vec![title.len() as u8], title]);
    build_script(
        &[
            set_inst(105, 123),
            instruction(0x15, &title_payload),
            instruction(0x19, &u32le(0x1234)),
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

fn message_fixture() -> MessageBuilder {
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Tester")];
    m.messages = vec![MessageItem::text("Synthetic line")];
    m.commands = vec![(0, vec![0])];
    m
}

fn confirm_pack(overlay_mode: Option<&str>, labels: Value) -> UiPack {
    let page_save: Vec<Value> = (0..10)
        .map(|d| json!(format!("fp{d}.alp")))
        .collect();
    let page_load: Vec<Value> = (0..10)
        .map(|d| json!(format!("Lfp{d}.alp")))
        .collect();
    let date_save: Vec<Value> = (0..10)
        .map(|d| json!(format!("fd{d}.alp")))
        .collect();
    let date_load: Vec<Value> = (0..10)
        .map(|d| json!(format!("Lfd{d}.alp")))
        .collect();
    let time_save: Vec<Value> = (0..10)
        .map(|d| json!(format!("ft{d}.alp")))
        .collect();
    let time_load: Vec<Value> = (0..10)
        .map(|d| json!(format!("Lft{d}.alp")))
        .collect();
    let index_save: Vec<Value> = (1..=8)
        .map(|d| json!(format!("fi{d}.alp")))
        .collect();
    let index_load: Vec<Value> = (1..=8)
        .map(|d| json!(format!("Lfi{d}.alp")))
        .collect();
    let mut root = json!({
        "schema_version": 1,
        "engine_family": "v5.8-new",
        "save_load": {
            "assets": {
                "load_variant_prefix": "L",
                "state_tokens": {
                    "normal": "normal",
                    "off": "off",
                    "hover": "hover",
                    "click": "click",
                    "selected": "selected"
                },
                "card": {
                    "blank_thumbnail": {
                        "save": "blank_save.bmp",
                        "load": "Lblank_save.bmp"
                    }
                },
                "confirm": {
                    "frames": {
                        "save": "save_frame.alp",
                        "overwrite": "overwrite_frame.alp",
                        "load": "load_frame.alp"
                    },
                    "buttons": {
                        "save_confirm": {
                            "stem": "btn_sc",
                            "states": {
                                "normal": "btn_sc_normal.alp",
                                "hover": "btn_sc_hover.alp",
                                "click": "btn_sc_click.alp"
                            }
                        },
                        "save_cancel": {
                            "stem": "btn_sx",
                            "states": {
                                "normal": "btn_sx_normal.alp",
                                "hover": "btn_sx_hover.alp",
                                "click": "btn_sx_click.alp"
                            }
                        },
                        "load_confirm": {
                            "stem": "Lbtn_lc",
                            "states": {
                                "normal": "Lbtn_lc_normal.alp",
                                "hover": "Lbtn_lc_hover.alp",
                                "click": "Lbtn_lc_click.alp"
                            }
                        },
                        "load_cancel": {
                            "stem": "Lbtn_lx",
                            "states": {
                                "normal": "Lbtn_lx_normal.alp",
                                "hover": "Lbtn_lx_hover.alp",
                                "click": "Lbtn_lx_click.alp"
                            }
                        }
                    },
                    "file_index_digits": { "save": index_save, "load": index_load },
                    "file_page_digits": { "save": page_save, "load": page_load },
                    "file_date_digits": { "save": date_save, "load": date_load },
                    "file_time_digits": { "save": time_save, "load": time_load },
                    "slash": { "save": "cs.alp", "load": "Lcs.alp" },
                    "colon": { "save": "cc.alp", "load": "Lcc.alp" },
                    "quick_badge": "quick_badge.alp",
                    "auto_badge": "auto_badge.alp"
                }
            }
        }
    });
    if let Some(mode) = overlay_mode {
        root["ui_label_overlay"] = json!({
            "mode": mode,
            "built_in_defaults": true,
            "save_load": labels,
            "style": {
                "save_load_confirm_button": {
                    "fill": [12, 34, 56, 255],
                    "outline": [12, 34, 56, 255],
                    "outline_px": 1
                }
            }
        });
    }
    UiPack::from_value(&root).unwrap()
}

struct ConfirmFixture {
    dir: PathBuf,
    game: Game,
    save_dir: PathBuf,
}

fn write_confirm_fixture(tmp: &TempDir, name: &str, include_placeholder: bool) -> ConfirmFixture {
    let dir = tmp.path.join(name);
    let save_dir = tmp.path.join(format!("{name}_saves"));
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &main_script())];
    assets.push(AssetSpec::new(
        "vrm",
        "save_frame.alp",
        &frame_ap2(SAVE_FRAME_BODY),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "overwrite_frame.alp",
        &frame_ap2(SAVE_FRAME_BODY),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "load_frame.alp",
        &frame_ap2(LOAD_FRAME_BODY),
    ));
    for state in ["normal", "hover", "click"] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("btn_sc_{state}.alp"),
            &button_ap2(434),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("btn_sx_{state}.alp"),
            &button_ap2(666),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("Lbtn_lc_{state}.alp"),
            &button_ap2(434),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("Lbtn_lx_{state}.alp"),
            &button_ap2(666),
        ));
    }
    for load in [false, true] {
        let prefix = if load { "L" } else { "" };
        for digit in 0..10u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}fp{digit}.alp"),
                &glyph_ap(20, 28, page_color(load, digit)),
            ));
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}fd{digit}.alp"),
                &glyph_ap(12, 17, date_color(load, digit)),
            ));
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}ft{digit}.alp"),
                &glyph_ap(16, 23, time_color(load, digit)),
            ));
        }
        for digit in 1..=8u8 {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{prefix}fi{digit}.alp"),
                &glyph_ap(22, 34, index_color(load, digit)),
            ));
        }
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}cs.alp"),
            &glyph_ap(10, 20, slash_color(load)),
        ));
        assets.push(AssetSpec::new(
            "vrm",
            &format!("{prefix}cc.alp"),
            &glyph_ap(5, 17, colon_color(load)),
        ));
    }
    assets.push(AssetSpec::new(
        "vrm",
        "quick_badge.alp",
        &build_ap2(
            501,
            189,
            100,
            37,
            &rows_solid(100, 37, QUICK_BADGE),
            24,
            b"",
        ),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "auto_badge.alp",
        &build_ap2(
            501,
            189,
            100,
            37,
            &rows_solid(100, 37, AUTO_BADGE),
            24,
            b"",
        ),
    ));
    if include_placeholder {
        for (name, color) in [
            ("blank_save.bmp", SAVE_PLACEHOLDER),
            ("Lblank_save.bmp", LOAD_PLACEHOLDER),
        ] {
            assets.push(AssetSpec::new(
                "vrm",
                name,
                &build_bmp(294, 166, &rows_solid(294, 166, color), 24, false, None, 0, b""),
            ));
        }
    }
    write_game_dir(&dir, &params, &message_fixture(), &assets);
    let game = Game::load(&dir).unwrap();
    ConfirmFixture { dir, game, save_dir }
}

fn click_hit_center(app: &mut InteractiveApp, rect: Rect) {
    let x = (rect.x + rect.width / 2) as f32;
    let y = (rect.y + rect.height / 2) as f32;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        x,
        y,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        x,
        y,
        None,
    ));
}

fn build_screen(game: &Game, pack: &UiPack) -> SaveLoadScreen {
    let mut screen = SaveLoadScreen::build(game, Some(pack));
    screen.drain_diagnostics();
    screen
}

fn render_view(
    screen: &mut SaveLoadScreen,
    game: &Game,
    view: &SaveLoadView,
) -> FrameBuffer {
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let _ = screen.render(game, &mut frame, None, view);
    frame
}

fn pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = ((y * frame.width + x) * 4) as usize;
    [frame.rgba[o], frame.rgba[o + 1], frame.rgba[o + 2], frame.rgba[o + 3]]
}

fn count_color_in_rect(frame: &FrameBuffer, rect: Rect, color: [u8; 4]) -> usize {
    let mut count = 0;
    for y in rect.y..rect.y + rect.height {
        for x in rect.x..rect.x + rect.width {
            if pixel(frame, x, y) == color {
                count += 1;
            }
        }
    }
    count
}

fn bbox_for_color(frame: &FrameBuffer, color: [u8; 4]) -> Option<Rect> {
    let mut min_x = i32::MAX;
    let mut min_y = i32::MAX;
    let mut max_x = -1;
    let mut max_y = -1;
    for y in 0..frame.height {
        for x in 0..frame.width {
            if pixel(frame, x, y) == color {
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if max_x < min_x {
        None
    } else {
        Some(Rect::new(min_x, min_y, max_x - min_x + 1, max_y - min_y + 1))
    }
}

fn solid_image(color: [u8; 4]) -> Rc<Image> {
    Rc::new(Image {
        format: "RGBA".into(),
        width: 64,
        height: 64,
        rgba: color.iter().copied().cycle().take(64 * 64 * 4).collect(),
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: Some(32),
        diagnostics: Vec::new(),
    })
}

fn save_view(page: usize, slot: u32, pending: SaveLoadPendingSave) -> SaveLoadView {
    SaveLoadView {
        mode: kaguya_native::system::SaveLoadMode::Save,
        tab: SaveLoadTab::Normal,
        page,
        dialog: Some(SaveLoadDialogKind::SaveConfirm),
        dialog_slot: Some(SaveLoadSlotView::empty(slot)),
        pending_slot: slot,
        pending_save: Some(pending),
        ..SaveLoadView::default()
    }
}

fn load_view(page: usize, slot: u32, slot_view: SaveLoadSlotView) -> SaveLoadView {
    SaveLoadView {
        mode: kaguya_native::system::SaveLoadMode::Load,
        tab: SaveLoadTab::Normal,
        page,
        dialog: Some(SaveLoadDialogKind::LoadConfirm),
        dialog_slot: Some(slot_view),
        pending_slot: slot,
        ..SaveLoadView::default()
    }
}

fn view_with_slot(
    dialog: SaveLoadDialogKind,
    tab: SaveLoadTab,
    mode: kaguya_native::system::SaveLoadMode,
    page: usize,
    slot_view: SaveLoadSlotView,
) -> SaveLoadView {
    SaveLoadView {
        mode,
        tab,
        page,
        dialog: Some(dialog),
        pending_slot: slot_view.slot,
        dialog_slot: Some(slot_view),
        ..SaveLoadView::default()
    }
}

fn filled_slot(slot: u32, title: &str, date: &str, thumbnail_path: Option<PathBuf>) -> SaveLoadSlotView {
    SaveLoadSlotView {
        slot,
        exists: true,
        error: None,
        title: title.into(),
        comment: String::new(),
        date: date.into(),
        is_new: false,
        thumbnail_path,
    }
}

// ---------------------------------------------------------------------------
// 1. Glyph geometry, twins, values and quick/auto badge replacement

#[test]
fn confirm_glyph_positions_values_twins_and_quick_auto_badges() {
    let tmp = TempDir::new("r41_glyphs");
    let fixture = write_confirm_fixture(&tmp, "glyphs", true);
    let pack = confirm_pack(None, json!({}));
    let mut screen = build_screen(&fixture.game, &pack);

    // SaveConfirm: page 50 -> %04d "0050" -> rightmost 3 digits "050";
    // slot 3, pending date/time 26/12/27 22:41.
    let view = save_view(
        49,
        3,
        SaveLoadPendingSave {
            date: "26/12/27 22:41".into(),
            caption: String::new(),
            title: String::new(),
            comment: String::new(),
            preview: None,
        },
    );
    let frame = render_view(&mut screen, &fixture.game, &view);
    let page_digits = [('0', 0u8), ('5', 5), ('0', 0)];
    for (index, (_, digit)) in page_digits.iter().enumerate() {
        let pos = SAVE_LOAD_CONFIRM_PAGE_POSITIONS[index];
        assert_eq!(
            pixel(&frame, pos[0], pos[1]),
            page_color(false, *digit),
            "PAGE glyph {index} position/twin/value mismatch"
        );
    }
    assert_eq!(
        pixel(
            &frame,
            SAVE_LOAD_CONFIRM_SLOT_POSITION[0],
            SAVE_LOAD_CONFIRM_SLOT_POSITION[1]
        ),
        index_color(false, 3)
    );
    let expected_date = ['2', '6', '/', '1', '2', '/', '2', '7'];
    for (index, ch) in expected_date.iter().enumerate() {
        let pos = SAVE_LOAD_CONFIRM_DATE_POSITIONS[index];
        let expected = if *ch == '/' {
            slash_color(false)
        } else {
            date_color(false, ch.to_digit(10).unwrap() as u8)
        };
        assert_eq!(pixel(&frame, pos[0], pos[1]), expected, "DATE glyph {index}");
    }
    // Slash sprites sit 2 px above digits; verify explicit local positions.
    assert_eq!(
        SAVE_LOAD_CONFIRM_DATE_POSITIONS[2],
        [378 + 145, 116 + 137]
    );
    assert_eq!(
        SAVE_LOAD_CONFIRM_DATE_POSITIONS[3],
        [378 + 158, 116 + 139]
    );
    let expected_time = ['2', '2', ':', '4', '1'];
    for (index, ch) in expected_time.iter().enumerate() {
        let pos = SAVE_LOAD_CONFIRM_TIME_POSITIONS[index];
        let expected = if *ch == ':' {
            colon_color(false)
        } else {
            time_color(false, ch.to_digit(10).unwrap() as u8)
        };
        assert_eq!(pixel(&frame, pos[0], pos[1]), expected, "TIME glyph {index}");
    }
    assert_eq!(
        SAVE_LOAD_CONFIRM_TIME_POSITIONS[2],
        [378 + 170, 116 + 182]
    );
    assert_eq!(
        SAVE_LOAD_CONFIRM_TIME_POSITIONS[3],
        [378 + 185, 116 + 178]
    );
    // No load-twin glyph colors may appear in a save-family dialog.
    for digit in 0..10u8 {
        for color in [
            page_color(true, digit),
            date_color(true, digit),
            time_color(true, digit),
        ] {
            assert_eq!(
                bbox_for_color(&frame, color),
                None,
                "load twin color {color:?} leaked into save dialog"
            );
        }
    }
    // PAGE glyphs stay within their 20x28 destination boxes.
    let page_rects: Vec<Rect> = (0..3)
        .map(|i| {
            let p = SAVE_LOAD_CONFIRM_PAGE_POSITIONS[i];
            Rect::new(p[0], p[1], 20, 28)
        })
        .collect();
    for digit in [0u8, 5] {
        let color = page_color(false, digit);
        for y in 0..frame.height {
            for x in 0..frame.width {
                if pixel(&frame, x, y) == color {
                    assert!(
                        page_rects.iter().any(|r| x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height),
                        "PAGE glyph color outside destination boxes at ({x},{y})"
                    );
                }
            }
        }
    }

    // LoadConfirm: stored metadata/date, L glyph twins on lavender frame.
    let load = load_view(
        0,
        8,
        filled_slot(8, "", "23/05/17 09:42", None),
    );
    let load_frame = render_view(&mut screen, &fixture.game, &load);
    let expected_load_date = ['2', '3', '/', '0', '5', '/', '1', '7'];
    for (index, ch) in expected_load_date.iter().enumerate() {
        let pos = SAVE_LOAD_CONFIRM_DATE_POSITIONS[index];
        let expected = if *ch == '/' {
            slash_color(true)
        } else {
            date_color(true, ch.to_digit(10).unwrap() as u8)
        };
        assert_eq!(pixel(&load_frame, pos[0], pos[1]), expected);
    }
    for (index, ch) in ['0', '9', ':', '4', '2'].iter().enumerate() {
        let pos = SAVE_LOAD_CONFIRM_TIME_POSITIONS[index];
        let expected = if *ch == ':' {
            colon_color(true)
        } else {
            time_color(true, ch.to_digit(10).unwrap() as u8)
        };
        assert_eq!(pixel(&load_frame, pos[0], pos[1]), expected);
    }
    assert_eq!(
        pixel(
            &load_frame,
            SAVE_LOAD_CONFIRM_SLOT_POSITION[0],
            SAVE_LOAD_CONFIRM_SLOT_POSITION[1]
        ),
        index_color(true, 8)
    );
    // Load preview falls back to the load-theme placeholder; page digits are
    // still shown for normal load.
    assert_eq!(
        pixel(&load_frame, SAVE_LOAD_CONFIRM_PREVIEW_RECT.x, SAVE_LOAD_CONFIRM_PREVIEW_RECT.y),
        LOAD_PLACEHOLDER
    );
    for digit in 0..10u8 {
        for color in [
            page_color(false, digit),
            date_color(false, digit),
            time_color(false, digit),
        ] {
            assert_eq!(
                bbox_for_color(&load_frame, color),
                None,
                "save twin color {color:?} leaked into load dialog"
            );
        }
    }

    // QuickSaveConfirm: QUICK badge replaces PAGE digits; pending save data.
    let mut quick_save = save_view(
        0,
        1,
        SaveLoadPendingSave {
            date: "01/02/03 04:05".into(),
            caption: String::new(),
            title: String::new(),
            comment: String::new(),
            preview: None,
        },
    );
    quick_save.dialog = Some(SaveLoadDialogKind::QuickSaveConfirm);
    let quick_save_frame = render_view(&mut screen, &fixture.game, &quick_save);
    assert_eq!(
        pixel(
            &quick_save_frame,
            SAVE_LOAD_QUICK_BADGE_RECT.x,
            SAVE_LOAD_QUICK_BADGE_RECT.y
        ),
        QUICK_BADGE
    );
    assert_eq!(
        pixel(
            &quick_save_frame,
            SAVE_LOAD_QUICK_BADGE_RECT.x + 50,
            SAVE_LOAD_QUICK_BADGE_RECT.y + 18
        ),
        QUICK_BADGE
    );
    for digit in 0..10u8 {
        assert_eq!(
            bbox_for_color(&quick_save_frame, page_color(false, digit)),
            None,
            "PAGE digit color must not render when QUICK badge replaces PAGE"
        );
    }
    assert_eq!(
        pixel(&quick_save_frame, SAVE_LOAD_CONFIRM_DATE_POSITIONS[0][0], SAVE_LOAD_CONFIRM_DATE_POSITIONS[0][1]),
        date_color(false, 0)
    );

    // QuickLoadConfirm: quick badge + stored load data / L twins.
    let quick_load = view_with_slot(
        SaveLoadDialogKind::QuickLoadConfirm,
        SaveLoadTab::Quick,
        kaguya_native::system::SaveLoadMode::Load,
        0,
        filled_slot(2, "", "25/07/19 08:15", None),
    );
    let quick_load_frame = render_view(&mut screen, &fixture.game, &quick_load);
    assert_eq!(
        pixel(
            &quick_load_frame,
            SAVE_LOAD_QUICK_BADGE_RECT.x,
            SAVE_LOAD_QUICK_BADGE_RECT.y
        ),
        QUICK_BADGE
    );
    assert_eq!(
        pixel(&quick_load_frame, SAVE_LOAD_CONFIRM_DATE_POSITIONS[0][0], SAVE_LOAD_CONFIRM_DATE_POSITIONS[0][1]),
        date_color(true, 2)
    );
    for digit in 0..10u8 {
        assert_eq!(bbox_for_color(&quick_load_frame, page_color(true, digit)), None);
    }

    // Auto load uses the AUTO badge and stored auto-slot values.
    let auto_load = view_with_slot(
        SaveLoadDialogKind::LoadConfirm,
        SaveLoadTab::Auto,
        kaguya_native::system::SaveLoadMode::Load,
        0,
        filled_slot(8, "", "25/07/19 08:15", None),
    );
    let auto_frame = render_view(&mut screen, &fixture.game, &auto_load);
    assert_eq!(
        pixel(
            &auto_frame,
            SAVE_LOAD_QUICK_BADGE_RECT.x,
            SAVE_LOAD_QUICK_BADGE_RECT.y
        ),
        AUTO_BADGE
    );
    assert_eq!(
        pixel(
            &auto_frame,
            SAVE_LOAD_CONFIRM_SLOT_POSITION[0],
            SAVE_LOAD_CONFIRM_SLOT_POSITION[1]
        ),
        index_color(true, 8)
    );
    for digit in 0..10u8 {
        assert_eq!(bbox_for_color(&auto_frame, page_color(true, digit)), None);
    }
}

// ---------------------------------------------------------------------------
// 2. Preview cover/crop, original BM

fn fill_half(frame: &mut FrameBuffer, x: i32, y: i32, w: i32, h: i32, color: [u8; 4]) {
    frame.fill_rect(x, y, w, h, color);
}

#[test]
fn confirm_preview_cover_crop_placeholders_and_missing_fallback() {
    let tmp = TempDir::new("r41_preview");
    let fixture = write_confirm_fixture(&tmp, "preview", true);
    let pack = confirm_pack(None, json!({}));
    let mut screen = build_screen(&fixture.game, &pack);
    fs::create_dir_all(&fixture.save_dir).unwrap();

    // Synthetic 1280x720 sidecar: quadrant colours, cropped edge bands and a
    // centre marker. Cover+crop removes the horizontal edge bands and fills
    // the full 294x166 preview rectangle with no white margins.
    let png_path = fixture.save_dir.join("slot_0001.png");
    let red = [220, 40, 40, 255];
    let green = [40, 220, 40, 255];
    let blue = [40, 40, 220, 255];
    let yellow = [220, 220, 40, 255];
    let magenta = [255, 0, 255, 255];
    let cyan = [0, 255, 255, 255];
    let center_marker = [255, 128, 0, 255];
    {
        let mut fb = FrameBuffer::new(1280, 720).unwrap();
        fill_half(&mut fb, 0, 0, 640, 360, red);
        fill_half(&mut fb, 640, 0, 640, 360, green);
        fill_half(&mut fb, 0, 360, 640, 360, blue);
        fill_half(&mut fb, 640, 360, 640, 360, yellow);
        fill_half(&mut fb, 0, 0, 3, 720, magenta);
        fill_half(&mut fb, 1277, 0, 3, 720, cyan);
        fill_half(&mut fb, 600, 320, 80, 80, center_marker);
        fb.to_png(&png_path).unwrap();
    }
    let load = load_view(
        0,
        1,
        filled_slot(1, "", "26/12/27 22:41", Some(png_path.clone())),
    );
    let frame = render_view(&mut screen, &fixture.game, &load);
    let r = SAVE_LOAD_CONFIRM_PREVIEW_RECT;
    assert_eq!(pixel(&frame, r.x, r.y), red);
    assert_eq!(pixel(&frame, r.x + r.width - 1, r.y), green);
    assert_eq!(pixel(&frame, r.x, r.y + r.height - 1), blue);
    assert_eq!(
        pixel(&frame, r.x + r.width - 1, r.y + r.height - 1),
        yellow
    );
    assert_eq!(
        pixel(&frame, r.x + r.width / 2, r.y + r.height / 2),
        center_marker,
        "centre marker should map to the preview centre"
    );
    for y in r.y..r.y + r.height {
        for x in r.x..r.x + r.width {
            let px = pixel(&frame, x, y);
            assert_ne!(px, magenta, "left crop band should be removed");
            assert_ne!(px, cyan, "right crop band should be removed");
            assert_ne!(px, WHITE, "no white margin/bar inside preview");
        }
    }

    // 294x166 original BMP is drawn 1:1 (orientation + exact pixel mapping).
    let bmp_path = fixture.save_dir.join("original_thumb.bmp");
    let mut rows = rows_solid(294, 166, [80, 80, 80, 255]);
    rows[0][0] = [1, 2, 3, 255];
    rows[0][293] = [4, 5, 6, 255];
    rows[165][0] = [7, 8, 9, 255];
    rows[165][293] = [10, 11, 12, 255];
    rows[83][147] = [13, 14, 15, 255];
    fs::write(
        &bmp_path,
        build_bmp(294, 166, &rows, 24, false, None, 0, b""),
    )
    .unwrap();
    let load_bmp = load_view(
        0,
        1,
        filled_slot(1, "", "26/12/27 22:41", Some(bmp_path)),
    );
    let bmp_frame = render_view(&mut screen, &fixture.game, &load_bmp);
    assert_eq!(pixel(&bmp_frame, r.x, r.y), [1, 2, 3, 255]);
    assert_eq!(pixel(&bmp_frame, r.x + 293, r.y), [4, 5, 6, 255]);
    assert_eq!(pixel(&bmp_frame, r.x, r.y + 165), [7, 8, 9, 255]);
    assert_eq!(
        pixel(&bmp_frame, r.x + 293, r.y + 165),
        [10, 11, 12, 255]
    );
    assert_eq!(
        pixel(&bmp_frame, r.x + 147, r.y + 83),
        [13, 14, 15, 255]
    );

    // Save with no pending capture uses the save-theme placeholder (無地).
    let save = save_view(
        0,
        1,
        SaveLoadPendingSave {
            date: "26/12/27 22:41".into(),
            caption: String::new(),
            title: String::new(),
            comment: String::new(),
            preview: None,
        },
    );
    let save_frame = render_view(&mut screen, &fixture.game, &save);
    for (x, y) in [(r.x, r.y), (r.x + r.width - 1, r.y + r.height - 1), (r.x + 100, r.y + 80)] {
        assert_eq!(pixel(&save_frame, x, y), SAVE_PLACEHOLDER);
    }
    assert_eq!(count_color_in_rect(&save_frame, r, SAVE_PLACEHOLDER), (294 * 166) as usize);

    // Load with missing/corrupt thumbnail uses the load-theme placeholder.
    let corrupt_path = fixture.save_dir.join("corrupt.png");
    fs::write(&corrupt_path, b"not an image").unwrap();
    let load_missing = load_view(
        0,
        1,
        filled_slot(1, "", "26/12/27 22:41", Some(corrupt_path)),
    );
    let load_missing_frame = render_view(&mut screen, &fixture.game, &load_missing);
    assert_eq!(count_color_in_rect(&load_missing_frame, r, LOAD_PLACEHOLDER), (294 * 166) as usize);

    // Save/Overwrite preview the pending new capture, never the old thumbnail.
    let pending_preview = solid_image(PENDING_PREVIEW);
    let mut overwrite = view_with_slot(
        SaveLoadDialogKind::OverwriteConfirm,
        SaveLoadTab::Normal,
        kaguya_native::system::SaveLoadMode::Save,
        0,
        filled_slot(1, "Old", "11/11/11 11:11", Some(png_path.clone())),
    );
    overwrite.pending_save = Some(SaveLoadPendingSave {
        date: "26/12/27 22:41".into(),
        caption: String::new(),
        title: String::new(),
        comment: String::new(),
        preview: Some(pending_preview.clone()),
    });
    let overwrite_frame = render_view(&mut screen, &fixture.game, &overwrite);
    assert_eq!(count_color_in_rect(&overwrite_frame, r, PENDING_PREVIEW), (294 * 166) as usize);
    assert_eq!(count_color_in_rect(&overwrite_frame, r, red), 0);

    // Missing thumbnail AND missing placeholder: leave the frame's white
    // preview rectangle untouched and emit a diagnostic.
    let tmp_missing = TempDir::new("r41_preview_missing");
    let no_placeholder = write_confirm_fixture(&tmp_missing, "missing", false);
    let mut missing_screen = build_screen(&no_placeholder.game, &pack);
    let missing_view = load_view(0, 1, filled_slot(1, "", "26/12/27 22:41", None));
    let missing_frame = render_view(&mut missing_screen, &no_placeholder.game, &missing_view);
    assert_eq!(count_color_in_rect(&missing_frame, r, WHITE), (294 * 166) as usize);
    let diagnostics = missing_screen.drain_diagnostics();
    assert!(
        diagnostics
            .iter()
            .any(|d| d.code == "save_load.confirm_preview_missing"),
        "expected missing-preview diagnostic, got {:?}",
        diagnostics.iter().map(|d| d.code.as_str()).collect::<Vec<_>>()
    );
}

// ---------------------------------------------------------------------------
// 3. Caption layout, truncation/trimming, colours and clipping

#[test]
fn confirm_caption_truncation_colors_lines_and_clip() {
    assert!(confirm_caption_lines("").is_empty());
    let forty = "A".repeat(40);
    assert_eq!(confirm_caption_lines(&forty), vec![forty.clone()]);
    let forty_one = format!("{}B", "A".repeat(40));
    let overflow = confirm_caption_lines(&forty_one);
    assert_eq!(overflow.len(), 1);
    assert_eq!(overflow[0], format!("{}…", "A".repeat(39)));
    assert_eq!(overflow[0].chars().count(), 40);

    let twenty_cjk = "あ".repeat(20);
    assert_eq!(confirm_caption_lines(&twenty_cjk), vec![twenty_cjk]);
    let twenty_one_cjk = "あ".repeat(21);
    let cjk_overflow = confirm_caption_lines(&twenty_one_cjk);
    assert_eq!(cjk_overflow[0], format!("{}…", "あ".repeat(19)));
    assert_eq!(confirm_caption_column_width('A'), 1);
    assert_eq!(confirm_caption_column_width('あ'), 2);

    assert_eq!(
        confirm_caption_lines("one\r\ntwo"),
        vec!["one".to_string(), "two".to_string()]
    );
    // CR is ignored by the renderer; LF is the explicit line break.
    assert_eq!(confirm_caption_lines("one\rtwo"), vec!["onetwo".to_string()]);
    assert_eq!(
        confirm_caption_lines("one\ntwo\nthree"),
        vec!["one".to_string(), "two".to_string()]
    );
    let exact_mixed = format!("{}あ", "A".repeat(38));
    assert_eq!(confirm_caption_lines(&exact_mixed), vec![exact_mixed]);
    let overflow_mixed = format!("{}あ", "A".repeat(39));
    assert_eq!(
        confirm_caption_lines(&overflow_mixed),
        vec![format!("{}…", "A".repeat(38))]
    );

    let tmp = TempDir::new("r41_caption");
    let fixture = write_confirm_fixture(&tmp, "caption", true);
    let pack = confirm_pack(None, json!({}));
    let mut screen = build_screen(&fixture.game, &pack);
    let clip = SAVE_LOAD_CONFIRM_CAPTION_CLIP_RECT;
    let save_color = SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR;
    let load_color = SAVE_LOAD_CONFIRM_CAPTION_LOAD_COLOR;

    // Origin, left alignment, save fill colour and no glyphs outside pill.
    let save = save_view(
        0,
        1,
        SaveLoadPendingSave {
            date: "26/12/27 22:41".into(),
            caption: "HH".into(),
            title: String::new(),
            comment: String::new(),
            preview: None,
        },
    );
    let frame = render_view(&mut screen, &fixture.game, &save);
    assert_eq!(pixel(&frame, 435, 393), save_color);
    let bbox = bbox_for_color(&frame, save_color).expect("save caption pixels");
    assert_eq!(bbox.x, 435);
    assert_eq!(bbox.y, 393);
    assert_eq!(count_color_in_rect(&frame, Rect::new(0, 0, 1280, 720), load_color), 0);
    for y in 0..720 {
        for x in 0..1280 {
            if pixel(&frame, x, y) == save_color {
                assert!(
                    x >= clip.x
                        && x < clip.x + clip.width
                        && y >= clip.y
                        && y < clip.y + clip.height,
                    "caption pixel outside pill clip at ({x},{y})"
                );
            }
        }
    }

    // Load family uses the blue-purple fill colour and stored title.
    let load = load_view(
        0,
        1,
        filled_slot(1, "HH", "26/12/27 22:41", None),
    );
    let load_frame = render_view(&mut screen, &fixture.game, &load);
    assert_eq!(pixel(&load_frame, 435, 393), load_color);
    assert_eq!(count_color_in_rect(&load_frame, Rect::new(0, 0, 1280, 720), save_color), 0);
    assert!(count_color_in_rect(&load_frame, clip, load_color) > 0);

    // Empty caption draws nothing (pill stays white).
    let empty_save = save_view(
        0,
        1,
        SaveLoadPendingSave {
            date: "26/12/27 22:41".into(),
            caption: String::new(),
            title: String::new(),
            comment: String::new(),
            preview: None,
        },
    );
    let empty_frame = render_view(&mut screen, &fixture.game, &empty_save);
    assert_eq!(count_color_in_rect(&empty_frame, clip, save_color), 0);
    let empty_load = load_view(0, 1, filled_slot(1, "", "26/12/27 22:41", None));
    let empty_load_frame = render_view(&mut screen, &fixture.game, &empty_load);
    assert_eq!(count_color_in_rect(&empty_load_frame, clip, load_color), 0);

    // Two explicit lines with ~21 px pitch; long ASCII lines shrink in the
    // fallback font so the 40-column layout fits inside the pill.
    let two_lines = format!("{}\n{}", "A".repeat(40), "B".repeat(40));
    let two_save = save_view(
        0,
        1,
        SaveLoadPendingSave {
            date: "26/12/27 22:41".into(),
            caption: two_lines,
            title: String::new(),
            comment: String::new(),
            preview: None,
        },
    );
    let two_frame = render_view(&mut screen, &fixture.game, &two_save);
    let mut rows_with_text = Vec::new();
    for y in clip.y..clip.y + clip.height {
        if (clip.x..clip.x + clip.width).any(|x| pixel(&two_frame, x, y) == save_color) {
            rows_with_text.push(y);
        }
    }
    assert!(!rows_with_text.is_empty());
    let first_band: Vec<i32> = rows_with_text.iter().copied().filter(|y| *y < 405).collect();
    let second_start = 414;
    assert!(
        rows_with_text.contains(&second_start),
        "second caption line at y={second_start}"
    );
    assert_eq!(*first_band.first().unwrap(), 393);
    assert_eq!(second_start, 414, "line pitch should be 21 logical px");
    for y in 0..720 {
        for x in 0..1280 {
            if pixel(&two_frame, x, y) == save_color {
                assert!(
                    x >= clip.x
                        && x < clip.x + clip.width
                        && y >= clip.y
                        && y < clip.y + clip.height,
                    "two-line caption escaped pill clip at ({x},{y})"
                );
            }
        }
    }

    // A third explicit line is dropped without adding an ellipsis to line 2;
    // the robust clip rect never leaks caption pixels into the pill border.
    let three_save = save_view(
        0,
        1,
        SaveLoadPendingSave {
            date: "26/12/27 22:41".into(),
            caption: "A\nB\nC".into(),
            title: String::new(),
            comment: String::new(),
            preview: None,
        },
    );
    let three_frame = render_view(&mut screen, &fixture.game, &three_save);
    let three_bbox = bbox_for_color(&three_frame, save_color).expect("three-line caption");
    assert!(three_bbox.y + three_bbox.height <= 435);
    assert_eq!(count_color_in_rect(&three_frame, clip, save_color), count_color_in_rect(&three_frame, Rect::new(0, 0, 1280, 720), save_color));
}

// ---------------------------------------------------------------------------
// 4. Per-dialog data binding and overlay-mode invariance

#[test]
fn confirm_dialog_data_binding_and_overlay_modes() {
    let tmp = TempDir::new("r41_binding");
    let fixture = write_confirm_fixture(&tmp, "binding", true);
    let pack = confirm_pack(None, json!({}));
    let mut screen = build_screen(&fixture.game, &pack);
    fs::create_dir_all(&fixture.save_dir).unwrap();
    let stored_path = fixture.save_dir.join("stored.png");
    {
        let mut fb = FrameBuffer::new(294, 166).unwrap();
        fb.clear(STORED_PREVIEW);
        fb.to_png(&stored_path).unwrap();
    }
    let old_path = fixture.save_dir.join("old.png");
    {
        let mut fb = FrameBuffer::new(294, 166).unwrap();
        fb.clear(OLD_PREVIEW);
        fb.to_png(&old_path).unwrap();
    }
    let preview = SAVE_LOAD_CONFIRM_PREVIEW_RECT;

    // SaveConfirm empty slot: page/slot from current selection; pending new
    // timestamp/caption/capture. Slot metadata is empty and must not blank it.
    let save = save_view(
        2,
        3,
        SaveLoadPendingSave {
            date: "26/12/27 22:41".into(),
            caption: "New Save".into(),
            title: String::new(),
            comment: String::new(),
            preview: Some(solid_image(PENDING_PREVIEW)),
        },
    );
    let save_frame = render_view(&mut screen, &fixture.game, &save);
    assert_eq!(pixel(&save_frame, SAVE_LOAD_CONFIRM_PAGE_POSITIONS[0][0], SAVE_LOAD_CONFIRM_PAGE_POSITIONS[0][1]), page_color(false, 0));
    assert_eq!(pixel(&save_frame, SAVE_LOAD_CONFIRM_PAGE_POSITIONS[1][0], SAVE_LOAD_CONFIRM_PAGE_POSITIONS[1][1]), page_color(false, 0));
    assert_eq!(pixel(&save_frame, SAVE_LOAD_CONFIRM_PAGE_POSITIONS[2][0], SAVE_LOAD_CONFIRM_PAGE_POSITIONS[2][1]), page_color(false, 3));
    assert_eq!(pixel(&save_frame, SAVE_LOAD_CONFIRM_SLOT_POSITION[0], SAVE_LOAD_CONFIRM_SLOT_POSITION[1]), index_color(false, 3));
    assert_eq!(count_color_in_rect(&save_frame, preview, PENDING_PREVIEW), (294 * 166) as usize);
    assert_eq!(
        pixel(&save_frame, SAVE_LOAD_CONFIRM_DATE_POSITIONS[0][0], SAVE_LOAD_CONFIRM_DATE_POSITIONS[0][1]),
        date_color(false, 2)
    );
    assert!(count_color_in_rect(&save_frame, SAVE_LOAD_CONFIRM_CAPTION_CLIP_RECT, SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR) > 0);

    // OverwriteConfirm on a filled slot: all fields use pending new data, not
    // the old slot's date/title/thumbnail.
    let mut overwrite = view_with_slot(
        SaveLoadDialogKind::OverwriteConfirm,
        SaveLoadTab::Normal,
        kaguya_native::system::SaveLoadMode::Save,
        0,
        filled_slot(4, "OLD TITLE LONG", "11/11/11 11:11", Some(old_path.clone())),
    );
    overwrite.pending_save = Some(SaveLoadPendingSave {
        date: "23/05/17 09:42".into(),
        caption: "N".into(),
        title: String::new(),
        comment: String::new(),
        preview: Some(solid_image(PENDING_PREVIEW)),
    });
    let overwrite_frame = render_view(&mut screen, &fixture.game, &overwrite);
    assert_eq!(count_color_in_rect(&overwrite_frame, preview, PENDING_PREVIEW), (294 * 166) as usize);
    assert_eq!(count_color_in_rect(&overwrite_frame, preview, OLD_PREVIEW), 0);
    let expected_overwrite_date = ['2', '3', '/', '0', '5', '/', '1', '7'];
    for (index, ch) in expected_overwrite_date.iter().enumerate() {
        let p = SAVE_LOAD_CONFIRM_DATE_POSITIONS[index];
        let expected = if *ch == '/' {
            slash_color(false)
        } else {
            date_color(false, ch.to_digit(10).unwrap() as u8)
        };
        assert_eq!(pixel(&overwrite_frame, p[0], p[1]), expected);
    }
    let caption_bbox = bbox_for_color(&overwrite_frame, SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR)
        .expect("pending caption pixels");
    assert!(caption_bbox.x >= 435 && caption_bbox.x + caption_bbox.width <= 470, "old long caption must not be used; bbox={caption_bbox:?}");
    assert_eq!(
        pixel(&overwrite_frame, SAVE_LOAD_CONFIRM_SLOT_POSITION[0], SAVE_LOAD_CONFIRM_SLOT_POSITION[1]),
        index_color(false, 4)
    );

    // LoadConfirm on filled slot: stored date/title/thumbnail win even when
    // pending-save data is present in the view.
    let mut load = load_view(
        0,
        5,
        filled_slot(5, "S", "24/06/18 10:30", Some(stored_path.clone())),
    );
    load.pending_save = Some(SaveLoadPendingSave {
        date: "99/99/99 11:11".into(),
        caption: "PENDING PENDING PENDING".into(),
        title: String::new(),
        comment: String::new(),
        preview: Some(solid_image(OLD_PREVIEW)),
    });
    let load_frame = render_view(&mut screen, &fixture.game, &load);
    assert_eq!(count_color_in_rect(&load_frame, preview, STORED_PREVIEW), (294 * 166) as usize);
    assert_eq!(count_color_in_rect(&load_frame, preview, OLD_PREVIEW), 0);
    let expected_stored_date = ['2', '4', '/', '0', '6', '/', '1', '8'];
    for (index, ch) in expected_stored_date.iter().enumerate() {
        let p = SAVE_LOAD_CONFIRM_DATE_POSITIONS[index];
        let expected = if *ch == '/' {
            slash_color(true)
        } else {
            date_color(true, ch.to_digit(10).unwrap() as u8)
        };
        assert_eq!(pixel(&load_frame, p[0], p[1]), expected);
    }
    let stored_caption_bbox = bbox_for_color(&load_frame, SAVE_LOAD_CONFIRM_CAPTION_LOAD_COLOR)
        .expect("stored caption pixels");
    assert!(stored_caption_bbox.x >= 435 && stored_caption_bbox.x + stored_caption_bbox.width <= 470, "pending caption must not be used on load; bbox={stored_caption_bbox:?}");

    // QuickLoad/Auto load also bind stored slot values + theme badge.
    let quick_view = view_with_slot(
        SaveLoadDialogKind::QuickLoadConfirm,
        SaveLoadTab::Quick,
        kaguya_native::system::SaveLoadMode::Load,
        0,
        filled_slot(1, "Q", "20/01/02 03:04", Some(stored_path.clone())),
    );
    let quick_frame = render_view(&mut screen, &fixture.game, &quick_view);
    assert_eq!(pixel(&quick_frame, SAVE_LOAD_QUICK_BADGE_RECT.x, SAVE_LOAD_QUICK_BADGE_RECT.y), QUICK_BADGE);
    assert_eq!(count_color_in_rect(&quick_frame, preview, STORED_PREVIEW), (294 * 166) as usize);
    assert_eq!(pixel(&quick_frame, SAVE_LOAD_CONFIRM_DATE_POSITIONS[0][0], SAVE_LOAD_CONFIRM_DATE_POSITIONS[0][1]), date_color(true, 2));

    // Dynamic content renders unchanged in every overlay mode; only heading
    // and permitted button/badge label roles are affected by the overlay.
    let view = save_view(
        0,
        2,
        SaveLoadPendingSave {
            date: "26/12/27 22:41".into(),
            caption: "Overlay Caption".into(),
            title: String::new(),
            comment: String::new(),
            preview: Some(solid_image(PENDING_PREVIEW)),
        },
    );
    let labels = json!({
        "confirm_heading_save": "Translated Save",
        "confirm_heading_overwrite": "Translated Overwrite",
        "confirm_heading_load": "Translated Load",
        "confirm_save": "Save",
        "confirm_save_cancel": "Cancel",
        "confirm_load": "Load",
        "confirm_load_cancel": "Cancel",
        "confirm_quick_badge": "QUICK",
        "confirm_auto_badge": "AUTO"
    });
    let modes = ["off", "overrides", "on", "auto"];
    let mut reference: Option<FrameBuffer> = None;
    for mode in modes {
        let mut mode_screen = build_screen(
            &fixture.game,
            &confirm_pack(Some(mode), labels.clone()),
        );
        let rendered = render_view(&mut mode_screen, &fixture.game, &view);
        // Dynamic regions must contain the same pixels in every mode.
        let regions = [
            preview,
            SAVE_LOAD_CONFIRM_CAPTION_CLIP_RECT,
            Rect::new(SAVE_LOAD_CONFIRM_PAGE_POSITIONS[0][0], SAVE_LOAD_CONFIRM_PAGE_POSITIONS[0][1], 74, 28),
            Rect::new(SAVE_LOAD_CONFIRM_SLOT_POSITION[0], SAVE_LOAD_CONFIRM_SLOT_POSITION[1], 22, 34),
            Rect::new(497, 254, 112, 40),
            Rect::new(495, 293, 115, 25),
        ];
        assert_eq!(count_color_in_rect(&rendered, preview, PENDING_PREVIEW), (294 * 166) as usize, "preview missing in mode {mode}");
        assert!(count_color_in_rect(&rendered, SAVE_LOAD_CONFIRM_CAPTION_CLIP_RECT, SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR) > 0, "caption missing in mode {mode}");
        // Static body marker is never cleaned/translated.
        assert_eq!(pixel(&rendered, 378 + 20, 116 + 90), STATIC_BODY_MARKER, "body marker changed in mode {mode}");
        if let Some(reference) = reference.as_ref() {
            for rect in regions {
                for y in rect.y..rect.y + rect.height {
                    for x in rect.x..rect.x + rect.width {
                        assert_eq!(
                            pixel(&rendered, x, y),
                            pixel(reference, x, y),
                            "dynamic pixel changed in overlay mode {mode} at ({x},{y})"
                        );
                    }
                }
            }
        } else {
            reference = Some(rendered);
        }
    }
}

// ---------------------------------------------------------------------------
// 5. App wiring: OverwriteConfirm previews pending new data, not old slot

#[test]
fn app_overwrite_confirm_uses_pending_new_caption_date_and_capture() {
    let tmp = TempDir::new("r41_app_binding");
    let fixture = write_confirm_fixture(&tmp, "app_binding", true);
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
    let save_store = SaveStore::new(&fixture.dir, Some(&fixture.save_dir));
    let old_thumb = FrameBuffer::new_with_clear(294, 166, OLD_PREVIEW).unwrap();
    let old_metadata = SlotMetadata {
        slot: 1,
        title: "OLD OLD LONG TITLE".into(),
        comment: None,
        date: "11/11/11 11:11".into(),
        place: None,
        script_index: None,
        script_name: None,
        pc: None,
        position: None,
        tick: 0,
        time: 0.0,
        thumbnail: None,
        save_point: None,
    };
    save_store
        .save_slot_family_v58(
            SlotFamily::Normal,
            1,
            &runtime.snapshot(),
            old_metadata,
            None,
            Some(&old_thumb),
        )
        .unwrap();

    let runtime = runtime;
    let pack = confirm_pack(None, json!({}));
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
            show_title_menu: false,
            ui_pack: Some(pack),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    app.present_frame().unwrap();
    let injected_epoch: i64 = 1_709_528_760; // 2024-03-04 05:06 UTC
    app.set_wall_clock_epoch(Some(injected_epoch));
    app.runtime.vm.current_text = None;
    app.runtime.vm.last_message_body = None;
    app.runtime.vm.save_metadata = json!({"title": "NEW", "point_value": null});
    app.runtime.vm.vars.set_variable(ScriptVariable::Month, 26).unwrap();
    app.runtime.vm.vars.set_variable(ScriptVariable::Date, 12).unwrap();
    app.runtime.vm.vars.set(44, 27).unwrap();
    app.runtime
        .vm
        .vars
        .set_variable(ScriptVariable::Time, 22 * 60 + 41)
        .unwrap();
    app.open_system_page(SystemPage::Save, 0);
    app.present_frame().unwrap();
    let card0 = app
        .last_save_load_hits
        .iter()
        .find(|hit| hit.index == SAVE_LOAD_HIT_CARD_BASE)
        .expect("card 0 hit")
        .rect;
    click_hit_center(&mut app, card0);
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    app.present_frame().unwrap();
    let frame = app.last_frame.clone().unwrap();
    let preview = SAVE_LOAD_CONFIRM_PREVIEW_RECT;
    assert_eq!(
        count_color_in_rect(&frame, preview, OLD_PREVIEW),
        0,
        "overwrite dialog must not preview the old slot thumbnail"
    );
    // The synthetic scene is empty, so its capture is the opaque black screen.
    // A missing capture would show
    // SAVE_PLACEHOLDER, and an undrawn one the dialog art's white rectangle.
    assert_eq!(
        count_color_in_rect(&frame, preview, SAVE_PLACEHOLDER),
        0,
        "pending capture should fill the preview instead of the placeholder"
    );
    assert_eq!(
        count_color_in_rect(&frame, preview, [0, 0, 0, 255]),
        (294 * 166) as usize,
        "pending scene capture should fill the preview"
    );
    // Pending timestamp comes from the injected local wall clock, not the
    // distinct script date variables (26/12/27) or old slot date (11/11/11).
    let expected_date =
        kaguya_native::persistence::format_unix_timestamp_local(injected_epoch);
    let expected_first_digit = expected_date
        .chars()
        .next()
        .unwrap()
        .to_digit(10)
        .unwrap() as u8;
    assert_eq!(
        pixel(
            &frame,
            SAVE_LOAD_CONFIRM_DATE_POSITIONS[0][0],
            SAVE_LOAD_CONFIRM_DATE_POSITIONS[0][1]
        ),
        date_color(false, expected_first_digit),
        "overwrite dialog must show pending date, not old 11/11/11 or script vars"
    );
    // Pending caption "NEW" is short; old title would be much wider.
    let caption_bbox = bbox_for_color(&frame, SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR)
        .expect("pending overwrite caption");
    assert!(
        caption_bbox.x >= 435 && caption_bbox.width < 100,
        "overwrite dialog must show pending caption, not old title; bbox={caption_bbox:?}"
    );
}

// ---------------------------------------------------------------------------
// 6. Distinct left/right translated confirm button safe boxes

#[test]
fn confirm_buttons_translated_labels_use_distinct_left_right_safe_boxes() {
    let tmp = TempDir::new("r41_buttons");
    let fixture = write_confirm_fixture(&tmp, "buttons", true);
    let labels = json!({
        "confirm_save": "SAVELEFT",
        "confirm_save_cancel": "SAVERIGHT",
        "confirm_load": "LOADLEFT",
        "confirm_load_cancel": "LOADRIGHT"
    });
    let left_safe = Rect::new(456, 465, 157, 34);
    let right_safe = Rect::new(688, 465, 157, 34);
    let fill = [12u8, 34, 56, 255];

    for mode in ["on", "overrides"] {
        let pack = confirm_pack(Some(mode), labels.clone());
        let mut screen = build_screen(&fixture.game, &pack);
        let save = save_view(
            0,
            1,
            SaveLoadPendingSave {
                date: "26/12/27 22:41".into(),
                caption: String::new(),
                title: String::new(),
                comment: String::new(),
                preview: None,
            },
        );
        let load = load_view(
            0,
            1,
            filled_slot(1, "", "26/12/27 22:41", None),
        );
        for (name, view) in [("save", &save), ("load", &load)] {
            let frame = render_view(&mut screen, &fixture.game, view);
            let left_pixels = count_color_in_rect(&frame, left_safe, fill);
            let right_pixels = count_color_in_rect(&frame, right_safe, fill);
            assert!(
                left_pixels > 20,
                "{name}/{mode}: left confirm translated label missing (pixels={left_pixels})"
            );
            assert!(
                right_pixels > 20,
                "{name}/{mode}: right cancel translated label missing (pixels={right_pixels})"
            );
            // Labels must be clipped to their own safe boxes and not overlap.
            for y in 0..720 {
                for x in 0..1280 {
                    if pixel(&frame, x, y) == fill {
                        let in_left = x >= left_safe.x
                            && x < left_safe.x + left_safe.width
                            && y >= left_safe.y
                            && y < left_safe.y + left_safe.height;
                        let in_right = x >= right_safe.x
                            && x < right_safe.x + right_safe.width
                            && y >= right_safe.y
                            && y < right_safe.y + right_safe.height;
                        assert!(
                            in_left || in_right,
                            "{name}/{mode}: translated button label outside safe boxes at ({x},{y})"
                        );
                    }
                }
            }
            let left_bbox = {
                let mut min_x = i32::MAX;
                let mut min_y = i32::MAX;
                let mut max_x = -1;
                let mut max_y = -1;
                for y in left_safe.y..left_safe.y + left_safe.height {
                    for x in left_safe.x..left_safe.x + left_safe.width {
                        if pixel(&frame, x, y) == fill {
                            min_x = min_x.min(x);
                            min_y = min_y.min(y);
                            max_x = max_x.max(x);
                            max_y = max_y.max(y);
                        }
                    }
                }
                Rect::new(min_x, min_y, max_x - min_x + 1, max_y - min_y + 1)
            };
            let right_bbox = {
                let mut min_x = i32::MAX;
                let mut min_y = i32::MAX;
                let mut max_x = -1;
                let mut max_y = -1;
                for y in right_safe.y..right_safe.y + right_safe.height {
                    for x in right_safe.x..right_safe.x + right_safe.width {
                        if pixel(&frame, x, y) == fill {
                            min_x = min_x.min(x);
                            min_y = min_y.min(y);
                            max_x = max_x.max(x);
                            max_y = max_y.max(y);
                        }
                    }
                }
                Rect::new(min_x, min_y, max_x - min_x + 1, max_y - min_y + 1)
            };
            assert!(
                left_bbox.right() <= right_bbox.x,
                "{name}/{mode}: left/right translated label boxes overlap: {left_bbox:?} vs {right_bbox:?}"
            );
        }
    }
}
