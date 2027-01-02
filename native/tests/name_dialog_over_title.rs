//! Name dialog over the title screen: layering, translucency, input blocking,
//! closing and confirming, with made-up data.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_F5, SDLK_F6, SDLK_F8, SDLK_F10, SDLK_RETURN,
    Sdl, SyntheticSDL3,
};
use kaguya_native::title::{TITLE_BUTTON_IDS, TITLE_BUTTON_ROLES, TitlePack};
use kaguya_native::ui::Rect;
use kaguya_native::ui_labels::UiLabelOverlayMode;
use serde_json::{Value, json};

const BG: [u8; 4] = [100, 150, 200, 255];
const PANEL: Rect = Rect {
    x: 340,
    y: 200,
    width: 600,
    height: 320,
};
const PANEL_COLOR: [u8; 4] = [210, 200, 180, 255];
const START: usize = 0;
const CONTINUE: usize = 1;

fn button_rect(role: usize) -> Rect {
    Rect::new(20, 60 + role as i32 * 90, 200, 60)
}

fn button_color(role: usize, state: usize) -> [u8; 4] {
    [40 + role as u8 * 30, 60 + state as u8 * 60, 90, 255]
}

fn ap2(rect: Rect, rows: &Rows) -> Vec<u8> {
    build_ap2(
        rect.x,
        rect.y,
        rect.width as u32,
        rect.height as u32,
        rows,
        32,
        b"",
    )
}

fn solid(rect: Rect, color: [u8; 4]) -> Vec<u8> {
    ap2(rect, &vec![vec![color; rect.width as usize]; rect.height as usize])
}

/// A full screen dialog picture: black with alpha 77 around an opaque panel.
fn veiled_base() -> Vec<u8> {
    let rows: Rows = (0..720)
        .map(|y| {
            (0..1280)
                .map(|x| {
                    if (PANEL.x..PANEL.x + PANEL.width).contains(&x)
                        && (PANEL.y..PANEL.y + PANEL.height).contains(&y)
                    {
                        PANEL_COLOR
                    } else {
                        [0, 0, 0, 77]
                    }
                })
                .collect()
        })
        .collect();
    ap2(Rect::new(0, 0, 1280, 720), &rows)
}

fn wav() -> Vec<u8> {
    let raw: Vec<u8> = (0..160_000)
        .flat_map(|i| (500 + (i / 8) as i16).to_le_bytes())
        .collect();
    concat(&[
        b"RIFF".to_vec(),
        u32le(36 + raw.len() as u32),
        b"WAVEfmt ".to_vec(),
        u32le(16),
        u16le(1),
        u16le(1),
        u32le(8_000),
        u32le(16_000),
        u16le(2),
        u16le(16),
        b"data".to_vec(),
        u32le(raw.len() as u32),
        raw,
    ])
}

#[derive(Clone, Copy, PartialEq)]
enum Art {
    /// The full screen dialog picture.
    Picture,
    /// No dialog pictures: the player's own dialog.
    Fallback,
}

struct Game {
    _tmp: TempDir,
    dir: PathBuf,
    saves: PathBuf,
}

fn game(version: (u8, u8), art: Art) -> Game {
    let tmp = TempDir::new("name_over_title");
    let dir = tmp.path.join("game");
    let saves = tmp.path.join("save");
    fs::create_dir_all(&saves).unwrap();
    let script = |value: i32| {
        let set = concat(&[vec![0, 0], u16le(6), i32le(0), i32le(value)]);
        build_script(
            &[instruction(0x01, &set), instruction(0x04, b"")],
            3,
            Some(vec![]),
            &[],
            b"",
        )
    };
    let mut assets = vec![
        AssetSpec::new("scr", "main.scr", &script(1)),
        AssetSpec::new("scr", "start.scr", &script(456)),
        AssetSpec::new("bgm", "syn_title.ogg", &wav()),
        AssetSpec::new("vrm", "bg.ap2", &solid(Rect::new(0, 0, 1280, 720), BG)),
    ];
    for role in 0..TITLE_BUTTON_ROLES.len() {
        for (state, name) in ["off", "target", "click"].iter().enumerate() {
            assets.push(AssetSpec::new(
                "vrm",
                &format!("b{role}_{name}.ap2"),
                &solid(button_rect(role), button_color(role, state)),
            ));
        }
    }
    if art == Art::Picture {
        assets.push(AssetSpec::new("vrm", "dlg.ap2", &veiled_base()));
    }
    let mut params = ParamsSpec::new(version);
    params.screen = (1280, 720);
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("start.scr".into()),
        FileSpec::Plain("syn_title.bgm".into()),
    ];
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    Game {
        _tmp: tmp,
        dir,
        saves,
    }
}

