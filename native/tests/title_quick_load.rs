//! Title-screen continue, F8 quick load, cursor selection, quick-save format,
//! env.ini confirmation and function keys, using synthetic clean-room game data
//! only.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::app::{
    InteractiveApp, PlayOptions, QuickLoadDialogState, SystemPage, GENERIC_CONFIRM_NO_RECT,
    GENERIC_CONFIRM_YES_RECT,
};
use kaguya_native::original_save::{
    ORIGINAL_SAVE_BLOCK1_LEN, ORIGINAL_SAVE_VARIABLE_COUNT, OriginalSaveDat,
    encode_original_save_dat, parse_original_save_dat,
};
use kaguya_native::persistence::{parse_env_ini, parse_sosf_ini, set_file_mtime_unix};
use kaguya_native::quick_save::{
    QUICK_LOAD_CONFIRM_ENV_OFFSET_FROM_END, QuickLoadError, SosfIniState,
    TITLE_TRANSITION_FRAMES, encode_sosf_ini_state, next_quick_slot, parse_quick_save_dat,
    parse_sosf_ini_state, quick_load_confirmation_from_env_bytes, quick_slot_count,
    quick_slot_filename, read_sosf_ini_state, write_sosf_ini_atomic,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_ESCAPE, SDLK_F6, SDLK_F8, SDLK_RETURN,
    Sdl, SyntheticSDL3,
};
use serde_json::json;

const FIRST_TEXT_OFFSET: i32 = 0x20;

fn synthetic_header() -> [u8; 32] {
    let mut header = [0u8; 32];
    for (index, byte) in header.iter_mut().enumerate() {
        *byte = (index as u8).wrapping_mul(11).wrapping_add(0x41);
    }
    header
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [
        command_index, 0, -1, -1, -1, -1, -1, -1, -1, -1, line,
    ];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn old_text_payload(command_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, 0, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn make_game(tmp: &TempDir, name: &str, version: (u8, u8)) -> PathBuf {
    let dir = tmp.path.join(name);
    let (minor, p0, p1) = if version >= (5, 8) {
        (3, text_payload(0, 1), text_payload(1, 2))
    } else {
        (2, old_text_payload(0, 1), old_text_payload(1, 2))
    };
    let script = build_script(
        &[
            set_inst(105, 42),
            instruction(0x07, &p0),
            instruction(0x07, &p1),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        minor,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    let mut params = ParamsSpec::new(version);
    params.screen = (1280, 720);
    params.given_name = "DefaultGiven".into();
    params.family_name = "DefaultFamily".into();
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("Line one"), MessageItem::text("Line two")];
    message.commands = vec![(0, vec![0]), (1, vec![1])];
    write_game_dir(
        &dir,
        &params,
        &message,
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    dir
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

fn app_for(
    dir: &Path,
    save_dir: &Path,
    show_title: bool,
    banner: Option<[u8; 32]>,
) -> InteractiveApp {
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
            show_title_menu: show_title,
            original_save_banner: banner,
            config_enabled: false,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn ready_title(app: &mut InteractiveApp) {
    for _ in 0..=TITLE_TRANSITION_FRAMES {
        app.logic_tick();
    }
}

fn press_f8(app: &mut InteractiveApp) {
    app.handle_event(&InputEvent::keydown(SDLK_F8));
    app.handle_event(&InputEvent::keyup(SDLK_F8));
}

fn finish_title_close(app: &mut InteractiveApp) {
    for _ in 0..TITLE_TRANSITION_FRAMES {
        app.logic_tick();
    }
}

fn vars_with(var100: i32) -> [i32; ORIGINAL_SAVE_VARIABLE_COUNT] {
    let mut vars = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
    vars[5] = 0;
    vars[54] = FIRST_TEXT_OFFSET;
    vars[100] = var100;
    vars
}

fn quick_dat(
    header: [u8; 32],
    title: &str,
    var100: i32,
) -> OriginalSaveDat {
    OriginalSaveDat::from_text(
        header,
        0x1234,
        title,
        "",
        0,
        0,
        &vars_with(var100),
        vec![0],
    )
    .unwrap()
}

fn write_quick(
    save_dir: &Path,
    slot_zero: u32,
    version: (u8, u8),
    dat: &OriginalSaveDat,
) -> PathBuf {
    fs::create_dir_all(save_dir).unwrap();
    let path = save_dir.join(quick_slot_filename(slot_zero, version).unwrap());
    fs::write(&path, encode_original_save_dat(dat).unwrap()).unwrap();
    path
}

fn click_rect(app: &mut InteractiveApp, x: f32, y: f32) {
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

fn click_confirm_button(app: &mut InteractiveApp, rect: kaguya_native::ui::Rect) {
    click_rect(
        app,
        (rect.x + rect.width / 2) as f32,
        (rect.y + rect.height / 2) as f32,
    );
}

fn title_hit_center(app: &mut InteractiveApp, label: &str) -> (f32, f32) {
    app.present_frame().unwrap();
    let rect = app
        .last_title_hits
        .iter()
        .find(|hit| hit.label == label)
        .unwrap_or_else(|| panic!("missing title hit {label}"))
        .rect;
    ((rect.x + rect.width / 2) as f32, (rect.y + rect.height / 2) as f32)
}

/// Synthetic env.ini with four zero counts, names "a" and
/// "b", length 109 and option flags at the documented offsets.
fn env_bytes_for_quick_load(confirm_quick_load: bool) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&[0x00, 0x01, 0x71, 0x02]);
    out.extend_from_slice(&u32le(1));
    out.extend_from_slice(&u32le(1));
    // Records, master volumes, voice groups, effect volumes counts.
    out.extend_from_slice(&u32le(0));
    out.extend_from_slice(&u32le(0));
    // One flag before voice groups.
    out.push(1);
    out.extend_from_slice(&u32le(0));
    out.extend_from_slice(&u32le(0));
    // Options section.
    out.extend_from_slice(&i32le(2));
    out.extend_from_slice(&u32le(1));
    out.extend_from_slice(&i32le(1));
    out.push(0); // skip name
    out.extend_from_slice(b"a\0b\0");
    out.extend_from_slice(&i32le(-1));
    out.extend_from_slice(&i32le(166));
    out.extend_from_slice(&i32le(-1));
    out.extend_from_slice(&i32le(102));
    out.extend_from_slice(&u16le(0x0101));
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&u32le(0x00FF_FFFF));
    out.extend_from_slice(&u32le(0x0063_FFF5));
    out.extend_from_slice(&[1, 1, 1, 1]);
    out.extend_from_slice(&i32le(2));
    out.push(0); // voice repeat
    out.extend_from_slice(&[1, 1, 1]);
    let mut flags = [1u8, 1, 1, u8::from(confirm_quick_load), 1, 1, 1, 1, 1, 1];
    // raw10[3] is the seventh of the 13 option flags overall; raw10 starts at
    // T+57 and the file has 80 tail bytes, so this is offset 89 / len-20.
    if confirm_quick_load {
        flags[3] = 1;
    } else {
        flags[3] = 0;
    }
    out.extend_from_slice(&flags);
    out.push(0);
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&u16le(0));
    out.extend_from_slice(&i32le(50));
    out.extend_from_slice(&i32le(1));
    out
}

fn write_env(save_dir: &Path, bytes: &[u8]) {
    fs::create_dir_all(save_dir).unwrap();
    fs::write(save_dir.join("env.ini"), bytes).unwrap();
}

#[test]
fn continue_with_no_saves_opens_empty_load_screen() {
    let tmp = TempDir::new("tql_c01");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&game, &save_dir, true, None);
    let (x, y) = title_hit_center(&mut app, "Continue");
    click_rect(&mut app, x, y);
    assert!(app.title_menu_active);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    assert!(app.current_save_load_page_entries().iter().all(|e| !e.exists));
    assert_eq!(app.runtime.steps, 0);
    // Cancelling returns to the title screen.
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    assert!(app.title_menu_active);
    app.close();
}

#[test]
fn continue_never_loads_a_save_by_itself() {
    let tmp = TempDir::new("tql_c02");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    write_quick(&save_dir, 0, (5, 8), &quick_dat(header, "Quick", 202));
    let mut app = app_for(&game, &save_dir, true, Some(header));
    let (x, y) = title_hit_center(&mut app, "Continue");
    click_rect(&mut app, x, y);
    assert!(app.title_menu_active);
    assert_eq!(app.system_page, SystemPage::Load);
    assert_eq!(app.runtime.steps, 0);
    assert_ne!(app.runtime.vm.vars.get(100).unwrap(), 202);
    assert!(!app.runtime.events().iter().any(|e| e.kind == "load_slot"));
    app.close();
}

#[test]
fn startup_cursor_picks_newest_valid_slot_and_lowest_tie() {
    let tmp = TempDir::new("tql_c0304");
    let game = make_game(&tmp, "game", (5, 8));
    let header = synthetic_header();
    // slot 1 at 10:00, slot 2 at 09:00 -> slot 1.
    let save3 = tmp.path.join("saves3");
    let p1 = write_quick(&save3, 0, (5, 8), &quick_dat(header, "One", 101));
    let p2 = write_quick(&save3, 1, (5, 8), &quick_dat(header, "Two", 202));
    set_file_mtime_unix(&p1, 10 * 3600).unwrap();
    set_file_mtime_unix(&p2, 9 * 3600).unwrap();
    let mut app = app_for(&game, &save3, true, Some(header));
    ready_title(&mut app);
    assert_eq!(app.quick_load_cursor, Some(0));
    press_f8(&mut app);
    finish_title_close(&mut app);
    assert!(!app.title_menu_active);
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 101);
    app.close();

    // slots 2 and 5 share the newest time -> lowest slot (2).
    let save4 = tmp.path.join("saves4");
    let p1 = write_quick(&save4, 0, (5, 8), &quick_dat(header, "Old1", 101));
    let p2 = write_quick(&save4, 1, (5, 8), &quick_dat(header, "Tie2", 202));
    let p5 = write_quick(&save4, 4, (5, 8), &quick_dat(header, "Tie5", 505));
    let p8 = write_quick(&save4, 7, (5, 8), &quick_dat(header, "Old8", 808));
    set_file_mtime_unix(&p1, 8 * 3600).unwrap();
    set_file_mtime_unix(&p8, 8 * 3600).unwrap();
    set_file_mtime_unix(&p2, 10 * 3600).unwrap();
    set_file_mtime_unix(&p5, 10 * 3600).unwrap();
    let mut app = app_for(&game, &save4, true, Some(header));
    ready_title(&mut app);
    assert_eq!(app.quick_load_cursor, Some(1));
    press_f8(&mut app);
    finish_title_close(&mut app);
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 202);
    app.close();
}

