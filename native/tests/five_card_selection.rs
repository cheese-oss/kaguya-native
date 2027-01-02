//! Five-card selection screen: card availability, icons, date/time overlays,
//! command strip and plain fallback controls. All pictures, names and numbers
//! here are made up.

#[path = "common/mod.rs"]
mod common;

use std::path::Path;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::game::Game;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_ESCAPE, SDLK_F5, SDLK_F7, SDLK_F8, SDLK_RETURN, SDLK_RIGHT,
    Sdl, SyntheticSDL3,
};
use kaguya_native::selection::{
    SELECTION_COMMAND_BUTTON_RECTS, SELECTION_HIT_FIVE_CARD_BASE, SelectionLayoutKind,
    SelectionPack, SelectionScreen,
};
use kaguya_native::title::TitlePack;
use kaguya_native::ui::Rect;
use serde_json::{Value, json};

type Color = [u8; 4];

const BASE: Color = [12, 24, 36, 255];
const BLACK: Color = [0, 0, 0, 255];
const MARCH: Color = [200, 10, 10, 255];
const AM: Color = [10, 200, 10, 255];
const PM: Color = [10, 10, 200, 255];
const SKIP: [Color; 3] = [[90, 90, 10, 255], [90, 90, 90, 255], [90, 90, 170, 255]];

/// Card rectangles. Cards 0 and 2, and cards 1 and 3, overlap.
const CARDS: [(i32, i32, i32, i32); 5] = [
    (200, 150, 300, 200),
    (200, 400, 300, 200),
    (350, 150, 300, 200),
    (450, 400, 300, 200),
    (800, 150, 100, 100),
];
/// Availability variables of the five cards; 12 is the result.
const VARIABLES: [i32; 5] = [9, 10, 11, 13, 14];
const SKIP_RECT: (i32, i32, i32, i32) = (40, 500, 100, 100);
/// Inside card 2's rectangle, on a clear part of its hit picture, over an
/// opaque part of card 0's.
const OVERLAP_CLEAR: (i32, i32) = (390, 250);
/// Points that lie on exactly one card's opaque hit area.
const ON_CARD: [(i32, i32); 5] = [(240, 250), (240, 500), (600, 250), (700, 500), (850, 200)];
const ON_SKIP: (i32, i32) = (90, 550);
const OWN_TARGET: (i32, i32, i32, i32) = (950, 250, 40, 60);
const OWN_CLICK: (i32, i32, i32, i32) = (1050, 350, 150, 30);
const ICON_AT: [(i32, i32); 4] = [(210, 160), (210, 410), (560, 160), (660, 410)];

fn card_color(card: usize, state: usize) -> Color {
    [40 + card as u8 * 30, 40 + state as u8 * 50, 120, 255]
}
const ON: usize = 0;
const LOCK: usize = 1;
const TARGET: usize = 2;
const CLICK: usize = 3;

fn icon_color(icon: usize) -> Color {
    [250, 40 + icon as u8 * 50, 250, 255]
}

fn digit_color(digit: usize) -> Color {
    [30 + digit as u8 * 20, 220, 210 - digit as u8 * 20, 255]
}

fn solid(w: u32, h: u32, color: Color) -> Rows {
    vec![vec![color; w as usize]; h as usize]
}

fn ap2(rect: (i32, i32, i32, i32), color: Color) -> Vec<u8> {
    let (x, y, w, h) = rect;
    build_ap2(x, y, w as u32, h as u32, &solid(w as u32, h as u32, color), 24, b"")
}

/// A hit picture: clear left of column `from`, alpha 1 from there on.
fn hit_picture(x: i32, y: i32, w: u32, h: u32, from: u32) -> Vec<u8> {
    let row: Vec<[u8; 4]> = (0..w)
        .map(|column| [255, 255, 255, u8::from(column >= from)])
        .collect();
    build_ap2(x, y, w, h, &vec![row; h as usize], 24, b"")
}

fn assets() -> Vec<(String, Vec<u8>)> {
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    let mut add = |name: &str, data: Vec<u8>| out.push((name.to_string(), data));
    add(
        "syn_base.bmp",
        build_bmp(1280, 720, &solid(1280, 720, BASE), 24, false, None, 0, b""),
    );
    add("syn_under.alp", ap2((0, 690, 1280, 30), [40, 50, 60, 166]));
    add("syn_march.alp", ap2((166, 81, 60, 130), MARCH));
    add("syn_am.alp", ap2((182, 183, 35, 17), AM));
    add("syn_pm.alp", ap2((183, 183, 34, 17), PM));
    for digit in 0..10 {
        add(
            &format!("syn_{digit}.alp"),
            build_ap(26, 30, &solid(26, 30, digit_color(digit)), 24, b""),
        );
    }
    for (card, stem) in ["a", "b", "c", "d", "e"].iter().enumerate() {
        for (state, suffix) in ["", "_l", "_t", "_c"].iter().enumerate() {
            add(
                &format!("syn_{stem}{suffix}.alp"),
                ap2(CARDS[card], card_color(card, state)),
            );
        }
    }
    add("syn_a_hit.alp", hit_picture(220, 150, 200, 200, 0));
    add("syn_b_hit.alp", hit_picture(220, 400, 200, 200, 0));
    // Clear up to x = 440.
    add("syn_c_hit.alp", hit_picture(380, 150, 200, 200, 60));
    add("syn_d_hit.alp", hit_picture(520, 400, 200, 200, 0));
    // Opaque over part of card 0's hit picture, x 380 to 420.
    add("syn_c_wide_hit.alp", hit_picture(380, 150, 200, 200, 0));
    // State pictures of card 4 with a place and size of their own.
    add("syn_e_own_t.alp", ap2(OWN_TARGET, card_color(4, TARGET)));
    add("syn_e_own_c.alp", ap2(OWN_CLICK, card_color(4, CLICK)));
    for icon in 0..4 {
        add(
            &format!("syn_i{icon}.alp"),
            build_ap(70, 73, &solid(70, 73, icon_color(icon)), 24, b""),
        );
    }
    for (state, suffix) in ["", "_t", "_c"].iter().enumerate() {
        add(&format!("syn_s{suffix}.alp"), ap2(SKIP_RECT, SKIP[state]));
    }
    add("syn_broken.alp", b"AP-2 but not a picture".to_vec());
    out
}

