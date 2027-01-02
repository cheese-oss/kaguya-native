#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::Path;
use std::rc::Rc;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::persistence::{SaveStore, SlotFamily, SlotMetadata};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::save_load::{SAVE_LOAD_HIT_CARD_BASE, SAVE_LOAD_HIT_DIALOG_ACCEPT};
use kaguya_native::sdl3::{InputEvent, Sdl, SyntheticSDL3, SDL_BUTTON_LEFT};
use kaguya_native::selection::*;
use kaguya_native::ui::{Rect, FULLSCREEN_BASE};
use kaguya_native::ui_labels::command_strip_expected_geometry;
use serde_json::{json, Value};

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

fn script_with_text(title: &str) -> Vec<u8> {
    let title_bytes = cp932(title);
    let title_payload = concat(&[vec![title_bytes.len() as u8], title_bytes]);
    build_script(
        &[
            set_inst(105, 123),
            instruction(0x15, &title_payload),
            instruction(0x07, &text_payload(0, 1)),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        3,
        Some(vec![0x50]),
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn write_save_game(
    tmp: &TempDir,
    name: &str,
    message: &MessageBuilder,
    script: &[u8],
) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = tmp.path.join(name);
    let save_dir = tmp.path.join(format!("{name}_saves"));
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.given_name = "SyntheticGiven".into();
    params.family_name = "SyntheticFamily".into();
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let assets = vec![AssetSpec::new("scr", "main.scr", script)];
    write_game_dir(&dir, &params, message, &assets);
    (dir, save_dir)
}

const SELECTION_BASE_COLOR: [u8; 4] = [10, 20, 30, 255];
const SELECTION_UNDERLAY_COLOR: [u8; 4] = [40, 50, 60, 166];
const SELECTION_HIDE_COLOR: [u8; 4] = [250, 250, 10, 255];

fn solid_rows(w: u32, h: u32, color: [u8; 4]) -> Rows {
    vec![vec![color; w as usize]; h as usize]
}

fn solid_ap2(rect: Rect, color: [u8; 4]) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        &solid_rows(rect.width as u32, rect.height as u32, color),
        24,
        b"",
    )
}

fn solid_ap(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    build_ap(width, height, &solid_rows(width, height, color), 24, b"")
}

fn solid_bmp(width: u32, height: u32, color: [u8; 4]) -> Vec<u8> {
    build_bmp(
        width as i32,
        height as i32,
        &solid_rows(width, height, color),
        24,
        false,
        None,
        0,
        b"",
    )
}

fn selection_card_state_color(role_index: usize, state: &str) -> [u8; 4] {
    let state_offset = match state {
        "on" => 0,
        "lock" => 1,
        "target" => 2,
        "click" => 3,
        _ => 4,
    };
    [
        40 + role_index as u8 * 17 + state_offset * 11,
        60 + state_offset * 40,
        80 + role_index as u8 * 5,
        255,
    ]
}

fn selection_branch_bg_color(page: usize) -> [u8; 4] {
    [
        20 + page as u8 * 45,
        40 + page as u8 * 20,
        80 + page as u8 * 30,
        102,
    ]
}

fn selection_branch_button_color(index: usize, state: &str) -> [u8; 4] {
    let offset = match state {
        "on" => 0,
        "target" => 1,
        "click" => 2,
        _ => 3,
    };
    [
        90 + index as u8 * 28 + offset * 10,
        110 + offset * 35,
        130 + index as u8 * 11,
        255,
    ]
}

fn selection_command_state_color(slot: usize, state: &str) -> [u8; 4] {
    let offset = match state {
        "on" => 0,
        "off" => 1,
        "target" => 2,
        "click" => 3,
        "range" => 4,
        "play" => 5,
        "play_off" => 6,
        "on2" => 7,
        "click2" => 8,
        _ => 9,
    };
    [
        25 + slot as u8 * 13 + offset * 9,
        35 + offset * 19,
        55 + slot as u8 * 7 + offset * 5,
        255,
    ]
}

fn selection_time_color(index: usize) -> [u8; 4] {
    match index {
        0 => [200, 30, 30, 255],
        1 => [30, 200, 30, 255],
        _ => [30, 30, 200, 255],
    }
}

fn selection_digit_color(digit: usize) -> [u8; 4] {
    [
        12 + digit as u8 * 23,
        30 + digit as u8 * 17,
        50 + digit as u8 * 11,
        255,
    ]
}