#[test]
fn truncated_newest_slot_is_skipped_for_older_valid_slot() {
    let tmp = TempDir::new("tql_c05");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    let p1 = write_quick(&save_dir, 0, (5, 8), &quick_dat(header, "Valid", 111));
    let bytes3 = encode_original_save_dat(&quick_dat(header, "Trunc", 333)).unwrap();
    let p3 = save_dir.join("qsave03.dat");
    fs::write(&p3, &bytes3[..bytes3.len() - 7]).unwrap();
    set_file_mtime_unix(&p1, 9 * 3600).unwrap();
    set_file_mtime_unix(&p3, 11 * 3600).unwrap();
    let mut app = app_for(&game, &save_dir, true, None);
    ready_title(&mut app);
    assert_eq!(app.quick_load_cursor, Some(0));
    press_f8(&mut app);
    finish_title_close(&mut app);
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 111);
    app.close();
}

#[test]
fn errors_no_quick_save_failed_and_header_change() {
    let tmp = TempDir::new("tql_c061011");
    let game = make_game(&tmp, "game", (5, 8));
    // Normal save does not satisfy quick load.
    let save6 = tmp.path.join("saves6");
    fs::create_dir_all(&save6).unwrap();
    fs::write(save6.join("slot_0001.json"), b"{}").unwrap();
    let mut app = app_for(&game, &save6, true, None);
    ready_title(&mut app);
    press_f8(&mut app);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert_eq!(app.system_menu_options(), vec!["OK".to_string()]);
    assert_eq!(app.system_message.as_deref(), Some("There is no quick save yet."));
    assert_eq!(app.last_quick_load_error, Some(QuickLoadError::NoQuickSave));
    assert!(app.title_menu_active);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.system_active);
    assert!(app.title_menu_active);
    app.close();

    // chosen slot deleted after startup -> failed.
    let save10 = tmp.path.join("saves10");
    let header = synthetic_header();
    let p1 = write_quick(&save10, 0, (5, 8), &quick_dat(header, "One", 101));
    set_file_mtime_unix(&p1, 10 * 3600).unwrap();
    let mut app = app_for(&game, &save10, true, Some(header));
    ready_title(&mut app);
    assert_eq!(app.quick_load_cursor, Some(0));
    fs::remove_file(&p1).unwrap();
    press_f8(&mut app);
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert_eq!(app.system_message.as_deref(), Some("The quick save could not be loaded. Nothing has changed."));
    assert!(matches!(
        app.last_quick_load_error,
        Some(QuickLoadError::QuickLoadFailed(_))
    ));
    app.close();

    // newest header byte changed after startup -> failed and no
    // fallback to the older slot.
    let save11 = tmp.path.join("saves11");
    let p1 = write_quick(&save11, 0, (5, 8), &quick_dat(header, "Fallback", 101));
    let p2 = write_quick(&save11, 1, (5, 8), &quick_dat(header, "Newest", 202));
    set_file_mtime_unix(&p1, 9 * 3600).unwrap();
    set_file_mtime_unix(&p2, 11 * 3600).unwrap();
    let mut app = app_for(&game, &save11, true, Some(header));
    ready_title(&mut app);
    assert_eq!(app.quick_load_cursor, Some(1));
    let mut changed = fs::read(&p2).unwrap();
    changed[0] ^= 0x80;
    fs::write(&p2, &changed).unwrap();
    press_f8(&mut app);
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert_eq!(app.system_message.as_deref(), Some("The quick save could not be loaded. Nothing has changed."));
    assert_eq!(app.runtime.vm.vars.get(100).unwrap_or(0), 0);
    assert!(app.title_menu_active);
    app.close();
}