fn card(index: usize, variable: i32) -> Value {
    let stem = ["a", "b", "c", "d", "e"][index];
    let reference = json!({"index": variable});
    let mut card = json!({
        "variable": reference, "result": index,
        "states": {"on": format!("syn_{stem}.alp"), "lock": format!("syn_{stem}_l.alp"),
                   "target": format!("syn_{stem}_t.alp"), "click": format!("syn_{stem}_c.alp")}
    });
    if index < 4 {
        let (x, y) = ICON_AT[index];
        card["icon_variable"] = json!({"index": variable});
        card["hit_mask"] = json!(format!("syn_{stem}_hit.alp"));
        card["icons"] = json!(["syn_i0.alp", "syn_i1.alp", "syn_i2.alp", "syn_i3.alp"]);
        card["icon_rect"] = json!([x, y, 70, 73]);
    }
    card
}

/// The base five-card pack, with cards 1 to 4 added.
fn pack() -> Value {
    let mut pack: Value = serde_json::from_str(
        r#"{
  "variables": {"result": {"index": 12}, "time": {"index": 45},
                "date": {"index": 43}, "month": {"index": 42}},
  "assets": {
    "selection": {
      "base": "syn_base.bmp", "underlay": "syn_under.alp",
      "time_overlays": ["syn_am.alp", "syn_pm.alp", ""],
      "date_digits": ["syn_0.alp", "syn_1.alp", "syn_2.alp", "syn_3.alp",
                      "syn_4.alp", "syn_5.alp", "syn_6.alp", "syn_7.alp",
                      "syn_8.alp", "syn_9.alp"]
    },
    "command_strip": {"underlay": "syn_under.alp", "buttons": {}}
  },
  "five_card": {
    "date_ones": [60, 20], "date_tens": [30, 20],
    "month_overlays": {"3": "syn_march.alp"},
    "time_overlays": [{"position": [10, 80]}, {"position": [11, 80]}],
    "cards": [
      {"variable": {"index": 9}, "result": 0, "icon_variable": {"index": 9},
       "states": {"on": "syn_a.alp", "lock": "syn_a_l.alp",
                  "target": "syn_a_t.alp", "click": "syn_a_c.alp"},
       "hit_mask": "syn_a_hit.alp",
       "icons": ["syn_i0.alp", "syn_i1.alp", "syn_i2.alp", "syn_i3.alp"],
       "icon_rect": [200, 100, 70, 73]}
    ],
    "skip": {"result": 5,
             "states": {"on": "syn_s.alp", "target": "syn_s_t.alp",
                        "click": "syn_s_c.alp"}}
  }
}"#,
    )
    .unwrap();
    let cards = pack["five_card"]["cards"].as_array_mut().unwrap();
    for index in 1..5 {
        cards.push(card(index, VARIABLES[index]));
    }
    pack
}

/// A pack using only keys accepted before month, skip and hit pictures.
fn plain_pack() -> Value {
    let mut pack = pack();
    let five = pack["five_card"].as_object_mut().unwrap();
    five.remove("month_overlays");
    five.remove("skip");
    for card in five["cards"].as_array_mut().unwrap() {
        card.as_object_mut().unwrap().remove("hit_mask");
    }
    pack
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

struct Fixture {
    tmp: TempDir,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let tmp = TempDir::new(name);
        let mut copy = vec![0x20u8, 0u8];
        copy.extend_from_slice(&u16le(700));
        copy.extend_from_slice(&i32le(0));
        copy.extend_from_slice(&i32le(12));
        let script = build_script(
            &[
                instruction(0x19, &u32le(0)),
                set_inst(12, 2),
                instruction(0x14, &concat(&[vec![1], u16le(14)])),
                instruction(0x01, &copy),
                instruction(0x04, b""),
            ],
            3,
            None,
            &[],
            b"",
        );
        let mut files = vec![AssetSpec::new("scr", "main.scr", &script)];
        for (name, data) in assets() {
            files.push(AssetSpec::new("vrm", &name, &data));
        }
        let mut params = ParamsSpec::new((5, 8));
        params.screen = (1280, 720);
        params.file_table.push(FileSpec::Plain("main.scr".into()));
        write_game_dir(&tmp.path.join("game"), &params, &MessageBuilder::default(), &files);
        Self { tmp }
    }

    fn game_dir(&self) -> std::path::PathBuf {
        self.tmp.path.join("game")
    }

    fn game(&self) -> Game {
        Game::load_with_options(&self.game_dir(), None, Some("D")).unwrap()
    }

    /// An app waiting on the open screen.
    fn app(&self, pack: &Value) -> InteractiveApp {
        let mut app = start(&self.game_dir(), &self.tmp.path.join("save"), pack);
        for _ in 0..16 {
            if app.selection_active() {
                return app;
            }
            app.logic_tick();
        }
        panic!("the selection screen did not open");
    }
}

fn start(dir: &Path, save_dir: &Path, pack: &Value) -> InteractiveApp {
    let selection = SelectionPack::from_value(pack).expect("pack loads");
    start_with(
        save_dir,
        dir,
        PlayOptions {
            selection_pack: Some(selection),
            ..PlayOptions::default()
        },
    )
}

