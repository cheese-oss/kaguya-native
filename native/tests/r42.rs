#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use std::ffi::CString;
use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::game::Game;
use kaguya_native::original_save::{
    OriginalSaveDat, encode_original_save_dat, parse_original_save_dat, read_original_save_entry,
};
use kaguya_native::persistence::{
    SaveStore, SlotFamily, SlotMetadata, format_local_datetime_parts,
    format_unix_timestamp_local, format_unix_timestamp_with_offset, is_valid_stored_timestamp,
    metadata_from_runtime, normalize_comment_text,
};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::save_load::{
    SAVE_LOAD_CONFIRM_CAPTION_CLIP_RECT, SAVE_LOAD_CONFIRM_CAPTION_LOAD_COLOR,
    SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR, SAVE_LOAD_HIT_CARD_BASE,
    SAVE_LOAD_HIT_DIALOG_ACCEPT, SaveLoadDialogKind, SaveLoadPendingSave, SaveLoadScreen,
    SaveLoadSlotView, SaveLoadView, parse_card_timestamp,
};
use kaguya_native::sdl3::{InputEvent, SDL_BUTTON_LEFT, Sdl, SyntheticSDL3};
use kaguya_native::system::SaveLoadTab;
use kaguya_native::ui::Rect;
use serde_json::{Value, json};