#[test]
fn confirmation_order_cancel_and_yes() {
    let tmp = TempDir::new("tql_c070809");
    let game = make_game(&tmp, "game", (5, 8));
    let env_on = env_bytes_for_quick_load(true);
    assert_eq!(env_on.len(), 109);
    assert_eq!(env_on[89], 1);

    // no quick save + confirmation on -> dialog first, yes then
    // no-quick-save box.
    let save7 = tmp.path.join("saves7");
    write_env(&save7, &env_on);
    let mut app = app_for(&game, &save7, true, None);
    ready_title(&mut app);
    press_f8(&mut app);
    assert_eq!(app.system_page, SystemPage::ConfirmQuickLoad);
    assert!(matches!(
        app.quick_load_dialog(),
        Some(QuickLoadDialogState::Confirm)
    ));
    assert_eq!(app.system_menu_options(), vec!["Yes".to_string(), "No".to_string()]);
    assert_eq!(app.last_quick_load_error, None);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN)); // yes
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert_eq!(app.system_message.as_deref(), Some("There is no quick save yet."));
    app.close();

    // answer no -> nothing happens.
    let save8 = tmp.path.join("saves8");
    write_env(&save8, &env_on);
    let mut app = app_for(&game, &save8, true, None);
    ready_title(&mut app);
    press_f8(&mut app);
    assert_eq!(app.system_page, SystemPage::ConfirmQuickLoad);
    click_confirm_button(&mut app, GENERIC_CONFIRM_NO_RECT);
    assert!(!app.system_active);
    assert!(app.title_menu_active);
    assert_eq!(app.last_quick_load_error, None);
    assert_eq!(app.title_closing_transition_remaining, 0);
    app.close();

    // answer no changes nothing, answer yes later loads.
    let save9 = tmp.path.join("saves9");
    write_env(&save9, &env_on);
    let header = synthetic_header();
    write_quick(&save9, 0, (5, 8), &quick_dat(header, "Confirm", 909));
    let mut app = app_for(&game, &save9, true, None);
    ready_title(&mut app);
    press_f8(&mut app);
    assert_eq!(app.system_page, SystemPage::ConfirmQuickLoad);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    assert!(app.title_menu_active);
    assert_eq!(app.title_closing_transition_remaining, 0);
    assert_ne!(app.runtime.vm.vars.get(100).unwrap(), 909);
    press_f8(&mut app);
    assert_eq!(app.system_page, SystemPage::ConfirmQuickLoad);
    click_confirm_button(&mut app, GENERIC_CONFIRM_YES_RECT);
    assert!(app.title_closing_transition_remaining > 0);
    finish_title_close(&mut app);
    assert!(!app.title_menu_active);
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 909);
    // Right click also means no.
    app.close();
}

#[test]
fn f8_edges_and_opening_transition() {
    let tmp = TempDir::new("tql_c1214");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    write_quick(&save_dir, 0, (5, 8), &quick_dat(header, "Edge", 121));

    // held from before title ready does nothing until released.
    let mut app = app_for(&game, &save_dir, false, None);
    app.handle_event(&InputEvent::keydown(SDLK_F8));
    app.open_title_menu();
    ready_title(&mut app);
    assert_eq!(app.title_closing_transition_remaining, 0);
    assert!(!app.system_active);
    // Auto-repeat while still held is ignored too.
    app.handle_event(&InputEvent::keydown_full(SDLK_F8, 0, true, 0));
    assert_eq!(app.title_closing_transition_remaining, 0);
    assert!(!app.system_active);
    app.handle_event(&InputEvent::keyup(SDLK_F8));
    press_f8(&mut app);
    finish_title_close(&mut app);
    assert!(app.runtime.vm.vars.get(100) == Ok(121));
    app.close();

    // F8 during the opening transition is ignored and not
    // remembered after it finishes.
    let mut app = app_for(&game, &save_dir, true, None);
    assert!(app.title_opening_transition_remaining > 0);
    press_f8(&mut app);
    for _ in 0..20 {
        app.logic_tick();
    }
    assert_eq!(app.title_opening_transition_remaining, 0);
    assert_eq!(app.title_closing_transition_remaining, 0);
    assert!(!app.system_active);
    assert!(app.title_menu_active);
    // After the transition an explicit new press works.
    press_f8(&mut app);
    assert!(app.title_closing_transition_remaining > 0);
    app.close();
}