fn start_with(save_dir: &Path, dir: &Path, options: PlayOptions) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("0".into()),
            build_profile: Some("D".into()),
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
            save_dir: Some(save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            original_save_banner: Some([0x41; 32]),
            ..options
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn set(app: &mut InteractiveApp, index: i64, value: i64) {
    app.runtime.vm.vars.set(index, value).unwrap();
}

fn var(app: &mut InteractiveApp, index: i64) -> i32 {
    app.runtime.vm.vars.get(index).unwrap()
}

/// Card variables -1, 0, 3, 7, 0: one locked card, two with icons, two enabled.
fn set_table_row(app: &mut InteractiveApp) {
    for (index, value) in [-1, 0, 3, 7, 0].into_iter().enumerate() {
        set(app, i64::from(VARIABLES[index]), value);
    }
}

fn frame(app: &mut InteractiveApp) -> FrameBuffer {
    let mut frame = FrameBuffer::new(1280, 720).unwrap();
    let screen = app.selection_screen.as_mut().expect("screen open");
    let values = screen.values_at(&app.runtime.vm.vars);
    screen.render(app.runtime.game(), &mut frame, &values);
    frame
}

fn pixel(frame: &FrameBuffer, (x, y): (i32, i32)) -> Color {
    let at = ((y * frame.width + x) * 4) as usize;
    frame.rgba[at..at + 4].try_into().unwrap()
}

fn pointer(app: &mut InteractiveApp, (x, y): (i32, i32)) {
    app.handle_event(&InputEvent::mouse_motion(x as f32, y as f32, 0.0, 0.0, None));
}

fn button(app: &mut InteractiveApp, down: bool, (x, y): (i32, i32)) {
    app.handle_event(&InputEvent::mouse_button(
        down,
        SDL_BUTTON_LEFT,
        x as f32,
        y as f32,
        None,
    ));
}

fn click(app: &mut InteractiveApp, at: (i32, i32)) {
    button(app, true, at);
    button(app, false, at);
}

/// The screen closed with `result`, and the script went on and saw it.
#[track_caller]
fn assert_finished(app: &mut InteractiveApp, result: i32) {
    assert!(!app.selection_active(), "the screen is still open");
    assert_eq!(var(app, 12), result);
    for _ in 0..4 {
        app.logic_tick();
    }
    assert_eq!(var(app, 700), result);
}

#[track_caller]
fn assert_waiting(app: &mut InteractiveApp) {
    assert!(app.selection_active(), "the screen closed");
    assert_eq!(var(app, 12), 2);
}

fn logged(app: &InteractiveApp, needle: &str) -> usize {
    app.runtime
        .vm
        .diagnostics
        .iter()
        .filter(|d| d.message.contains(needle))
        .count()
}

// ---- pack field validation and results -------------------------------------

#[test]
fn table_card_variables_lock_icons_and_enable() {
    let fx = Fixture::new("five_row1");
    let mut app = fx.app(&pack());
    set_table_row(&mut app);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, ON_CARD[0]), card_color(0, LOCK));
    for card in 1..5 {
        assert_eq!(pixel(&shown, ON_CARD[card]), card_color(card, ON), "card {card}");
    }
    let inside_icon = |card: usize| (ICON_AT[card].0 + 5, ICON_AT[card].1 + 5);
    assert_eq!(pixel(&shown, inside_icon(0)), card_color(0, LOCK));
    assert_eq!(pixel(&shown, inside_icon(1)), icon_color(0));
    assert_eq!(pixel(&shown, inside_icon(2)), icon_color(3));
    assert_eq!(pixel(&shown, inside_icon(3)), card_color(3, ON));
    click(&mut app, ON_CARD[4]);
    assert_finished(&mut app, 4);
}

#[test]
fn table_transparent_part_of_a_hit_picture_gives_the_card_below() {
    let fx = Fixture::new("five_row2");
    let mut app = fx.app(&pack());
    pointer(&mut app, OVERLAP_CLEAR);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, ON_CARD[0]), card_color(0, TARGET));
    assert_eq!(pixel(&shown, ON_CARD[2]), card_color(2, ON));
    click(&mut app, OVERLAP_CLEAR);
    assert_finished(&mut app, 0);
}

#[test]
fn table_click_on_a_locked_card_does_nothing() {
    let fx = Fixture::new("five_row3");
    let mut app = fx.app(&pack());
    set_table_row(&mut app);
    click(&mut app, ON_CARD[0]);
    assert_waiting(&mut app);
}

#[test]
fn table_skip_writes_five_and_the_script_goes_on() {
    let fx = Fixture::new("five_row4");
    let mut app = fx.app(&pack());
    assert_eq!(var(&mut app, 12), 2);
    click(&mut app, ON_SKIP);
    assert_finished(&mut app, 5);
}

#[test]
fn table_month_with_and_without_an_overlay() {
    let fx = Fixture::new("five_row5");
    let mut app = fx.app(&pack());
    for (month, color) in [(3, MARCH), (4, BASE), (0, BASE), (-1, BASE), (13, BASE), (259, BASE)] {
        set(&mut app, 42, month);
        assert_eq!(pixel(&frame(&mut app), (170, 90)), color, "month {month}");
    }
}

#[test]
fn table_date_seven_draws_zero_seven() {
    let fx = Fixture::new("five_row6");
    let mut app = fx.app(&pack());
    set(&mut app, 43, 7);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, (65, 25)), digit_color(7));
    assert_eq!(pixel(&shown, (35, 25)), digit_color(0));
    for date in [-1, 100] {
        set(&mut app, 43, date);
        let shown = frame(&mut app);
        assert_eq!(pixel(&shown, (65, 25)), BASE, "date {date}");
        assert_eq!(pixel(&shown, (35, 25)), BASE, "date {date}");
    }
}

// ---- pack fields -----------------------------------------------------------

#[test]
fn example_pack_loads_without_warnings() {
    let pack = SelectionPack::from_value(&pack()).expect("the example loads");
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
    assert!(pack.unknown_root_keys.is_empty());
}

