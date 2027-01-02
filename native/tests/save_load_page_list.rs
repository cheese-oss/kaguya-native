//! The save/load screen's page list (v5.8 and v5.7 layouts, scrolling,
//! selection and picture control geometry), on invented games made of
//! single-colour pictures.

#[allow(dead_code)]
#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::persistence::{SaveStore, SlotFamily};
use kaguya_native::render::{FrameBuffer, MenuHitRegion};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_DOWN, SDLK_ESCAPE, SDLK_PAGEDOWN,
    SDLK_RETURN, SDLK_UP, Sdl, SyntheticSDL3,
};
use kaguya_native::system::SaveLoadTab;
use kaguya_native::ui::Rect;
use kaguya_native::ui_pack::UiPack;
use serde_json::{Map, Value, json};

type Color = [u8; 4];

const DISPLAY: i32 = 32;
const TITLE: i32 = 41;
const UP: i32 = 50;
const DOWN: i32 = 51;
const ROW: i32 = 100;
const BAR: i32 = 96;

const STATES: [&str; 5] = ["normal", "off", "hover", "click", "off_hover"];
const THUMB: Color = [250, 250, 10, 255];
const THUMB_L: Color = [250, 250, 90, 255];
const MARK: Color = [10, 250, 10, 255];
const MARK_CURRENT: Color = [10, 250, 250, 255];
const NEW: Color = [250, 10, 250, 255];
const NEW_L: Color = [150, 10, 150, 255];
const BADGE: Color = [240, 120, 10, 255];
const BADGE_L: Color = [120, 60, 10, 255];

fn state_index(state: &str) -> u8 {
    STATES.iter().position(|s| *s == state).unwrap() as u8
}
fn row_color(state: &str) -> Color {
    [10, 20, 40 + 40 * state_index(state), 255]
}
fn up_color(state: &str) -> Color {
    [90, 20, 40 + 40 * state_index(state), 255]
}
fn down_color(state: &str) -> Color {
    [130, 20, 40 + 40 * state_index(state), 255]
}
fn digit_color(digit: u32, state: &str) -> Color {
    [20 * digit as u8 + 15, 60 + 40 * state_index(state), 201, 255]
}

fn picture(assets: &mut Vec<AssetSpec>, name: &str, w: u32, h: u32, color: Color) -> String {
    let rows = vec![vec![color; w as usize]; h as usize];
    assets.push(AssetSpec::new(
        "vrm",
        name,
        &build_ap(w, h, &rows, 32, b""),
    ));
    name.to_string()
}

fn with_states(
    assets: &mut Vec<AssetSpec>,
    stem: &str,
    states: &[&str],
    size: (u32, u32),
    color: fn(&str) -> Color,
) -> Value {
    let map: Map<String, Value> = states
        .iter()
        .map(|state| {
            let name = format!("{stem}_{state}.alp");
            picture(assets, &name, size.0, size.1, color(state));
            (state.to_string(), json!(name))
        })
        .collect();
    json!({ "states": map })
}