fn pack(art: Art, overlay: bool) -> TitlePack {
    let mut buttons = serde_json::Map::new();
    for (role, name) in TITLE_BUTTON_ROLES.iter().enumerate() {
        let r = button_rect(role);
        buttons.insert(
            (*name).into(),
            json!({
                "id": TITLE_BUTTON_IDS[role],
                "rect": [r.x, r.y, r.width, r.height],
                "states": {
                    "off": format!("b{role}_off.ap2"),
                    "target": format!("b{role}_target.ap2"),
                    "click": format!("b{role}_click.ap2")
                }
            }),
        );
    }
    let mut name_dialog = json!({});
    if art == Art::Picture {
        name_dialog = json!({"assets": {"base": "dlg.ap2"}});
    }
    let mut value: Value = json!({
        "schema_version": 1,
        "title": {
            "bgm_ref": "syn_title",
            "start_script": "start.scr",
            "assets": {"background": "bg.ap2", "buttons": buttons}
        },
        "name_dialog": name_dialog
    });
    if overlay {
        value["ui_label_overlay"] = json!({
            "mode": "on",
            "title": {"continue": "Synthetic"},
            "boxes": {"title": {"continue": [20, 10, 160, 40]}},
            "style": {"title_button": {"fill": "ffffff", "outline": [0, 0, 0]}}
        });
    }
    TitlePack::from_value(&value).unwrap()
}

fn app(game: &Game, art: Art, overlay: bool, skip: bool) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        &game.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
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
            audio: true,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(game.saves.to_string_lossy().into_owned()),
            config_enabled: false,
            show_title_menu: true,
            title_pack: Some(pack(art, overlay)),
            ui_label_overlay: overlay.then_some(UiLabelOverlayMode::On),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.player_profile.name_registration_skip = skip;
    for _ in 0..20 {
        app.logic_tick();
    }
    app.present_frame().unwrap();
    app
}

fn pixel(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 3] {
    let at = ((y * frame.width + x) * 4) as usize;
    [frame.rgba[at], frame.rgba[at + 1], frame.rgba[at + 2]]
}

fn centre(role: usize) -> (i32, i32) {
    let r = button_rect(role);
    (r.x + r.width / 2, r.y + r.height / 2)
}

fn pointer(app: &mut InteractiveApp, (x, y): (i32, i32)) {
    app.handle_event(&InputEvent::mouse_motion(x as f32, y as f32, 0.0, 0.0, None));
}

fn click(app: &mut InteractiveApp, (x, y): (i32, i32)) {
    for down in [true, false] {
        app.handle_event(&InputEvent::mouse_button(
            down,
            SDL_BUTTON_LEFT,
            x as f32,
            y as f32,
            None,
        ));
    }
}

fn click_start(app: &mut InteractiveApp) {
    pointer(app, centre(START));
    app.present_frame().unwrap();
    click(app, centre(START));
}

fn click_dialog(app: &mut InteractiveApp, id: i32) {
    app.present_frame().unwrap();
    let rect = app
        .last_name_dialog_hits
        .iter()
        .find(|hit| hit.index == id)
        .unwrap_or_else(|| panic!("no dialog control {id}: {:?}", app.last_name_dialog_hits))
        .rect;
    click(app, (rect.x + rect.width / 2, rect.y + rect.height / 2));
}

const CONFIRM: i32 = 7;
const CLOSE: i32 = 8;

fn track(app: &InteractiveApp) -> Option<String> {
    app.audio_player.as_ref().unwrap().bgm_stored_filename()
}

/// The sample level rises with the track's position.
fn level(app: &mut InteractiveApp, seconds: f64) -> i16 {
    let pcm = app.update_audio(Some((seconds * 44_100.0) as usize));
    i16::from_le_bytes([pcm[pcm.len() - 2], pcm[pcm.len() - 1]])
}