const LOCAL_EPOCH: i64 = 1_798_407_664; // 2026-12-27 21:41:04 UTC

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
) -> (PathBuf, PathBuf) {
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

fn app_for(dir: &Path, save_dir: &Path) -> InteractiveApp {
    let runtime = runtime_for(dir);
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
    app.logic_tick();
    app.present_frame().unwrap();
    app
}

fn click_center(app: &mut InteractiveApp, rect: Rect) {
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

fn write_native_slot_json(
    path: &Path,
    slot: u32,
    title: &str,
    comment: Option<&str>,
    date: &str,
) -> String {
    let mut metadata = json!({
        "slot": slot,
        "title": title,
        "date": date,
    });
    if let Some(comment) = comment {
        metadata["comment"] = json!(comment);
    }
    let envelope = json!({
        "format": "kaguya-headless-slot-v1",
        "slot": slot,
        "family": "normal",
        "metadata": metadata,
        "state": {"format": "kaguya-headless-state-v1"}
    });
    let text = serde_json::to_string_pretty(&envelope).unwrap();
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, &text).unwrap();
    text
}

#[cfg(unix)]
fn set_file_mtime(path: &Path, seconds: i64) {
    use std::ffi::{c_char, c_int, c_long};
    #[repr(C)]
    struct Timespec {
        tv_sec: c_long,
        tv_nsec: c_long,
    }
    unsafe extern "C" {
        fn utimensat(
            dirfd: c_int,
            pathname: *const c_char,
            times: *const Timespec,
            flags: c_int,
        ) -> c_int;
    }
    let c_path = CString::new(path.to_string_lossy().as_bytes()).unwrap();
    let times = [
        Timespec {
            tv_sec: seconds as c_long,
            tv_nsec: 0,
        },
        Timespec {
            tv_sec: seconds as c_long,
            tv_nsec: 0,
        },
    ];
    // SAFETY: path and times are valid NUL-terminated/owned buffers for the
    // duration of the libc call; AT_FDCWD is -100 on Linux.
    let result = unsafe { utimensat(-100, c_path.as_ptr(), times.as_ptr(), 0) };
    assert_eq!(result, 0, "utimensat failed for {}", path.display());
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

#[test]
fn timestamp_formatter_validator_and_timezone_conversion() {
    assert_eq!(
        format_local_datetime_parts(2026, 1, 2, 3, 4),
        "26/01/02 03:04"
    );
    assert_eq!(
        format_local_datetime_parts(2000, 12, 31, 23, 59),
        "00/12/31 23:59"
    );
    assert_eq!(
        format_local_datetime_parts(1999, 2, 28, 0, 0),
        "99/02/28 00:00"
    );

    // Same fixed epoch formats differently in UTC and UTC+1; seconds truncate.
    assert_eq!(
        format_unix_timestamp_with_offset(LOCAL_EPOCH, 0),
        "26/12/27 21:41"
    );
    assert_eq!(
        format_unix_timestamp_with_offset(LOCAL_EPOCH, 3600),
        "26/12/27 22:41"
    );
    assert_eq!(
        format_unix_timestamp_with_offset(LOCAL_EPOCH - 4 + 59, 0),
        "26/12/27 21:41"
    );
    // Cross midnight/day boundary under +01:00.
    assert_eq!(
        format_unix_timestamp_with_offset(LOCAL_EPOCH + 7200, 3600),
        "26/12/28 00:41"
    );
    // The local wrapper must produce the same shape as the offset formatter.
    assert_eq!(
        format_unix_timestamp_local(LOCAL_EPOCH).len(),
        "26/12/27 21:41".len()
    );

    for valid in [
        "26/12/27 22:41",
        "24/02/29 23:59",
        "00/01/01 00:00",
        "08/11/03 00:01",
        "08/02/01 00:02",
    ] {
        assert!(is_valid_stored_timestamp(valid), "expected valid: {valid}");
    }
    for invalid in [
        "",
        "tick 123 (08/01/00 00:00)",
        "00/00/00 00:00",
        "01/01/00 00:00",
        "08/01/00 00:00",
        "26/13/01 00:00",
        "26/00/01 00:00",
        "26/01/32 00:00",
        "26/02/30 00:00",
        "25/02/29 00:00",
        "26/12/27 24:00",
        "26/12/27 23:60",
        "26/12/27 22:4",
    ] {
        assert!(
            !is_valid_stored_timestamp(invalid),
            "expected invalid: {invalid}"
        );
    }

    assert_eq!(
        parse_card_timestamp("").iter().collect::<String>(),
        "00/00/0000:00"
    );
}

#[test]
fn invalid_stored_date_falls_back_to_slot_json_mtime_without_rewriting() {
    let tmp = TempDir::new("r42_date_fallback");
    let dir = tmp.path.join("game");
    let save_dir = tmp.path.join("saves");
    fs::create_dir_all(&dir).unwrap();
    let store = SaveStore::new(&dir, Some(&save_dir));
    let path = store.slot_path(1).unwrap();
    let expected = format_unix_timestamp_local(LOCAL_EPOCH);

    for invalid in [
        "00/00/00 00:00",
        "01/01/00 00:00",
        "08/01/00 00:00",
        "tick 42 (08/01/00 00:00)",
        "",
        "26/02/30 12:00",
        "26/12/27 24:00",
    ] {
        let text = write_native_slot_json(&path, 1, "Legacy Slot", None, invalid);
        #[cfg(unix)]
        set_file_mtime(&path, LOCAL_EPOCH);
        let before_mtime = fs::metadata(&path).unwrap().modified().unwrap();
        let listed = store.list_slots_for_family(SlotFamily::Normal);
        assert_eq!(
            listed[0].metadata.as_ref().unwrap().date, expected,
            "list fallback for stored date {invalid:?}"
        );
        let loaded = store.load_slot(1).unwrap();
        assert_eq!(loaded.metadata.date, expected);
        assert_eq!(loaded.metadata.title, "Legacy Slot");
        assert_eq!(loaded.metadata.comment, None);
        assert_eq!(fs::read_to_string(&path).unwrap(), text, "JSON untouched on read");
        assert_eq!(
            fs::metadata(&path).unwrap().modified().unwrap(),
            before_mtime,
            "mtime untouched on read"
        );
    }

    // Structurally valid stored dates (including ambiguous script-shaped ones)
    // are preserved verbatim and never heuristically migrated.
    for valid in ["26/12/27 22:41", "08/11/03 00:01", "24/02/29 23:59"] {
        let text = write_native_slot_json(&path, 1, "Valid Slot", Some("Caption"), valid);
        #[cfg(unix)]
        set_file_mtime(&path, LOCAL_EPOCH + 86_400);
        assert_eq!(
            store.list_slots_for_family(SlotFamily::Normal)[0]
                .metadata
                .as_ref()
                .unwrap()
                .date,
            valid
        );
        assert_eq!(store.load_slot(1).unwrap().metadata.date, valid);
        assert_eq!(fs::read_to_string(&path).unwrap(), text);
    }

    // Legacy/missing/empty/null comment all read as no comment; JSON schema
    // round-trips both empty and non-empty comments.
    let legacy = write_native_slot_json(&path, 1, "Title Only", None, "26/12/27 22:41");
    let loaded = store.load_slot(1).unwrap();
    assert_eq!(loaded.metadata.comment, None);
    assert_eq!(loaded.metadata.display_caption(), "Title Only");
    assert_eq!(fs::read_to_string(&path).unwrap(), legacy);

    let empty = write_native_slot_json(&path, 1, "Title Empty", Some(""), "26/12/27 22:41");
    let loaded = store.load_slot(1).unwrap();
    assert_eq!(loaded.metadata.comment, None);
    assert_eq!(loaded.metadata.display_caption(), "Title Empty");
    assert_eq!(fs::read_to_string(&path).unwrap(), empty);

    let with_comment = write_native_slot_json(
        &path,
        1,
        "Stored Title",
        Some("Stored\r\nComment"),
        "26/12/27 22:41",
    );
    let loaded = store.load_slot(1).unwrap();
    assert_eq!(loaded.metadata.comment.as_deref(), Some("Stored\r\nComment"));
    assert_eq!(loaded.metadata.display_caption(), "Stored\r\nComment");
    assert_eq!(fs::read_to_string(&path).unwrap(), with_comment);
    let serialized = loaded.metadata.to_json();
    assert_eq!(serialized["comment"], json!("Stored\r\nComment"));
}

#[test]
fn live_caption_composition_normalization_f0_expansion_and_fallback() {
    let tmp = TempDir::new("r42_comment");
    let mut messages = MessageBuilder::default();
    messages.names = vec![cp932("Synthetic Speaker")];
    let mut raw = cp932("Hello ");
    raw.extend_from_slice(b"\xF0\x40 ");
    raw.extend_from_slice(b"\xF0\x41");
    raw.extend_from_slice(&cp932("\r\nローカル \"quoted\" 01\n二行目\n"));
    messages.messages = vec![MessageItem::raw(&raw), MessageItem::text("Second variant body")];
    messages.commands = vec![(0, vec![0, 1])];
    let script = script_with_text("Synthetic Save Title");
    let (dir, _) = write_save_game(&tmp, "game", &messages, &script);
    let mut runtime = runtime_for(&dir);
    let _ = runtime.run(100, None).unwrap();
    let current = runtime.vm.current_text.as_ref().unwrap();
    assert_eq!(current.get("speaker"), Some(&json!("Synthetic Speaker")));
    assert_eq!(
        current.get("text").and_then(Value::as_str),
        Some("Hello SyntheticGiven SyntheticFamily\nローカル \"quoted\" 01\n二行目\n")
    );
    let metadata = metadata_from_runtime(&mut runtime, 1);
    assert_eq!(metadata.title, "Synthetic Save Title");
    assert_eq!(
        metadata.comment.as_deref(),
        Some("Hello SyntheticGiven SyntheticFamily\r\nローカル \"quoted\" 01\r\n二行目"),
        "body only, F0 names expanded, localized text verbatim, LF->CRLF, trailing break dropped"
    );
    assert!(!metadata.comment.as_deref().unwrap().contains("Synthetic Speaker"));

    // Multi-message row: only the currently displayed text is captured, never
    // both variants concatenated; switching active displayed text captures it.
    let first_messages = runtime.vm.current_text.as_ref().unwrap()["messages"].clone();
    // Only the chosen version of a two-message row is shown and kept.
    assert_eq!(first_messages.as_array().unwrap().len(), 1);
    runtime.vm.current_text.as_mut().unwrap()["text"] = json!("Second variant body\n");
    let switched = metadata_from_runtime(&mut runtime, 1);
    assert_eq!(switched.comment.as_deref(), Some("Second variant body"));
    assert!(!switched.comment.as_deref().unwrap().contains("Hello "));

    // Separate lines and CR/CRLF contract.
    assert_eq!(
        normalize_comment_text("A\rB\nC\r\n\nD"),
        Some("AB\r\nC\r\n\r\nD".to_string())
    );
    assert_eq!(normalize_comment_text("trail\n"), Some("trail".into()));
    assert_eq!(normalize_comment_text("trail\r\n\r\n"), Some("trail".into()));
    assert_eq!(normalize_comment_text("\n"), None);
    assert_eq!(normalize_comment_text(""), None);

    // Direct composition preserves leading/internal whitespace and quotes.
    runtime.vm.current_text = Some(json!({
        "speaker": "Speaker Not Included",
        "text": "  leading \"quote\"\r\nsecond line\n"
    }));
    let direct = metadata_from_runtime(&mut runtime, 2);
    assert_eq!(
        direct.comment.as_deref(),
        Some("  leading \"quote\"\r\nsecond line")
    );
    assert_eq!(direct.title, "Synthetic Save Title");

    // No active message: the last body displayed counts, else both strings are
    // the title.
    runtime.vm.current_text = None;
    runtime.vm.save_metadata = json!({"title": "Fallback Title", "point_value": null});
    let cleared = metadata_from_runtime(&mut runtime, 3);
    assert!(cleared.comment.as_deref().unwrap().starts_with("Hello "));
    runtime.vm.last_message_body = None;
    let no_message = metadata_from_runtime(&mut runtime, 3);
    assert_eq!(no_message.comment.as_deref(), Some("Fallback Title"));
    assert_eq!(no_message.title, "Fallback Title");
    assert_eq!(no_message.display_caption(), "Fallback Title");

    runtime.vm.current_text = Some(json!({"speaker": "Speaker", "text": ""}));
    let empty = metadata_from_runtime(&mut runtime, 3);
    assert_eq!(empty.comment.as_deref(), Some("Fallback Title"));
    assert_eq!(empty.display_caption(), "Fallback Title");
}

#[test]
fn pending_timestamp_and_caption_capture_commit_overwrite_and_load_binding() {
    let tmp = TempDir::new("r42_pending_binding");
    let script = script_with_text("Pending Title");
    let (dir, save_dir) = write_save_game(&tmp, "game_binding", &empty_message_fixture(), &script);

    // Seed an old slot for overwrite/load tests.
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
    let runtime_for_old = runtime_for(&dir);
    store
        .save_slot_family_v58(
            SlotFamily::Normal,
            1,
            &runtime_for_old.snapshot(),
            old_metadata,
            None,
            None,
        )
        .unwrap();

    let mut app = app_for(&dir, &save_dir);
    let first_epoch = 1_709_528_760; // 2024-03-04 05:06 UTC
    let second_epoch = 1_751_965_800; // 2025-07-08 09:10 UTC
    let expected_first = format_unix_timestamp_local(first_epoch);
    app.set_wall_clock_epoch(Some(first_epoch));
    app.runtime.vm.save_metadata = json!({"title": "Pending Title", "point_value": null});
    app.runtime.vm.current_text = Some(json!({
        "speaker": "Pending Speaker",
        "text": "Pending body line1\nline2\n"
    }));
    // Distinct non-wall-clock script date variables must be ignored.
    app.runtime.vm.vars.set_variable(ScriptVariable::Month, 8).unwrap();
    app.runtime.vm.vars.set_variable(ScriptVariable::Date, 11).unwrap();
    app.runtime.vm.vars.set(44, 3).unwrap();
    app.runtime.vm.vars.set_variable(ScriptVariable::Time, 0).unwrap();
    app.runtime.vm.vars.set(46, 0).unwrap();

    app.open_system_page(SystemPage::Save, 0);
    app.present_frame().unwrap();
    let card0 = hit_rect(&app, SAVE_LOAD_HIT_CARD_BASE);
    click_center(&mut app, card0);
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    app.present_frame().unwrap();
    let pending = app.pending_save_data().cloned().expect("pending save captured");
    assert_eq!(pending.date, expected_first);
    assert_eq!(pending.title, "Pending Title");
    assert_eq!(pending.comment, "Pending body line1\r\nline2");
    assert_eq!(pending.caption, "Pending body line1\r\nline2");
    assert_eq!(pending.display_caption(), "Pending body line1\r\nline2");
    assert!(!pending.date.starts_with("08/11/03"), "script vars ignored");
    assert_ne!(pending.date, "11/11/11 11:11");

    // Advance injected wall clock and change/clear live text before accept:
    // committed values must remain the captured pending values.
    app.set_wall_clock_epoch(Some(second_epoch));
    app.runtime.vm.current_text = Some(json!({
        "speaker": "Changed Speaker",
        "text": "Changed live text that must not be committed"
    }));
    let accept = hit_rect(&app, SAVE_LOAD_HIT_DIALOG_ACCEPT);
    click_center(&mut app, accept);
    assert_eq!(app.system_page, SystemPage::Save);

    let raw: Value = serde_json::from_str(
        &fs::read_to_string(save_dir.join("slot_0001.json")).unwrap(),
    )
    .unwrap();
    assert_eq!(raw["metadata"]["title"], json!("Pending Title"));
    assert_eq!(raw["metadata"]["date"], json!(expected_first));
    assert_eq!(raw["metadata"]["comment"], json!("Pending body line1\r\nline2"));
    app.present_frame().unwrap();
    let card_label = app
        .last_save_load_hits
        .iter()
        .find(|hit| hit.index == SAVE_LOAD_HIT_CARD_BASE)
        .unwrap()
        .label
        .clone();
    assert!(card_label.contains("Pending body line1"));

    // LoadConfirm binds stored slot caption/date, never changed live text or
    // the current injected clock. Missing comment falls back to title.
    let stored = store.load_slot_family_v58(SlotFamily::Normal, 1).unwrap();
    assert_eq!(stored.metadata.date, expected_first);
    assert_eq!(
        stored.metadata.comment.as_deref(),
        Some("Pending body line1\r\nline2")
    );
    let slot_view = SaveLoadSlotView {
        slot: 1,
        exists: true,
        error: None,
        title: stored.metadata.title.clone(),
        comment: stored.metadata.comment.clone().unwrap_or_default(),
        date: stored.metadata.date.clone(),
        is_new: false,
        thumbnail_path: None,
    };
    assert_eq!(slot_view.display_caption(), "Pending body line1\r\nline2");

    // Empty comment falls back to stored title; legacy missing comment too.
    let title_only = SaveLoadSlotView {
        comment: String::new(),
        title: "Stored Title".into(),
        ..slot_view.clone()
    };
    assert_eq!(title_only.display_caption(), "Stored Title");
    let pending_title_only = SaveLoadPendingSave {
        date: "24/06/18 10:30".into(),
        caption: "Pending Title".into(),
        title: "Pending Title".into(),
        comment: String::new(),
        preview: None,
    };
    assert_eq!(pending_title_only.display_caption(), "Pending Title");
    let pending_comment = SaveLoadPendingSave {
        comment: "Pending comment".into(),
        caption: "Pending comment".into(),
        title: "Pending Title".into(),
        ..pending_title_only.clone()
    };
    assert_eq!(pending_comment.display_caption(), "Pending comment");
}

#[test]
fn confirm_caption_precedence_rendering_and_original_roundtrip() {
    let tmp = TempDir::new("r42_precedence");
    let script = script_with_text("Save Title");
    let (dir, save_dir) = write_save_game(&tmp, "game_render", &empty_message_fixture(), &script);
    let game = Game::load(&dir).unwrap();
    let mut screen = SaveLoadScreen::build(&game, None);
    screen.drain_diagnostics();

    let render = |screen: &mut SaveLoadScreen, view: &SaveLoadView| {
        let mut frame = FrameBuffer::new(1280, 720).unwrap();
        let _ = screen.render(&game, &mut frame, None, view);
        frame
    };
    let load_view = |title: &str, comment: &str, date: &str| SaveLoadView {
        mode: kaguya_native::system::SaveLoadMode::Load,
        tab: SaveLoadTab::Normal,
        page: 0,
        dialog: Some(SaveLoadDialogKind::LoadConfirm),
        dialog_slot: Some(SaveLoadSlotView {
            slot: 1,
            exists: true,
            error: None,
            title: title.into(),
            comment: comment.into(),
            date: date.into(),
            is_new: false,
            thumbnail_path: None,
        }),
        pending_slot: 1,
        ..SaveLoadView::default()
    };

    let short_comment = render(&mut screen, &load_view("Long Stored Title Text", "C", "24/06/18 10:30"));
    let comment_bbox =
        bbox_for_color(&short_comment, SAVE_LOAD_CONFIRM_CAPTION_LOAD_COLOR).expect("comment pixels");
    let title_fallback = render(
        &mut screen,
        &load_view("Long Stored Title Text", "", "24/06/18 10:30"),
    );
    let title_bbox =
        bbox_for_color(&title_fallback, SAVE_LOAD_CONFIRM_CAPTION_LOAD_COLOR).expect("title pixels");
    assert!(
        title_bbox.width > comment_bbox.width * 2,
        "non-empty comment must take precedence over title: comment={comment_bbox:?} title={title_bbox:?}"
    );
    let two_line = render(
        &mut screen,
        &load_view("Title", "line one\r\nline two", "24/06/18 10:30"),
    );
    let two_bbox =
        bbox_for_color(&two_line, SAVE_LOAD_CONFIRM_CAPTION_LOAD_COLOR).expect("two line pixels");
    assert!(two_bbox.height > comment_bbox.height, "internal CRLF renders two lines");
    assert!(two_bbox.y + two_bbox.height <= SAVE_LOAD_CONFIRM_CAPTION_CLIP_RECT.bottom());

    let blank = render(&mut screen, &load_view("", "", "24/06/18 10:30"));
    let blank_bbox =
        bbox_for_color(&blank, SAVE_LOAD_CONFIRM_CAPTION_LOAD_COLOR);
    assert!(blank_bbox.is_none(), "empty stored title/comment draws nothing");

    let save_view = |title: &str, comment: &str| SaveLoadView {
        mode: kaguya_native::system::SaveLoadMode::Save,
        tab: SaveLoadTab::Normal,
        page: 0,
        dialog: Some(SaveLoadDialogKind::SaveConfirm),
        dialog_slot: Some(SaveLoadSlotView::empty(1)),
        pending_slot: 1,
        pending_save: Some(SaveLoadPendingSave {
            date: "26/12/27 22:41".into(),
            caption: if comment.is_empty() { title.into() } else { comment.into() },
            title: title.into(),
            comment: comment.into(),
            preview: None,
        }),
        ..SaveLoadView::default()
    };
    let pending_comment = render(&mut screen, &save_view("Pending Very Long Title Text", "C"));
    let pending_comment_bbox =
        bbox_for_color(&pending_comment, SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR)
            .expect("pending comment pixels");
    let pending_title = render(&mut screen, &save_view("Pending Very Long Title Text", ""));
    let pending_title_bbox =
        bbox_for_color(&pending_title, SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR)
            .expect("pending title pixels");
    assert!(pending_title_bbox.width > pending_comment_bbox.width * 2);
    let pending_blank = render(&mut screen, &save_view("", ""));
    assert!(bbox_for_color(&pending_blank, SAVE_LOAD_CONFIRM_CAPTION_SAVE_COLOR).is_none());

    // Original import/export block-0 mapping and localized round-trip.
    let banner = [0x5Au8; 32];
    let title = "Original Title";
    let comment = "合成コメント \"引用\"\r\n二行目";
    let dat = OriginalSaveDat::from_text(
        banner,
        0x1234,
        title,
        comment,
        0,
        1,
        &[0i32; 512],
        vec![1],
    )
    .unwrap();
    let bytes = encode_original_save_dat(&dat).unwrap();
    let parsed = parse_original_save_dat(&bytes, &banner).unwrap();
    assert_eq!(parsed.title, title);
    assert_eq!(parsed.comment, comment);
    assert_eq!(parsed.comment_raw, dat.comment_raw);
    assert_eq!(parsed.display_caption(), comment);

    let dat_path = save_dir.join("save0001_01.dat");
    fs::create_dir_all(&save_dir).unwrap();
    fs::write(&dat_path, encode_original_save_dat(&dat).unwrap()).unwrap();
    #[cfg(unix)]
    set_file_mtime(&dat_path, LOCAL_EPOCH);
    let filename = "save0001_01.dat";
    let location =
        kaguya_native::original_save::parse_original_slot_filename(filename).unwrap();
    let entry = read_original_save_entry(&dat_path, filename, location, Some(&banner)).unwrap();
    let expected_local = format_unix_timestamp_local(LOCAL_EPOCH);
    assert_eq!(entry.timestamp, expected_local);
    assert_eq!(entry.display_caption(), comment);
    let metadata = SlotMetadata::from_original_entry(&entry, 1);
    assert_eq!(metadata.title, title);
    assert_eq!(metadata.comment.as_deref(), Some(comment));
    assert_eq!(metadata.date, expected_local);
    assert_eq!(metadata.display_caption(), comment);

    // Empty second string: stored comment stays empty; display falls back to
    // title; export emits an empty second string and suppresses fallback write.
    let empty_comment_dat = OriginalSaveDat::from_text(
        banner,
        0x2345,
        "Quick Title",
        "",
        0,
        1,
        &[0i32; 512],
        vec![],
    )
    .unwrap();
    let empty_bytes = encode_original_save_dat(&empty_comment_dat).unwrap();
    let empty_decoded = parse_original_save_dat(&empty_bytes, &banner).unwrap();
    assert_eq!(empty_decoded.title, "Quick Title");
    assert_eq!(empty_decoded.comment, "");
    assert_eq!(empty_decoded.display_caption(), "Quick Title");
    let mut empty_entry = entry.clone();
    empty_entry.dat = empty_decoded;
    empty_entry.stem = "save0001_02".into();
    let empty_metadata = SlotMetadata::from_original_entry(&empty_entry, 2);
    assert_eq!(empty_metadata.title, "Quick Title");
    assert_eq!(empty_metadata.comment, None);
    assert_eq!(empty_metadata.display_caption(), "Quick Title");

    // Native runtime save exports stored metadata title/comment (localized)
    // into original block-0 CP932 strings in order; no truncation at storage.
    let mut runtime = runtime_for(&dir);
    runtime.vm.script_index = Some(0);
    runtime.vm.current_position = 0x50;
    runtime.vm.pc = 0x50;
    runtime
        .vm
        .set_variable(ScriptVariable::ResumePosition, 0x50)
        .unwrap();
    runtime.vm.vars.set(54, 0x50).unwrap();
    runtime.vm.save_metadata = json!({"title": "Export Title", "point_value": null});
    runtime.vm.current_text = Some(json!({
        "speaker": "Speaker",
        "text": "Export localized comment\n第二行\n"
    }));
    let store = SaveStore::new(&dir, Some(&save_dir)).with_original_save_banner(banner);
    let saved = store
        .save_runtime_slot_family(
            SlotFamily::Normal,
            &mut runtime,
            2,
            None,
            None,
        )
        .unwrap();
    assert_eq!(saved.title, "Export Title");
    assert_eq!(
        saved.comment.as_deref(),
        Some("Export localized comment\r\n第二行")
    );
    let exported = parse_original_save_dat(
        &fs::read(save_dir.join("save0001_02.dat")).unwrap(),
        &banner,
    )
    .unwrap();
    assert_eq!(exported.title, "Export Title");
    assert_eq!(exported.comment, "Export localized comment\r\n第二行");
    let native = store.load_slot_family(SlotFamily::Normal, 2).unwrap();
    assert_eq!(native.metadata.comment.as_deref(), saved.comment.as_deref());
    assert_eq!(native.metadata.display_caption(), "Export localized comment\r\n第二行");
}