fn main_script(older: bool) -> Vec<u8> {
    let mut set = vec![0u8, 0];
    set.extend_from_slice(&u16le(105));
    set.extend_from_slice(&i32le(0));
    set.extend_from_slice(&i32le(42));
    // The newer generation's text instruction has one word more.
    let words: &[i32] = if older {
        &[0, 0, -1, -1, -1, -1, -1, -1, -1, 1]
    } else {
        &[0, 0, -1, -1, -1, -1, -1, -1, -1, -1, 1]
    };
    let text: Vec<u8> = words.iter().flat_map(|word| i32le(*word)).collect();
    build_script(
        &[
            instruction(0x01, &set),
            instruction(0x07, &text),
            instruction(0x04, b""),
        ],
        3,
        if older { None } else { Some(vec![]) },
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

struct Fixture {
    _tmp: TempDir,
    dir: PathBuf,
    save_dir: PathBuf,
    pack: Value,
    older: bool,
}

fn write(name: &str, older: bool, assets: Vec<AssetSpec>, pack: Value) -> Fixture {
    let tmp = TempDir::new(name);
    let dir = tmp.path.join("game");
    let mut params = ParamsSpec::new(if older { (5, 7) } else { (5, 8) });
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Narrator")];
    message.messages = vec![MessageItem::text("A line")];
    message.commands = vec![(0, vec![0])];
    let mut all = vec![AssetSpec::new("scr", "main.scr", &main_script(older))];
    all.extend(assets);
    write_game_dir(&dir, &params, &message, &all);
    let save_dir = tmp.path.join("saves");
    Fixture {
        _tmp: tmp,
        dir,
        save_dir,
        pack,
        older,
    }
}

/// A newer game. The pack names the list's pictures but no saved-page mark;
/// the archive has both marks and the Load twins.
fn newer(name: &str) -> Fixture {
    let mut assets = Vec::new();
    let a = &mut assets;
    let button = with_states(a, "row", &STATES, (170, 33), row_color);
    let up = with_states(a, "up", &STATES[..4], (170, 35), up_color);
    let down = with_states(a, "down", &STATES[..4], (170, 35), down_color);
    let bar = picture(a, "bar.alp", 25, 398, [60, 60, 60, 255]);
    let thumb = picture(a, "thumb.alp", 25, 51, THUMB);
    picture(a, "Lthumb.alp", 25, 51, THUMB_L);
    let new = picture(a, "popnew.alp", 41, 30, NEW);
    picture(a, "Lpopnew.alp", 41, 30, NEW_L);
    for (stem, color) in [("ノーマル＊", MARK), ("タゲ＊", MARK_CURRENT)] {
        picture(a, &format!("{stem}.alp"), 19, 19, color);
        picture(a, &format!("L{stem}.alp"), 19, 19, color);
    }
    let badge = picture(a, "badge.alp", 60, 37, BADGE);
    let badge_l = picture(a, "Lbadge.alp", 60, 37, BADGE_L);
    let mut digits = Map::new();
    for digit in 0..10 {
        let mut states = Map::new();
        for state in ["normal", "hover", "click"] {
            let name = format!("digit{digit}_{state}.alp");
            picture(a, &name, 13, 24, digit_color(digit, state));
            states.insert(state.into(), json!(name));
        }
        digits.insert(digit.to_string(), Value::Object(states));
    }
    let pack = json!({
        "schema_version": 1,
        "save_load": {"assets": {
            "load_variant_prefix": "L",
            "page": {
                "popup_button": button,
                "popup_up": up,
                "popup_down": down,
                "popup_bar": bar,
                "popup_new": new,
                "popup_digits": digits,
                "slide": {"states": {"normal": thumb, "click": thumb}},
            },
            "card": {"new_badge": {"save": badge, "load": badge_l}},
        }}
    });
    write(name, false, assets, pack)
}

const OLDER_UP: Color = [90, 20, 40, 255];
const OLDER_UP_OFF: Color = [90, 20, 80, 255];
const OLDER_DOWN_OFF: Color = [130, 20, 80, 255];
const STRIP: Color = [50, 0, 50, 255];

/// An older game whose pack has the list's pictures.
fn older(name: &str) -> Fixture {
    let mut assets = Vec::new();
    let a = &mut assets;
    let button = with_states(a, "row", &STATES, (123, 39), row_color);
    let up = with_states(a, "up", &STATES[..4], (123, 41), up_color);
    let down = with_states(a, "down", &STATES[..4], (123, 41), down_color);
    let bar = picture(a, "bar.alp", 24, 468, [60, 60, 60, 255]);
    let center = picture(a, "center.alp", 123, 390, STRIP);
    let thumb = picture(a, "thumb.alp", 24, 52, THUMB);
    let mut digits = Map::new();
    for digit in 0..10 {
        let mut states = Map::new();
        for state in &STATES[..4] {
            let name = format!("digit{digit}_{state}.alp");
            picture(a, &name, 24, 25, digit_color(digit, state));
            states.insert((*state).into(), json!(name));
        }
        digits.insert(digit.to_string(), Value::Object(states));
    }
    let pack = json!({
        "schema_version": 1,
        "save_load": {
            "layout": {"version": "v5.7"},
            "assets": {"page": {
                "popup_button": button,
                "popup_up": up,
                "popup_down": down,
                "popup_bar": bar,
                "popup_center": center,
                "popup_digits": digits,
                "slide": {"states": {"normal": thumb, "click": thumb}},
            }}
        }
    });
    write(name, true, assets, pack)
}

fn app_with(fixture: &Fixture, pack: &Value) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        &fixture.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some(if fixture.older { "A" } else { "D" }.into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let mut app = InteractiveApp::new(
        runtime,
        Sdl::new(SyntheticSDL3::new((1280, 720))),
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(fixture.save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            show_title_menu: false,
            ui_pack: Some(UiPack::from_value(pack).unwrap()),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    assert!(app.waiting_text, "{:?}", app.error);
    app
}

fn app(fixture: &Fixture) -> InteractiveApp {
    app_with(fixture, &fixture.pack)
}

// ---------------------------------------------------------------------------
// Saves

/// Save into `slot` and give the save the stored date `date`.
fn save(app: &mut InteractiveApp, fixture: &Fixture, slot: u32, date: &str) {
    assert!(app.save_slot(slot), "{:?}", app.error);
    let store = SaveStore::new(&fixture.dir, Some(&fixture.save_dir));
    let path = if fixture.older {
        store.slot_path_for_v57(SlotFamily::Normal, slot)
    } else {
        store.slot_path_for_v58(SlotFamily::Normal, slot)
    }
    .unwrap();
    let mut value: Value = serde_json::from_str(&fs::read_to_string(&path).unwrap()).unwrap();
    value["metadata"]["date"] = json!(date);
    fs::write(&path, value.to_string()).unwrap();
}

/// The first slot of a page of eight.
fn slot_of(page: u32) -> u32 {
    (page - 1) * 8 + 1
}

// ---------------------------------------------------------------------------
// Driving the screen

fn frame(app: &mut InteractiveApp) -> FrameBuffer {
    app.present_frame().unwrap()
}

fn pixel(frame: &FrameBuffer, x: i32, y: i32) -> Color {
    let at = ((y * frame.width + x) * 4) as usize;
    frame.rgba[at..at + 4].try_into().unwrap()
}

fn hit(app: &mut InteractiveApp, id: i32) -> Option<MenuHitRegion> {
    frame(app);
    app.last_system_hits.iter().find(|h| h.index == id).cloned()
}

fn centre(app: &mut InteractiveApp, id: i32) -> (f32, f32) {
    let r = hit(app, id)
        .unwrap_or_else(|| panic!("no control {id}"))
        .rect;
    ((r.x + r.width / 2) as f32, (r.y + r.height / 2) as f32)
}

fn move_to(app: &mut InteractiveApp, (x, y): (f32, f32)) {
    app.handle_event(&InputEvent::mouse_motion(x, y, 0.0, 0.0, None));
}

fn button(app: &mut InteractiveApp, down: bool, which: u32, (x, y): (f32, f32)) {
    app.handle_event(&InputEvent::mouse_button(down, which, x, y, None));
}

fn click_at(app: &mut InteractiveApp, at: (f32, f32)) {
    move_to(app, at);
    button(app, true, SDL_BUTTON_LEFT, at);
    button(app, false, SDL_BUTTON_LEFT, at);
}

fn click(app: &mut InteractiveApp, id: i32) {
    let at = centre(app, id);
    click_at(app, at);
}

fn key(app: &mut InteractiveApp, code: u32) {
    app.handle_event(&InputEvent::keydown(code));
    app.handle_event(&InputEvent::keyup(code));
}

fn wheel(app: &mut InteractiveApp, at: (f32, f32), up: f32) {
    move_to(app, at);
    app.handle_event(&InputEvent::mouse_wheel(at.0, at.1, 0.0, up));
}

fn open_screen(app: &mut InteractiveApp, page: SystemPage) {
    app.open_system_page(page, 0);
    frame(app);
}

fn open_list(app: &mut InteractiveApp) {
    click(app, DISPLAY);
    assert!(app.save_load_popup.is_some(), "the list did not open");
}

/// Turn the screen to `page` with PgDn.
fn go_to(app: &mut InteractiveApp, page: usize) {
    while app.save_load_display_page() < page {
        key(app, SDLK_PAGEDOWN);
    }
    assert_eq!(app.save_load_display_page(), page);
}

fn save_screen_on(app: &mut InteractiveApp, page: usize) {
    open_screen(app, SystemPage::Save);
    go_to(app, page);
    open_list(app);
}

fn first(app: &InteractiveApp) -> u16 {
    app.save_load_popup.expect("the list is closed").first
}

/// The pages of the listed rows, from the rows' labels.
fn listed(app: &mut InteractiveApp) -> Vec<u32> {
    frame(app);
    let mut rows: Vec<&MenuHitRegion> = app
        .last_system_hits
        .iter()
        .filter(|h| (ROW..ROW + 11).contains(&h.index))
        .collect();
    rows.sort_by_key(|h| h.index);
    rows.iter()
        .map(|h| h.label.trim_start_matches("Page ").parse().unwrap())
        .collect()
}

fn pages(from: u32, to: u32) -> Vec<u32> {
    (from..=to).collect()
}

/// The topmost height at which `color` is found in column `x`.
fn top_of(frame: &FrameBuffer, x: i32, color: Color) -> Option<i32> {
    (0..720).find(|y| pixel(frame, x, *y) == color)
}

fn count_in(frame: &FrameBuffer, rect: Rect, color: Color) -> usize {
    (rect.y..rect.y + rect.height)
        .flat_map(|y| (rect.x..rect.x + rect.width).map(move |x| (x, y)))
        .filter(|(x, y)| pixel(frame, *x, *y) == color)
        .count()
}

const SCREEN: Rect = Rect::new(0, 0, 1280, 720);

/// A newer row's rectangle.
fn row(index: i32) -> Rect {
    Rect::new(1036, 224 + 33 * index, 170, 33)
}

/// The colour of the middle of digit `at` of a newer row.
fn digit_at(frame: &FrameBuffer, index: i32, at: i32) -> Color {
    let r = row(index);
    pixel(frame, r.x + 59 + 20 * at + 6, r.y + 4 + 12)
}

// ---------------------------------------------------------------------------
// Newer

#[test]
fn l1_opening_lists_from_the_current_page() {
    let fixture = newer("l1");
    let mut app = app(&fixture);
    open_screen(&mut app, SystemPage::Save);
    go_to(&mut app, 7);
    let before = frame(&mut app);
    open_list(&mut app);
    move_to(&mut app, (600.0, 60.0));
    assert_eq!(listed(&mut app), pages(7, 17));
    assert_eq!(hit(&mut app, ROW).unwrap().rect, row(0));
    assert_eq!(hit(&mut app, UP).unwrap().rect, Rect::new(1036, 189, 170, 35));
    assert_eq!(hit(&mut app, DOWN).unwrap().rect, Rect::new(1036, 587, 170, 35));
    assert_eq!(hit(&mut app, BAR).unwrap().rect, Rect::new(1214, 207, 25, 398));
    let shown = frame(&mut app);
    // The current row is the disabled picture with the pressed digits 007.
    assert_eq!(pixel(&shown, 1040, 226), row_color("off"));
    for (at, digit) in [0, 0, 7].into_iter().enumerate() {
        assert_eq!(digit_at(&shown, 0, at as i32), digit_color(digit, "click"));
    }
    assert_eq!(pixel(&shown, 1040, 259), row_color("normal"));
    assert_eq!(digit_at(&shown, 1, 2), digit_color(8, "normal"));
    assert_eq!(top_of(&shown, 1220, THUMB), Some(260));
    // The screen behind is dimmed by black at alpha 160, with no panel.
    for (x, y) in [(60, 60), (640, 400), (950, 400), (1260, 700)] {
        let (under, over) = (pixel(&before, x, y), pixel(&shown, x, y));
        for c in 0..3 {
            let expected = u32::from(under[c]) * 95 / 255;
            assert!(
                u32::from(over[c]).abs_diff(expected) <= 2,
                "({x},{y}) {under:?} -> {over:?}"
            );
        }
    }
}

#[test]
fn l2_the_end_limits_the_opening_position() {
    let fixture = newer("l2");
    let mut app = app(&fixture);
    save_screen_on(&mut app, 45);
    move_to(&mut app, (600.0, 60.0));
    assert_eq!(listed(&mut app), pages(40, 50));
    assert_eq!(hit(&mut app, ROW + 5).unwrap().rect.y, 389);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, 1040, 391), row_color("off"));
    assert_eq!(pixel(&shown, 1040, 590), down_color("off"));
    assert_eq!(pixel(&shown, 1040, 192), up_color("normal"));
    assert_eq!(top_of(&shown, 1220, THUMB), Some(554));
}

#[test]
fn l3_the_up_button_is_off_at_the_top() {
    let fixture = newer("l3");
    let mut app = app(&fixture);
    save_screen_on(&mut app, 1);
    assert_eq!(pixel(&frame(&mut app), 1040, 192), up_color("off"));
    click(&mut app, UP);
    assert_eq!(listed(&mut app), pages(1, 11));
    click(&mut app, DOWN);
    assert_eq!(listed(&mut app), pages(2, 12));
    move_to(&mut app, (600.0, 60.0));
    assert_eq!(pixel(&frame(&mut app), 1040, 192), up_color("normal"));
    // The buttons act on release and do not repeat.
    let down = centre(&mut app, DOWN);
    move_to(&mut app, down);
    button(&mut app, true, SDL_BUTTON_LEFT, down);
    assert_eq!(first(&app), 1);
    assert_eq!(pixel(&frame(&mut app), 1040, 590), down_color("click"));
    for _ in 0..90 {
        app.logic_tick();
    }
    button(&mut app, false, SDL_BUTTON_LEFT, down);
    assert_eq!(first(&app), 2);
}

fn two_saves(name: &str) -> (Fixture, InteractiveApp) {
    let fixture = newer(name);
    let mut app = app(&fixture);
    save(&mut app, &fixture, slot_of(3), "31/04/01 10:00");
    save(&mut app, &fixture, slot_of(12), "31/03/09 10:00");
    (fixture, app)
}

#[test]
fn l4_marks_saved_pages_and_one_newest() {
    let (_fixture, mut app) = two_saves("l4");
    save_screen_on(&mut app, 1);
    move_to(&mut app, (600.0, 60.0));
    let shown = frame(&mut app);
    // Page 3 is the third row, page 12 is not listed yet.
    assert_eq!(count_in(&shown, Rect::new(row(2).x + 31, row(2).y + 7, 19, 19), MARK), 361);
    assert_eq!(count_in(&shown, SCREEN, MARK), 361);
    assert_eq!(count_in(&shown, Rect::new(row(2).x + 129, row(2).y + 1, 41, 30), NEW), 41 * 30);
    assert_eq!(count_in(&shown, SCREEN, NEW), 41 * 30);
    click(&mut app, DOWN);
    move_to(&mut app, (600.0, 60.0));
    let shown = frame(&mut app);
    assert_eq!(listed(&mut app), pages(2, 12));
    assert_eq!(count_in(&shown, row(10), MARK), 361);
    assert_eq!(count_in(&shown, row(10), NEW), 0);
}

/// The card badges found on the shown page, with the card they are on.
fn badges(app: &mut InteractiveApp, color: Color) -> Vec<i32> {
    let shown = frame(app);
    (0..8)
        .filter(|card| {
            let rect = hit(app, *card).unwrap().rect;
            count_in(&shown, rect, color) > 0
        })
        .collect()
}

#[test]
fn l5_and_l6_new_follows_the_newest_save_and_loading_keeps_it() {
    let (fixture, mut app) = two_saves("l5");
    open_screen(&mut app, SystemPage::Save);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    save(&mut app, &fixture, 93, "31/05/01 10:00");
    save_screen_on(&mut app, 12);
    move_to(&mut app, (600.0, 60.0));
    assert_eq!(listed(&mut app), pages(12, 22));
    let shown = frame(&mut app);
    assert_eq!(count_in(&shown, row(0), NEW), 41 * 30);
    assert_eq!(count_in(&shown, SCREEN, NEW), 41 * 30);
    key(&mut app, SDLK_ESCAPE);
    // Slot 93 is the fifth card of page 12; slot 89 is older.
    assert_eq!(badges(&mut app, BADGE), vec![4]);
    key(&mut app, SDLK_ESCAPE);
    open_screen(&mut app, SystemPage::Save);
    while app.save_load_display_page() > 3 {
        key(&mut app, kaguya_native::sdl3::SDLK_PAGEUP);
    }
    assert_eq!(badges(&mut app, BADGE), Vec::<i32>::new());

    assert!(app.load_slot(93), "{:?}", app.error);
    open_screen(&mut app, SystemPage::Load);
    go_to(&mut app, 12);
    assert_eq!(badges(&mut app, BADGE_L), vec![4]);
    open_list(&mut app);
    move_to(&mut app, (600.0, 60.0));
    let shown = frame(&mut app);
    assert_eq!(count_in(&shown, row(0), NEW_L), 41 * 30);
    assert_eq!(count_in(&shown, SCREEN, NEW_L), 41 * 30);
}

#[test]
fn newest_ties_go_to_the_lowest_page() {
    let fixture = newer("tie");
    let mut app = app(&fixture);
    save(&mut app, &fixture, slot_of(4), "31/04/01 10:00");
    save(&mut app, &fixture, slot_of(2), "31/04/01 10:00");
    save_screen_on(&mut app, 1);
    let shown = frame(&mut app);
    assert_eq!(count_in(&shown, row(1), NEW), 41 * 30);
    assert_eq!(count_in(&shown, SCREEN, NEW), 41 * 30);
}

#[test]
fn l7_no_saves_no_marks() {
    let fixture = newer("l7");
    let mut app = app(&fixture);
    save_screen_on(&mut app, 1);
    let shown = frame(&mut app);
    for color in [MARK, MARK_CURRENT, NEW] {
        assert_eq!(count_in(&shown, SCREEN, color), 0);
    }
}

#[test]
fn the_current_saved_row_has_the_current_mark() {
    let fixture = newer("current_mark");
    let mut app = app(&fixture);
    save(&mut app, &fixture, 1, "31/04/01 10:00");
    save_screen_on(&mut app, 1);
    let shown = frame(&mut app);
    assert_eq!(count_in(&shown, row(0), MARK_CURRENT), 361);
    assert_eq!(count_in(&shown, SCREEN, MARK), 0);
    // Pointing at it changes the button, not the mark.
    let at = centre(&mut app, ROW);
    move_to(&mut app, at);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, 1040, 226), row_color("off_hover"));
    assert_eq!(count_in(&shown, row(0), MARK_CURRENT), 361);
    // Another row hovers and presses with its own digits.
    let at = centre(&mut app, ROW + 1);
    move_to(&mut app, at);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, 1040, 259), row_color("hover"));
    assert_eq!(digit_at(&shown, 1, 2), digit_color(2, "hover"));
    button(&mut app, true, SDL_BUTTON_LEFT, at);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, 1040, 259), row_color("click"));
    assert_eq!(digit_at(&shown, 1, 2), digit_color(2, "click"));
}