fn selection_icon_color(role: &str) -> [u8; 4] {
    match role {
        "a" => [230, 170, 50, 255],
        "b" => [80, 210, 110, 255],
        "c" => [210, 70, 90, 255],
        _ => [160, 110, 210, 255],
    }
}

fn selection_command_states_for_slot(slot: usize) -> &'static [&'static str] {
    match slot {
        4 => &[
            "on", "off", "target", "click", "range", "play", "on2", "click2",
        ],
        5 => &["on", "off", "target", "click", "range", "play", "play_off"],
        _ => &["on", "off", "target", "click", "range"],
    }
}

fn write_selection_save_game(
    tmp: &TempDir,
    name: &str,
    message: &MessageBuilder,
    script: &[u8],
) -> (std::path::PathBuf, std::path::PathBuf) {
    let dir = tmp.path.join(name);
    let save_dir = tmp.path.join(format!("{name}_saves"));
    let mut assets: Vec<AssetSpec> = Vec::new();
    assets.push(AssetSpec::new("scr", "main.scr", script));
    assets.push(AssetSpec::new(
        "vrm",
        "syn_base.bmp",
        &solid_bmp(1280, 720, SELECTION_BASE_COLOR),
    ));
    assets.push(AssetSpec::new(
        "vrm",
        "syn_underlay.ap2",
        &solid_ap2(SELECTION_COMMAND_UNDERLAY_RECT, SELECTION_UNDERLAY_COLOR),
    ));
    for state in ["on", "target", "click"] {
        let g = command_strip_expected_geometry("hide", state).unwrap();
        assets.push(AssetSpec::new(
            "vrm",
            &format!("extra_hide_{state}.ap2"),
            &solid_ap2(
                Rect::new(g.origin_x, g.origin_y, g.width, g.height),
                SELECTION_HIDE_COLOR,
            ),
        ));
    }
    let bg_order = [
        (3usize, "fourth"),
        (1, "second"),
        (0, "first"),
        (2, "third"),
    ];
    for (page, token) in bg_order {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_bg_{token}.ap2"),
            &solid_ap2(FULLSCREEN_BASE, selection_branch_bg_color(page)),
        ));
    }
    let card_roles: [(&str, Rect, usize); 9] = [
        ("syn_card_first_", SELECTION_CARD_RECTS[0], 0),
        ("syn_card_second_", SELECTION_CARD_RECTS[1], 1),
        ("syn_card_extra_", SELECTION_CARD_RECTS[2], 2),
        ("syn_card_third_", SELECTION_CARD_RECTS[3], 3),
        ("syn_card_fourth_", SELECTION_CARD_RECTS[4], 4),
        ("syn_card_left_", SELECTION_CARD_RECTS[5], 5),
        ("syn_card_right_", SELECTION_CARD_RECTS[8], 8),
        ("syn_action_explore_", SELECTION_CARD_RECTS[9], 9),
        ("syn_action_skip_", SELECTION_CARD_RECTS[10], 10),
    ];
    for (stem, rect, role_index) in card_roles {
        for state in ["on", "lock", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{stem}{state}.ap2"),
                &solid_ap2(rect, selection_card_state_color(role_index, state)),
            ));
        }
    }
    for (stem, role_index) in [("syn_mid_pre_", 6usize), ("syn_mid_", 7usize)] {
        for state in ["on", "lock", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{stem}{state}.ap2"),
                &solid_ap2(
                    SELECTION_CARD_RECTS[6],
                    selection_card_state_color(role_index, state),
                ),
            ));
        }
    }
    for (index, (role, rect)) in [
        ("syn_branch_info_", SELECTION_BRANCH_BUTTON_RECTS[0]),
        ("syn_branch_meeting_", SELECTION_BRANCH_BUTTON_RECTS[1]),
        ("syn_branch_close_", SELECTION_BRANCH_BUTTON_RECTS[2]),
    ]
    .iter()
    .enumerate()
    {
        for state in ["on", "target", "click"] {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("{role}{state}.ap2"),
                &solid_ap2(*rect, selection_branch_button_color(index, state)),
            ));
        }
    }
    for index in [2usize, 0, 1] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_time_{index}.ap2"),
            &solid_ap2(SELECTION_TIME_RECTS[index], selection_time_color(index)),
        ));
    }
    for digit in 0..10usize {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_{digit}.ap"),
            &solid_ap(49, 55, selection_digit_color(digit)),
        ));
    }
    for letter in ["a", "b", "c", "d"] {
        assets.push(AssetSpec::new(
            "vrm",
            &format!("syn_icon_{letter}.ap"),
            &solid_ap(48, 48, selection_icon_color(letter)),
        ));
    }
    for slot in 0..10usize {
        let role = if slot == 9 {
            "title"
        } else {
            SELECTION_COMMAND_SLOT_ROLES[slot]
        };
        for state in selection_command_states_for_slot(slot) {
            let g = command_strip_expected_geometry(role, state).unwrap();
            assets.push(AssetSpec::new(
                "vrm",
                &format!("syn_cmd_{role}_{state}.ap2"),
                &solid_ap2(
                    Rect::new(g.origin_x, g.origin_y, g.width, g.height),
                    selection_command_state_color(slot, state),
                ),
            ));
        }
    }
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.given_name = "SyntheticGiven".into();
    params.family_name = "SyntheticFamily".into();
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(&dir, &params, message, &assets);
    (dir, save_dir)
}

