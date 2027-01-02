//! The older generation's (v5.7) 6-card save/load screen, on an invented game
//! and an invented UI pack made of single-colour pictures.

#[allow(dead_code)]
#[path = "common/mod.rs"]
mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::audio::{ChannelKey, FakeAudioBackend};
use kaguya_native::game::Game;
use kaguya_native::persistence::{CONFIG_FILE_NAME, CONFIG_FORMAT, SlotFamily};
use kaguya_native::player_messages::MessageId;
use kaguya_native::render::FrameBuffer;
use kaguya_native::ui::Rect;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::save_load::{
    OlderPageView, SaveLoadDialogKind, SaveLoadPendingSave, SaveLoadScreen, SaveLoadSlotView,
    SaveLoadView,
};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_A, SDLK_DELETE, SDLK_DOWN, SDLK_ESCAPE, SDLK_S,
    SDLK_PAGEDOWN, SDLK_PAGEUP, SDLK_RETURN, SDLK_TAB, Sdl, SyntheticSDL3,
};
use kaguya_native::system::{SaveLoadMode, SaveLoadTab};
use kaguya_native::ui_labels::UiLabelRuntimeSources;
use kaguya_native::ui_pack::UiPack;
use serde_json::{Map, Value, json};

type Color = [u8; 4];

// Hit ids.
const CARD: i32 = 0;
const DELETE_X: i32 = 10;
const CATEGORY: i32 = 20;
const PREV: i32 = 30;
const NEXT: i32 = 31;
const DISPLAY: i32 = 32;
const SWITCH: i32 = 40;
const TITLE: i32 = 41;
const CANCEL: i32 = 42;
const BULK: i32 = 43;
const UP: i32 = 50;
const DOWN: i32 = 51;
const ROW: i32 = 100;
const ACCEPT: i32 = 70;
const REJECT: i32 = 71;
const YES: i32 = 72;
const NO: i32 = 73;
const TAB: i32 = 80;
const TAB_X: i32 = 90;
const ADD: i32 = 95;
const BAR: i32 = 96;

const CARD_ORIGINS: [(i32, i32); 6] = [
    (157, 148),
    (480, 148),
    (803, 148),
    (157, 400),
    (480, 400),
    (803, 400),
];
const TIMESTAMP_POSITIONS: [(i32, i32); 15] = [
    (134, 190),
    (149, 190),
    (164, 190),
    (179, 190),
    (196, 190),
    (214, 190),
    (229, 190),
    (252, 190),
    (267, 190),
    (282, 190),
    (173, 215),
    (190, 215),
    (213, 219),
    (224, 215),
    (241, 215),
];

const BASE: Color = [10, 20, 30, 255];
const CARD_COLOR: Color = [200, 210, 220, 255];
const DELETE_COLOR: Color = [210, 30, 30, 255];
const TAB_COLOR: Color = [30, 140, 30, 255];
const TAB_X_COLOR: Color = [150, 20, 90, 255];
const PREV_COLOR: Color = [20, 200, 200, 255];
const NEXT_COLOR: Color = [20, 160, 200, 255];
const ADD_COLOR: Color = [200, 120, 20, 255];
const ADD_OFF_COLOR: Color = [250, 1, 250, 255];
const DISPLAY_COLOR: Color = [120, 20, 200, 255];
const CATEGORY_COLORS: [Color; 3] = [[90, 90, 10, 255], [10, 90, 90, 255], [90, 10, 90, 255]];
const SWITCH_COLOR: Color = [240, 200, 40, 255];
const TITLE_COLOR: Color = [40, 200, 90, 255];
const CANCEL_COLOR: Color = [60, 70, 230, 255];
const BULK_COLOR: Color = [230, 70, 160, 255];
const UP_COLOR: Color = [70, 70, 70, 255];
const DOWN_COLOR: Color = [110, 110, 110, 255];
const ROW_COLOR: Color = [160, 160, 60, 255];
const BAR_COLOR: Color = [60, 160, 160, 255];
const ACCEPT_COLOR: Color = [255, 120, 120, 255];
const REJECT_COLOR: Color = [120, 255, 120, 255];
const YES_COLOR: Color = [255, 90, 0, 255];
const NO_COLOR: Color = [0, 90, 255, 255];

fn digit_color(d: usize) -> Color {
    [(d * 20 + 5) as u8, 240, 10, 255]
}
const SLASH_COLOR: Color = [1, 2, 250, 255];
const COLON_COLOR: Color = [250, 2, 1, 255];
fn slot_color(n: usize) -> Color {
    [3, (n * 30) as u8, 3, 255]
}
fn tab_digit_color(d: usize) -> Color {
    [(d * 20 + 7) as u8, 7, 240, 255]
}

// ---------------------------------------------------------------------------
// The invented game and pack

#[derive(Default)]
struct Art {
    assets: Vec<AssetSpec>,
}

impl Art {
    fn add(&mut self, payload: Vec<u8>) -> String {
        let name = format!("pic_{:03}.alp", self.assets.len());
        self.assets.push(AssetSpec::new("vrm", &name, &payload));
        name
    }

    /// A picture that says where it goes.
    fn at(&mut self, x: i32, y: i32, w: u32, h: u32, color: Color) -> String {
        let rows = vec![vec![color; w as usize]; h as usize];
        self.add(build_ap2(x, y, w, h, &rows, 32, b""))
    }

    fn plain(&mut self, w: u32, h: u32, color: Color) -> String {
        let rows = vec![vec![color; w as usize]; h as usize];
        self.add(build_ap(w, h, &rows, 32, b""))
    }
}

fn states(names: &[&str], picture: &str) -> Value {
    let map: Map<String, Value> = names
        .iter()
        .map(|name| (name.to_string(), json!(picture)))
        .collect();
    json!({ "states": map })
}

fn digit_list(art: &mut Art, count: usize, w: u32, h: u32, color: fn(usize) -> Color, first: usize) -> Value {
    Value::Array(
        (first..first + count)
            .map(|d| json!(art.plain(w, h, color(d))))
            .collect(),
    )
}

const FOUR: &[&str] = &["normal", "off", "hover", "click"];
const THREE: &[&str] = &["normal", "hover", "click"];

fn layout_value() -> Value {
    let pairs = |list: &[(i32, i32)]| Value::Array(list.iter().map(|(x, y)| json!([x, y])).collect());
    json!({
        "version": "v5.7",
        "slot_count": 6,
        "columns": 3,
        "rows": 2,
        "quick_auto_slots": 6,
        "page_mode": "dynamic",
        "page_count": 0,
        "page_number_digits": 4,
        "card_size": [320, 248],
        "thumbnail_rect": [13, 15, 294, 166],
        "card_origins": pairs(&CARD_ORIGINS),
        "timestamp_positions": pairs(&TIMESTAMP_POSITIONS),
        "page_digit_positions": [],
        "page_tab_positions": [[357, 86], [563, 86], [769, 86]],
        "page_tab_delete_positions": [[519, 99], [725, 99], [931, 99]],
        "page_tab_digit_positions": [[20, 7], [53, 7], [86, 7], [119, 7]],
        "page_tab_size": [201, 48],
        "card_slot_digit_rect": [16, 184, 30, 26],
        "delete_x_rect": [16, 212, 30, 25],
        "marker_rect": [0, 161]
    })
}