#[test]
fn f8_same_frame_as_start_click_has_priority() {
    let tmp = TempDir::new("tql_c13");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&game, &save_dir, true, None);
    ready_title(&mut app);
    app.present_frame().unwrap();
    let start = app
        .last_title_hits
        .iter()
        .find(|hit| hit.label == "Start" || hit.label == "New Game")
        .unwrap()
        .rect;
    let sx = (start.x + start.width / 2) as f32;
    let sy = (start.y + start.height / 2) as f32;
    // F8 first, then click in the same frame.
    app.handle_event(&InputEvent::keydown(SDLK_F8));
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        sx,
        sy,
        None,
    ));
    assert!(app.title_menu_active);
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert_eq!(app.system_message.as_deref(), Some("There is no quick save yet."));
    assert!(app.name_dialog.is_none());
    assert_eq!(app.runtime.steps, 0);
    assert!(!app
        .runtime
        .events()
        .iter()
        .any(|e| e.kind == "title_action" && e.data.get("action") == Some(&json!("new_game"))));
    app.close();

    // Click first, then F8 in the same frame, also discards the click.
    let mut app = app_for(&game, &save_dir, true, None);
    ready_title(&mut app);
    app.present_frame().unwrap();
    let start = app
        .last_title_hits
        .iter()
        .find(|hit| hit.label == "Start" || hit.label == "New Game")
        .unwrap()
        .rect;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (start.x + start.width / 2) as f32,
        (start.y + start.height / 2) as f32,
        None,
    ));
    app.handle_event(&InputEvent::keydown(SDLK_F8));
    assert!(app.title_menu_active);
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert_eq!(app.system_message.as_deref(), Some("There is no quick save yet."));
    assert!(app.name_dialog.is_none());
    app.close();
}

#[test]
fn cursor_rotation_and_failed_write_rollback() {
    let tmp = TempDir::new("tql_c151617");
    let game = make_game(&tmp, "game", (5, 8));
    let header = synthetic_header();

    // cursor on slot 8 (value 7) -> quick save writes qsave01.
    let save15 = tmp.path.join("saves15");
    let p8 = write_quick(&save15, 7, (5, 8), &quick_dat(header, "Eight", 808));
    set_file_mtime_unix(&p8, 10 * 3600).unwrap();
    let mut app = app_for(&game, &save15, false, None);
    app.logic_tick();
    assert!(app.waiting_text);
    app.runtime.vm.vars.set(100, 155).unwrap();
    assert_eq!(app.quick_load_cursor, Some(7));
    assert!(app.quick_save());
    assert_eq!(app.quick_load_cursor, Some(0));
    assert!(save15.join("qsave01.dat").is_file());
    let dat = parse_quick_save_dat(&fs::read(save15.join("qsave01.dat")).unwrap(), &header).unwrap();
    assert_eq!(dat.variables[100], 155);
    app.runtime.vm.vars.set(100, 999).unwrap();
    assert!(app.quick_load());
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 155);
    app.close();

    // cursor none -> quick save writes qsave01 and cursor 0.
    let save16 = tmp.path.join("saves16");
    let mut app = app_for(&game, &save16, false, None);
    app.logic_tick();
    assert!(app.waiting_text);
    app.runtime.vm.vars.set(100, 166).unwrap();
    assert_eq!(app.quick_load_cursor, None);
    assert!(app.quick_save());
    assert_eq!(app.quick_load_cursor, Some(0));
    assert!(save16.join("qsave01.dat").is_file());
    app.close();

    // cursor 2, quick save fails -> cursor stays 2; later quick
    // load reads qsave03.
    let save17 = tmp.path.join("saves17");
    let p3 = write_quick(&save17, 2, (5, 8), &quick_dat(header, "Three", 333));
    set_file_mtime_unix(&p3, 10 * 3600).unwrap();
    let mut app = app_for(&game, &save17, false, None);
    app.logic_tick();
    assert!(app.waiting_text);
    assert_eq!(app.quick_load_cursor, Some(2));
    // qsave04.dat is the next rotation target; make it impossible to rename a
    // file over a directory.
    fs::create_dir_all(save17.join("qsave04.dat")).unwrap();
    app.runtime.vm.vars.set(100, 444).unwrap();
    assert!(!app.quick_save());
    assert_eq!(app.quick_load_cursor, Some(2));
    assert!(save17.join("qsave04.dat").is_dir());
    app.runtime.vm.vars.set(100, 999).unwrap();
    assert!(app.quick_load());
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 333);
    app.close();
}

#[test]
fn delete_all_quick_saves_resets_cursor() {
    let tmp = TempDir::new("tql_c18");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    write_quick(&save_dir, 0, (5, 8), &quick_dat(header, "One", 101));
    let mut app = app_for(&game, &save_dir, true, None);
    ready_title(&mut app);
    assert_eq!(app.quick_load_cursor, Some(0));
    app.delete_all_quick_saves();
    assert_eq!(app.quick_load_cursor, None);
    assert!(!save_dir.join("qsave01.dat").exists());
    // Returning to the title does not re-examine files and the cursor stays none.
    app.open_title_menu();
    ready_title(&mut app);
    assert_eq!(app.quick_load_cursor, None);
    press_f8(&mut app);
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert_eq!(app.system_message.as_deref(), Some("There is no quick save yet."));
    app.close();
}