fn runtime_for(dir: &Path) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn build_app(runtime: HeadlessRuntime, save_dir: &Path) -> InteractiveApp {
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            show_title_menu: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn app_for(dir: &Path, save_dir: &Path) -> InteractiveApp {
    let mut app = build_app(runtime_for(dir), save_dir);
    app.logic_tick();
    app.present_frame().unwrap();
    app
}

fn click_center(app: &mut InteractiveApp, rect: Rect) {
    let x = (rect.x + rect.width / 2) as f32;
    let y = (rect.y + rect.height / 2) as f32;
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, x, y, None));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        x,
        y,
        None,
    ));
}

fn hit_rect(app: &InteractiveApp, index: i32) -> Rect {
    app.last_save_load_hits
        .iter()
        .find(|hit| hit.index == index)
        .unwrap_or_else(|| panic!("missing hit {index}: {:?}", app.last_save_load_hits))
        .rect
}

fn empty_message_fixture() -> MessageBuilder {
    let mut m = MessageBuilder::default();
    m.names = vec![cp932("Synthetic Speaker")];
    m.messages = vec![MessageItem::text("Synthetic body")];
    m.commands = vec![(0, vec![0])];
    m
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

fn first_differing_pixel(a: &FrameBuffer, b: &FrameBuffer) -> Option<(i32, i32)> {
    if a.width != b.width || a.height != b.height {
        return Some((0, 0));
    }
    for y in 0..a.height {
        for x in 0..a.width {
            if pixel(a, x, y) != pixel(b, x, y) {
                return Some((x, y));
            }
        }
    }
    None
}

fn decode_slot_thumbnail(app: &mut InteractiveApp, path: &Path) -> Rc<Image> {
    app.save_load_screen
        .as_mut()
        .expect("stylized save/load screen should be built")
        .cached_thumbnail(path)
        .expect("saved PNG thumbnail should decode")
}

fn read_slot_json(save_dir: &Path, file: &str) -> Value {
    serde_json::from_str(&fs::read_to_string(save_dir.join(file)).unwrap()).unwrap()
}

#[test]
fn pending_save_and_saved_thumbnail_capture_composited_selection_overlay() {
    let tmp = TempDir::new("save_preview_selection");
    let script = script_with_text("Selection Save");
    let (dir, save_dir) =
        write_selection_save_game(&tmp, "selection", &empty_message_fixture(), &script);
    let mut app = app_for(&dir, &save_dir);
    app.set_wall_clock_epoch(Some(1_709_528_760));
    app.preview_controller_status(13).unwrap();
    assert!(app.selection_active());
    app.present_frame().unwrap();

    let composited = app.last_frame.clone().expect("app composited frame");
    let runtime_frame = app
        .runtime
        .last_rendered_frame
        .clone()
        .expect("runtime frame");
    let overlay_pixel = first_differing_pixel(&composited, &runtime_frame)
        .expect("selection overlay must differ from runtime-only frame");
    let overlay_color = pixel(&composited, overlay_pixel.0, overlay_pixel.1);
    assert_ne!(
        overlay_color,
        pixel(&runtime_frame, overlay_pixel.0, overlay_pixel.1)
    );

    app.open_system_page(SystemPage::Save, 0);
    app.present_frame().unwrap();
    let card0 = hit_rect(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_center(&mut app, card0);
    assert_eq!(app.system_page, SystemPage::ConfirmSave);
    app.present_frame().unwrap();

    let pending = app
        .pending_save_data()
        .cloned()
        .expect("pending save captured");
    let preview = pending.preview.as_ref().expect("pending preview captured");
    assert_eq!(
        (preview.width as i32, preview.height as i32),
        (composited.width, composited.height)
    );
    assert_eq!(
        preview.rgba, composited.rgba,
        "pending preview must be the composited app frame, not runtime-only frame"
    );
    assert_ne!(preview.rgba, runtime_frame.rgba);
    let preview_offset = ((overlay_pixel.1 * preview.width as i32 + overlay_pixel.0) * 4) as usize;
    assert_eq!(
        &preview.rgba[preview_offset..preview_offset + 4],
        &overlay_color,
        "selection overlay pixel must survive in pending preview"
    );

    let accept = hit_rect(&app, SAVE_LOAD_HIT_DIALOG_ACCEPT);
    click_center(&mut app, accept);
    assert_eq!(app.system_page, SystemPage::Save);

    let raw = read_slot_json(&save_dir, "slot_0001.json");
    assert_eq!(raw["metadata"]["thumbnail"], json!("slot_0001.png"));
    assert_eq!(raw["metadata"]["is_new"], json!(true));
    let png_path = save_dir.join("slot_0001.png");
    assert!(png_path.is_file());
    let saved = decode_slot_thumbnail(&mut app, &png_path);
    assert_eq!(
        (saved.width as i32, saved.height as i32),
        (composited.width, composited.height)
    );
    assert_eq!(
        saved.rgba, composited.rgba,
        "saved slot thumbnail must commit the composited selection overlay frame"
    );
    assert_ne!(saved.rgba, runtime_frame.rgba);
}

#[test]
fn pending_save_and_direct_save_fall_back_to_runtime_frame_without_app_frame() {
    let tmp = TempDir::new("save_preview_fallback");
    let script = script_with_text("Fallback Save");
    let (dir, save_dir) = write_save_game(&tmp, "fallback", &empty_message_fixture(), &script);

    // Never render an app frame; only the runtime last_rendered_frame exists
    // once the save pages are drawn.
    let mut app = build_app(runtime_for(&dir), &save_dir);
    app.logic_tick();
    assert!(app.last_frame.is_none());
    assert!(app.runtime.last_rendered_frame.is_none());
    app.open_system_page(SystemPage::Save, 0);
    app.present_frame().unwrap();
    let card0 = hit_rect(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_center(&mut app, card0);
    assert_eq!(app.system_page, SystemPage::ConfirmSave);

    app.last_frame = None;
    app.runtime.last_rendered_frame = None;
    app.present_frame().unwrap();
    let runtime_frame = app
        .runtime
        .last_rendered_frame
        .clone()
        .expect("runtime fallback frame rendered");
    let pending = app
        .pending_save_data()
        .cloned()
        .expect("pending save captured");
    let preview = pending.preview.as_ref().expect("pending preview captured");
    assert_eq!(
        (preview.width as i32, preview.height as i32),
        (runtime_frame.width, runtime_frame.height)
    );
    assert_eq!(
        preview.rgba, runtime_frame.rgba,
        "without an app frame, pending preview must fall back to runtime last_rendered_frame"
    );
    assert_ne!(
        preview.rgba,
        app.last_frame.as_ref().expect("confirm frame").rgba,
        "confirm modal itself must not be captured"
    );

    // Direct save path (quick save / public save_slot) uses the same
    // composited -> runtime fallback chain when no pending preview exists.
    app.last_frame = None;
    app.runtime.last_rendered_frame = Some(runtime_frame.clone());
    app.runtime.vm.save_metadata = json!({"title": "Direct Fallback", "point_value": null});
    assert!(app.save_slot(2));
    let raw = read_slot_json(&save_dir, "slot_0002.json");
    assert_eq!(raw["metadata"]["thumbnail"], json!("slot_0002.png"));
    let saved = decode_slot_thumbnail(&mut app, &save_dir.join("slot_0002.png"));
    assert_eq!(
        (saved.width as i32, saved.height as i32),
        (runtime_frame.width, runtime_frame.height)
    );
    assert_eq!(saved.rgba, runtime_frame.rgba);
}

#[test]
fn pending_preview_captured_once_and_committed_exact_on_overwrite() {
    let tmp = TempDir::new("save_preview_once");
    let script = script_with_text("Fresh Title");
    let (dir, save_dir) = write_save_game(&tmp, "overwrite", &empty_message_fixture(), &script);

    let store = SaveStore::new(&dir, Some(&save_dir));
    let old_metadata = SlotMetadata {
        slot: 1,
        title: "Old Title".into(),
        comment: Some("Old stored comment".into()),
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
    let old_thumb = FrameBuffer::new_with_clear(32, 18, [188, 77, 99, 255]).unwrap();
    store
        .save_slot_family_v58(
            SlotFamily::Normal,
            1,
            &runtime_for(&dir).snapshot(),
            old_metadata,
            None,
            Some(&old_thumb),
        )
        .unwrap();
    store
        .set_slot_metadata_flag_v58(SlotFamily::Normal, 1, "is_new", true)
        .unwrap();

    let mut app = app_for(&dir, &save_dir);
    let first_epoch = 1_709_528_760; // 2024-03-04 05:06 UTC
    let second_epoch = 1_751_965_800; // 2025-07-08 09:10 UTC
    let expected_date = kaguya_native::persistence::format_unix_timestamp_local(first_epoch);
    app.set_wall_clock_epoch(Some(first_epoch));
    app.runtime.vm.save_metadata = json!({"title": "Pending Overwrite", "point_value": null});
    app.runtime.vm.current_text = Some(json!({
        "speaker": "Pending Speaker",
        "text": "Pending body line1\nline2\n"
    }));

    app.open_system_page(SystemPage::Save, 0);
    app.present_frame().unwrap();
    let card0 = hit_rect(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_center(&mut app, card0);
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    app.present_frame().unwrap();

    let pending = app
        .pending_save_data()
        .cloned()
        .expect("pending save captured");
    assert_eq!(pending.title, "Pending Overwrite");
    assert_eq!(pending.comment, "Pending body line1\r\nline2");
    assert_eq!(pending.date, expected_date);
    let pending_preview = pending.preview.as_ref().expect("pending preview");
    let pending_rgba = pending_preview.rgba.clone();

    // Mutate live request state and the app frame while the confirm modal is
    // open: the pending payload/preview must remain captured-once.
    app.set_wall_clock_epoch(Some(second_epoch));
    app.runtime.vm.save_metadata = json!({"title": "Changed After Open", "point_value": null});
    app.runtime.vm.current_text = Some(json!({
        "speaker": "Changed Speaker",
        "text": "Changed live comment"
    }));
    app.last_frame = Some(FrameBuffer::new_with_clear(1280, 720, [1, 2, 3, 255]).unwrap());
    app.present_frame().unwrap();
    let recaptured = app.pending_save_data().cloned().expect("pending retained");
    assert_eq!(
        recaptured, pending,
        "pending dialog data must be captured once"
    );
    assert_eq!(
        recaptured.preview.as_ref().unwrap().rgba,
        pending_rgba,
        "pending preview must not be recaptured after first capture"
    );

    let accept = hit_rect(&app, SAVE_LOAD_HIT_DIALOG_ACCEPT);
    click_center(&mut app, accept);
    assert_eq!(app.system_page, SystemPage::Save);

    let raw = read_slot_json(&save_dir, "slot_0001.json");
    assert_eq!(raw["metadata"]["title"], json!("Pending Overwrite"));
    assert_eq!(
        raw["metadata"]["comment"],
        json!("Pending body line1\r\nline2")
    );
    assert_eq!(raw["metadata"]["date"], json!(expected_date));
    assert_eq!(raw["metadata"]["thumbnail"], json!("slot_0001.png"));
    assert_eq!(
        raw["metadata"]["is_new"],
        json!(true),
        "overwriting an existing NEW slot preserves the NEW marker"
    );
    let saved = decode_slot_thumbnail(&mut app, &save_dir.join("slot_0001.png"));
    assert_eq!(saved.rgba, pending_rgba);
    assert_ne!(
        saved.rgba,
        FrameBuffer::new_with_clear(1280, 720, [1, 2, 3, 255])
            .unwrap()
            .rgba,
        "saved thumbnail must use the captured pending frame, not a later frame"
    );
}