/// A pack with every asset the older screen knows.
fn full_pack(art: &mut Art) -> Value {
    let base = art.plain(1280, 720, BASE);
    let dim = art.at(0, 0, 1280, 720, [0, 0, 0, 128]);
    let dim_fallback = art.plain(1280, 720, [0, 0, 0, 128]);
    // Each confirmation strip has its own size and origin.
    let strips: Map<String, Value> = [
        ("quick_save", 496, 327, 315, 27),
        ("quick_load", 496, 328, 315, 26),
        ("title", 509, 328, 288, 26),
        ("initial_settings", 507, 328, 290, 26),
        ("exit", 508, 327, 289, 27),
        ("char_select", 494, 327, 314, 26),
    ]
    .into_iter()
    .map(|(role, x, y, w, h)| {
        (role.to_string(), json!(art.at(x, y, w, h, [99, 99, 99, 255])))
    })
    .collect();

    let mut tabs = Map::new();
    for (i, name) in ["normal", "quick", "auto"].into_iter().enumerate() {
        let picture = art.at(18, 130 + 150 * i as i32, 125, 125, CATEGORY_COLORS[i]);
        tabs.insert(name.into(), states(&["normal", "selected", "hover", "click"], &picture));
    }

    let prev = art.at(301, 86, 44, 44, PREV_COLOR);
    let next = art.at(983, 86, 44, 44, NEXT_COLOR);
    // The arrows' load-screen twins are required.
    for (x, color, name) in [(301, PREV_COLOR, &prev), (983, NEXT_COLOR, &next)] {
        let rows = vec![vec![color; 44]; 44];
        art.assets.push(AssetSpec::new(
            "vrm",
            &format!("L{name}"),
            &build_ap2(x, 86, 44, 44, &rows, 32, b""),
        ));
    }
    let display = art.at(1128, 71, 129, 71, DISPLAY_COLOR);
    let add = art.at(1029, 70, 97, 71, ADD_COLOR);
    // A distinguishable off picture catches any code that uses the off state
    // instead of the normal state; it is never shown here.
    let add_off = art.at(1029, 70, 97, 71, ADD_OFF_COLOR);
    let tab = art.plain(201, 48, TAB_COLOR);
    let tab_x = art.plain(25, 25, TAB_X_COLOR);
    let popup_button = art.plain(123, 39, ROW_COLOR);
    let popup_digit = art.plain(24, 25, [5, 5, 5, 255]);
    let tab_digits: Vec<Value> = (0..10)
        .map(|d| states(&["normal", "hover", "click", "off"], &art.plain(31, 33, tab_digit_color(d))))
        .collect();
    let popup_digits: Map<String, Value> = (0..10)
        .map(|d| {
            let states = states(&["normal", "hover", "click", "off"], &popup_digit);
            (d.to_string(), states["states"].clone())
        })
        .collect();
    let page = json!({
        "prev": states(THREE, &prev),
        "next": states(THREE, &next),
        "display_button": states(FOUR, &display),
        "popup_bar": art.plain(24, 468, BAR_COLOR),
        "popup_center": art.plain(123, 390, [50, 0, 50, 255]),
        "popup_button": states(&["normal", "off", "hover", "click", "off_hover"], &popup_button),
        "popup_digits": popup_digits,
        "popup_up": states(FOUR, &art.plain(123, 41, UP_COLOR)),
        "popup_down": states(FOUR, &art.plain(123, 41, DOWN_COLOR)),
        "slide": states(&["normal", "click"], &art.plain(24, 52, [240, 240, 240, 255])),
        "add_button": {"states": {"normal": add, "off": add_off, "hover": add, "click": add}},
        "page_tab": states(FOUR, &tab),
        "page_tab_digits": tab_digits,
        "page_tab_delete": states(FOUR, &tab_x),
    });

    let card_art = art.plain(320, 248, CARD_COLOR);
    let delete_x = art.plain(30, 25, DELETE_COLOR);
    let nodata = art.plain(294, 162, [70, 80, 90, 255]);
    let blank = art.plain(294, 162, [90, 80, 70, 255]);
    let slot_digits = digit_list(art, 6, 30, 26, slot_color, 1);
    let times = digit_list(art, 10, 15, 17, digit_color, 0);
    let colon = art.plain(4, 12, COLON_COLOR);
    let slash = art.plain(10, 18, SLASH_COLOR);
    let both = |v: &str| json!({"save": v, "load": v});
    let card = json!({
        "save": states(&["normal", "hover"], &card_art),
        "load": states(&["normal", "hover"], &card_art),
        "nodata": both(&nodata),
        "blank_thumbnail": both(&blank),
        "new_badge": null,
        "marker_animations": {"normal": nodata, "auto": nodata},
        "slot_digits": {"save": slot_digits, "load": slot_digits},
        "timestamp_digits": {"save": times, "load": times},
        "colon": both(&colon),
        "slash": both(&slash),
        "delete_x": {"save": states(FOUR, &delete_x), "load": states(FOUR, &delete_x)},
    });

    let switch = art.at(9, 561, 140, 140, SWITCH_COLOR);
    let title = art.at(801, 651, 262, 64, TITLE_COLOR);
    let cancel = art.at(1090, 650, 184, 64, CANCEL_COLOR);
    let bulk = art.at(1128, 95, 140, 140, BULK_COLOR);
    let accept = art.at(431, 457, 208, 53, ACCEPT_COLOR);
    let reject = art.at(665, 457, 208, 53, REJECT_COLOR);
    let save_frame = art.at(377, 113, 556, 416, [180, 170, 160, 255]);
    let load_frame = art.at(377, 115, 556, 414, [160, 170, 180, 255]);
    let yes_text = art.at(520, 360, 63, 29, YES_COLOR);
    let yes_big = art.at(481, 350, 141, 48, YES_COLOR);
    let no_text = art.at(680, 360, 94, 30, NO_COLOR);
    let no_big = art.at(659, 350, 141, 48, NO_COLOR);
    let ok_text = art.at(575, 365, 131, 38, [9, 9, 200, 255]);
    let ok_big = art.at(570, 360, 141, 48, [9, 9, 200, 255]);
    let ten = |art: &mut Art, w, h| json!(digit_list(art, 10, w, h, |d| [(d * 9) as u8, 100, 100, 255], 0));
    let six = |art: &mut Art| json!(digit_list(art, 6, 33, 35, slot_color, 1));
    let index = six(art);
    let page_digits = ten(art, 27, 35);
    let date_digits = ten(art, 17, 23);
    let time_digits = ten(art, 22, 29);
    let prompt_digits = ten(art, 14, 22);
    let confirm_button = |picture: &str| states(THREE, picture);
    let confirm = json!({
        "frames": {"save": save_frame, "overwrite": save_frame, "load": load_frame},
        "buttons": {
            "save_confirm": confirm_button(&accept),
            "save_cancel": confirm_button(&reject),
            "load_confirm": confirm_button(&accept),
            "load_cancel": confirm_button(&reject),
        },
        "page_digits": prompt_digits,
        "file_index_digits": {"save": index, "load": index},
        "file_page_digits": {"save": page_digits, "load": page_digits},
        "file_date_digits": {"save": date_digits, "load": date_digits},
        "file_time_digits": {"save": time_digits, "load": time_digits},
        "slash": null,
        "colon": null,
        "quick_badge": art.at(499, 195, 99, 28, [8, 8, 8, 255]),
        "auto_badge": art.at(507, 195, 83, 27, [8, 8, 8, 255]),
        "message_strips": strips,
        "delete_prompts": {
            "page_slot": art.at(361, 284, 570, 61, [77, 0, 0, 255]),
            "page_all": art.at(361, 284, 613, 61, [0, 77, 0, 255]),
            "quick_all": art.at(413, 282, 487, 61, [0, 0, 77, 255]),
            "auto_all": art.at(359, 284, 574, 61, [77, 77, 0, 255]),
        },
        "small_frame": art.at(407, 316, 475, 105, [44, 44, 44, 255]),
        "large_frame": art.at(289, 264, 711, 157, [55, 55, 55, 255]),
        "prompt_slash": art.at(626, 364, 17, 31, [6, 6, 6, 255]),
        "ok_button": {"states": {"normal": ok_text, "hover": ok_big, "click": ok_big}},
        "yes": {"states": {"normal": yes_text, "hover": yes_big, "click": yes_big}},
        "no": {"states": {"normal": no_text, "hover": no_big, "click": no_big}},
    });

    json!({
        "schema_version": 1,
        "save_load": {
            "layout": layout_value(),
            "assets": {
                "load_variant_prefix": "L",
                "bases": {"save": base, "load_normal": base, "load_quick": null, "load_auto": ""},
                "dim_layer": {"primary": dim, "fallback": dim_fallback},
                "tabs": tabs,
                "page": page,
                "card": card,
                "switch_buttons": {
                    "to_save": states(FOUR, &switch),
                    "to_load": states(THREE, &switch),
                },
                "title_button": {"save": states(THREE, &title), "load": states(FOUR, &title)},
                "cancel_button": {"save": states(THREE, &cancel), "load": states(THREE, &cancel)},
                "bulk_delete_button": {
                    "save": null, "load": null,
                    "quick_all": states(FOUR, &bulk), "auto_all": states(FOUR, &bulk),
                },
                "confirm": confirm,
            },
            "display_labels": {
                "save": "Keep", "load": "Fetch", "normal": "Plain", "quick": "Swift",
                "auto": "Self", "confirm": "Fine", "cancel": "Back out",
                "delete": "Drop", "yes": "Aye", "no": "Nay"
            }
        }
    })
}