#[test]
fn quick_save_dat_format_bytes_key_and_sizes() {
    let header = synthetic_header();
    let mut vars = [0i32; ORIGINAL_SAVE_VARIABLE_COUNT];
    vars[5] = 123;
    // seed 4660 -> key 52; title "AB", empty comment -> block0
    // stored as 75 76 34 34.
    let dat = OriginalSaveDat::from_text(
        header,
        4660,
        "AB",
        "",
        0,
        0,
        &vars,
        vec![],
    )
    .unwrap();
    let bytes = encode_original_save_dat(&dat).unwrap();
    assert_eq!(&bytes[0..32], &header);
    assert_eq!(&bytes[32..36], &[0x34, 0x12, 0x00, 0x00]);
    assert_eq!(u32::from_le_bytes(bytes[36..40].try_into().unwrap()), 4);
    assert_eq!(&bytes[40..44], &[0x75, 0x76, 0x34, 0x34]);
    let parsed = parse_original_save_dat(&bytes, &header).unwrap();
    assert_eq!(parsed.seed, 4660);
    assert_eq!(parsed.title, "AB");
    assert_eq!(parsed.comment, "");
    assert_eq!(parsed.variables, vars);

    // block0 of 4 bytes, block2 holding one ID -> L2 = 8 and
    // total file size 48 + 4 + 2056 + 8 = 2116.
    let one_id = OriginalSaveDat::from_text(
        header,
        0x2222,
        "AB",
        "",
        0,
        0,
        &vars,
        vec![7],
    )
    .unwrap();
    let one_bytes = encode_original_save_dat(&one_id).unwrap();
    let l0 = u32::from_le_bytes(one_bytes[36..40].try_into().unwrap()) as usize;
    assert_eq!(l0, 4);
    let l1_pos = 40 + l0;
    let l1 = u32::from_le_bytes(one_bytes[l1_pos..l1_pos + 4].try_into().unwrap()) as usize;
    assert_eq!(l1, ORIGINAL_SAVE_BLOCK1_LEN);
    let l2_pos = l1_pos + 4 + l1;
    let l2 = u32::from_le_bytes(one_bytes[l2_pos..l2_pos + 4].try_into().unwrap()) as usize;
    assert_eq!(l2, 8);
    assert_eq!(one_bytes.len(), 2116);
    assert_eq!(one_bytes.len(), 48 + l0 + l1 + l2);
}

#[test]
fn env_confirm_byte_offsets_defaults_and_dialog() {
    let off = env_bytes_for_quick_load(false);
    let on = env_bytes_for_quick_load(true);
    assert_eq!(off.len(), 109);
    assert_eq!(on.len(), 109);
    assert_eq!(off[89], 0);
    assert_eq!(on[89], 1);
    assert_eq!(
        off.len() - QUICK_LOAD_CONFIRM_ENV_OFFSET_FROM_END,
        89
    );
    let parsed_off = parse_env_ini(&off).unwrap();
    let parsed_on = parse_env_ini(&on).unwrap();
    assert!(!parsed_off.confirm_quick_load());
    assert!(parsed_on.confirm_quick_load());
    assert!(!parsed_off.tail.confirm_switches[2] != 0);
    assert!(!quick_load_confirmation_from_env_bytes(&off));
    assert!(quick_load_confirmation_from_env_bytes(&on));
    assert!(!quick_load_confirmation_from_env_bytes(&off[..10]));

    // env byte 1 -> F8 shows the confirmation dialog.
    let tmp = TempDir::new("tql_c22");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    write_env(&save_dir, &on);
    let mut app = app_for(&game, &save_dir, true, None);
    ready_title(&mut app);
    press_f8(&mut app);
    assert_eq!(app.system_page, SystemPage::ConfirmQuickLoad);
    assert!(matches!(
        app.quick_load_dialog(),
        Some(QuickLoadDialogState::Confirm)
    ));
    app.close();
}

#[test]
fn quick_load_restores_variables_and_keeps_player_names() {
    let tmp = TempDir::new("tql_c23");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    let dat = OriginalSaveDat::from_text(
        header,
        0x1234,
        "Vars",
        "",
        0,
        0,
        &vars_with(-7),
        vec![0],
    )
    .unwrap();
    write_quick(&save_dir, 0, (5, 8), &dat);
    let mut app = app_for(&game, &save_dir, true, Some(header));
    app.player_profile.given_name = "KeepFirst".into();
    app.player_profile.family_name = "KeepLast".into();
    app.player_profile.name_registration_skip = true;
    ready_title(&mut app);
    assert_eq!(app.quick_load_cursor, Some(0));
    press_f8(&mut app);
    finish_title_close(&mut app);
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), -7);
    assert_eq!(app.player_profile.given_name, "KeepFirst");
    assert_eq!(app.player_profile.family_name, "KeepLast");
    assert!(app.player_profile.name_registration_skip);
    assert_eq!(app.quick_load_cursor, Some(0));
    app.close();
}

#[test]
fn quick_save_format_errors_and_inconsistent_save_are_failed_reads() {
    let tmp = TempDir::new("tql_badformat");
    let game = make_game(&tmp, "game", (5, 8));
    let header = synthetic_header();
    let dat = quick_dat(header, "Bad", 1);
    let good = encode_original_save_dat(&dat).unwrap();
    // Strict header, truncation, trailing bytes, block1 length, block2 length.
    let mut wrong_header = header;
    wrong_header[0] ^= 1;
    assert!(parse_quick_save_dat(&good, &wrong_header).is_err());
    for cut in [0, 3, 31, 32, 35, 36, 40, good.len() - 1] {
        assert!(parse_quick_save_dat(&good[..cut], &header).is_err(), "cut {cut}");
    }
    let mut trailing = good.clone();
    trailing.push(0);
    assert!(parse_quick_save_dat(&trailing, &header).is_err());
    // Parseable file naming a missing script/save point counts as failed and
    // leaves runtime variables untouched.
    let save_dir = tmp.path.join("saves");
    let mut bad_script = quick_dat(header, "NoScript", 555);
    bad_script.script_index = 99;
    write_quick(&save_dir, 0, (5, 8), &bad_script);
    let mut app = app_for(&game, &save_dir, true, Some(header));
    app.runtime.vm.vars.set(100, 999).unwrap();
    ready_title(&mut app);
    press_f8(&mut app);
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert_eq!(app.system_message.as_deref(), Some("The quick save could not be loaded. Nothing has changed."));
    assert!(app.title_menu_active);
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 999);
    app.close();
}