#[test]
fn l8_a_press_on_the_track_places_the_thumb() {
    let fixture = newer("l8");
    let mut app = app(&fixture);
    save_screen_on(&mut app, 1);
    move_to(&mut app, (1220.0, 400.0));
    button(&mut app, true, SDL_BUTTON_LEFT, (1220.0, 400.0));
    assert_eq!(first(&app), 22);
    assert_eq!(listed(&mut app), pages(23, 33));
    assert_eq!(top_of(&frame(&mut app), 1220, THUMB), Some(400));
    // Nothing more until the release.
    move_to(&mut app, (1220.0, 500.0));
    assert_eq!(first(&app), 22);
    button(&mut app, false, SDL_BUTTON_LEFT, (1220.0, 500.0));
    assert_eq!(first(&app), 22);
}

#[test]
fn l9_dragging_the_thumb() {
    let fixture = newer("l9");
    let mut app = app(&fixture);
    save_screen_on(&mut app, 1);
    // Taken ten rows below its top, which is kept.
    move_to(&mut app, (1220.0, 217.0));
    button(&mut app, true, SDL_BUTTON_LEFT, (1220.0, 217.0));
    assert_eq!(first(&app), 0);
    move_to(&mut app, (1220.0, 260.0));
    assert_eq!(first(&app), 5);
    assert_eq!(listed(&mut app), pages(6, 16));
    assert_eq!(top_of(&frame(&mut app), 1220, THUMB), Some(250));
    move_to(&mut app, (900.0, 710.0));
    assert_eq!(first(&app), 39);
    button(&mut app, false, SDL_BUTTON_LEFT, (900.0, 710.0));
    move_to(&mut app, (1220.0, 300.0));
    assert_eq!(first(&app), 39);
}