fn main_script() -> Vec<u8> {
    let mut set = vec![0u8, 0];
    set.extend_from_slice(&u16le(105));
    set.extend_from_slice(&i32le(0));
    set.extend_from_slice(&i32le(42));
    let mut text = Vec::new();
    for word in [0, 0, -1, -1, -1, -1, -1, -1, -1, 1] {
        text.extend_from_slice(&i32le(word));
    }
    build_script(
        &[
            instruction(0x01, &set),
            instruction(0x07, &text),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

struct Fixture {
    _tmp: TempDir,
    dir: PathBuf,
    save_dir: PathBuf,
    pack: Value,
}

fn fixture(name: &str) -> Fixture {
    fixture_with(name, main_script(), &[])
}

/// The game with `script`, and `sounds` as its files 1 onwards.
fn fixture_with(name: &str, script: Vec<u8>, sounds: &[(&str, Vec<u8>)]) -> Fixture {
    let tmp = TempDir::new(name);
    let dir = tmp.path.join("game");
    let mut art = Art::default();
    let pack = full_pack(&mut art);
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("vrm.arc".into(), "DVD-ROM".into()),
    ];
    for (name, _) in sounds {
        // A `.bgm` name stands for an entry of the music archive.
        params.file_table.push(FileSpec::Plain(format!("{name}.bgm")));
    }
    if !sounds.is_empty() {
        params.archives.push(("bgm.arc".into(), "DVD-ROM".into()));
    }
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Narrator")];
    message.messages = vec![
        MessageItem::text("A first line\nand a second"),
        MessageItem::text("Another line"),
    ];
    message.commands = vec![(0, vec![0]), (0, vec![1])];
    let mut assets = vec![AssetSpec::new("scr", "main.scr", &script)];
    assets.append(&mut art.assets);
    for (name, payload) in sounds {
        assets.push(AssetSpec::new("bgm", &format!("{name}.wav"), payload));
    }
    write_game_dir(&dir, &params, &message, &assets);
    let save_dir = tmp.path.join("saves");
    Fixture {
        _tmp: tmp,
        dir,
        save_dir,
        pack,
    }
}

fn app(fixture: &Fixture, pack: Option<&Value>, show_title: bool) -> InteractiveApp {
    app_with_config(fixture, pack, show_title, false)
}

fn app_with_config(
    fixture: &Fixture,
    pack: Option<&Value>,
    show_title: bool,
    config_enabled: bool,
) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        &fixture.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("A".into()),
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
            config_enabled,
            show_title_menu: show_title,
            ui_pack: pack.map(|value| UiPack::from_value(value).unwrap()),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.logic_tick();
    assert!(show_title || app.waiting_text, "{:?}", app.error);
    app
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

/// The clickable parts of each control, by hit id.
fn areas(app: &mut InteractiveApp) -> BTreeMap<i32, Vec<Rect>> {
    frame(app);
    let mut out: BTreeMap<i32, Vec<Rect>> = BTreeMap::new();
    for hit in &app.last_system_hits {
        out.entry(hit.index).or_default().push(hit.rect);
    }
    out
}

fn bounds(parts: &[Rect]) -> Rect {
    let x = parts.iter().map(|r| r.x).min().unwrap();
    let y = parts.iter().map(|r| r.y).min().unwrap();
    let right = parts.iter().map(|r| r.x + r.width).max().unwrap();
    let bottom = parts.iter().map(|r| r.y + r.height).max().unwrap();
    Rect::new(x, y, right - x, bottom - y)
}

fn assert_no_overlap(app: &InteractiveApp) {
    let hits = &app.last_system_hits;
    for (i, a) in hits.iter().enumerate() {
        for b in &hits[i + 1..] {
            let (p, q) = (a.rect, b.rect);
            let apart = p.x + p.width <= q.x
                || q.x + q.width <= p.x
                || p.y + p.height <= q.y
                || q.y + q.height <= p.y;
            assert!(apart, "{} {:?} overlaps {} {:?}", a.label, p, b.label, q);
        }
    }
}

fn centre(app: &mut InteractiveApp, id: i32) -> (f32, f32) {
    let areas = areas(app);
    let parts = areas
        .get(&id)
        .unwrap_or_else(|| panic!("no control {id} in {:?}", areas.keys()));
    // The first part is the largest one.
    let r = parts
        .iter()
        .max_by_key(|r| r.width * r.height)
        .copied()
        .unwrap();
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

fn key(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown(key));
    app.handle_event(&InputEvent::keyup(key));
}

fn save(app: &mut InteractiveApp, slots: &[u32]) {
    for slot in slots {
        assert!(app.save_slot(*slot), "save {slot}");
    }
}

fn slot_file(fixture: &Fixture, prefix: &str, slot: u32) -> PathBuf {
    fixture.save_dir.join(format!("{prefix}_{slot:04}.json"))
}

fn shown_slots(app: &InteractiveApp) -> Vec<(u32, bool)> {
    app.current_save_load_page_entries()
        .iter()
        .map(|e| (e.slot, e.exists))
        .collect()
}

fn warnings(app: &InteractiveApp) -> Vec<String> {
    app.runtime
        .diagnostics()
        .iter()
        .filter(|d| {
            d.level == "warning"
                && (d.code.starts_with("save_load") || d.code.starts_with("ui_pack"))
        })
        .map(|d| format!("{}: {}", d.code, d.message))
        .collect()
}

fn design_cards() -> Vec<(i32, Rect, Color)> {
    let mut out = Vec::new();
    for (i, (x, y)) in CARD_ORIGINS.into_iter().enumerate() {
        out.push((CARD + i as i32, Rect::new(x, y, 320, 248), CARD_COLOR));
        out.push((
            DELETE_X + i as i32,
            Rect::new(x + 16, y + 212, 30, 25),
            DELETE_COLOR,
        ));
    }
    out
}

/// The controls on show are exactly `expected`: each is clickable over the
/// rectangle given, its picture fills that rectangle, and none overlap.
fn check(app: &mut InteractiveApp, what: &str, expected: &[(i32, Rect, Color)]) {
    let image = frame(app);
    let areas = areas(app);
    let want: BTreeSet<i32> = expected.iter().map(|(id, ..)| *id).collect();
    let have: BTreeSet<i32> = areas.keys().copied().collect();
    assert_eq!(have, want, "{what}: controls");
    assert_no_overlap(app);
    for (id, rect, color) in expected {
        let parts = &areas[id];
        assert_eq!(bounds(parts), *rect, "{what}: control {id}");
        // A card is clickable everywhere but under its delete button, and a
        // page tab everywhere but under its own.
        let hole = if (CARD..CARD + 6).contains(id) {
            30 * 25
        } else if (TAB..TAB + 3).contains(id) {
            25 * 25
        } else {
            0
        };
        let area: i32 = parts.iter().map(|r| r.width * r.height).sum();
        assert_eq!(area, rect.width * rect.height - hole, "{what}: area {id}");
        let (right, bottom) = (rect.x + rect.width - 1, rect.y + rect.height - 1);
        for (x, y) in [(rect.x, rect.y), (right, rect.y), (rect.x, bottom), (right, bottom)] {
            // The chooser's slide handle rides on its bar.
            if *id == BAR {
                continue;
            }
            assert_eq!(pixel(&image, x, y), *color, "{what}: control {id} at {x},{y}");
        }
        // Rows of the chooser touch each other; nothing else does its like.
        if (ROW..ROW + 10).contains(id) || *id == BAR {
            continue;
        }
        for (x, y) in [
            (rect.x - 1, rect.y),
            (rect.x, rect.y - 1),
            (right + 1, bottom),
            (right, bottom + 1),
        ] {
            if x >= 0 && y >= 0 && x < image.width && y < image.height {
                assert_ne!(pixel(&image, x, y), *color, "{what}: {id} spills to {x},{y}");
            }
        }
    }
}

fn save_screen_controls(tabs: usize) -> Vec<(i32, Rect, Color)> {
    let mut out = design_cards();
    for i in 0..tabs as i32 {
        out.push((TAB + i, Rect::new(357 + 206 * i, 86, 201, 48), TAB_COLOR));
        out.push((TAB_X + i, Rect::new(519 + 206 * i, 99, 25, 25), TAB_X_COLOR));
    }
    out.extend([
        (PREV, Rect::new(301, 86, 44, 44), PREV_COLOR),
        (NEXT, Rect::new(983, 86, 44, 44), NEXT_COLOR),
        (ADD, Rect::new(1029, 70, 97, 71), ADD_COLOR),
        (DISPLAY, Rect::new(1128, 71, 129, 71), DISPLAY_COLOR),
        (SWITCH, Rect::new(9, 561, 140, 140), SWITCH_COLOR),
        (TITLE, Rect::new(801, 651, 262, 64), TITLE_COLOR),
        (CANCEL, Rect::new(1090, 650, 184, 64), CANCEL_COLOR),
    ]);
    out
}

fn categories() -> Vec<(i32, Rect, Color)> {
    (0..3)
        .map(|i| {
            (
                CATEGORY + i,
                Rect::new(18, 130 + 150 * i, 125, 125),
                CATEGORY_COLORS[i as usize],
            )
        })
        .collect()
}

fn load_normal_controls(tabs: usize) -> Vec<(i32, Rect, Color)> {
    let mut out = save_screen_controls(tabs);
    out.extend(categories());
    out
}

fn load_family_controls() -> Vec<(i32, Rect, Color)> {
    let mut out = design_cards();
    out.extend(categories());
    out.extend([
        (SWITCH, Rect::new(9, 561, 140, 140), SWITCH_COLOR),
        (TITLE, Rect::new(801, 651, 262, 64), TITLE_COLOR),
        (CANCEL, Rect::new(1090, 650, 184, 64), CANCEL_COLOR),
        (BULK, Rect::new(1128, 95, 140, 140), BULK_COLOR),
    ]);
    out
}

// ---------------------------------------------------------------------------
// Tests

#[test]
fn the_engine_generation_picks_the_screen_not_the_pack() {
    let fixture = fixture("v57_generation");
    let map_only = json!({"schema_version": 1, "map": {}});
    for pack in [None, Some(&map_only)] {
        let mut app = app(&fixture, pack, false);
        assert!(!app.save_load_uses_v58());
        app.open_system_page(SystemPage::Save, 0);
        let areas = areas(&mut app);
        assert_no_overlap(&app);
        for (i, (x, y)) in CARD_ORIGINS.into_iter().enumerate() {
            assert_eq!(bounds(&areas[&(CARD + i as i32)]), Rect::new(x, y, 320, 248));
            assert_eq!(
                bounds(&areas[&(DELETE_X + i as i32)]),
                Rect::new(x + 16, y + 212, 30, 25)
            );
        }
        assert!(!areas.contains_key(&6), "no seventh card");
        for (id, rect) in [
            (TAB, Rect::new(357, 86, 201, 48)),
            (TAB_X, Rect::new(519, 99, 25, 25)),
            (ADD, Rect::new(1027, 73, 97, 71)),
            (DISPLAY, Rect::new(1125, 74, 129, 71)),
            (SWITCH, Rect::new(7, 567, 140, 140)),
            (TITLE, Rect::new(803, 653, 262, 64)),
            (CANCEL, Rect::new(1092, 653, 184, 64)),
        ] {
            assert_eq!(bounds(&areas[&id]), rect, "{id}");
        }
        // Panels stand where the art would.
        let image = frame(&mut app);
        for id in [TITLE, CANCEL, SWITCH, ADD] {
            let r = bounds(&areas[&id]);
            assert_ne!(pixel(&image, r.x, r.y), pixel(&image, r.x - 2, r.y - 2));
        }

        key(&mut app, SDLK_ESCAPE);
        app.open_system_page(SystemPage::Load, 0);
        click(&mut app, CATEGORY + 1);
        assert_eq!(app.save_load_tab, SaveLoadTab::Quick);
        let areas = self::areas(&mut app);
        assert_eq!(bounds(&areas[&BULK]), Rect::new(1131, 98, 140, 140));
        assert!(!areas.contains_key(&TAB) && !areas.contains_key(&DISPLAY));
        for i in 0..3 {
            assert_eq!(
                bounds(&areas[&(CATEGORY + i)]),
                Rect::new(16, 128 + 150 * i, 125, 125)
            );
        }
        assert_no_overlap(&app);
        assert!(warnings(&app).is_empty(), "{:?}", warnings(&app));
    }
}

#[test]
fn a_complete_pack_gives_no_warnings_and_clicks_match_the_pictures() {
    let fixture = fixture("v57_pack");
    let parsed = UiPack::from_value(&fixture.pack).unwrap();
    assert!(parsed.warnings.is_empty(), "{:?}", parsed.warnings);
    let mut app = app(&fixture, Some(&fixture.pack), false);

    app.open_system_page(SystemPage::Save, 0);
    check(&mut app, "save", &save_screen_controls(1));
    // Hovering changes the art, not where it is.
    let at = centre(&mut app, CANCEL);
    move_to(&mut app, at);
    check(&mut app, "save, cancel hovered", &save_screen_controls(1));

    // Add pages 2 and 3: three tabs are visible; the arrows are always drawn.
    click(&mut app, ADD);
    click(&mut app, ADD);
    check(&mut app, "three tabs", &save_screen_controls(3));
    click(&mut app, ADD); // page 4: still three visible tabs in the window
    assert_eq!(app.save_load_display_page(), 4);
    check(&mut app, "four pages", &save_screen_controls(3));
    click(&mut app, PREV);
    assert_eq!(app.save_load_display_page(), 3);
    click(&mut app, NEXT);
    assert_eq!(app.save_load_display_page(), 4);

    click(&mut app, DISPLAY);
    let mut popup = vec![
        (UP, Rect::new(1128, 150, 123, 41), UP_COLOR),
        // Four pages: the down button is under the fourth row and there is
        // no slider.
        (DOWN, Rect::new(1128, 347, 123, 41), DOWN_COLOR),
    ];
    popup.extend((0..4).map(|i| (ROW + i, Rect::new(1128, 191 + 39 * i, 123, 39), ROW_COLOR)));
    check(&mut app, "popup", &popup);
    key(&mut app, SDLK_ESCAPE);

    // Confirmations.
    click(&mut app, TITLE);
    assert_eq!(app.system_page, SystemPage::ConfirmTitle);
    // The focused button is drawn with its hover picture.
    check(
        &mut app,
        "title prompt",
        &[
            (YES, Rect::new(481, 350, 141, 48), YES_COLOR),
            (NO, Rect::new(680, 360, 94, 30), NO_COLOR),
        ],
    );
    let at = centre(&mut app, NO);
    move_to(&mut app, at);
    check(
        &mut app,
        "title prompt, no hovered",
        &[
            (YES, Rect::new(520, 360, 63, 29), YES_COLOR),
            (NO, Rect::new(659, 350, 141, 48), NO_COLOR),
        ],
    );
    click(&mut app, NO);
    assert_eq!(app.system_page, SystemPage::Save);

    let buttons = [
        (ACCEPT, Rect::new(431, 457, 208, 53), ACCEPT_COLOR),
        (REJECT, Rect::new(665, 457, 208, 53), REJECT_COLOR),
    ];
    click(&mut app, CARD);
    assert_eq!(app.system_page, SystemPage::ConfirmSave);
    check(&mut app, "save confirm", &buttons);
    click(&mut app, ACCEPT);
    assert_eq!(app.system_page, SystemPage::Save);
    click(&mut app, CARD);
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    check(&mut app, "overwrite confirm", &buttons);
    click(&mut app, REJECT);
    click(&mut app, DELETE_X);
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteSlot);
    let at = centre(&mut app, NO);
    move_to(&mut app, at);
    assert_no_overlap(&app);
    click(&mut app, NO);
    click(&mut app, TAB_X);
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteAll);
    click(&mut app, NO);

    // Load: all three categories. Load remembers its own selected page;
    // on first opening it starts at the first page.
    click(&mut app, SWITCH);
    assert_eq!(app.system_page, SystemPage::Load);
    assert_eq!(app.save_load_display_page(), 1);
    check(&mut app, "load", &load_normal_controls(3));
    click(&mut app, NEXT);
    assert_eq!(app.save_load_display_page(), 2);
    click(&mut app, PREV);
    assert_eq!(app.save_load_display_page(), 1);
    click(&mut app, NEXT);
    click(&mut app, NEXT);
    click(&mut app, NEXT);
    assert_eq!(app.save_load_display_page(), 4);
    click(&mut app, CARD);
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    check(&mut app, "load confirm", &buttons);
    click(&mut app, REJECT);
    for (category, tab) in [(1, SaveLoadTab::Quick), (2, SaveLoadTab::Auto)] {
        click(&mut app, CATEGORY + category);
        assert_eq!(app.save_load_tab, tab);
        check(&mut app, "category", &load_family_controls());
    }
    assert!(warnings(&app).is_empty(), "{:?}", warnings(&app));
}

