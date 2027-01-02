//! One wheel step acts once, in its own direction, on the screen it was made on.
//! Mouse wheel in the galleries and on the title screen.

#[path = "common/mod.rs"]
mod common;

use std::fs;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::gallery::GalleryKind;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{InputEvent, Sdl, SyntheticSDL3};
use serde_json::json;

fn app(tmp: &TempDir, title: bool) -> InteractiveApp {
    app_with(tmp, title, &[])
}

/// Both galleries have one character: 27 items, three pages. The first items
/// of the picture gallery show `pictures`, in order; each has two variations.
fn app_with(tmp: &TempDir, title: bool, pictures: &[(u32, u32)]) -> InteractiveApp {
    let dir = tmp.path.join("game");
    let saves = tmp.path.join("save");
    fs::create_dir_all(&saves).unwrap();
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.picture_gallery = vec![CgSpec {
        name: "who".into(),
        items: (1..=27)
            .map(|n| (format!("pic{n}"), (0, 0), 0))
            .collect(),
    }];
    params.scene_gallery = vec![SceneRegSpec {
        name: "who".into(),
        items: (1..=27)
            .map(|n| (format!("scene{n}"), "label".into(), Some(1)))
            .collect(),
    }];
    let mut assets = Vec::new();
    for (index, &(width, height)) in pictures.iter().enumerate() {
        let file = format!("p{index}.ap2");
        // Red follows the column and green the row, in bands of 40.
        let rows: Rows = (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| [(x / 40) as u8, (y / 40) as u8, 7, 255])
                    .collect()
            })
            .collect();
        assets.push(AssetSpec::new(
            "vrm",
            &file,
            &build_ap2(0, 0, width, height, &rows, 32, b""),
        ));
        params.file_table.push(FileSpec::Plain(format!("vrm:\\{file}")));
        params.layer_group_table.push(vec![1 + index as i32]);
        let shown = params.layer_group_table.len() as i32 - 1;
        params
            .picture_groups
            .push((format!("pic{}", index + 1), vec![shown, shown]));
    }
    let script = build_script(&[instruction(0x04, b"")], 3, Some(vec![]), &[], b"");
    assets.push(AssetSpec::new("scr", "main.scr", &script));
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    let runtime = HeadlessRuntime::from_game_dir(
        &dir,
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
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(saves.to_string_lossy().into_owned()),
            config_enabled: false,
            show_title_menu: title,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app.present_frame().unwrap();
    app
}

/// `notches` of wheel movement in one event; positive is up.
fn wheel(app: &mut InteractiveApp, notches: f32) {
    app.handle_event(&InputEvent::mouse_wheel(640.0, 360.0, 0.0, notches));
}

/// Scroll up well past what any later check scrolls down.
fn wind_up(app: &mut InteractiveApp) {
    for _ in 0..7 {
        wheel(app, 1.0);
    }
}

/// `at` reads a position that a step down raises and wraps at `count`.
fn assert_steps(app: &mut InteractiveApp, count: usize, at: fn(&InteractiveApp) -> usize) {
    assert!(count > 2, "{count}");
    let next = |from: usize, by: i64| (from as i64 + by).rem_euclid(count as i64) as usize;
    for (notches, by) in [
        (-1.0, 1),
        (-1.0, 1),
        (1.0, -1),
        (1.0, -1),
        (1.0, -1),
        (-1.0, 1),
        // Several steps reported together each act.
        (-2.0, 2),
        (2.0, -2),
    ] {
        let from = at(app);
        wheel(app, notches);
        assert_eq!(at(app), next(from, by), "wheel {notches} from {from}");
    }
    // A smooth wheel: four quarters make one step, and turning back starts over.
    let from = at(app);
    for _ in 0..3 {
        wheel(app, -0.25);
        assert_eq!(at(app), from);
    }
    wheel(app, -0.25);
    assert_eq!(at(app), next(from, 1));
    wheel(app, -0.75);
    wheel(app, 0.75);
    assert_eq!(at(app), next(from, 1));
    wheel(app, 0.25);
    assert_eq!(at(app), from);
}