#[test]
fn card_variable_references_accept_objects_and_legacy_integers() {
    let mut value = pack();
    value["five_card"]["cards"][0]["variable"] = json!({"index": 201, "name": "anything"});
    value["five_card"]["cards"][0]["icon_variable"] = json!({"index": 202, "name": 7});
    let parsed = SelectionPack::from_value(&value).unwrap();
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let card = &parsed.five_card.as_ref().unwrap().cards[0];
    assert_eq!(card.variable, Some(201));
    assert_eq!(card.icon_variable, Some(202));

    // An entry without an index is handled like a missing entry.
    let mut missing = pack();
    missing["five_card"]["cards"][0]["variable"] = json!({"name": "anything"});
    missing["five_card"]["cards"][0]["icon_variable"] = json!({"name": "anything"});
    let parsed = SelectionPack::from_value(&missing).unwrap();
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let card = &parsed.five_card.as_ref().unwrap().cards[0];
    assert_eq!(card.variable, None);
    assert_eq!(card.icon_variable, None);

    // Old plain integers keep working silently.
    let mut legacy = pack();
    legacy["five_card"]["cards"][0]["variable"] = json!(9);
    legacy["five_card"]["cards"][0]["icon_variable"] = json!(9);
    let parsed = SelectionPack::from_value(&legacy).unwrap();
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let card = &parsed.five_card.as_ref().unwrap().cards[0];
    assert_eq!(card.variable, Some(9));
    assert_eq!(card.icon_variable, Some(9));
}

#[test]
fn card_variable_objects_name_the_availability_and_icon_variables() {
    let fx = Fixture::new("five_varref");
    let mut value = plain_pack();
    value["five_card"]["cards"][0]["variable"] =
        json!({"index": 201, "name": "synthetic availability"});
    value["five_card"]["cards"][0]["icon_variable"] =
        json!({"index": 202, "name": {"ignored": true}});
    let mut app = fx.app(&value);
    set(&mut app, 201, -1);
    set(&mut app, 202, 2);
    click(&mut app, ON_CARD[0]);
    assert_waiting(&mut app);
    set(&mut app, 201, 0);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, ON_CARD[0]), card_color(0, ON));
    assert_eq!(
        pixel(&shown, (ICON_AT[0].0 + 5, ICON_AT[0].1 + 5)),
        icon_color(2)
    );
}

#[test]
fn month_is_a_known_variable_key_for_the_title_reader_too() {
    let pack = TitlePack::from_value(&json!({"variables": {"month": {"index": 42}}})).unwrap();
    assert!(pack.warnings.is_empty(), "{:?}", pack.warnings);
}

#[test]
fn unknown_keys_are_ignored_with_a_logged_warning() {
    let mut value = pack();
    let five = &mut value["five_card"];
    five["syn_top"] = json!(1);
    five["cards"][1]["syn_card"] = json!([2]);
    five["cards"][1]["states"]["syn_state"] = json!(3);
    five["skip"]["syn_skip"] = json!({});
    five["skip"]["states"]["syn_lock"] = json!("x");
    five["time_overlays"][0]["syn_time"] = json!(4);
    five["month_overlays"]["13"] = json!(5);
    let parsed = SelectionPack::from_value(&value).expect("unknown keys do not reject");
    assert_eq!(parsed.warnings.len(), 7, "{:?}", parsed.warnings);
    let fx = Fixture::new("five_unknown");
    let app = fx.app(&value);
    for key in [
        "five_card.syn_top",
        "five_card.cards[1].syn_card",
        "five_card.cards[1].states.syn_state",
        "five_card.skip.syn_skip",
        "five_card.skip.states.syn_lock",
        "five_card.time_overlays[0].syn_time",
        "five_card.month_overlays.13",
    ] {
        assert_eq!(logged(&app, key), 1, "{key}");
    }
}

#[test]
fn wrong_types_and_results_out_of_range_are_errors() {
    for (path, value, needle) in [
        ("/five_card/month_overlays", json!([1]), "five_card.month_overlays"),
        ("/five_card/month_overlays/3", json!(1), "five_card.month_overlays.3"),
        ("/five_card/skip", json!(5), "five_card.skip"),
        ("/five_card/skip/result", json!("5"), "five_card.skip.result"),
        ("/five_card/skip/result", json!(5.5), "five_card.skip.result"),
        ("/five_card/skip/result", json!(0), "five_card.skip.result"),
        ("/five_card/skip/result", json!(4), "five_card.skip.result"),
        ("/five_card/skip/result", json!(1_i64 << 40), "five_card.skip.result"),
        ("/five_card/skip/states", json!([]), "five_card.skip.states"),
        ("/five_card/skip/states/on", json!(1), "five_card.skip.states.on"),
        ("/five_card/cards/0/hit_mask", json!(1), "five_card.cards[0].hit_mask"),
        ("/five_card/cards/0/result", json!(5), "five_card.cards[0].result"),
        ("/five_card/cards/0/result", json!(-1), "five_card.cards[0].result"),
        ("/five_card/cards/0/states/on", json!(1), "five_card.cards[0].states.on"),
        ("/five_card/cards/0/variable", json!({"index": 512}), "five_card.cards[0].variable.index"),
        ("/five_card/cards/0/variable", json!({"index": -1}), "five_card.cards[0].variable.index"),
        ("/five_card/cards/0/variable", json!({"index": 1.5}), "five_card.cards[0].variable.index"),
        ("/five_card/cards/0/variable", json!({"index": "9"}), "five_card.cards[0].variable.index"),
        ("/five_card/cards/0/variable", json!({"index": null}), "five_card.cards[0].variable.index"),
        ("/five_card/cards/0/variable", json!(512), "five_card.cards[0].variable"),
        ("/five_card/cards/0/variable", json!(-1), "five_card.cards[0].variable"),
        ("/five_card/cards/0/variable", json!([9]), "five_card.cards[0].variable"),
        (
            "/five_card/cards/0/icon_variable",
            json!({"index": 512}),
            "five_card.cards[0].icon_variable.index",
        ),
        (
            "/five_card/cards/0/icon_variable",
            json!({"index": -1}),
            "five_card.cards[0].icon_variable.index",
        ),
        (
            "/five_card/cards/0/icon_variable",
            json!({"index": 2.5}),
            "five_card.cards[0].icon_variable.index",
        ),
        ("/five_card/cards/0/icon_variable", json!("9"), "five_card.cards[0].icon_variable"),
        ("/variables/month", json!(42), "variables.month"),
    ] {
        let mut bad = pack();
        *bad.pointer_mut(path).unwrap() = value.clone();
        let error = SelectionPack::from_value(&bad).expect_err(path);
        assert!(error.contains(needle), "{path} = {value}: {error}");
        assert!(!error.contains("not a recognized"), "{error}");
    }
}