#[test]
fn old_saves_keep_their_slots_on_six_slot_pages() {
    let fixture = fixture("v57_pages");
    let mut app = app(&fixture, None, false);
    save(&mut app, &[1, 6, 7, 13]);
    let files: Vec<Vec<u8>> = [1, 6, 7, 13]
        .map(|slot| fs::read(slot_file(&fixture, "slot", slot)).unwrap())
        .into();

    app.open_system_page(SystemPage::Load, 0);
    assert_eq!(app.save_load_display_page(), 1);
    assert_eq!(app.save_load_page_count(), 3);
    let page = |first: u32, used: &[u32]| -> Vec<(u32, bool)> {
        (first..first + 6).map(|s| (s, used.contains(&s))).collect()
    };
    assert_eq!(shown_slots(&app), page(1, &[1, 6]));
    key(&mut app, SDLK_PAGEDOWN);
    assert_eq!(app.save_load_display_page(), 2);
    assert_eq!(shown_slots(&app), page(7, &[7]));
    key(&mut app, SDLK_PAGEDOWN);
    assert_eq!(app.save_load_display_page(), 3);
    assert_eq!(shown_slots(&app), page(13, &[13]));
    key(&mut app, SDLK_PAGEDOWN);
    assert_eq!(app.save_load_display_page(), 3);
    key(&mut app, SDLK_PAGEUP);
    click(&mut app, TAB);
    assert_eq!(shown_slots(&app), page(1, &[1, 6]));

    let after: Vec<Vec<u8>> = [1, 6, 7, 13]
        .map(|slot| fs::read(slot_file(&fixture, "slot", slot)).unwrap())
        .into();
    assert_eq!(files, after, "looking does not rewrite saves");

    // A slot above the old 20-slot list is an ordinary slot.
    key(&mut app, SDLK_ESCAPE);
    save(&mut app, &[31]);
    app.open_save_load_page_at_slot(SystemPage::Load, 31);
    assert_eq!(app.save_load_display_page(), 6);
    assert_eq!(app.save_load_selected_slot(), Some(31));
}

#[test]
fn deleting_a_page_removes_only_its_six_saves() {
    let fixture = fixture("v57_delete_page");
    let mut app = app(&fixture, Some(&fixture.pack), false);
    // Save pages 2, 4 and 7 (slots 7, 19 and 37).
    save(&mut app, &[7, 19, 37]);
    let exists = |prefix: &str| -> Vec<u32> {
        (1..=37)
            .filter(|s| slot_file(&fixture, prefix, *s).is_file())
            .collect()
    };

    app.open_system_page(SystemPage::Save, 0);
    assert_eq!(app.save_load_display_page(), 2);
    assert_eq!(app.save_load_page_count(), 3);

    // Pages {2,4,7}: select 4, delete page 2 (before it) -> selected 7.
    click(&mut app, TAB + 1); // page 4
    assert_eq!(app.save_load_display_page(), 4);
    click(&mut app, TAB_X); // delete tab 0 = page 2
    assert_eq!(app.system_page, SystemPage::ConfirmDeleteAll);
    assert_eq!(exists("slot"), vec![7, 19, 37], "nothing goes before the answer");
    click(&mut app, YES);
    assert_eq!(app.system_page, SystemPage::Save);
    assert_eq!(exists("slot"), vec![19, 37]);
    assert_eq!(app.save_load_page_count(), 2);
    assert_eq!(app.save_load_display_page(), 7);

    // Delete the selected last page 7 -> previous page 4 remains selected.
    click(&mut app, TAB_X + 1); // page 7
    click(&mut app, YES);
    assert_eq!(exists("slot"), vec![19]);
    assert_eq!(app.save_load_page_count(), 1);
    assert_eq!(app.save_load_display_page(), 4);

    // Deleting the only page leaves page 1 selected, which cannot be deleted.
    click(&mut app, TAB_X);
    click(&mut app, YES);
    assert_eq!(app.save_load_display_page(), 1);
    assert!(exists("slot").is_empty());
    assert_eq!(app.save_load_page_count(), 1);
    click(&mut app, TAB_X);
    assert_eq!(app.system_page, SystemPage::Save);
}
#[test]
fn pages_are_added_scrolled_and_chosen() {
    let fixture = fixture("v57_chooser");
    let mut app = app(&fixture, None, false);
    save(&mut app, &[1, 13]); // pages 1 and 3
    app.open_system_page(SystemPage::Save, 0);
    // Highest listed page + 1.
    click(&mut app, ADD);
    assert_eq!(app.save_load_display_page(), 4);
    assert_eq!(app.save_load_page_count(), 3);
    click(&mut app, ADD);
    assert_eq!(app.save_load_display_page(), 5);
    assert_eq!(app.save_load_page_count(), 4);

    // Arrows select previous/next page and stop at the ends.
    click(&mut app, NEXT);
    assert_eq!(app.save_load_display_page(), 5);
    click(&mut app, PREV);
    assert_eq!(app.save_load_display_page(), 4);
    click(&mut app, PREV);
    assert_eq!(app.save_load_display_page(), 3);
    click(&mut app, PREV);
    assert_eq!(app.save_load_display_page(), 1);
    click(&mut app, PREV);
    assert_eq!(app.save_load_display_page(), 1);
    click(&mut app, NEXT);
    assert_eq!(app.save_load_display_page(), 3);

    // The chooser lists the existing pages (1, 3, 4, 5) and no others.
    click(&mut app, DISPLAY);
    let shown = areas(&mut app);
    assert!(shown.contains_key(&(ROW + 3)) && !shown.contains_key(&(ROW + 4)));
    assert!(!shown.contains_key(&BAR));
    click(&mut app, ROW + 3);
    assert_eq!(app.save_load_display_page(), 5);

    // Twelve pages: up/down, bar and keys scroll the ten rows.
    for _ in 0..8 {
        click(&mut app, ADD);
    }
    assert_eq!(app.save_load_display_page(), 13);
    click(&mut app, DISPLAY);
    click(&mut app, UP);
    click(&mut app, UP);
    click(&mut app, ROW);
    assert_eq!(app.save_load_display_page(), 1);
    click(&mut app, DISPLAY);
    click_at(&mut app, (1266.0, 600.0));
    assert!(areas(&mut app).contains_key(&ROW), "the bar only moves the list");
    assert_eq!(app.save_load_popup.unwrap().first, 2);
    key(&mut app, SDLK_PAGEUP);
    key(&mut app, SDLK_DOWN);
    key(&mut app, SDLK_DOWN);
    key(&mut app, SDLK_RETURN);
    assert_eq!(app.save_load_display_page(), 12);
    assert!(shown_slots(&app).starts_with(&[(67, false)]));

    // Escape leaves the page as it was.
    click(&mut app, DISPLAY);
    key(&mut app, SDLK_DOWN);
    key(&mut app, SDLK_ESCAPE);
    assert_eq!(app.save_load_display_page(), 12);
    assert!(app.system_active);
}
#[test]
fn quick_and_auto_show_six_and_leave_older_files_alone() {
    let fixture = fixture("v57_quick");
    let mut app = app(&fixture, Some(&fixture.pack), false);
    save(&mut app, &[1]);
    // Six quick and auto saves, plus two beyond them left by earlier play.
    for (prefix, family) in [("qslot", SlotFamily::Quick), ("aslot", SlotFamily::Auto)] {
        let InteractiveApp {
            save_store,
            runtime,
            ..
        } = &mut app;
        for slot in [2, 6, 7, 8] {
            save_store
                .save_runtime_slot_family(family, runtime, slot, None, None)
                .unwrap();
        }
        assert!(slot_file(&fixture, prefix, 8).is_file());
    }
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Load, 0);
    for (category, prefix) in [(1, "qslot"), (2, "aslot")] {
        click(&mut app, CATEGORY + category);
        assert_eq!(
            shown_slots(&app),
            (1..=6).map(|s| (s, s == 2 || s == 6)).collect::<Vec<_>>()
        );
        click(&mut app, BULK);
        assert_eq!(app.system_page, SystemPage::ConfirmDeleteAll);
        click(&mut app, YES);
        assert_eq!(app.system_page, SystemPage::Load);
        assert!(!slot_file(&fixture, prefix, 2).exists());
        assert!(!slot_file(&fixture, prefix, 6).exists());
        assert!(slot_file(&fixture, prefix, 7).is_file());
        assert!(slot_file(&fixture, prefix, 8).is_file());
        // Nothing is left to delete.
        click(&mut app, BULK);
        assert_eq!(app.system_page, SystemPage::Load);
    }
    assert!(slot_file(&fixture, "slot", 1).is_file());
}