/// One wheel event in a frame of its own.
fn frame_wheel(app: &mut InteractiveApp, notches: f32) {
    wheel(app, notches);
    app.logic_tick();
    app.present_frame().unwrap();
}

fn open_gallery(app: &mut InteractiveApp, kind: GalleryKind) {
    assert!(app.open_gallery_mode(kind, true));
    app.present_frame().unwrap();
}

#[test]
fn title_screen_ignores_the_wheel() {
    let tmp = TempDir::new("wheel_title");
    let mut app = app(&tmp, true);
    for selected in [0, 2] {
        app.title_menu_selected = selected;
        for notches in [1.0, -1.0, -3.0] {
            frame_wheel(&mut app, notches);
            assert!(app.title_menu_active);
            assert_eq!(app.title_menu_selected, selected);
        }
    }
}

#[test]
fn gallery_wheel_down_goes_on_and_stops_at_the_last_page() {
    for kind in [GalleryKind::Cg, GalleryKind::Scene] {
        let tmp = TempDir::new("wheel_down");
        let mut app = app(&tmp, true);
        open_gallery(&mut app, kind);
        for page in [1, 2, 2] {
            frame_wheel(&mut app, -1.0);
            assert_eq!(app.gallery_view.cell_page, page, "{kind:?}");
            assert_eq!(app.gallery_view.selected_group, 0);
        }
        frame_wheel(&mut app, 1.0);
        assert_eq!(app.gallery_view.cell_page, 1, "{kind:?}");
    }
}

#[test]
fn gallery_wheel_up_stops_at_the_first_page() {
    for kind in [GalleryKind::Cg, GalleryKind::Scene] {
        let tmp = TempDir::new("wheel_up");
        let mut app = app(&tmp, true);
        open_gallery(&mut app, kind);
        frame_wheel(&mut app, 1.0);
        assert_eq!(app.gallery_view.cell_page, 0, "{kind:?}");
    }
}

#[test]
fn gallery_takes_one_step_per_frame() {
    let tmp = TempDir::new("wheel_frame");
    let mut app = app(&tmp, true);
    open_gallery(&mut app, GalleryKind::Cg);
    // Several notches in one event, then more events before the next frame.
    wheel(&mut app, -3.0);
    wheel(&mut app, -1.0);
    wheel(&mut app, 1.0);
    assert_eq!(app.gallery_view.cell_page, 1);
    app.logic_tick();
    wheel(&mut app, -5.0);
    assert_eq!(app.gallery_view.cell_page, 2);
}

/// Open picture `slot` of the first page with every variation seen.
fn open_picture(app: &mut InteractiveApp, slot: usize) {
    for layer_group in 0..3 {
        for key in [format!("fm:{layer_group}#0"), format!("fm:{layer_group}#1")] {
            app.config
                .gallery_unlocks
                .set_unlocked(GalleryKind::Cg, &format!("pic{}", slot + 1), &key, true);
        }
    }
    open_gallery(app, GalleryKind::Cg);
    let unlocks = app.config.gallery_unlocks.clone();
    let screen = app.gallery_screen.as_ref().unwrap();
    assert!(
        screen
            .open_detail(&mut app.gallery_view, slot, &unlocks)
            .is_some()
    );
    app.present_frame().unwrap();
}

/// The picture's band numbers under the top left pixel, and the variation.
fn shown(app: &mut InteractiveApp) -> (u8, u8, usize) {
    let frame = app.present_frame().unwrap();
    let detail = app.gallery_view.detail.as_ref().unwrap();
    (frame.rgba[0], frame.rgba[1], detail.variation_index)
}

const PICTURES: [(u32, u32); 3] = [(1280, 800), (1360, 720), (1280, 720)];