/// No `selection` section: given as the UI pack only, its assets and five-card
/// data still supply the screen.
#[test]
fn the_example_given_as_ui_pack_supplies_the_screen() {
    let fx = Fixture::new("five_uipack");
    let mut value = pack();
    value["schema_version"] = json!(1);
    assert!(value.get("selection").is_none());
    let path = fx.tmp.path.join("ui.json");
    std::fs::write(&path, value.to_string()).unwrap();
    let mut app = start_with(
        &fx.tmp.path.join("save"),
        &fx.game_dir(),
        PlayOptions {
            ui_pack_path: Some(path.to_string_lossy().into_owned()),
            ..PlayOptions::default()
        },
    );
    for _ in 0..16 {
        app.logic_tick();
    }
    assert_waiting(&mut app);
    assert!(app.selection_pack.as_ref().unwrap().bgm_ref.is_empty());
    set(&mut app, 42, 3);
    set(&mut app, 43, 7);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, (170, 90)), MARCH);
    assert_eq!(pixel(&shown, (65, 25)), digit_color(7));
    assert_eq!(pixel(&shown, ON_CARD[1]), card_color(1, ON));
    click(&mut app, ON_SKIP);
    assert_finished(&mut app, 5);
}

// ---- hit test --------------------------------------------------------------

#[test]
fn hover_press_and_activation_share_the_hit_test() {
    let fx = Fixture::new("five_states");
    let mut app = fx.app(&pack());
    // Inside card 0's rectangle but outside its hit picture.
    pointer(&mut app, (210, 340));
    assert_eq!(pixel(&frame(&mut app), ON_CARD[0]), card_color(0, ON));
    click(&mut app, (210, 340));
    assert_waiting(&mut app);
    // Alpha 1 counts.
    pointer(&mut app, (440, 250));
    assert_eq!(pixel(&frame(&mut app), ON_CARD[2]), card_color(2, TARGET));
    button(&mut app, true, OVERLAP_CLEAR);
    assert_eq!(pixel(&frame(&mut app), ON_CARD[0]), card_color(0, CLICK));
    // Released elsewhere: nothing is chosen.
    button(&mut app, false, ON_CARD[2]);
    assert_waiting(&mut app);
    click(&mut app, (440, 250));
    assert_finished(&mut app, 2);
}

#[test]
fn unusable_hit_pictures_are_logged_once_and_fall_back_to_the_rectangle() {
    let fx = Fixture::new("five_badmask");
    for name in ["syn_missing.alp", "syn_broken.alp"] {
        let mut value = pack();
        value["five_card"]["cards"][0]["hit_mask"] = json!(name);
        let mut app = fx.app(&value);
        for _ in 0..3 {
            pointer(&mut app, (210, 340));
            app.present_frame().unwrap();
        }
        assert_eq!(logged(&app, name), 1, "{name}");
        click(&mut app, (210, 340));
        assert_finished(&mut app, 0);
    }
}

#[test]
fn where_opaque_parts_overlap_the_card_on_top_takes_the_click() {
    const BOTH: (i32, i32) = (400, 250);
    let fx = Fixture::new("five_overlap");
    let mut value = pack();
    value["five_card"]["cards"][2]["hit_mask"] = json!("syn_c_wide_hit.alp");

    let mut app = fx.app(&value);
    pointer(&mut app, BOTH);
    assert_eq!(pixel(&frame(&mut app), ON_CARD[2]), card_color(2, TARGET));
    assert_eq!(pixel(&frame(&mut app), ON_CARD[0]), card_color(0, ON));
    click(&mut app, BOTH);
    assert_finished(&mut app, 2);

    // Disabled, with and then without a lock picture.
    for lock_picture in [true, false] {
        let mut value = value.clone();
        if !lock_picture {
            let states = &mut value["five_card"]["cards"][2]["states"];
            states.as_object_mut().unwrap().remove("lock");
        }
        let mut app = fx.app(&value);
        set(&mut app, i64::from(VARIABLES[2]), -1);
        pointer(&mut app, BOTH);
        assert_eq!(app.selection_screen.as_ref().unwrap().hovered, None);
        assert_eq!(pixel(&frame(&mut app), ON_CARD[0]), card_color(0, ON));
        click(&mut app, BOTH);
        assert_waiting(&mut app);
    }
}

// ---- skip ------------------------------------------------------------------

#[test]
fn skip_has_three_states_and_is_never_locked() {
    let fx = Fixture::new("five_skip");
    let mut value = pack();
    value["five_card"]["skip"]["result"] = json!(-7);
    let mut app = fx.app(&value);
    for index in VARIABLES {
        set(&mut app, i64::from(index), -1);
    }
    assert_eq!(pixel(&frame(&mut app), ON_SKIP), SKIP[0]);
    pointer(&mut app, ON_SKIP);
    assert_eq!(pixel(&frame(&mut app), ON_SKIP), SKIP[1]);
    button(&mut app, true, ON_SKIP);
    assert_eq!(pixel(&frame(&mut app), ON_SKIP), SKIP[2]);
    button(&mut app, false, ON_SKIP);
    assert_finished(&mut app, -7);
}

// ---- remaining five-card behaviour -----------------------------------------

#[test]
fn locked_cards_ignore_the_pointer_and_show_no_icon() {
    let fx = Fixture::new("five_locked");
    let mut app = fx.app(&plain_pack());
    set(&mut app, 9, -2);
    pointer(&mut app, ON_CARD[0]);
    assert_eq!(app.selection_screen.as_ref().unwrap().hovered, None);
    button(&mut app, true, ON_CARD[0]);
    assert_eq!(app.selection_screen.as_ref().unwrap().pressed, None);
    assert_eq!(pixel(&frame(&mut app), ON_CARD[0]), card_color(0, LOCK));
}