#[test]
fn l10_the_wheel_works_anywhere() {
    let fixture = newer("l10");
    let mut app = app(&fixture);
    open_screen(&mut app, SystemPage::Save);
    let card = centre(&mut app, 0);
    let selected = app.system_selected_index;
    open_list(&mut app);
    wheel(&mut app, (60.0, 60.0), 1.0);
    assert_eq!(first(&app), 0);
    wheel(&mut app, card, -1.0);
    wheel(&mut app, card, -1.0);
    assert_eq!(first(&app), 2);
    assert_eq!(app.system_selected_index, selected);
}

#[test]
fn l11_and_l12_rows_choose_a_page() {
    let fixture = newer("l11");
    let mut app = app(&fixture);
    save_screen_on(&mut app, 7);
    click(&mut app, ROW);
    assert!(app.save_load_popup.is_some());
    // A press is not yet a choice, and leaving the row cancels it.
    let ninth = centre(&mut app, ROW + 2);
    move_to(&mut app, ninth);
    button(&mut app, true, SDL_BUTTON_LEFT, ninth);
    assert!(app.save_load_popup.is_some());
    button(&mut app, false, SDL_BUTTON_LEFT, (60.0, 60.0));
    assert!(app.save_load_popup.is_some());
    assert_eq!(app.save_load_display_page(), 7);
    click(&mut app, ROW + 2);
    assert!(app.save_load_popup.is_none());
    assert_eq!(app.save_load_display_page(), 9);
}

