//! Character selector page buttons of the gallery: three rows with made-up data.

#[path = "common/mod.rs"]
mod common;

use std::fs;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::gallery::{
    GALLERY_HIT_SELECTOR_BASE, GALLERY_HIT_SELECTOR_PAGE_NEXT, GALLERY_HIT_SELECTOR_PAGE_PREV,
    GalleryKind,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{InputEvent, SDL_BUTTON_LEFT, Sdl, SyntheticSDL3};

/// A game with `characters` picture gallery tabs and no page button pictures.
/// The player's default layout has five selector positions.
fn gallery_app(tmp: &TempDir, characters: usize) -> InteractiveApp {
    let dir = tmp.path.join("game");
    let saves = tmp.path.join("save");
    fs::create_dir_all(&saves).unwrap();
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.picture_gallery = (1..=characters)
        .map(|n| CgSpec {
            name: format!("who{n}"),
            items: vec![(format!("pic{n}"), (0, 0), 0)],
        })
        .collect();
    let script = build_script(&[instruction(0x04, b"")], 3, Some(vec![]), &[], b"");
    write_game_dir(
        &dir,
        &params,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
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
            show_title_menu: true,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    assert!(app.open_gallery_mode(GalleryKind::Cg, true));
    app.present_frame().unwrap();
    app
}

fn ids(app: &InteractiveApp) -> Vec<i32> {
    app.last_gallery_hits.iter().map(|hit| hit.index).collect()
}

fn selectors(app: &InteractiveApp) -> Vec<String> {
    app.last_gallery_hits
        .iter()
        .filter(|hit| hit.label.starts_with("Gallery group "))
        .map(|hit| hit.label["Gallery group ".len()..].to_string())
        .collect()
}

fn page_warnings(app: &InteractiveApp) -> usize {
    app.runtime
        .diagnostics()
        .iter()
        .filter(|d| d.code.starts_with("gallery.selector_page"))
        .count()
}

fn log_entries(tmp: &TempDir) -> usize {
    fs::read_to_string(tmp.path.join("save/kaguya-native.log"))
        .unwrap_or_default()
        .lines()
        .filter(|line| line.contains("selector page"))
        .count()
}

fn click_hit(app: &mut InteractiveApp, id: i32) {
    let rect = app
        .last_gallery_hits
        .iter()
        .find(|hit| hit.index == id)
        .unwrap_or_else(|| panic!("no hit {id}"))
        .rect;
    let (x, y) = (rect.x + rect.width / 2, rect.y + rect.height / 2);
    for down in [true, false] {
        app.handle_event(&InputEvent::mouse_button(
            down,
            SDL_BUTTON_LEFT,
            x as f32,
            y as f32,
            None,
        ));
    }
    app.present_frame().unwrap();
}

fn assert_all_fit(characters: usize) {
    let tmp = TempDir::new("gallery_pages_fit");
    let app = gallery_app(&tmp, characters);
    assert_eq!(selectors(&app).len(), characters);
    assert!(!ids(&app).contains(&GALLERY_HIT_SELECTOR_PAGE_PREV));
    assert!(!ids(&app).contains(&GALLERY_HIT_SELECTOR_PAGE_NEXT));
    assert_eq!(page_warnings(&app), 0, "{:?}", app.runtime.diagnostics());
    assert_eq!(log_entries(&tmp), 0);
}

#[test]
fn row_1_five_characters_in_five_positions_need_no_page_buttons() {
    assert_all_fit(5);
}

#[test]
fn row_2_three_characters_give_three_selectors_and_no_page_buttons() {
    assert_all_fit(3);
}

#[test]
fn row_3_seven_characters_are_paged_with_plain_buttons_and_one_log_entry() {
    let tmp = TempDir::new("gallery_pages_paged");
    let mut app = gallery_app(&tmp, 7);
    assert_eq!(selectors(&app), ["who1", "who2", "who3", "who4", "who5"]);
    assert!(ids(&app).contains(&GALLERY_HIT_SELECTOR_PAGE_NEXT));
    click_hit(&mut app, GALLERY_HIT_SELECTOR_PAGE_NEXT);
    assert_eq!(selectors(&app), ["who6", "who7"]);
    click_hit(&mut app, GALLERY_HIT_SELECTOR_BASE + 1);
    assert_eq!(app.gallery_view.selected_group, 6);
    click_hit(&mut app, GALLERY_HIT_SELECTOR_PAGE_PREV);
    assert_eq!(selectors(&app).len(), 5);
    // Opening the gallery again does not repeat the entry.
    app.close_gallery_mode("test");
    assert!(app.open_gallery_mode(GalleryKind::Cg, true));
    app.present_frame().unwrap();
    assert_eq!(page_warnings(&app), 1);
    assert_eq!(log_entries(&tmp), 1);
}