#[test]
fn icons_are_drawn_over_every_card_and_only_for_cards_zero_to_three() {
    let fx = Fixture::new("five_icons");
    let mut value = plain_pack();
    // Card 0's icon lies where card 2 is drawn later.
    value["five_card"]["cards"][0]["icon_rect"] = json!([400, 200, 70, 73]);
    let last = &mut value["five_card"]["cards"][4];
    last["icon_variable"] = json!({"index": VARIABLES[4], "name": "synthetic icon"});
    last["icons"] = json!(["syn_i0.alp", "syn_i1.alp", "syn_i2.alp", "syn_i3.alp"]);
    last["icon_rect"] = json!([810, 160, 70, 73]);
    let mut app = fx.app(&value);
    set(&mut app, 9, 2);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, (405, 205)), icon_color(2));
    assert_eq!(pixel(&shown, (815, 165)), card_color(4, ON));
    set(&mut app, 9, 4);
    assert_eq!(pixel(&frame(&mut app), (405, 205)), card_color(2, ON));
}

#[test]
fn time_overlays_follow_the_pack_positions_and_empty_means_none() {
    let fx = Fixture::new("five_time");
    let mut app = fx.app(&plain_pack());
    // Positions from the pack, not from the picture headers.
    for (time, at, color) in [(0, (12, 82), AM), (1, (13, 82), PM)] {
        set(&mut app, 45, time);
        let shown = frame(&mut app);
        assert_eq!(pixel(&shown, at), color, "time {time}");
        assert_eq!(pixel(&shown, (190, 190)), BASE, "time {time}");
    }
    set(&mut app, 45, 2);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, (13, 82)), BASE);
    assert_eq!(pixel(&shown, (190, 190)), BASE);
    // Without positions the headers place them.
    let mut value = plain_pack();
    value["five_card"].as_object_mut().unwrap().remove("time_overlays");
    let mut app = fx.app(&value);
    for (time, color) in [(0, AM), (1, PM), (2, BASE)] {
        set(&mut app, 45, time);
        assert_eq!(pixel(&frame(&mut app), (190, 190)), color, "time {time}");
    }
}

#[test]
fn month_time_date_and_cards_are_drawn_in_order() {
    let fx = Fixture::new("five_order");
    let mut value = pack();
    value["five_card"]["time_overlays"][0]["position"] = json!([170, 100]);
    value["five_card"]["date_tens"] = json!([180, 105]);
    let mut app = fx.app(&value);
    set(&mut app, 42, 3);
    set(&mut app, 43, 10);
    let shown = frame(&mut app);
    assert_eq!(pixel(&shown, (1000, 50)), BASE);
    assert_eq!(pixel(&shown, (175, 90)), MARCH);
    assert_eq!(pixel(&shown, (175, 102)), AM);
    assert_eq!(pixel(&shown, (185, 110)), digit_color(1));
    // Card 0 covers the month overlay.
    assert_eq!(pixel(&shown, (210, 205)), card_color(0, ON));
    assert_ne!(pixel(&shown, (1000, 50)), BLACK);
}

#[test]
fn card_rectangles_come_from_the_on_header_unless_the_pack_gives_one() {
    let fx = Fixture::new("five_rects");
    let mut value = plain_pack();
    value["five_card"]["cards"][4]["rect"] = json!([1000, 300, 50, 50]);
    let mut app = fx.app(&value);
    let shown = frame(&mut app);
    // Card 1 from its header.
    assert_eq!(pixel(&shown, (201, 401)), card_color(1, ON));
    assert_eq!(pixel(&shown, (199, 401)), BASE);
    // Card 4 where the pack says.
    assert_eq!(pixel(&shown, (1025, 325)), card_color(4, ON));
    assert_eq!(pixel(&shown, ON_CARD[4]), BASE);
    click(&mut app, (1025, 325));
    assert_finished(&mut app, 4);
}

#[test]
fn target_and_click_pictures_keep_their_own_place_and_size() {
    let fx = Fixture::new("five_ownplace");
    let mut value = plain_pack();
    let states = &mut value["five_card"]["cards"][4]["states"];
    states["target"] = json!("syn_e_own_t.alp");
    states["click"] = json!("syn_e_own_c.alp");
    let mut app = fx.app(&value);
    for (press, (x, y, w, h), state) in [(false, OWN_TARGET, TARGET), (true, OWN_CLICK, CLICK)] {
        pointer(&mut app, ON_CARD[4]);
        if press {
            button(&mut app, true, ON_CARD[4]);
        }
        let shown = frame(&mut app);
        let color = card_color(4, state);
        assert_eq!(pixel(&shown, (x, y)), color);
        assert_eq!(pixel(&shown, (x + w - 1, y + h - 1)), color);
        assert_eq!(pixel(&shown, (x + w, y)), BASE);
        assert_eq!(pixel(&shown, (x, y + h)), BASE);
        // Nothing is stretched into the rectangle of the `on` picture.
        assert_eq!(pixel(&shown, ON_CARD[4]), BASE);
    }
}

#[test]
fn an_icon_without_a_position_is_not_stretched_over_its_card() {
    let fx = Fixture::new("five_noiconplace");
    let mut value = plain_pack();
    value["five_card"]["cards"][0].as_object_mut().unwrap().remove("icon_rect");
    let mut app = fx.app(&value);
    set(&mut app, i64::from(VARIABLES[0]), 0);
    let shown = frame(&mut app);
    for at in [(200, 150), ON_CARD[0], (499, 349)] {
        assert_ne!(pixel(&shown, at), icon_color(0), "{at:?}");
    }
    assert_eq!(pixel(&shown, ON_CARD[0]), card_color(0, ON));
}