#[test]
fn controls_act_on_release_and_empty_cards_do_nothing() {
    let fixture = fixture("v57_pointer");
    let mut app = app(&fixture, None, false);
    app.open_system_page(SystemPage::Save, 0);
    let card = centre(&mut app, CARD + 1);
    let title = centre(&mut app, TITLE);

    move_to(&mut app, card);
    button(&mut app, true, SDL_BUTTON_LEFT, card);
    assert_eq!(app.system_page, SystemPage::Save, "not before release");
    move_to(&mut app, title);
    button(&mut app, false, SDL_BUTTON_LEFT, title);
    assert_eq!(app.system_page, SystemPage::Save, "dragged off");

    click_at(&mut app, card);
    assert_eq!(app.system_page, SystemPage::ConfirmSave);
    assert_eq!(app.pending_slot, Some(2));
    button(&mut app, true, SDL_BUTTON_RIGHT, card);
    assert_eq!(app.system_page, SystemPage::Save);
    assert!(!slot_file(&fixture, "slot", 2).exists());
    click_at(&mut app, card);
    key(&mut app, SDLK_RETURN);
    assert!(slot_file(&fixture, "slot", 2).is_file());

    // Delete key and delete button on empty slots do nothing.
    click(&mut app, DELETE_X);
    assert_eq!(app.system_page, SystemPage::Save);
    app.system_selected_index = 0;
    key(&mut app, SDLK_DELETE);
    assert_eq!(app.system_page, SystemPage::Save);
    // Tab has no category to switch on the save screen.
    key(&mut app, SDLK_TAB);
    assert_eq!(app.save_load_tab, SaveLoadTab::Normal);

    // A held arrow repeats, and its release is not one more click.
    for _ in 0..5 {
        click(&mut app, ADD);
    }
    let first_tab = |app: &mut InteractiveApp| {
        frame(app);
        app.last_system_hits
            .iter()
            .find(|hit| hit.index == TAB)
            .unwrap()
            .label
            .clone()
    };
    assert_eq!(first_tab(&mut app), "Page 0004");
    let prev = centre(&mut app, PREV);
    move_to(&mut app, prev);
    button(&mut app, true, SDL_BUTTON_LEFT, prev);
    for _ in 0..61 {
        app.logic_tick();
    }
    button(&mut app, false, SDL_BUTTON_LEFT, prev);
    assert_eq!(app.save_load_display_page(), 4);

    // Escape and the right button leave the screen.
    button(&mut app, true, SDL_BUTTON_RIGHT, prev);
    assert!(!app.system_active);

    app.open_system_page(SystemPage::Load, 0);
    click(&mut app, CARD);
    assert_eq!(app.system_page, SystemPage::Load, "an empty card loads nothing");
    click(&mut app, CANCEL);
    assert!(!app.system_active);
}

#[test]
fn cards_show_the_four_digit_date_and_time_and_no_caption() {
    let fixture = fixture("v57_card");
    let mut app = app(&fixture, Some(&fixture.pack), false);
    save(&mut app, &[1, 2]);
    app.open_system_page(SystemPage::Load, 0);
    let image = frame(&mut app);
    let date = app.current_save_load_page_entries()[1]
        .metadata
        .as_ref()
        .unwrap()
        .date
        .clone();
    // Stored as `yy/mm/dd`, a line break and `hh:mm`.
    let d: Vec<usize> = date
        .chars()
        .filter_map(|c| c.to_digit(10))
        .map(|d| d as usize)
        .collect();
    assert_eq!(d.len(), 10, "{date:?}");
    let n = digit_color;
    let expected = [
        n(2), n(0), n(d[0]), n(d[1]), SLASH_COLOR, n(d[2]), n(d[3]), SLASH_COLOR, n(d[4]), n(d[5]),
        n(d[6]), n(d[7]), COLON_COLOR, n(d[8]), n(d[9]),
    ];
    let (x, y) = CARD_ORIGINS[1];
    for (color, (dx, dy)) in expected.into_iter().zip(TIMESTAMP_POSITIONS) {
        assert_eq!(pixel(&image, x + dx, y + dy), color, "glyph at {dx},{dy}");
    }
    assert_eq!(pixel(&image, x + 16, y + 184), slot_color(2));
    // Outside the picture, the numbers and the delete button the card is bare.
    for dy in 182..248 {
        for dx in 0..320 {
            let field = (16..46).contains(&dx) || (130..300).contains(&dx) && (190..232).contains(&dy);
            if !field {
                assert_eq!(pixel(&image, x + dx, y + dy), CARD_COLOR, "{dx},{dy}");
            }
        }
    }

    // The caption is in the confirmation's message pill.
    app.system_selected_index = 1;
    key(&mut app, SDLK_RETURN);
    let image = frame(&mut app);
    let pill = [180, 170, 160, 255];
    let load_frame = [160, 170, 180, 255];
    let inked = (0..495).any(|dx| {
        (0..58).any(|dy| {
            let color = pixel(&image, 377 + 28 + dx, 115 + 270 + dy);
            color != load_frame && color != pill
        })
    });
    assert!(inked, "caption drawn");

    // List rows keep a caption with line breaks on one line.
    for row in app.system_menu_options() {
        assert!(!row.contains('\n'), "{row:?}");
    }
}

#[test]
fn loading_from_the_title_screen_and_quick_save_still_work() {
    let fixture = fixture("v57_title");
    {
        let mut first = app(&fixture, None, false);
        save(&mut first, &[8]);
        first.runtime.vm.vars.set(105, 7).unwrap();
        assert!(first.quick_save(), "{:?}", first.logs.iter().rev().take(4).collect::<Vec<_>>());
        assert!(slot_file(&fixture, "qslot", 1).is_file());
        first.runtime.vm.vars.set(105, 999).unwrap();
        assert!(first.quick_load());
        assert_eq!(first.runtime.vm.vars.get(105).unwrap(), 7);
    }
    let mut app = app(&fixture, Some(&fixture.pack), true);
    assert!(app.title_menu_active);
    app.open_system_page(SystemPage::Load, 0);
    assert_eq!(app.save_load_display_page(), 2);
    // Load-to-save is off when the screen came from the title.
    click(&mut app, SWITCH);
    assert_eq!(app.system_page, SystemPage::Load);
    click(&mut app, CARD + 1);
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    click(&mut app, ACCEPT);
    assert!(!app.system_active && !app.title_menu_active);
    assert_eq!(app.runtime.vm.vars.get(105).unwrap(), 42);
}

#[test]
fn a_bad_field_is_refused_on_its_own() {
    let fixture = fixture("v57_bad_fields");
    let mut pack = fixture.pack.clone();
    let save_load = &mut pack["save_load"];
    save_load["layout"]["card_origins"] = json!([[0, 0]]);
    save_load["layout"]["delete_x_rect"] = json!("nowhere");
    // A picture of the wrong size, a name that is not there, an unknown state.
    let wrong = save_load["assets"]["card"]["colon"]["save"].clone();
    save_load["assets"]["card"]["load"]["states"]["normal"] = wrong;
    save_load["assets"]["title_button"]["save"]["states"]["normal"] = json!("missing.alp");
    save_load["assets"]["cancel_button"]["save"]["states"]["sideways"] = json!("pic_000.alp");

    let mut app = app(&fixture, Some(&pack), false);
    app.open_system_page(SystemPage::Save, 0);
    let save_areas = areas(&mut app);
    for (i, (x, y)) in CARD_ORIGINS.into_iter().enumerate() {
        assert_eq!(bounds(&save_areas[&(CARD + i as i32)]), Rect::new(x, y, 320, 248));
    }
    assert_eq!(bounds(&save_areas[&DELETE_X]), Rect::new(173, 360, 30, 25));
    // The rest of the pack still applies.
    assert_eq!(bounds(&save_areas[&CANCEL]), Rect::new(1090, 650, 184, 64));
    assert_no_overlap(&app);
    let text = format!(
        "{:?} {:?}",
        warnings(&app),
        UiPack::from_value(&pack).unwrap().warnings
    );
    for expected in ["card_origins", "delete_x_rect", "card.load", "missing.alp", "sideways"] {
        assert!(text.contains(expected), "no diagnostic for {expected}: {text}");
    }
}

#[test]
fn a_layout_for_the_newer_generation_is_refused() {
    let fixture = fixture("v57_newer_layout");
    let pack = json!({"schema_version": 1, "save_load": {"layout": {
        "version": "v5.8", "slot_count": 8, "rows": 2, "columns": 4,
        "card_origins": [[0,0],[1,1],[2,2],[3,3],[4,4],[5,5],[6,6],[7,7]]
    }}});
    let mut app = app(&fixture, Some(&pack), false);
    app.open_system_page(SystemPage::Save, 0);
    let areas = areas(&mut app);
    assert_eq!(bounds(&areas[&CARD]), Rect::new(157, 148, 320, 248));
    assert!(!areas.contains_key(&6));
    assert!(
        warnings(&app)
            .iter()
            .any(|w| w.starts_with("save_load.layout_generation_mismatch"))
    );
}

#[test]
fn overlay_labels_stay_on_their_own_controls() {
    let fixture = fixture("v57_overlay");
    let mut labelled = fixture.pack.clone();
    let roles = [
        "tab_normal", "tab_quick", "tab_auto", "tab_suffix", "tab_selected", "page_display",
        "switch_to_save", "switch_to_load", "title_button", "cancel_button", "bulk_delete",
        "bulk_delete_quick", "bulk_delete_auto",
    ];
    let words: Map<String, Value> = roles
        .iter()
        .map(|role| (role.to_string(), json!("Word")))
        .collect();
    labelled["ui_label_overlay"] = json!({"mode": "on", "save_load": words});
    let mut off = labelled.clone();
    off["ui_label_overlay"]["mode"] = json!("off");

    let shoot = |pack: &Value, tab: Option<i32>| {
        let mut app = app(&fixture, Some(pack), false);
        app.open_system_page(SystemPage::Load, 0);
        if let Some(category) = tab {
            click(&mut app, CATEGORY + category);
        }
        move_to(&mut app, (640.0, 30.0));
        let image = frame(&mut app);
        let areas = areas(&mut app);
        (image, areas)
    };
    for tab in [None, Some(1)] {
        let (plain, _) = shoot(&fixture.pack, tab);
        let (switched_off, _) = shoot(&off, tab);
        assert!(plain.rgba == switched_off.rgba, "off changes nothing");
        let (with_words, areas) = shoot(&labelled, tab);
        let mut changed = BTreeSet::new();
        for y in 0..720 {
            for x in 0..1280 {
                if pixel(&plain, x, y) == pixel(&with_words, x, y) {
                    continue;
                }
                let owner = areas.iter().find(|(_, parts)| {
                    parts.iter().any(|r| {
                        x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
                    })
                });
                let (id, _) = owner.unwrap_or_else(|| panic!("paint at {x},{y} off any control"));
                changed.insert(*id);
            }
        }
        let mut expected = vec![CATEGORY, CATEGORY + 1, CATEGORY + 2, SWITCH, TITLE, CANCEL];
        expected.push(if tab.is_none() { DISPLAY } else { BULK });
        assert_eq!(changed, expected.into_iter().collect());
    }
}

// ---------------------------------------------------------------------------
// States and errors