#[test]
fn older_title_six_slots_sosf_ini_rebuild_preserve_and_f8_ignored() {
    let tmp = TempDir::new("tql_older");
    let game = make_game(&tmp, "game", (5, 7));
    let header = synthetic_header();
    assert_eq!(quick_slot_count((5, 7)), 6);
    assert_eq!(quick_slot_count((5, 8)), 8);
    assert_eq!(next_quick_slot(Some(5), 6), Some(0));
    assert_eq!(next_quick_slot(None, 6), Some(0));

    // sosf.ini layout round-trip and preservation of the five other fields and
    // counted u16 values.
    let state = SosfIniState {
        quick_cursor: 2,
        auto_cursor: 3,
        other_fields: [11, 22, 33, 44, 55],
        slots: vec![7, 9, 1000],
    };
    let encoded = encode_sosf_ini_state(&state).unwrap();
    assert_eq!(&encoded[0..4], &2i32.to_le_bytes());
    assert_eq!(&encoded[4..8], &3i32.to_le_bytes());
    assert_eq!(encoded.len(), 28 + 4 + 3 * 2);
    assert_eq!(parse_sosf_ini_state(&encoded).unwrap(), state);
    assert_eq!(parse_sosf_ini(&encoded).unwrap().slots, vec![7, 9, 1000]);

    // Rebuild when sosf.ini is malformed: cursor comes from newest valid quick
    // file, and sosf.ini is written at exit.
    let save_dir = tmp.path.join("saves_old");
    let p2 = write_quick(&save_dir, 1, (5, 7), &quick_dat(header, "OldTwo", 222));
    let p5 = write_quick(&save_dir, 4, (5, 7), &quick_dat(header, "OldFive", 555));
    set_file_mtime_unix(&p2, 9 * 3600).unwrap();
    set_file_mtime_unix(&p5, 11 * 3600).unwrap();
    fs::write(save_dir.join("sosf.ini"), b"broken").unwrap();
    let mut app = app_for(&game, &save_dir, true, None);
    ready_title(&mut app);
    assert_eq!(app.quick_load_cursor, Some(4));
    // F8 is ignored on older titles; F6 still opens the load screen.
    press_f8(&mut app);
    assert_eq!(app.title_closing_transition_remaining, 0);
    assert!(!app.system_active);
    app.handle_event(&InputEvent::keydown(SDLK_F6));
    assert_eq!(app.system_page, SystemPage::Load);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.close();
    let written = read_sosf_ini_state(&save_dir).unwrap().unwrap();
    assert_eq!(written.quick_cursor_slot(), Some(4));

    // Valid sosf.ini is preserved on exit, including fields/auto cursor/slots.
    let save_dir2 = tmp.path.join("saves_old_valid");
    fs::create_dir_all(&save_dir2).unwrap();
    write_sosf_ini_atomic(&save_dir2.join("sosf.ini"), &state).unwrap();
    let mut app = app_for(&game, &save_dir2, true, Some(header));
    assert_eq!(app.quick_load_cursor, Some(2));
    app.close();
    let written = read_sosf_ini_state(&save_dir2).unwrap().unwrap();
    assert_eq!(written.auto_cursor, 3);
    assert_eq!(written.other_fields, [11, 22, 33, 44, 55]);
    assert_eq!(written.slots, vec![7, 9, 1000]);
    assert_eq!(written.quick_cursor_slot(), Some(2));

    // Newer titles neither read nor write sosf.ini.
    let newer_game = make_game(&tmp, "game58", (5, 8));
    let newer_save = tmp.path.join("saves_newer");
    fs::create_dir_all(&newer_save).unwrap();
    let marker = b"untouched-sosf".to_vec();
    fs::write(newer_save.join("sosf.ini"), &marker).unwrap();
    let mut app = app_for(&newer_game, &newer_save, true, Some(header));
    assert_eq!(app.quick_load_cursor, None);
    app.close();
    assert_eq!(fs::read(newer_save.join("sosf.ini")).unwrap(), marker);
}

#[test]
fn config_confirm_quick_load_toggle_updates_env_byte_and_persists() {
    let tmp = TempDir::new("tql_toggle");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let mut bytes = env_bytes_for_quick_load(false);
    write_env(&save_dir, &bytes);
    let mut app = app_for(&game, &save_dir, true, None);
    assert!(!app.quick_load_confirmation_enabled());
    app.open_system_page(SystemPage::Config, 0);
    let options = app.system_menu_options();
    let index = options
        .iter()
        .position(|option| option.starts_with("Confirm Quick Load:"))
        .expect("confirm quick load option");
    assert_eq!(options[index], "Confirm Quick Load: OFF");
    app.system_selected_index = index;
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.quick_load_confirmation_enabled());
    app.close();
    bytes[89] = 1;
    // Parsed env writer preserves the rest of the file and sets the byte.
    assert_eq!(fs::read(save_dir.join("env.ini")).unwrap(), bytes);
    let parsed = parse_env_ini(&fs::read(save_dir.join("env.ini")).unwrap()).unwrap();
    assert!(parsed.confirm_quick_load());
}

#[test]
fn right_click_on_title_does_not_load_or_open_system_menu() {
    let tmp = TempDir::new("tql_right");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    write_quick(&save_dir, 0, (5, 8), &quick_dat(header, "Right", 321));
    let mut app = app_for(&game, &save_dir, true, Some(header));
    ready_title(&mut app);
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        640.0,
        360.0,
        None,
    ));
    assert!(app.title_menu_active);
    assert!(!app.system_active);
    assert_eq!(app.title_closing_transition_remaining, 0);
    assert_ne!(app.runtime.vm.vars.get(100).unwrap(), 321);
    app.close();
}

#[test]
fn title_quick_load_clears_history_and_stops_audio() {
    let tmp = TempDir::new("tql_postload");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    write_quick(&save_dir, 0, (5, 8), &quick_dat(header, "Post", 456));
    let mut app = app_for(&game, &save_dir, false, None);
    app.logic_tick();
    assert!(app.waiting_text);
    app.runtime.vm.audio_state.bgm = Some(json!({"file_index": 1}));
    app.backlog.push(kaguya_native::app::BacklogEntry {
        tick: 0,
        speaker: Some("Old".into()),
        text: "old line".into(),
        signature: "old".into(),
    });
    app.runtime.queue_scene_key("load screen", "test");
    app.open_title_menu();
    ready_title(&mut app);
    press_f8(&mut app);
    finish_title_close(&mut app);
    assert!(!app.title_menu_active);
    assert!(app.backlog.is_empty());
    assert!(app.runtime.vm.audio_state.bgm.is_none());
    assert!(app.runtime.post_load.is_none());
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 456);
    app.close();
}