#[test]
fn l13_right_press_or_esc_closes_without_change() {
    let fixture = newer("l13");
    let mut app = app(&fixture);
    for esc in [true, false] {
        save_screen_on(&mut app, 7);
        click(&mut app, DOWN);
        click(&mut app, DOWN);
        if esc {
            key(&mut app, SDLK_ESCAPE);
        } else {
            button(&mut app, true, SDL_BUTTON_RIGHT, (60.0, 60.0));
            button(&mut app, false, SDL_BUTTON_RIGHT, (60.0, 60.0));
        }
        assert!(app.save_load_popup.is_none());
        assert_eq!(app.system_page, SystemPage::Save);
        assert_eq!(app.save_load_display_page(), 7);
    }
}

#[test]
fn l14_nothing_under_the_list_reacts() {
    let fixture = newer("l14");
    let mut app = app(&fixture);
    open_screen(&mut app, SystemPage::Save);
    let under = [0, TITLE, DISPLAY].map(|id| centre(&mut app, id));
    open_list(&mut app);
    for at in under.into_iter().chain([(600.0, 60.0)]) {
        click_at(&mut app, at);
        assert!(app.save_load_popup.is_some(), "{at:?}");
        assert_eq!(app.system_page, SystemPage::Save, "{at:?}");
    }
    for code in [
        kaguya_native::sdl3::SDLK_LEFT,
        kaguya_native::sdl3::SDLK_RIGHT,
        SDLK_PAGEDOWN,
        kaguya_native::sdl3::SDLK_DELETE,
        kaguya_native::sdl3::SDLK_BACKSPACE,
        kaguya_native::sdl3::SDLK_TAB,
        SDLK_RETURN,
    ] {
        key(&mut app, code);
        assert!(app.save_load_popup.is_some(), "{code}");
    }
    assert_eq!(first(&app), 0);
    assert_eq!(app.system_page, SystemPage::Save);
    assert_eq!(app.save_load_display_page(), 1);
}