fn listing(fixture: &Fixture) -> BTreeMap<String, Vec<u8>> {
    let Ok(entries) = fs::read_dir(&fixture.save_dir) else {
        return BTreeMap::new();
    };
    entries
        .map(Result::unwrap)
        // Failures are logged; that is not a save.
        .filter(|entry| entry.file_name() != "kaguya-native.log")
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                fs::read(entry.path()).unwrap_or_default(),
            )
        })
        .collect()
}

#[test]
fn damaged_slot_files_read_as_empty_and_leave_the_game_alone() {
    let fixture = fixture("v57_damaged");
    let mut app = app(&fixture, Some(&fixture.pack), false);
    save(&mut app, &[1, 2, 3, 4]);
    let good = fs::read(slot_file(&fixture, "slot", 1)).unwrap();
    // Cut short, not JSON at all, and empty.
    fs::write(slot_file(&fixture, "slot", 1), &good[..good.len() / 2]).unwrap();
    fs::write(slot_file(&fixture, "slot", 2), b"\x00\xffnot a save").unwrap();
    fs::write(slot_file(&fixture, "slot", 3), b"").unwrap();
    // Readable, but with a state that cannot be restored.
    let mut broken: Value =
        serde_json::from_slice(&fs::read(slot_file(&fixture, "slot", 4)).unwrap()).unwrap();
    broken["state"].as_object_mut().unwrap().remove("pc");
    fs::write(slot_file(&fixture, "slot", 4), broken.to_string()).unwrap();
    app.invalidate_slot_entries_cache();
    app.runtime.vm.vars.set(105, 999).unwrap();
    let closed = app.runtime.snapshot();
    let files = listing(&fixture);

    app.open_system_page(SystemPage::Load, 0);
    // With the screen open one display flag is cleared, until it closes.
    let before = app.runtime.snapshot();
    assert_eq!(app.system_page, SystemPage::Load);
    let image = frame(&mut app);
    for (i, (x, y)) in CARD_ORIGINS.into_iter().enumerate().take(3) {
        // The empty-card picture, and no date under it.
        assert_eq!(pixel(&image, x + 20, y + 20), [70, 80, 90, 255], "card {i}");
        assert_eq!(pixel(&image, x + 134, y + 190), CARD_COLOR, "card {i}");
    }
    // Clicking or entering an empty card asks nothing.
    for i in 0..3 {
        click(&mut app, CARD + i);
        assert_eq!(app.system_page, SystemPage::Load);
        app.system_selected_index = i as usize;
        key(&mut app, SDLK_RETURN);
        assert_eq!(app.system_page, SystemPage::Load);
    }
    assert_eq!(app.runtime.snapshot(), before);

    // The fourth looks filled until loading it fails.
    click(&mut app, CARD + 3);
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    click(&mut app, ACCEPT);
    assert_eq!(app.system_page, SystemPage::SaveLoadError);
    assert!(app.system_active);
    assert_eq!(app.runtime.snapshot(), before);

    // Asking for a damaged slot directly fails the same way.
    key(&mut app, SDLK_ESCAPE);
    assert_eq!(app.system_page, SystemPage::Load);
    key(&mut app, SDLK_ESCAPE);
    assert!(!app.system_active);
    assert_eq!(app.runtime.snapshot(), closed);
    for slot in 1..=4 {
        assert!(!app.load_slot(slot), "slot {slot}");
        assert_eq!(app.runtime.snapshot(), closed, "slot {slot}");
    }
    assert_eq!(listing(&fixture), files);
}

/// Two lines of text with a music instruction between them.
fn music_script() -> Vec<u8> {
    let text = |command: i32, bgm: i32| {
        let mut payload = Vec::new();
        for word in [command, 0, bgm, -1, -1, -1, -1, -1, -1, 1] {
            payload.extend_from_slice(&i32le(word));
        }
        instruction(0x07, &payload)
    };
    build_script(
        &[
            text(0, -1),
            instruction(0x0A, &i32le(1)),
            text(1, -1),
            instruction(0x04, b""),
        ],
        3,
        None,
        &[vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    )
}

fn tone() -> Vec<u8> {
    let samples: Vec<u8> = (0..8000i16).flat_map(|i| ((i % 64) * 100).to_le_bytes()).collect();
    let mut wav = b"RIFF".to_vec();
    wav.extend_from_slice(&u32le(36 + samples.len() as u32));
    wav.extend_from_slice(b"WAVEfmt ");
    wav.extend_from_slice(&u32le(16));
    wav.extend_from_slice(&u16le(1));
    wav.extend_from_slice(&u16le(1));
    wav.extend_from_slice(&u32le(8000));
    wav.extend_from_slice(&u32le(16000));
    wav.extend_from_slice(&u16le(2));
    wav.extend_from_slice(&u16le(16));
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&u32le(samples.len() as u32));
    wav.extend_from_slice(&samples);
    wav
}

/// The game at its second line with the music playing.
fn music_app(fixture: &Fixture) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        &fixture.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("A".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let mut app = InteractiveApp::new(
        runtime,
        Sdl::new(SyntheticSDL3::new((1280, 720))),
        PlayOptions {
            audio: true,
            audio_sample_rate: 8000,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(fixture.save_dir.to_string_lossy().into_owned()),
            config_enabled: false,
            show_title_menu: false,
            ..PlayOptions::default()
        },
    )
    .unwrap()
    .with_audio_backend(Box::new(FakeAudioBackend::new(true, false)));
    app.setup_display();
    app.logic_tick();
    assert!(app.waiting_text, "{:?}", app.error);
    app
}

fn advance_to_the_music(app: &mut InteractiveApp) {
    assert!(!music_plays(app), "silent on the first line");
    for _ in 0..600 {
        if music_plays(app) {
            break;
        }
        key(app, SDLK_RETURN);
        app.logic_tick();
    }
    assert!(music_plays(app), "{:?}", app.error);
    assert!(app.waiting_text);
}

fn music_plays(app: &InteractiveApp) -> bool {
    app.audio_player
        .as_ref()
        .is_some_and(|player| player.is_playing(&ChannelKey::Bgm))
}

fn music_starts(app: &InteractiveApp) -> usize {
    app.runtime
        .events()
        .iter()
        .filter(|e| e.kind == "audio" && e.data.get("command") == Some(&json!("bgm")))
        .count()
}

#[test]
fn opening_and_closing_changes_no_mode_music_or_file() {
    let fixture = fixture_with("v57_untouched", music_script(), &[("song", tone())]);
    let mut app = music_app(&fixture);
    advance_to_the_music(&mut app);
    for on in [false, true] {
        if app.auto_mode != on {
            key(&mut app, SDLK_A);
        }
        if app.skip_mode != on {
            key(&mut app, SDLK_S);
        }
        assert_eq!((app.auto_mode, app.skip_mode), (on, on));
        for page in [SystemPage::Save, SystemPage::Load] {
            let files = listing(&fixture);
            let music = app.runtime.vm.audio_state.bgm.clone();
            let starts = music_starts(&app);
            app.open_system_page(page, 0);
            frame(&mut app);
            for _ in 0..40 {
                app.logic_tick();
            }
            if page == SystemPage::Load {
                click(&mut app, CATEGORY + 1);
                click(&mut app, CATEGORY + 2);
            }
            click(&mut app, CANCEL);
            assert!(!app.system_active);
            assert_eq!((app.auto_mode, app.skip_mode), (on, on), "{page:?}");
            assert_eq!(app.runtime.vm.audio_state.bgm, music, "{page:?}");
            assert_eq!(music_starts(&app), starts, "no stop or restart");
            assert!(music_plays(&app));
            assert_eq!(listing(&fixture), files, "{page:?}");
        }
    }
}

#[test]
fn a_confirmed_load_stops_the_old_audio() {
    let fixture = fixture_with("v57_load_audio", music_script(), &[("song", tone())]);
    let mut app = music_app(&fixture);
    save(&mut app, &[1]); // before the music
    advance_to_the_music(&mut app);

    // Cancelling leaves it playing.
    app.open_system_page(SystemPage::Load, 0);
    click(&mut app, CARD);
    click(&mut app, REJECT);
    assert!(music_plays(&app));
    click(&mut app, CARD);
    assert!(music_plays(&app), "still playing under the question");
    click(&mut app, ACCEPT);
    assert!(!app.system_active);
    assert!(!music_plays(&app));
    assert!(app.runtime.vm.audio_state.bgm.is_none());
}

// ---------------------------------------------------------------------------
// Confirmation contents