#[test]
fn f8_ctrl_confirmation_error_and_closing_ignored_and_f6_opens_load() {
    let tmp = TempDir::new("tql_f8gates");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    write_quick(&save_dir, 0, (5, 8), &quick_dat(header, "Gate", 404));

    // Ctrl held with F8 is ignored.
    let mut app = app_for(&game, &save_dir, true, None);
    ready_title(&mut app);
    app.handle_event(&InputEvent::keydown(kaguya_native::sdl3::SDLK_LCTRL));
    press_f8(&mut app);
    assert_eq!(app.title_closing_transition_remaining, 0);
    assert!(!app.system_active);
    app.handle_event(&InputEvent::keyup(kaguya_native::sdl3::SDLK_LCTRL));
    press_f8(&mut app);
    assert!(app.title_closing_transition_remaining > 0);
    // F8 during the closing transition is ignored.
    let before = app.title_closing_transition_remaining;
    press_f8(&mut app);
    assert_eq!(app.title_closing_transition_remaining, before);
    app.close();

    // F6 opens the load screen once the opening transition has finished.
    let mut app = app_for(&game, &save_dir, true, None);
    assert!(app.title_opening_transition_remaining > 0);
    app.handle_event(&InputEvent::keydown(SDLK_F6));
    assert!(!app.system_active);
    ready_title(&mut app);
    app.handle_event(&InputEvent::keydown(SDLK_F6));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    assert_eq!(app.runtime.steps, 0);
    app.close();
}

#[test]
fn f8_priority_over_continue_click_loads_instead_of_opening_load_screen() {
    let tmp = TempDir::new("tql_priority_continue");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    write_quick(&save_dir, 0, (5, 8), &quick_dat(header, "Priority", 707));
    let mut app = app_for(&game, &save_dir, true, None);
    ready_title(&mut app);
    let (cx, cy) = title_hit_center(&mut app, "Continue");
    app.handle_event(&InputEvent::keydown(SDLK_F8));
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        cx,
        cy,
        None,
    ));
    assert!(!app.system_active);
    assert!(app.title_closing_transition_remaining > 0);
    finish_title_close(&mut app);
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 707);
    app.close();
}

#[test]
fn confirmation_dialog_uses_small_generic_layout_and_right_click_cancels() {
    let tmp = TempDir::new("tql_confirm_layout");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    write_env(&save_dir, &env_bytes_for_quick_load(true));
    let mut app = app_for(&game, &save_dir, true, None);
    ready_title(&mut app);
    press_f8(&mut app);
    app.present_frame().unwrap();
    assert_eq!(app.last_system_hits.len(), 2);
    assert_eq!(app.last_system_hits[0].label, "Yes");
    assert_eq!(app.last_system_hits[1].label, "No");
    assert_eq!(app.last_system_hits[0].rect, GENERIC_CONFIRM_YES_RECT);
    assert_eq!(app.last_system_hits[1].rect, GENERIC_CONFIRM_NO_RECT);
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_RIGHT,
        640.0,
        360.0,
        None,
    ));
    assert!(!app.system_active);
    assert!(app.title_menu_active);
    assert_eq!(app.last_quick_load_error, None);
    app.close();
}

#[test]
fn malformed_env_defaults_quick_load_confirmation_off() {
    let tmp = TempDir::new("tql_bad_env");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let mut bad = env_bytes_for_quick_load(true);
    bad.push(0); // trailing byte makes the file malformed
    write_env(&save_dir, &bad);
    let mut app = app_for(&game, &save_dir, true, None);
    assert_eq!(app.open_message().map(|(id, _)| id.id()), Some("system-data"));
    app.dismiss_message();
    ready_title(&mut app);
    press_f8(&mut app);
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert_eq!(app.system_message.as_deref(), Some("There is no quick save yet."));
    app.close();
}

#[test]
fn error_ok_retry_and_read_command_ids_restored() {
    let tmp = TempDir::new("tql_retry");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    let dat = OriginalSaveDat::from_text(
        header,
        0x1234,
        "Retry",
        "",
        0,
        0,
        &vars_with(818),
        vec![0, 0],
    )
    .unwrap();
    let path = write_quick(&save_dir, 0, (5, 8), &dat);
    let saved_bytes = fs::read(&path).unwrap();
    let mut app = app_for(&game, &save_dir, true, Some(header));
    ready_title(&mut app);
    // Remove after startup -> failure; put it back and retry after OK.
    fs::remove_file(&path).unwrap();
    press_f8(&mut app);
    assert_eq!(app.system_message.as_deref(), Some("The quick save could not be loaded. Nothing has changed."));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.system_active);
    assert!(app.title_menu_active);
    fs::write(&path, &saved_bytes).unwrap();
    press_f8(&mut app);
    finish_title_close(&mut app);
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 818);
    assert_eq!(app.runtime.original_read_command_ids, vec![0, 0]);
    assert!(!app.read_signatures.is_empty());
    app.close();
}

#[test]
fn older_title_quick_save_rotates_six_slots_and_delete_all_resets_sosf() {
    let tmp = TempDir::new("tql_old_rotate");
    let game = make_game(&tmp, "game", (5, 7));
    let save_dir = tmp.path.join("saves");
    let mut app = app_for(&game, &save_dir, false, None);
    for _ in 0..10 {
        app.logic_tick();
        if app.waiting_text {
            break;
        }
    }
    assert!(app.waiting_text);
    for expected in 0..6usize {
        app.runtime.vm.vars.set(100, expected as i64 + 10).unwrap();
        assert!(app.quick_save());
        assert_eq!(app.quick_load_cursor, Some(expected));
        assert!(save_dir.join(format!("qsave{:02}.dat", expected + 1)).is_file());
    }
    app.runtime.vm.vars.set(100, 99).unwrap();
    assert!(app.quick_save());
    assert_eq!(app.quick_load_cursor, Some(0));
    assert!(save_dir.join("qsave01.dat").is_file());
    // Cursor value is written to sosf.ini at exit.
    app.close();
    let sosf = read_sosf_ini_state(&save_dir).unwrap().unwrap();
    assert_eq!(sosf.quick_cursor_slot(), Some(0));

    let mut app = app_for(&game, &save_dir, false, None);
    assert_eq!(app.quick_load_cursor, Some(0));
    app.delete_all_quick_saves();
    assert_eq!(app.quick_load_cursor, None);
    for slot in 1..=6 {
        assert!(!save_dir.join(format!("qsave{slot:02}.dat")).exists());
    }
    app.close();
    let sosf = read_sosf_ini_state(&save_dir).unwrap().unwrap();
    assert_eq!(sosf.quick_cursor_slot(), None);
}