#[test]
fn l15_arrows_move_a_focus_between_the_rows() {
    let fixture = newer("l15");
    let mut app = app(&fixture);
    save_screen_on(&mut app, 1);
    assert_eq!(app.save_load_popup.unwrap().focus, None);
    for _ in 0..30 {
        key(&mut app, SDLK_DOWN);
    }
    assert_eq!(app.save_load_popup.unwrap().focus, Some(10));
    assert_eq!(first(&app), 0);
    key(&mut app, SDLK_UP);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, 1040, row(9).y + 2), row_color("hover"));
    key(&mut app, SDLK_RETURN);
    assert!(app.save_load_popup.is_none());
    assert_eq!(app.save_load_display_page(), 10);
}

#[test]
fn l16_quick_and_auto_have_no_list() {
    let fixture = newer("l16");
    let mut app = app(&fixture);
    open_screen(&mut app, SystemPage::Load);
    assert!(hit(&mut app, DISPLAY).is_some());
    for (tab, id) in [(SaveLoadTab::Quick, 21), (SaveLoadTab::Auto, 22)] {
        click(&mut app, id);
        assert_eq!(app.save_load_tab, tab);
        assert!(hit(&mut app, DISPLAY).is_none());
        click_at(&mut app, (1120.0, 147.0));
        assert!(app.save_load_popup.is_none());
    }
}

#[test]
fn l17_each_screen_remembers_its_page() {
    let (_fixture, mut app) = two_saves("l17");
    open_screen(&mut app, SystemPage::Save);
    go_to(&mut app, 4);
    key(&mut app, SDLK_ESCAPE);
    open_screen(&mut app, SystemPage::Load);
    go_to(&mut app, 30);
    // A visit to another category keeps the normal page.
    click(&mut app, 21);
    click(&mut app, 20);
    assert_eq!(app.save_load_display_page(), 30);
    key(&mut app, SDLK_ESCAPE);

    for (screen, page) in [(SystemPage::Save, 4), (SystemPage::Load, 30)] {
        open_screen(&mut app, screen);
        assert_eq!(app.save_load_display_page(), page);
        open_list(&mut app);
        assert_eq!(listed(&mut app), pages(page as u32, page as u32 + 10));
        let popup = app.save_load_popup.unwrap();
        assert_eq!((popup.marked, popup.newest), (1 << 2 | 1 << 11, Some(3)));
        key(&mut app, SDLK_ESCAPE);
        key(&mut app, SDLK_ESCAPE);
    }
    // The switch button goes to the other screen's own page.
    open_screen(&mut app, SystemPage::Save);
    click(&mut app, 40);
    assert_eq!(app.save_load_display_page(), 30);
    click(&mut app, 40);
    assert_eq!(app.save_load_display_page(), 4);
}

/// The messages about save/load pictures.
fn messages(app: &InteractiveApp) -> Vec<String> {
    app.runtime
        .diagnostics()
        .iter()
        .filter(|d| d.code.starts_with("save_load."))
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect()
}

fn about<'a>(messages: &'a [String], word: &str) -> Vec<&'a String> {
    messages.iter().filter(|m| m.contains(word)).collect()
}

#[test]
fn l18_marks_are_found_by_name_without_a_message() {
    let (_fixture, mut app) = two_saves("l18");
    save_screen_on(&mut app, 1);
    assert_eq!(count_in(&frame(&mut app), SCREEN, MARK), 361);
    assert_eq!(about(&messages(&app), "popup_saved_mark"), Vec::<&String>::new());
}

#[test]
fn the_pack_names_the_marks() {
    let mut fixture = newer("pack_marks");
    // The two names swapped.
    fixture.pack["save_load"]["assets"]["page"]["popup_saved_mark"] =
        json!({"normal": "タゲ＊.alp", "current": "ノーマル＊.alp"});
    let mut app = app(&fixture);
    save(&mut app, &fixture, 1, "31/04/01 10:00");
    save_screen_on(&mut app, 1);
    let shown = frame(&mut app);
    assert_eq!(count_in(&shown, row(0), MARK), 361);
}

#[test]
fn a_title_without_marks_is_silent() {
    let mut assets = Vec::new();
    picture(&mut assets, "unrelated.alp", 7, 7, MARK);
    let fixture = write("no_marks", false, assets, json!({"schema_version": 1}));
    let mut app = app(&fixture);
    save(&mut app, &fixture, 1, "31/04/01 10:00");
    save_screen_on(&mut app, 1);
    frame(&mut app);
    assert_eq!(about(&messages(&app), "popup_saved_mark"), Vec::<&String>::new());
}

/// Full-screen-positioned AP-2 pictures shaped like title buttons.
fn title_picture(assets: &mut Vec<AssetSpec>, name: &str, x: i32, y: i32, w: u32, h: u32) {
    let rows = vec![vec![[1, 2, 3, 255]; w as usize]; h as usize];
    assets.push(AssetSpec::new(
        "vrm",
        name,
        &build_ap2(x, y, w, h, &rows, 32, b""),
    ));
}