/// The fixture's game, detected as the older generation.
fn runtime(fixture: &Fixture) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        &fixture.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("A".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn confirm_view(
    dialog: SaveLoadDialogKind,
    tab: SaveLoadTab,
    slot: u32,
    caption: &str,
) -> SaveLoadView {
    let load = dialog == SaveLoadDialogKind::LoadConfirm;
    let date = "31/12/28\r\n   23:59".to_string();
    let mut shown = SaveLoadSlotView::empty(slot);
    shown.exists = true;
    shown.date = date.clone();
    shown.comment = caption.to_string();
    SaveLoadView {
        mode: if load { SaveLoadMode::Load } else { SaveLoadMode::Save },
        tab,
        dialog: Some(dialog),
        dialog_slot: Some(shown),
        pending_slot: slot,
        pending_save: (!load).then(|| SaveLoadPendingSave {
            date,
            caption: caption.to_string(),
            title: String::new(),
            comment: caption.to_string(),
            preview: None,
        }),
        older: Some(OlderPageView {
            pages: vec![(slot - 1) / 6 + 1],
            page: (slot - 1) / 6 + 1,
            window: 0,
            occupied: Vec::new(),
            max_page: 1000,
        }),
        slots: (1..=6).map(SaveLoadSlotView::empty).collect(),
        ..SaveLoadView::default()
    }
}

fn confirm_frame(dialog: &SaveLoadDialogKind) -> Rect {
    if *dialog == SaveLoadDialogKind::LoadConfirm {
        Rect::new(377, 115, 556, 414)
    } else {
        Rect::new(377, 113, 556, 416)
    }
}

fn inside(r: Rect, x: i32, y: i32) -> bool {
    x >= r.x && x < r.x + r.width && y >= r.y && y < r.y + r.height
}

fn render(screen: &mut SaveLoadScreen, game: &Game, view: &SaveLoadView) -> FrameBuffer {
    let mut image = FrameBuffer::new(1280, 720).unwrap();
    screen.render(game, &mut image, None, view);
    image
}

fn differences(a: &FrameBuffer, b: &FrameBuffer) -> Vec<(i32, i32)> {
    let mut out = Vec::new();
    for y in 0..720 {
        for x in 0..1280 {
            if pixel(a, x, y) != pixel(b, x, y) {
                out.push((x, y));
            }
        }
    }
    out
}

const CONFIRMS: [SaveLoadDialogKind; 3] = [
    SaveLoadDialogKind::SaveConfirm,
    SaveLoadDialogKind::OverwriteConfirm,
    SaveLoadDialogKind::LoadConfirm,
];

#[test]
fn confirmation_glyphs_and_caption_stay_inside_the_frame() {
    let fixture = fixture("v57_confirm_glyphs");
    let runtime = runtime(&fixture);
    let game = runtime.game();
    let pack = UiPack::from_value(&fixture.pack).unwrap();
    let long = "An invented caption that goes on and on, well past the width of the field, \
                and then over a second and a third line of it\nand one more";
    for pack in [Some(&pack), None] {
        let mut screen = SaveLoadScreen::build(game, pack);
        for dialog in CONFIRMS {
            let area = confirm_frame(&dialog);
            // Slot 6000 is the last cell of page 1000.
            for slot in [1, 6000] {
                let view = confirm_view(dialog.clone(), SaveLoadTab::Normal, slot, long);
                let image = render(&mut screen, game, &view);
                let blank = confirm_view(dialog.clone(), SaveLoadTab::Normal, slot, "");
                let drawn = differences(&image, &render(&mut screen, game, &blank));
                assert!(!drawn.is_empty(), "{dialog:?}: no caption");
                for (x, y) in drawn {
                    assert!(inside(area, x, y), "{dialog:?}: caption at {x},{y}");
                }
                if pack.is_none() {
                    continue;
                }
                // Every glyph is there in full, and only inside the frame.
                // PAGE, six date and four time digits share a palette; the
                // card number has its own.
                let digit = |d: usize| [(d * 9) as u8, 100, 100, 255];
                let mut wanted: BTreeMap<Color, i32> = BTreeMap::new();
                let page = format!("{:04}", (slot - 1) / 6 + 1);
                for (text, size) in [(page.as_str(), 27 * 35), ("311228", 17 * 23), ("2359", 22 * 29)]
                {
                    for c in text.chars() {
                        *wanted
                            .entry(digit(c.to_digit(10).unwrap() as usize))
                            .or_default() += size;
                    }
                }
                wanted.insert(slot_color((slot as usize - 1) % 6 + 1), 33 * 35);
                let palette: Vec<Color> = (0..10)
                    .map(digit)
                    .chain((1..=6).map(slot_color))
                    .collect();
                let mut found: BTreeMap<Color, i32> = BTreeMap::new();
                for y in 0..720 {
                    for x in 0..1280 {
                        let color = pixel(&image, x, y);
                        if palette.contains(&color) {
                            assert!(inside(area, x, y), "{dialog:?}: glyph at {x},{y}");
                            *found.entry(color).or_default() += 1;
                        }
                    }
                }
                assert_eq!(found, wanted, "{dialog:?} slot {slot}");
            }
        }
        // Without art, the fallback's own lettering stays inside too.
        if pack.is_none() {
            for dialog in CONFIRMS {
                let area = confirm_frame(&dialog);
                let first = confirm_view(dialog.clone(), SaveLoadTab::Normal, 1, long);
                let mut last = confirm_view(dialog.clone(), SaveLoadTab::Normal, 6000, long);
                // Only the dialog differs, not the page tabs behind it.
                last.older = first.older.clone();
                let changed = differences(
                    &render(&mut screen, game, &first),
                    &render(&mut screen, game, &last),
                );
                assert!(!changed.is_empty());
                assert!(changed.iter().all(|(x, y)| inside(area, *x, *y)));
            }
        }
    }
}

#[test]
fn overlay_labels_in_dialogs_stay_inside_their_own_controls() {
    let fixture = fixture("v57_dialog_overlay");
    let runtime = runtime(&fixture);
    let game = runtime.game();
    let roles = [
        "confirm_heading_save", "confirm_heading_overwrite", "confirm_heading_load",
        "confirm_save", "confirm_save_cancel", "confirm_load", "confirm_load_cancel",
        "confirm_quick_badge", "confirm_auto_badge", "delete_prompt_page_slot",
        "delete_prompt_page_all", "delete_prompt_quick_all", "delete_prompt_auto_all",
        "prompt_title", "yes", "no",
    ];
    let words: Map<String, Value> = roles
        .iter()
        .map(|role| (role.to_string(), json!("A rather long invented label for this control")))
        .collect();
    let mut labelled = fixture.pack.clone();
    labelled["ui_label_overlay"] = json!({"mode": "on", "save_load": words});
    let labelled = UiPack::from_value(&labelled).unwrap();
    let plain_pack = UiPack::from_value(&fixture.pack).unwrap();
    let mut diagnostics = Vec::new();
    let overlay = kaguya_native::title::resolve_combined_ui_overlay_with_selection(
        None,
        Some(&labelled),
        None,
        &UiLabelRuntimeSources::default(),
        &mut diagnostics,
    );
    let mut plain = SaveLoadScreen::build(game, Some(&plain_pack));
    let mut words = SaveLoadScreen::build_with_overlay(game, Some(&labelled), overlay);

    // The heading band at the top of a confirmation frame.
    let heading = |f: Rect| Rect::new(f.x + 28, f.y + 4, f.width - 56, 50);
    let accept = Rect::new(431, 457, 208, 53);
    let reject = Rect::new(665, 457, 208, 53);
    // The focused yes is drawn with its larger hover picture.
    let yes = Rect::new(481, 350, 141, 48);
    let no = Rect::new(680, 360, 94, 30);
    let mut cases: Vec<(SaveLoadDialogKind, SaveLoadTab, Vec<Rect>)> = Vec::new();
    for dialog in CONFIRMS {
        let area = confirm_frame(&dialog);
        cases.push((dialog, SaveLoadTab::Normal, vec![heading(area), accept, reject]));
    }
    for (tab, badge) in [
        (SaveLoadTab::Quick, Rect::new(499, 195, 99, 28)),
        (SaveLoadTab::Auto, Rect::new(507, 195, 83, 27)),
    ] {
        let area = confirm_frame(&SaveLoadDialogKind::LoadConfirm);
        cases.push((
            SaveLoadDialogKind::LoadConfirm,
            tab,
            vec![heading(area), accept, reject, badge],
        ));
    }
    for (dialog, strip) in [
        (SaveLoadDialogKind::DeleteSlot { slot: 1 }, Rect::new(361, 284, 570, 61)),
        (SaveLoadDialogKind::DeletePage, Rect::new(361, 284, 613, 61)),
        (SaveLoadDialogKind::DeleteQuickAll, Rect::new(413, 282, 487, 61)),
        (SaveLoadDialogKind::DeleteAutoAll, Rect::new(359, 284, 574, 61)),
        (SaveLoadDialogKind::TitleConfirm, Rect::new(496, 328, 315, 27)),
    ] {
        cases.push((dialog, SaveLoadTab::Normal, vec![strip, yes, no]));
    }
    for (dialog, tab, controls) in cases {
        let view = confirm_view(dialog.clone(), tab, 1, "");
        // Labels behind the dim layer belong to the screen under the dialog;
        // compare the dialog alone by labelling the same screen under both.
        let mut under = view.clone();
        under.dialog = None;
        let before = render(&mut plain, game, &view);
        let after = render(&mut words, game, &view);
        let beneath = differences(
            &render(&mut plain, game, &under),
            &render(&mut words, game, &under),
        );
        let changed: Vec<(i32, i32)> = differences(&before, &after)
            .into_iter()
            .filter(|at| !beneath.contains(at) || controls.iter().any(|r| inside(*r, at.0, at.1)))
            .collect();
        for (x, y) in &changed {
            assert!(
                controls.iter().any(|r| inside(*r, *x, *y)),
                "{dialog:?} {tab:?}: paint at {x},{y}"
            );
        }
        for control in &controls {
            assert!(
                changed.iter().any(|(x, y)| inside(*control, *x, *y)),
                "{dialog:?} {tab:?}: no label in {control:?}"
            );
        }
    }
}

fn tab_labels(app: &mut InteractiveApp) -> Vec<String> {
    frame(app);
    let mut out: BTreeMap<i32, String> = BTreeMap::new();
    for hit in &app.last_system_hits {
        if (TAB..=TAB + 2).contains(&hit.index) {
            out.entry(hit.index).or_insert_with(|| hit.label.clone());
        }
    }
    out.into_values().collect()
}

#[test]
fn page_list_and_mode_positions_survive_restart() {
    let fixture = fixture("v57_persist_restart");
    let mut app = app_with_config(&fixture, Some(&fixture.pack), false, true);
    save(&mut app, &[7, 19]); // pages 2 and 4
    app.open_system_page(SystemPage::Save, 0);
    assert_eq!(app.save_load_display_page(), 2);
    click(&mut app, ADD); // highest 4 -> 5 (empty, kept in list)
    assert_eq!(app.save_load_display_page(), 5);
    click(&mut app, ADD); // 6
    assert_eq!(app.save_load_display_page(), 6);
    assert_eq!(app.save_load_page_count(), 4);
    assert_eq!(tab_labels(&mut app), ["Page 0004", "Page 0005", "Page 0006"]);
    click(&mut app, TAB); // select page 4; window stays on [4, 5, 6]
    assert_eq!(app.save_load_display_page(), 4);
    assert_eq!(tab_labels(&mut app), ["Page 0004", "Page 0005", "Page 0006"]);

    // Load normal remembers its own page and window.
    click(&mut app, SWITCH);
    assert_eq!(app.system_page, SystemPage::Load);
    assert_eq!(app.save_load_display_page(), 2);
    assert_eq!(tab_labels(&mut app), ["Page 0002", "Page 0004", "Page 0005"]);
    click(&mut app, NEXT);
    click(&mut app, NEXT); // page 5, window still starts at page 2
    assert_eq!(app.save_load_display_page(), 5);
    assert_eq!(tab_labels(&mut app), ["Page 0002", "Page 0004", "Page 0005"]);
    app.close();

    let config_path = fixture.save_dir.join(CONFIG_FILE_NAME);
    let saved: Value = serde_json::from_str(&fs::read_to_string(&config_path).unwrap()).unwrap();
    assert_eq!(saved["save_load_v57_pages"], json!([2, 4, 5, 6]));
    assert_eq!(saved["save_load_v57_save_page"], json!(4));
    assert_eq!(saved["save_load_v57_save_window"], json!(1));
    assert_eq!(saved["save_load_v57_load_page"], json!(5));
    assert_eq!(saved["save_load_v57_load_window"], json!(0));

    // A new process restores the list and each mode's remembered position,
    // including the empty added pages 5 and 6.
    let mut restarted = app_with_config(&fixture, Some(&fixture.pack), false, true);
    restarted.open_system_page(SystemPage::Save, 0);
    assert_eq!(restarted.save_load_display_page(), 4);
    assert_eq!(restarted.save_load_page_count(), 4);
    assert_eq!(
        tab_labels(&mut restarted),
        ["Page 0004", "Page 0005", "Page 0006"]
    );
    click(&mut restarted, SWITCH);
    assert_eq!(restarted.system_page, SystemPage::Load);
    assert_eq!(restarted.save_load_display_page(), 5);
    assert_eq!(
        tab_labels(&mut restarted),
        ["Page 0002", "Page 0004", "Page 0005"]
    );
    restarted.close();
}

#[test]
fn older_config_without_page_fields_and_no_config_behaviour() {
    // Saves on pages 3 and 6, with an older config that has none of the new
    // page-list fields: the screen rebuilds the list from the saves.
    let old_fixture = fixture("v57_old_config");
    let mut maker = app_with_config(&old_fixture, Some(&old_fixture.pack), false, false);
    save(&mut maker, &[13, 31]);
    maker.close();
    fs::create_dir_all(&old_fixture.save_dir).unwrap();
    fs::write(
        old_fixture.save_dir.join(CONFIG_FILE_NAME),
        serde_json::to_string_pretty(&json!({
            "format": CONFIG_FORMAT,
            "config_version": 1,
            "audio": false
        }))
        .unwrap(),
    )
    .unwrap();
    let mut app = app_with_config(&old_fixture, Some(&old_fixture.pack), false, true);
    assert!(!app.config.audio);
    assert!(app.config.save_load_v57_pages.is_empty());
    app.open_system_page(SystemPage::Save, 0);
    assert_eq!(app.save_load_display_page(), 3);
    assert_eq!(app.save_load_page_count(), 2);
    assert_eq!(tab_labels(&mut app), ["Page 0003", "Page 0006"]);
    click(&mut app, ADD);
    assert_eq!(app.save_load_display_page(), 7);
    click(&mut app, SWITCH);
    assert_eq!(app.save_load_display_page(), 3);
    app.close();
    let saved: Value = serde_json::from_str(
        &fs::read_to_string(old_fixture.save_dir.join(CONFIG_FILE_NAME)).unwrap(),
    )
    .unwrap();
    assert_eq!(saved["save_load_v57_pages"], json!([3, 6, 7]));

    // --no-config: page state works in memory but nothing is written and a
    // restart falls back to the saves alone.
    let no_config = fixture("v57_no_config");
    let mut app = app_with_config(&no_config, Some(&no_config.pack), false, false);
    save(&mut app, &[13]); // page 3
    app.open_system_page(SystemPage::Save, 0);
    click(&mut app, ADD); // page 4
    assert_eq!(app.save_load_display_page(), 4);
    assert_eq!(app.save_load_page_count(), 2);
    click(&mut app, SWITCH);
    assert_eq!(app.save_load_display_page(), 3);
    click(&mut app, NEXT);
    assert_eq!(app.save_load_display_page(), 4);
    click(&mut app, SWITCH); // back to Save remembers page 4
    assert_eq!(app.system_page, SystemPage::Save);
    assert_eq!(app.save_load_display_page(), 4);
    app.close();
    assert!(!no_config.save_dir.join(CONFIG_FILE_NAME).exists());

    let mut restarted = app_with_config(&no_config, Some(&no_config.pack), false, false);
    restarted.open_system_page(SystemPage::Save, 0);
    assert_eq!(restarted.save_load_display_page(), 3);
    assert_eq!(restarted.save_load_page_count(), 1);
    assert_eq!(tab_labels(&mut restarted), ["Page 0003"]);
    restarted.close();
}

#[test]
fn add_page_with_all_thousand_pages_shows_message_and_changes_nothing() {
    let fixture = fixture("v57_full_pages");
    fs::create_dir_all(&fixture.save_dir).unwrap();
    fs::write(
        fixture.save_dir.join(CONFIG_FILE_NAME),
        serde_json::to_string_pretty(&json!({
            "format": CONFIG_FORMAT,
            "config_version": 1,
            "save_load_v57_pages": (1..=1000).collect::<Vec<u32>>(),
        }))
        .unwrap(),
    )
    .unwrap();
    let mut app = app_with_config(&fixture, Some(&fixture.pack), false, true);
    app.open_system_page(SystemPage::Save, 0);
    assert_eq!(app.save_load_page_count(), 1000);
    assert_eq!(app.save_load_display_page(), 1);
    // The full add-page button is drawn with its normal picture, never off.
    let image = frame(&mut app);
    assert_eq!(pixel(&image, 1077, 108), ADD_COLOR);
    click(&mut app, ADD);
    assert_eq!(app.open_message(), Some((MessageId::NoMorePages, "No more pages can be added.")));
    assert_eq!(app.save_load_page_count(), 1000);
    assert_eq!(app.save_load_display_page(), 1);
    assert_eq!(app.system_page, SystemPage::Save);
    let ok = app.message_ok_rect().expect("message OK button");
    click_at(
        &mut app,
        (
            (ok.x + ok.width / 2) as f32,
            (ok.y + ok.height / 2) as f32,
        ),
    );
    assert!(app.open_message().is_none());
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Save);
    assert_eq!(app.save_load_display_page(), 1);
    // Still full and still clickable.
    click(&mut app, ADD);
    assert_eq!(app.open_message().map(|(id, _)| id), Some(MessageId::NoMorePages));
    app.close();
}