#[test]
fn startup_header_is_discovered_from_existing_quick_save_without_configuration() {
    let tmp = TempDir::new("tql_discover");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    write_quick(&save_dir, 0, (5, 8), &quick_dat(header, "Discovered", 123));
    let mut app = app_for(&game, &save_dir, true, None);
    assert_eq!(app.quick_load_header(), Some(header));
    ready_title(&mut app);
    press_f8(&mut app);
    finish_title_close(&mut app);
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 123);
    app.close();
}


#[test]
fn f8_nonrepeat_keydown_without_keyup_can_retry_and_repeat_event_is_ignored() {
    let tmp = TempDir::new("tql_f8_retry_nokeyup");
    let game = make_game(&tmp, "game", (5, 8));
    let save_dir = tmp.path.join("saves");
    let header = synthetic_header();
    write_quick(&save_dir, 0, (5, 8), &quick_dat(header, "RetryNoUp", 135));
    let mut app = app_for(&game, &save_dir, true, Some(header));
    ready_title(&mut app);
    // First press opens no-save error (file removed after startup is not used
    // here); instead use an existing file with confirmation on so the first
    // press opens the dialog and the second keydown without keyup can retry.
    app.close();
    let save_on = tmp.path.join("saves_on");
    write_env(&save_on, &env_bytes_for_quick_load(true));
    write_quick(&save_on, 0, (5, 8), &quick_dat(header, "RetryNoUp", 135));
    let mut app = app_for(&game, &save_on, true, None);
    ready_title(&mut app);
    app.handle_event(&InputEvent::keydown(SDLK_F8));
    assert_eq!(app.system_page, SystemPage::ConfirmQuickLoad);
    // Auto-repeat while the dialog is open is ignored.
    app.handle_event(&InputEvent::keydown_full(SDLK_F8, 0, true, 0));
    assert_eq!(app.system_page, SystemPage::ConfirmQuickLoad);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(!app.system_active);
    // A fresh non-repeat keydown without an intervening keyup still counts as
    // a new synthetic press.
    app.handle_event(&InputEvent::keydown(SDLK_F8));
    assert_eq!(app.system_page, SystemPage::ConfirmQuickLoad);
    app.close();
}

fn app_for_packs(
    dir: &Path,
    save_dir: &Path,
    show_title: bool,
    banner: Option<[u8; 32]>,
    title_pack_path: Option<&str>,
    ui_pack_path: Option<&str>,
) -> InteractiveApp {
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
            show_title_menu: show_title,
            original_save_banner: banner,
            config_enabled: false,
            title_pack_path: title_pack_path.map(str::to_string),
            ui_pack_path: ui_pack_path.map(str::to_string),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

#[test]
fn configured_replay_variable_index_300_is_used_from_title_pack_and_ui_pack() {
    let tmp = TempDir::new("tql_replay_index");
    let game = make_game(&tmp, "game", (5, 8));
    let header = synthetic_header();
    let pack_json = json!({
        "schema_version": 1,
        "variables": {"replay": {"index": 300, "name": "ignored"}},
        "title": {}
    })
    .to_string();
    let title_path = tmp.path.join("title.json");
    let ui_path = tmp.path.join("ui.json");
    fs::write(&title_path, &pack_json).unwrap();
    fs::write(&ui_path, &pack_json).unwrap();
    let title_path = title_path.to_string_lossy().into_owned();
    let ui_path = ui_path.to_string_lossy().into_owned();

    for (label, title_pack, ui_pack) in [
        ("title-pack", Some(title_path.as_str()), None),
        ("ui-pack", None, Some(ui_path.as_str())),
    ] {
        let save_dir = tmp.path.join(format!("saves_{label}"));
        write_quick(
            &save_dir,
            0,
            (5, 8),
            &quick_dat(header, "Indexed replay", 424),
        );

        // Entering the title reads and resets variable 300 (not default 5).
        let mut app = app_for_packs(
            &game,
            &save_dir,
            false,
            Some(header),
            title_pack,
            ui_pack,
        );
        assert_eq!(app.replay_variable, Some(300), "{label}");
        app.runtime.vm.vars.set(5, 9).unwrap();
        app.runtime.vm.vars.set(300, 7).unwrap();
        app.open_title_menu();
        let enter = app
            .runtime
            .vm
            .events
            .iter()
            .rev()
            .find(|event| event.kind == "title_scene_enter")
            .expect("title_scene_enter event");
        assert_eq!(enter.data.get("replay_before"), Some(&json!(7)), "{label}");
        assert_eq!(enter.data.get("replay_entry"), Some(&json!(true)), "{label}");
        assert_eq!(app.runtime.vm.vars.get(300).unwrap(), 0, "{label}");
        assert_eq!(app.runtime.vm.vars.get(5).unwrap(), 9, "{label}");

        ready_title(&mut app);
        // F8 checks the configured replay variable 300, not 5.
        app.runtime.vm.vars.set(300, 1).unwrap();
        press_f8(&mut app);
        assert_eq!(
            app.title_closing_transition_remaining, 0,
            "{label}: nonzero replay 300 must block F8"
        );
        assert!(!app.system_active, "{label}");
        app.runtime.vm.vars.set(300, 0).unwrap();
        app.runtime.vm.vars.set(5, 1).unwrap();
        press_f8(&mut app);
        assert!(
            app.title_closing_transition_remaining > 0,
            "{label}: zero configured replay 300 must allow F8 even when variable 5 is nonzero"
        );
        finish_title_close(&mut app);
        assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 424, "{label}");
        app.close();
    }
}