#[test]
fn l19_named_roles_are_never_reported() {
    let mut assets = Vec::new();
    let a = &mut assets;
    let mut save_states = Map::new();
    let mut load_states = Map::new();
    for (state, x, y, w, h) in [
        ("normal", 489, 634, 227, 77),
        ("off", 489, 634, 227, 77),
        ("hover", 484, 629, 237, 87),
        ("click", 484, 629, 236, 83),
    ] {
        for stem in ["ttl", "other", "third"] {
            title_picture(a, &format!("{stem}_{state}.alp"), x, y, w, h);
            title_picture(a, &format!("L{stem}_{state}.alp"), x, y, w, h);
        }
        if state != "off" {
            save_states.insert(state.into(), json!(format!("ttl_{state}.alp")));
        }
        load_states.insert(state.into(), json!(format!("Lttl_{state}.alp")));
    }
    // Two pictures of each list role: a search would find them ambiguous.
    let bar = picture(a, "bar.alp", 25, 398, [1; 4]);
    picture(a, "bar2.alp", 25, 398, [2; 4]);
    let new = picture(a, "new.alp", 41, 30, [1; 4]);
    picture(a, "new2.alp", 41, 30, [2; 4]);
    let mut digits = Map::new();
    for digit in 0..10 {
        let mut states = Map::new();
        for state in ["normal", "hover", "click"] {
            let name = format!("a{digit}_{state}.alp");
            picture(a, &name, 13, 24, [3; 4]);
            picture(a, &format!("b{digit}_{state}.alp"), 13, 24, [4; 4]);
            states.insert(state.into(), json!(name));
        }
        digits.insert(digit.to_string(), Value::Object(states));
    }
    let pack = json!({"schema_version": 1, "save_load": {"assets": {
        "load_variant_prefix": "L",
        "page": {"popup_bar": bar, "popup_new": new, "popup_digits": digits},
        "title_button": {
            "save": {"stem": "ttl", "states": save_states},
            "load": {"stem": "Lttl", "states": load_states},
        },
    }}});
    let fixture = write("l19", false, assets, pack);
    let mut app = app(&fixture);
    open_screen(&mut app, SystemPage::Save);
    let messages = messages(&app);
    for role in ["popup_bar", "popup_new", "popup_digits", "title."] {
        assert_eq!(about(&messages, role), Vec::<&String>::new());
    }
}

#[test]
fn l20_a_state_the_title_does_not_have_is_not_looked_up() {
    let mut assets = Vec::new();
    for state in ["normal", "hover", "click"] {
        title_picture(&mut assets, &format!("ttl{state}.alp"), 489, 634, 227, 77);
    }
    let pack = json!({"schema_version": 1, "save_load": {"assets": {
        "state_tokens": {"normal": "normal", "off": "off", "hover": "hover", "click": "click"},
        "title_button": {"save": {"stem": "ttl"}},
        "page": {"popup_button": {"stem": "nothing"}},
    }}});
    let fixture = write("l20", false, assets, pack);
    let mut app = app(&fixture);
    open_screen(&mut app, SystemPage::Save);
    let messages = messages(&app);
    assert_eq!(about(&messages, "title.save"), Vec::<&String>::new());
    assert_eq!(about(&messages, "ttl_off"), Vec::<&String>::new());
    assert_eq!(about(&messages, "off_hover"), Vec::<&String>::new());
}

// ---------------------------------------------------------------------------
// Older

/// An older game with a save on the first slot of each of `listed`, its Save
/// screen on page `current` with the list open.
fn older_list(name: &str, listed: &[u32], current: u32) -> (Fixture, InteractiveApp) {
    let fixture = older(name);
    let mut app = app(&fixture);
    for page in listed {
        save(&mut app, &fixture, (page - 1) * 6 + 1, "31/04/01 10:00");
    }
    open_screen(&mut app, SystemPage::Save);
    while app.save_load_display_page() < current as usize {
        key(&mut app, SDLK_PAGEDOWN);
    }
    assert_eq!(app.save_load_display_page(), current as usize);
    open_list(&mut app);
    move_to(&mut app, (60.0, 60.0));
    (fixture, app)
}

fn all_25(name: &str, current: u32) -> (Fixture, InteractiveApp) {
    older_list(name, &pages(1, 25), current)
}

#[test]
fn l21_only_existing_pages_are_listed() {
    let (_fixture, mut app) = older_list("l21", &[1, 2, 5], 1);
    assert_eq!(listed(&mut app), vec![1, 2, 5]);
    for (index, y) in [191, 230, 269].into_iter().enumerate() {
        assert_eq!(
            hit(&mut app, ROW + index as i32).unwrap().rect,
            Rect::new(1128, y, 123, 39)
        );
    }
    assert_eq!(hit(&mut app, UP).unwrap().rect, Rect::new(1128, 150, 123, 41));
    assert_eq!(hit(&mut app, DOWN).unwrap().rect, Rect::new(1128, 308, 123, 41));
    assert!(hit(&mut app, BAR).is_none());
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, 1130, 152), OLDER_UP_OFF);
    assert_eq!(pixel(&shown, 1130, 310), OLDER_DOWN_OFF);
    assert_eq!(count_in(&shown, SCREEN, THUMB), 0);
    assert_eq!(count_in(&shown, Rect::new(1128, 350, 123, 250), STRIP), 0);
    // Row digits 0001, the current row's disabled, the others' normal.
    for (i, digit) in [0, 0, 0, 1].into_iter().enumerate() {
        let x = 1128 + 14 + 24 * i as i32 + 12;
        assert_eq!(pixel(&shown, x, 191 + 7 + 12), digit_color(digit, "off"));
    }
    assert_eq!(pixel(&shown, 1128 + 86 + 12, 230 + 19), digit_color(2, "normal"));
    // The current row does nothing; another shows its page on the press.
    click(&mut app, ROW);
    assert!(app.save_load_popup.is_some());
    let third = centre(&mut app, ROW + 2);
    move_to(&mut app, third);
    button(&mut app, true, SDL_BUTTON_LEFT, third);
    assert!(app.save_load_popup.is_none());
    button(&mut app, false, SDL_BUTTON_LEFT, third);
    assert_eq!(app.save_load_display_page(), 5);
    assert_eq!(app.system_page, SystemPage::Save);
}