#[track_caller]
fn goes_on(app: &mut InteractiveApp, before: i16) -> i16 {
    assert_eq!(track(app).as_deref(), Some("syn_title.ogg"));
    let now = level(app, 0.05);
    assert!(now > before, "the title track restarted: {now} <= {before}");
    now
}

fn fill_names(app: &mut InteractiveApp) {
    let dialog = app.name_dialog.as_mut().expect("name dialog");
    for field in 0..2 {
        if dialog.focus_field(field) {
            dialog.insert_text("Ab");
        }
    }
}

fn dim(color: [u8; 4]) -> [i32; 3] {
    [0, 1, 2].map(|i| color[i] as i32 * (255 - 77) / 255)
}

#[track_caller]
fn assert_near(actual: [u8; 3], expected: [i32; 3]) {
    for i in 0..3 {
        assert!(
            (actual[i] as i32 - expected[i]).abs() <= 2,
            "{actual:?} is not near {expected:?}"
        );
    }
}

#[test]
fn dialog_appears_at_once_over_the_title_with_its_music() {
    for version in [(5, 8), (5, 7)] {
        let game = game(version, Art::Fallback);
        let mut app = app(&game, Art::Fallback, false, false);
        let heard = level(&mut app, 1.0);
        click_start(&mut app);
        assert!(app.name_dialog.is_some());
        assert_eq!(app.title_closing_transition_remaining, 0);
        // No update in between: nothing fades or wipes.
        let frame = app.present_frame().unwrap();
        assert!(!app.last_name_dialog_hits.is_empty());
        assert_eq!(pixel(&frame, 1200, 40), BG[..3], "{version:?}");
        assert_eq!(pixel(&frame, 30, button_rect(CONTINUE).y + 5), button_color(CONTINUE, 0)[..3]);
        // The start button as it was when clicked.
        assert_eq!(pixel(&frame, 30, button_rect(START).y + 5), button_color(START, 1)[..3]);
        goes_on(&mut app, heard);
    }
}

#[test]
fn title_shows_through_a_translucent_dialog_picture() {
    for version in [(5, 8), (5, 7)] {
        let game = game(version, Art::Picture);
        let mut app = app(&game, Art::Picture, false, false);
        click_start(&mut app);
        let frame = app.present_frame().unwrap();
        assert_near(pixel(&frame, 1200, 40), dim(BG));
        assert_near(
            pixel(&frame, 30, button_rect(CONTINUE).y + 5),
            dim(button_color(CONTINUE, 0)),
        );
        assert_eq!(pixel(&frame, PANEL.x + 10, PANEL.y + 10), PANEL_COLOR[..3]);
    }
}

#[test]
fn title_button_labels_stay_visible_under_the_dialog() {
    let game = game((5, 8), Art::Picture);
    let mut app = app(&game, Art::Picture, true, false);
    let before = app.present_frame().unwrap();
    let r = button_rect(CONTINUE);
    let plain = button_color(CONTINUE, 0);
    let labelled: Vec<(i32, i32)> = (r.y..r.y + r.height)
        .flat_map(|y| (r.x..r.x + r.width).map(move |x| (x, y)))
        .filter(|(x, y)| pixel(&before, *x, *y) != plain[..3])
        .collect();
    assert!(!labelled.is_empty(), "no label on the button");
    click_start(&mut app);
    let frame = app.present_frame().unwrap();
    for (x, y) in labelled {
        assert_near(
            pixel(&frame, x, y),
            dim({
                let p = pixel(&before, x, y);
                [p[0], p[1], p[2], 255]
            }),
        );
    }
}

#[test]
fn title_buttons_are_inactive_under_the_dialog() {
    let game = game((5, 8), Art::Picture);
    let mut app = app(&game, Art::Picture, false, false);
    click_start(&mut app);
    let before = app.present_frame().unwrap();
    pointer(&mut app, centre(CONTINUE));
    let after = app.present_frame().unwrap();
    assert_eq!(before.rgba, after.rgba, "a title button reacted to the pointer");
    click(&mut app, centre(CONTINUE));
    for key in [SDLK_F5, SDLK_F6, SDLK_F8, SDLK_F10] {
        app.handle_event(&InputEvent::keydown(key));
        app.logic_tick();
        app.handle_event(&InputEvent::keyup(key));
    }
    assert!(!app.system_active);
    assert!(app.name_dialog.is_some());
    assert!(app.title_menu_active);
    assert!(!app.runtime.events().iter().any(|e| e.kind == "gallery_page"));
}