#[test]
fn damaged_slot_save_click_opens_overwrite_confirmation_and_overwrites() {
    let fixture = fixture("v57_damaged_overwrite");
    let mut app = app(&fixture, Some(&fixture.pack), false);
    save(&mut app, &[1]);
    let path = slot_file(&fixture, "slot", 1);
    fs::write(&path, b"not a save at all").unwrap();
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Save, 0);
    // It reads as empty on the card ...
    click(&mut app, CARD);
    // ... but the file exists, so saving asks to overwrite it.
    assert_eq!(app.system_page, SystemPage::ConfirmOverwrite);
    click(&mut app, ACCEPT);
    assert_eq!(app.system_page, SystemPage::Save);
    let repaired: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
    assert!(repaired.is_object());
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Load, 0);
    assert!(shown_slots(&app)[0].1);
    app.close();
}

#[test]
fn bulk_delete_labels_use_their_family_roles_and_legacy_delete_does_not_map() {
    let fixture = fixture("v57_bulk_roles");
    let render = |pack: &Value, category: i32| {
        let mut app = app(&fixture, Some(pack), false);
        app.open_system_page(SystemPage::Load, 0);
        click(&mut app, CATEGORY + category);
        move_to(&mut app, (640.0, 30.0));
        frame(&mut app).rgba
    };
    let overlay = |settings: Value| {
        let mut pack = fixture.pack.clone();
        pack["ui_label_overlay"] = settings;
        pack
    };
    let base = overlay(json!({
        "mode": "on",
        "built_in_defaults": false,
        "save_load": {
            "bulk_delete_quick": "Word",
            "bulk_delete_auto": "Word",
            "bulk_delete": "Word"
        }
    }));
    let quick_word = render(&base, 1);
    let auto_word = render(&base, 2);
    let with = |role: &str| {
        let mut labels = Map::new();
        for (key, value) in [
            ("bulk_delete_quick", "Word"),
            ("bulk_delete_auto", "Word"),
            ("bulk_delete", "Word"),
        ] {
            labels.insert(
                key.to_string(),
                json!(if key == role { "XXXXXX" } else { value }),
            );
        }
        overlay(json!({
            "mode": "on",
            "built_in_defaults": false,
            "save_load": Value::Object(labels)
        }))
    };
    // Quick tab uses bulk_delete_quick and neither auto nor the v5.8 role.
    assert_ne!(render(&with("bulk_delete_quick"), 1), quick_word);
    assert_eq!(render(&with("bulk_delete_auto"), 1), quick_word);
    assert_eq!(render(&with("bulk_delete"), 1), quick_word);
    // Auto tab uses bulk_delete_auto and neither quick nor bulk_delete.
    assert_ne!(render(&with("bulk_delete_auto"), 2), auto_word);
    assert_eq!(render(&with("bulk_delete_quick"), 2), auto_word);
    assert_eq!(render(&with("bulk_delete"), 2), auto_word);

    // The legacy display_labels.delete key maps only to bulk_delete, not to
    // the two v5.7 family roles.
    let legacy = |delete: &str| {
        let mut pack = fixture.pack.clone();
        pack["save_load"]["display_labels"]["delete"] = json!(delete);
        pack["ui_label_overlay"] = json!({"mode": "on", "built_in_defaults": false});
        pack
    };
    let drop_pack = legacy("Drop");
    let unset_pack = legacy("");
    assert_eq!(render(&drop_pack, 1), render(&unset_pack, 1));
    assert_eq!(render(&drop_pack, 2), render(&unset_pack, 2));
}

#[test]
fn add_page_numbering_wraps_after_thousand_to_first_free() {
    let view = |pages: Vec<u32>| OlderPageView {
        pages,
        page: 1,
        window: 0,
        occupied: Vec::new(),
        max_page: 1000,
    };
    assert_eq!(view(vec![1, 5]).next_add_page(), Some(6));
    assert_eq!(view(vec![2, 999, 1000]).next_add_page(), Some(1));
    assert_eq!(view(vec![1, 2, 1000]).next_add_page(), Some(3));
    assert_eq!(view((1..=999).collect()).next_add_page(), Some(1000));
    assert_eq!(view((1..=1000).collect()).next_add_page(), None);
}

#[test]
fn wrong_pictures_and_missing_arrow_twins_are_reported_and_left_out() {
    let mut fixture = fixture("v57_wrong_pictures");
    let confirm = &mut fixture.pack["save_load"]["assets"]["confirm"];
    // One strip's picture is not accepted for another.
    let exit_strip = confirm["message_strips"]["exit"].clone();
    confirm["message_strips"]["title"] = exit_strip.clone();
    // A plain (AP) picture is not the positioned dim layer.
    let fallback = fixture.pack["save_load"]["assets"]["dim_layer"]["fallback"].clone();
    fixture.pack["save_load"]["assets"]["dim_layer"]["primary"] = fallback;
    let page = &mut fixture.pack["save_load"]["assets"]["page"];
    let next_states = page["next"].clone();
    page["prev"] = json!({"states": {
        "normal": exit_strip.clone(), "hover": next_states["states"]["hover"].clone(),
        "click": next_states["states"]["click"].clone()
    }});
    let mut app = app(&fixture, Some(&fixture.pack), false);
    app.open_system_page(SystemPage::Save, 0);
    let found = warnings(&app);
    for key in [
        "confirm.message_strip.title",
        "dim.primary",
        "page.prev.normal",
    ] {
        assert!(
            found.iter().any(|w| w.contains(key) && w.contains("must be")),
            "{key}: {found:?}"
        );
    }
    assert!(
        !found.iter().any(|w| w.contains("message_strip.exit")),
        "{found:?}"
    );
}