#[test]
fn viewer_scrolls_a_tall_picture() {
    let tmp = TempDir::new("wheel_tall");
    let mut app = app_with(&tmp, true, &PICTURES);
    open_picture(&mut app, 0);
    assert_eq!(shown(&mut app), (0, 0, 0));
    frame_wheel(&mut app, -1.0);
    assert_eq!(shown(&mut app), (0, 1, 0));
    frame_wheel(&mut app, 1.0);
    assert_eq!(shown(&mut app), (0, 0, 0));
    // Held within the edges.
    frame_wheel(&mut app, 1.0);
    assert_eq!(shown(&mut app), (0, 0, 0));
    for _ in 0..4 {
        frame_wheel(&mut app, -1.0);
    }
    assert_eq!(shown(&mut app), (0, 2, 0));
}

#[test]
fn viewer_scrolls_a_wide_picture_sideways() {
    let tmp = TempDir::new("wheel_wide");
    let mut app = app_with(&tmp, true, &PICTURES);
    open_picture(&mut app, 1);
    frame_wheel(&mut app, -1.0);
    assert_eq!(shown(&mut app), (1, 0, 0));
    for _ in 0..3 {
        frame_wheel(&mut app, -1.0);
    }
    assert_eq!(shown(&mut app), (2, 0, 0));
    frame_wheel(&mut app, 1.0);
    assert_eq!(shown(&mut app), (1, 0, 0));
}

#[test]
fn viewer_leaves_a_screen_sized_picture() {
    let tmp = TempDir::new("wheel_fits");
    let mut app = app_with(&tmp, true, &PICTURES);
    open_picture(&mut app, 2);
    let before = app.gallery_view.clone();
    for notches in [1.0, -1.0, -3.0] {
        frame_wheel(&mut app, notches);
        assert_eq!(app.gallery_view, before);
        assert_eq!(shown(&mut app), (0, 0, 0));
    }
}

#[test]
fn system_menu_after_scrolling_on_the_title() {
    let tmp = TempDir::new("wheel_system");
    let mut app = app(&tmp, true);
    wind_up(&mut app);
    app.open_system_page(SystemPage::Main, 0);
    // A step on the main page of the menu moves two entries.
    let count = app.system_menu_options().len();
    for (notches, by) in [(-1.0, 2), (1.0, -2), (1.0, -2), (-1.0, 2)] {
        let from = app.system_selected_index as i64;
        wheel(&mut app, notches);
        assert_eq!(
            app.system_selected_index as i64,
            (from + by).rem_euclid(count as i64),
            "wheel {notches} from {from}"
        );
    }
}

#[test]
fn story_choice_menu_after_scrolling_elsewhere() {
    let tmp = TempDir::new("wheel_choice");
    let mut app = app(&tmp, false);
    app.open_system_page(SystemPage::Main, 0);
    wind_up(&mut app);
    app.close_system_menu();
    app.runtime.vm.current_menu = Some(json!({
        "options": ["a", "b", "c", "d", "e"],
        "prompt": "Choose",
        "selected_index": 0,
        "hits": []
    }));
    app.runtime.menu_selected_index = 0;
    assert_steps(&mut app, 5, |app| app.runtime.menu_selected_index as usize);
}

#[test]
fn plain_music_screen_ignores_the_wheel() {
    let tmp = TempDir::new("wheel_music");
    let mut app = app(&tmp, false);
    app.music_mode_active = true;
    let selected = app.music_mode_selected;
    for notches in [1.0, -1.0, -2.0] {
        frame_wheel(&mut app, notches);
        assert_eq!(app.music_mode_selected, selected);
    }
}

#[test]
fn part_of_a_step_stays_on_its_screen() {
    let tmp = TempDir::new("wheel_part");
    let mut app = app(&tmp, true);
    wheel(&mut app, -0.75);
    open_gallery(&mut app, GalleryKind::Cg);
    app.logic_tick();
    wheel(&mut app, -0.25);
    assert_eq!(app.gallery_view.cell_page, 0);
    // Quarters on one screen make a step.
    wheel(&mut app, -0.75);
    assert_eq!(app.gallery_view.cell_page, 1);
}