#[test]
fn closing_returns_to_the_title_at_once() {
    for version in [(5, 8), (5, 7)] {
        let game = game(version, Art::Picture);
        let mut app = app(&game, Art::Picture, false, false);
        let title = app.present_frame().unwrap();
        let mut heard = level(&mut app, 1.0);
        click_start(&mut app);
        heard = goes_on(&mut app, heard);
        click_dialog(&mut app, CLOSE);
        assert!(app.name_dialog.is_none());
        assert_eq!(app.title_closing_transition_remaining, 0);
        assert_eq!(app.title_opening_transition_remaining, 0);
        // Every button in its normal look.
        let frame = app.present_frame().unwrap();
        assert_eq!(frame.rgba, title.rgba);
        goes_on(&mut app, heard);
        click(&mut app, centre(CONTINUE));
        assert!(app.system_active, "the title did not take input at once");
    }
}

/// Follow the closing wipe; returns once the title is gone.
fn follow_wipe(app: &mut InteractiveApp, mut heard: i16) {
    let mut covered = Vec::new();
    let mut last = app.present_frame().unwrap();
    while app.title_menu_active {
        assert!(covered.len() < 30, "the wipe does not end");
        assert!(app.name_dialog.is_none());
        assert_eq!(app.runtime.vm.vars.get(6).unwrap(), 0, "the script ran early");
        heard = goes_on(app, heard);
        // Bands are covered from their left edges.
        covered.push(
            (0..64)
                .take_while(|x| pixel(&last, 640 + x, 40) == [0, 0, 0])
                .count(),
        );
        // Neither the buttons nor the keys act during the wipe.
        click(app, centre(CONTINUE));
        app.handle_event(&InputEvent::keydown(SDLK_F10));
        app.handle_event(&InputEvent::keyup(SDLK_F10));
        assert!(!app.system_active);
        app.logic_tick();
        if app.title_menu_active {
            last = app.present_frame().unwrap();
        }
    }
    assert!((13..=15).contains(&covered.len()), "{covered:?}");
    assert_eq!(covered[0], 0);
    assert_eq!(*covered.last().unwrap(), 64);
    assert!(covered.windows(2).all(|w| w[0] <= w[1]), "{covered:?}");
    assert!(last.rgba.chunks_exact(4).all(|p| p[..3] == [0, 0, 0]));
    assert_eq!(track(app), None);
    for _ in 0..5 {
        app.logic_tick();
    }
    assert_eq!(app.runtime.vm.vars.get(6).unwrap(), 456);
}

#[test]
fn confirming_wipes_to_black_then_runs_the_start_script() {
    for version in [(5, 8), (5, 7)] {
        let game = game(version, Art::Picture);
        let mut app = app(&game, Art::Picture, false, false);
        let heard = level(&mut app, 1.0);
        click_start(&mut app);
        fill_names(&mut app);
        click_dialog(&mut app, CONFIRM);
        assert!(app.name_dialog.is_none());
        follow_wipe(&mut app, heard);
    }
}

#[test]
fn dialog_switched_off_wipes_at_once() {
    let game = game((5, 8), Art::Picture);
    let mut app = app(&game, Art::Picture, false, true);
    let heard = level(&mut app, 1.0);
    click_start(&mut app);
    assert!(app.name_dialog.is_none());
    assert!(app.title_menu_active);
    follow_wipe(&mut app, heard);
}

#[test]
fn quick_load_key_in_the_frame_of_the_start_click_beats_the_wipe() {
    let game = game((5, 8), Art::Picture);
    let mut app = app(&game, Art::Picture, false, true);
    pointer(&mut app, centre(START));
    click(&mut app, centre(START));
    app.handle_event(&InputEvent::keydown(SDLK_F8));
    assert!(app.system_active, "no quick load error box");
    for _ in 0..30 {
        app.logic_tick();
    }
    assert!(app.title_menu_active);
    assert_eq!(app.runtime.vm.vars.get(6).unwrap(), 0);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
}