#[test]
fn l22_and_l23_opening_position_and_thumb() {
    let (_fixture, mut app) = all_25("l22", 4);
    assert_eq!(listed(&mut app), pages(4, 13));
    assert_eq!(hit(&mut app, DOWN).unwrap().rect.y, 581);
    assert_eq!(hit(&mut app, BAR).unwrap().rect, Rect::new(1254, 153, 24, 468));
    let shown = frame(&mut app);
    assert_eq!(top_of(&shown, 1260, THUMB), Some(236));
    assert_eq!(pixel(&shown, 1130, 152), OLDER_UP);

    let (_fixture, mut app) = all_25("l23", 20);
    assert_eq!(listed(&mut app), pages(16, 25));
    let shown = frame(&mut app);
    assert_eq!(top_of(&shown, 1260, THUMB), Some(569));
    assert_eq!(pixel(&shown, 1130, 583), OLDER_DOWN_OFF);
}

#[test]
fn l24_a_press_below_the_thumb_moves_ten_rows() {
    let (_fixture, mut app) = all_25("l24", 4);
    for expected in [13, 15] {
        move_to(&mut app, (1260.0, 615.0));
        button(&mut app, true, SDL_BUTTON_LEFT, (1260.0, 615.0));
        assert_eq!(first(&app), expected);
        for _ in 0..40 {
            app.logic_tick();
        }
        assert_eq!(first(&app), expected, "once per press");
        button(&mut app, false, SDL_BUTTON_LEFT, (1260.0, 615.0));
    }
    move_to(&mut app, (1260.0, 160.0));
    button(&mut app, true, SDL_BUTTON_LEFT, (1260.0, 160.0));
    assert_eq!(first(&app), 5);
}

#[test]
fn l25_dragging_the_older_thumb() {
    let (_fixture, mut app) = all_25("l25", 1);
    move_to(&mut app, (1260.0, 163.0));
    button(&mut app, true, SDL_BUTTON_LEFT, (1260.0, 163.0));
    move_to(&mut app, (1260.0, 310.0));
    assert_eq!(first(&app), 5);
    button(&mut app, false, SDL_BUTTON_LEFT, (1260.0, 310.0));
    assert_eq!(first(&app), 5);
    // At rest the thumb is where its row puts it.
    assert_eq!(top_of(&frame(&mut app), 1260, THUMB), Some(153 + 5 * 416 / 15));
}

#[test]
fn l26_a_held_button_repeats() {
    let (_fixture, mut app) = all_25("l26", 1);
    let down = centre(&mut app, DOWN);
    move_to(&mut app, down);
    button(&mut app, true, SDL_BUTTON_LEFT, down);
    assert_eq!(first(&app), 1);
    let mut seen = Vec::new();
    for _ in 0..20 {
        app.logic_tick();
        seen.push(first(&app));
    }
    let mut expected = vec![1; 14];
    expected.extend([2, 3, 4, 5, 6, 7]);
    assert_eq!(seen, expected);
    for _ in 0..40 {
        app.logic_tick();
    }
    assert_eq!(first(&app), 15);
    button(&mut app, false, SDL_BUTTON_LEFT, down);
    assert_eq!(first(&app), 15);
}

#[test]
fn l27_arrows_scroll_at_the_end_rows_and_held_keys_repeat() {
    let (_fixture, mut app) = all_25("l27", 1);
    // The first arrow only places the focus.
    key(&mut app, SDLK_DOWN);
    assert_eq!(app.save_load_popup.unwrap().focus, Some(9));
    assert_eq!(first(&app), 0);
    key(&mut app, SDLK_DOWN);
    assert_eq!(app.save_load_popup.unwrap().focus, Some(9));
    assert_eq!(first(&app), 1);

    app.handle_event(&InputEvent::keydown(SDLK_DOWN));
    assert_eq!(first(&app), 2);
    for _ in 0..14 {
        app.handle_event(&InputEvent::keydown_full(SDLK_DOWN, 0, true, 0));
        app.logic_tick();
    }
    assert_eq!(first(&app), 2);
    app.logic_tick();
    app.logic_tick();
    assert_eq!(first(&app), 4);
    app.handle_event(&InputEvent::keyup(SDLK_DOWN));
    app.logic_tick();
    assert_eq!(first(&app), 4);

    key(&mut app, SDLK_PAGEDOWN);
    assert_eq!(first(&app), 14);
    key(&mut app, kaguya_native::sdl3::SDLK_PAGEUP);
    assert_eq!(first(&app), 4);
    key(&mut app, SDLK_RETURN);
    assert!(app.save_load_popup.is_none());
    assert_eq!(app.save_load_display_page(), 14);
}

#[test]
fn l28_a_short_list_does_not_scroll() {
    let (_fixture, mut app) = older_list("l28", &pages(1, 8), 1);
    key(&mut app, SDLK_PAGEDOWN);
    wheel(&mut app, (60.0, 60.0), -1.0);
    assert_eq!(first(&app), 0);
    assert_eq!(listed(&mut app), pages(1, 8));
    assert_eq!(app.save_load_display_page(), 1);
    key(&mut app, SDLK_ESCAPE);
    assert!(app.save_load_popup.is_none());
    assert_eq!(app.save_load_display_page(), 1);
}

#[test]
fn a_smooth_wheel_moves_the_list_one_row_per_whole_step() {
    let fixture = newer("wheel_parts");
    let mut app = app(&fixture);
    open_screen(&mut app, SystemPage::Load);
    open_list(&mut app);
    for _ in 0..3 {
        wheel(&mut app, (10.0, 10.0), -0.25);
        assert_eq!(first(&app), 0);
    }
    wheel(&mut app, (10.0, 10.0), -0.25);
    assert_eq!(first(&app), 1);
    wheel(&mut app, (10.0, 10.0), -3.0);
    assert_eq!(first(&app), 4);
}