#[test]
fn a_card_without_a_result_gives_its_own_number() {
    let fx = Fixture::new("five_noresult");
    let mut value = plain_pack();
    value["five_card"]["cards"][1].as_object_mut().unwrap().remove("result");
    let mut app = fx.app(&value);
    click(&mut app, ON_CARD[1]);
    assert_finished(&mut app, 1);
}

#[test]
fn without_cards_the_plain_controls_give_the_card_numbers() {
    let fx = Fixture::new("five_nocards");
    let mut value = pack();
    value["five_card"].as_object_mut().unwrap().remove("cards");
    let build = SelectionScreen::build(&fx.game(), SelectionPack::from_value(&value).unwrap());
    let mut app = fx.app(&value);
    assert!(
        build
            .diagnostics
            .iter()
            .any(|d| d.code == "selection.five_card_mapping_missing")
    );
    let cards = build.screen.unwrap().five_card.unwrap().cards;
    assert_eq!(cards.len(), 5);
    for (index, card) in cards.iter().enumerate() {
        assert_eq!(card.result, Some(index as u8));
    }
    // The pack's own skip picture is not used without a `cards` list.
    click(&mut app, ON_SKIP);
    assert_waiting(&mut app);
    let Rect { x, y, width, height } = cards[2].rect;
    click(&mut app, (x + width / 2, y + height / 2));
    assert_finished(&mut app, 2);
}

// ---- keyboard --------------------------------------------------------------

#[test]
fn keyboard_reaches_skip_and_never_a_locked_card() {
    let fx = Fixture::new("five_keys");
    let enter = InputEvent::keydown(SDLK_RETURN);
    let mut app = fx.app(&pack());
    set_table_row(&mut app);
    pointer(&mut app, ON_CARD[0]);
    app.handle_event(&enter);
    assert_waiting(&mut app);
    pointer(&mut app, ON_SKIP);
    app.handle_event(&enter);
    assert_finished(&mut app, 5);
}

// ---- save and load ---------------------------------------------------------

#[test]
fn save_and_load_bring_the_screen_back_waiting() {
    let fx = Fixture::new("five_save");
    let value = pack();
    let mut app = fx.app(&value);
    set_table_row(&mut app);
    set(&mut app, 42, 3);
    set(&mut app, 43, 7);
    set(&mut app, 45, 1);
    let before = frame(&mut app);
    assert!(app.save_slot(1));
    assert_waiting(&mut app);
    app.close();

    let mut app = start(&fx.game_dir(), &fx.tmp.path.join("save"), &value);
    assert!(app.load_slot(1));
    assert_waiting(&mut app);
    assert_eq!(var(&mut app, 42), 3);
    let after = frame(&mut app);
    assert_eq!(pixel(&after, (170, 90)), MARCH);
    assert!(before.rgba == after.rgba, "the screen looks as it did");
    click(&mut app, ON_CARD[0]);
    assert_waiting(&mut app);
    click(&mut app, ON_SKIP);
    assert_finished(&mut app, 5);
}

// ---- without title data: plain controls and fallbacks ----------------------

/// A game with the five-card pictures, started with `pack` or nothing.
fn plain_app(fx: &Fixture, pack: Option<Value>) -> InteractiveApp {
    let mut app = start_with(
        &fx.tmp.path.join("save"),
        &fx.game_dir(),
        PlayOptions {
            selection_pack: pack.map(|value| SelectionPack::from_value(&value).unwrap()),
            ..PlayOptions::default()
        },
    );
    for _ in 0..16 {
        app.logic_tick();
    }
    assert!(app.selection_active(), "the call was passed over");
    app.present_frame().unwrap();
    app
}

/// The middle of control `index`: 0 to 4 are the choices, 5 passes.
fn control(app: &InteractiveApp, index: i32) -> (i32, i32) {
    let rect = app
        .last_selection_hits
        .iter()
        .find(|hit| hit.index == SELECTION_HIT_FIVE_CARD_BASE + index)
        .expect("control present")
        .rect;
    (rect.x + rect.width / 2, rect.y + rect.height / 2)
}

fn log_entries(fx: &Fixture, needle: &str) -> usize {
    std::fs::read_to_string(fx.tmp.path.join("save/kaguya-native.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains(needle))
        .count()
}

const PLAIN_LOG: &str = "locks are not applied";

#[test]
fn f5_on_the_five_card_screen() {
    let fx = Fixture::new("five_f5");
    let mut app = fx.app(&pack());
    app.handle_event(&InputEvent::keydown(SDLK_F5));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Save);
    assert_waiting(&mut app);
}

#[test]
fn plain_controls_wait_and_are_logged_once() {
    let fx = Fixture::new("five_c55");
    let mut app = plain_app(&fx, None);
    for index in VARIABLES {
        set(&mut app, i64::from(index), -1);
    }
    for _ in 0..600 {
        app.logic_tick();
    }
    app.present_frame().unwrap();
    assert_waiting(&mut app);
    let controls: Vec<Rect> = app
        .last_selection_hits
        .iter()
        .filter(|hit| (0..6).contains(&(hit.index - SELECTION_HIT_FIVE_CARD_BASE)))
        .map(|hit| hit.rect)
        .collect();
    assert_eq!(controls.len(), 6);
    for (i, a) in controls.iter().enumerate() {
        assert!(a.y + a.height <= 690, "clear of the command strip");
        for b in &controls[i + 1..] {
            let apart = a.x + a.width <= b.x
                || b.x + b.width <= a.x
                || a.y + a.height <= b.y
                || b.y + b.height <= a.y;
            assert!(apart, "{a:?} {b:?}");
        }
    }
    let shown = frame(&mut app);
    // No card, skip or icon picture is picked, and no base is guessed.
    for index in 0..6 {
        let color = pixel(&shown, control(&app, index));
        for card in 0..5 {
            assert_ne!(color, card_color(card, ON));
        }
        assert_ne!(color, SKIP[0]);
    }
    assert_ne!(pixel(&shown, (1200, 50)), BASE);
    assert_eq!(log_entries(&fx, PLAIN_LOG), 1);
}

#[test]
fn a_plain_choice_or_pass_writes_its_result() {
    for (index, result) in [(2, 2), (5, 5), (0, 0), (4, 4)] {
        let fx = Fixture::new("five_c56");
        let mut app = plain_app(&fx, None);
        assert_waiting(&mut app);
        let at = control(&app, index);
        click(&mut app, at);
        assert_finished(&mut app, result);
    }
    // The data's result variable is used when it names one.
    let fx = Fixture::new("five_c56_var");
    let mut app = plain_app(&fx, Some(json!({"variables": {"result": {"index": 200}}})));
    let at = control(&app, 3);
    click(&mut app, at);
    assert_eq!(var(&mut app, 200), 3);
    assert_eq!(var(&mut app, 12), 2);
}

#[test]
fn the_base_the_data_names_is_behind_the_controls() {
    let fx = Fixture::new("five_c57");
    let mut app = plain_app(
        &fx,
        Some(json!({"assets": {"selection": {"base": "syn_base.bmp"}}})),
    );
    assert_eq!(pixel(&frame(&mut app), (1200, 50)), BASE);
    let at = control(&app, 1);
    click(&mut app, at);
    assert_finished(&mut app, 1);
}

#[test]
fn the_strip_returns_to_the_same_plain_controls() {
    let fx = Fixture::new("five_c58");
    let mut app = plain_app(&fx, None);
    let before = app.last_selection_hits.clone();
    let save = SELECTION_COMMAND_BUTTON_RECTS[3];
    click(&mut app, (save.x + save.width / 2, save.y + save.height / 2));
    assert!(app.system_active);
    app.close_system_menu();
    app.present_frame().unwrap();
    assert_waiting(&mut app);
    assert_eq!(app.last_selection_hits, before);
    assert_eq!(log_entries(&fx, PLAIN_LOG), 1);
    // Loading a save opens the screen again, and that is logged again.
    app.handle_event(&InputEvent::keydown(SDLK_F7));
    app.handle_event(&InputEvent::keydown(SDLK_F8));
    for _ in 0..16 {
        app.logic_tick();
    }
    assert!(app.selection_active());
    assert_eq!(log_entries(&fx, PLAIN_LOG), 2);
}

/// A newer title with no pictures at all.
fn bare_fixture(name: &str) -> Fixture {
    let tmp = TempDir::new(name);
    let script = build_script(
        &[
            instruction(0x19, &u32le(0)),
            set_inst(12, 2),
            instruction(0x14, &concat(&[vec![1], u16le(14)])),
            set_inst(700, 1),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[],
        b"",
    );
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table.push(FileSpec::Plain("main.scr".into()));
    write_game_dir(
        &tmp.path.join("game"),
        &params,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    Fixture { tmp }
}

#[track_caller]
fn assert_unshown(app: &mut InteractiveApp) {
    let text = app.open_message().map(|(_, text)| text);
    assert!(
        text.is_some_and(|text| text.contains("cannot be shown")),
        "{text:?}"
    );
    assert!(!app.selection_active(), "no choice controls");
    assert_eq!(var(app, 12), 2);
    assert_eq!(var(app, 700), 0);
}

#[test]
fn an_unknown_layout_offers_load_and_title() {
    let fx = bare_fixture("five_c59");
    let dir = fx.game_dir();
    let open = || {
        let mut app = start_with(&fx.tmp.path.join("save"), &dir, PlayOptions::default());
        for _ in 0..16 {
            app.logic_tick();
        }
        app
    };
    let mut app = open();
    for _ in 0..600 {
        app.logic_tick();
    }
    app.present_frame().unwrap();
    assert_unshown(&mut app);
    assert_eq!(log_entries(&fx, "selection-unshown"), 1);

    // Load, by keyboard; leaving the load screen brings the message back.
    assert!(app.save_slot(1));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.logic_tick();
    assert_unshown(&mut app);
    assert_eq!(log_entries(&fx, "selection-unshown"), 1);
    // Loading a save made here waits here again.
    assert!(app.load_slot(1));
    app.logic_tick();
    assert_unshown(&mut app);

    // Title, by keyboard.
    app.handle_event(&InputEvent::keydown(SDLK_RIGHT));
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.title_menu_active);
    assert!(app.open_message().is_none());
    assert_eq!(var(&mut app, 700), 0);
    app.close();

    // Both buttons by pointer: they mirror each other about the middle.
    let mut app = open();
    let load = app.message_ok_rect().unwrap();
    let middle = (load.x + load.width / 2, load.y + load.height / 2);
    click(&mut app, middle);
    assert_eq!(app.system_page, SystemPage::Load);
    let mut app = open();
    click(&mut app, (1280 - middle.0, middle.1));
    assert!(app.title_menu_active);
}

#[test]
fn large_date_digits_mean_the_grouped_layout_whatever_else_there_is() {
    let fx = Fixture::new("five_both_sets");
    let dir = fx.game_dir();
    let mut files = vec![AssetSpec::new("scr", "main.scr", b"")];
    for (name, data) in assets() {
        files.push(AssetSpec::new("vrm", &name, &data));
    }
    for digit in 0..10 {
        files.push(AssetSpec::new(
            "vrm",
            &format!("big_{digit}.ap"),
            &build_ap(49, 55, &solid(49, 55, BASE), 24, b""),
        ));
    }
    let mut params = ParamsSpec::new((5, 8));
    params.file_table.push(FileSpec::Plain("main.scr".into()));
    let both = fx.tmp.path.join("both");
    write_game_dir(&both, &params, &MessageBuilder::default(), &files);
    for (dir, layout) in [
        (dir, SelectionLayoutKind::FiveCard),
        (both, SelectionLayoutKind::GroupedRoute),
    ] {
        let game = Game::load_with_options(&dir, None, Some("D")).unwrap();
        let build = SelectionScreen::build(&game, SelectionPack::default());
        assert_eq!(build.layout, layout);
    }
}
