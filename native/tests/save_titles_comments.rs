//! Which title and comment a save gets, in the slot list, load confirmation and
//! quick-save prompt, with made-up game data. Every save is checked in both of
//! its files: the program's own slot and the original-format one beside it.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::original_save::parse_original_save_dat;
use kaguya_native::persistence::{EnvSettings, SaveStore, SlotFamily, SlotMetadata};
use kaguya_native::ui::Rect;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::save_load::{SAVE_LOAD_HIT_CARD_BASE, SAVE_LOAD_HIT_DIALOG_ACCEPT};
use kaguya_native::sdl3::{InputEvent, SDL_BUTTON_LEFT, Sdl, SyntheticSDL3};
use kaguya_native::system::SaveLoadTab;
use serde_json::json;

const QUICK: SlotFamily = SlotFamily::Quick;
const NORMAL: SlotFamily = SlotFamily::Normal;

fn title(text: &str) -> Vec<u8> {
    let raw = cp932(text);
    instruction(0x15, &concat(&[vec![raw.len() as u8], raw]))
}

fn text(command: i32) -> Vec<u8> {
    let words = [command, 0, -1, -1, -1, -1, -1, -1, -1, -1, command + 1];
    instruction(0x07, &words.iter().flat_map(|w| i32le(*w)).collect::<Vec<_>>())
}

/// A one-choice menu whose message row is the first one, "Morning.".
fn menu() -> Vec<u8> {
    let words = [0, 0, 0, -1, -1, -1, -1, -1, -1, -1, -1, 9];
    let mut payload = vec![0xFF, 1];
    payload.extend(words.iter().flat_map(|w| i32le(*w)));
    instruction(0x08, &payload)
}

fn script(instructions: &[Vec<u8>]) -> Vec<u8> {
    let layer = layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0");
    build_script(instructions, 3, None, &[vec![layer]], b"")
}

struct Game {
    _tmp: TempDir,
    dir: PathBuf,
    saves: PathBuf,
}

/// "Morning." in the first script, which then goes to a second one for Mira's
/// "Dust everywhere.", "Rain again.", a title instruction, "Later." and a menu.
fn game() -> Game {
    let tmp = TempDir::new("save_titles");
    let dir = tmp.path.join("game");
    let main = script(&[
        title("Attic"),
        instruction(0x19, &u32le(0)),
        text(0),
        instruction(0x10, &concat(&[vec![4], u32le(1)])),
        instruction(0x04, b""),
    ]);
    let other = script(&[text(1), text(2), title("Roof"), text(3), menu(), instruction(0x04, b"")]);
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.file_table = vec![FileSpec::Plain("main.scr".into()), FileSpec::Plain("other.scr".into())];
    let mut messages = MessageBuilder::default();
    messages.names = vec![cp932("Mira")];
    messages.choices = vec![cp932("Stay")];
    messages.messages = ["Morning.", "Dust everywhere.", "Rain again.", "Later."]
        .into_iter()
        .map(MessageItem::text)
        .collect();
    messages.commands = (0..4).map(|i| (0, vec![i])).collect();
    write_game_dir(
        &dir,
        &params,
        &messages,
        &[AssetSpec::new("scr", "main.scr", &main), AssetSpec::new("scr", "other.scr", &other)],
    );
    let saves = tmp.path.join("saves");
    Game { _tmp: tmp, dir, saves }
}

fn banner() -> [u8; 32] {
    std::array::from_fn(|i| i as u8 + 0x41)
}

fn runtime(game: &Game) -> HeadlessRuntime {
    let startup = StartupOptions {
        script_spec: Some("main.scr".into()),
        build_profile: Some("D".into()),
        ..StartupOptions::default()
    };
    HeadlessRuntime::from_game_dir(&game.dir, startup, RuntimeOptions::default()).unwrap()
}

/// An app that has not run any instruction yet.
fn unstarted(game: &Game) -> InteractiveApp {
    let options = PlayOptions {
        audio: false,
        font: false,
        window_size: Some((1280, 720)),
        save_dir: Some(game.saves.to_string_lossy().into_owned()),
        original_save_banner: Some(banner()),
        original_save_export: true,
        config_enabled: false,
        show_title_menu: false,
        ..PlayOptions::default()
    };
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut app = InteractiveApp::new(runtime(game), sdl, options).unwrap();
    app.setup_display();
    app
}

fn started(game: &Game) -> InteractiveApp {
    let mut app = unstarted(game);
    app.logic_tick();
    app.present_frame().unwrap();
    assert_eq!(body(&app), "Morning.");
    app
}

fn body(app: &InteractiveApp) -> String {
    let shown = app.runtime.vm.current_text.as_ref();
    shown.and_then(|t| t["text"].as_str()).unwrap_or("").to_string()
}

fn advance_to(app: &mut InteractiveApp, wanted: &str) {
    for _ in 0..60 {
        if body(app) == wanted {
            return;
        }
        app.advance_text();
        app.logic_tick();
    }
    panic!("never reached {wanted:?}, showing {:?}", body(app));
}

fn current_title(app: &InteractiveApp) -> &str {
    app.runtime.vm.save_metadata["title"].as_str().unwrap_or("")
}

fn store(game: &Game) -> SaveStore {
    let mut store = SaveStore::new(&game.dir, Some(&game.saves));
    store.original_save_banner = Some(banner());
    store
}

fn native(game: &Game, family: SlotFamily, slot: u32) -> SlotMetadata {
    store(game).load_slot_family_v58(family, slot).unwrap().metadata
}

/// Title and comment of a slot, which both of its files must agree on.
fn stored(game: &Game, family: SlotFamily, slot: u32) -> (String, String) {
    let own = native(game, family, slot);
    let path = store(game).original_dat_path_for(family, slot).unwrap();
    let dat = parse_original_save_dat(&fs::read(&path).unwrap(), &banner()).unwrap();
    let own = (own.title, own.comment.unwrap_or_default());
    assert_eq!((dat.title, dat.comment), own, "{}", path.display());
    own
}

fn pair(title: &str, comment: &str) -> (String, String) {
    (title.into(), comment.into())
}

fn quick_save_twice(app: &mut InteractiveApp) {
    assert!(app.quick_save());
    assert!(app.quick_save());
}

/// The captions of the list cards of a tab's first page.
fn list_labels(app: &mut InteractiveApp, family: SlotFamily) -> Vec<String> {
    app.open_system_page(SystemPage::Load, 0);
    app.save_load_tab = match family {
        SlotFamily::Normal => SaveLoadTab::Normal,
        SlotFamily::Quick => SaveLoadTab::Quick,
        SlotFamily::Auto => SaveLoadTab::Auto,
    };
    app.invalidate_slot_entries_cache();
    app.present_frame().unwrap();
    app.current_save_load_page_entries()
        .iter()
        .filter_map(|entry| entry.metadata.as_ref())
        .map(|meta| meta.display_caption().to_string())
        .collect()
}

#[test]
fn each_kind_of_save_gets_its_own_title_and_comment() {
    let game = game();
    let mut app = started(&game);
    advance_to(&mut app, "Dust everywhere.");
    quick_save_twice(&mut app);
    assert!(app.quick_save());
    // 25: quick slot 3 with a message on screen.
    assert_eq!(stored(&game, QUICK, 3), pair("クイックセーブ03", ""));
    assert_eq!(current_title(&app), "Attic");
    // 21 and 27: the normal save keeps the title and takes the body alone.
    assert!(app.save_slot(1));
    assert_eq!(stored(&game, QUICK, 2), pair("クイックセーブ02", ""));
    assert_eq!(stored(&game, NORMAL, 1), pair("Attic", "Dust everywhere."));
}

#[test]
fn a_loaded_title_stays_and_a_loaded_comment_does_not() {
    let game = game();
    let mut app = started(&game);
    quick_save_twice(&mut app);
    app.runtime.vm.save_metadata["title"] = json!("Cellar");
    assert!(app.quick_load_now(), "quick load of slot 2");
    assert_eq!(current_title(&app), "クイックセーブ02");
    // The second script has no title instruction before these lines.
    advance_to(&mut app, "Dust everywhere.");
    assert!(app.save_slot(1));
    assert_eq!(stored(&game, NORMAL, 1), pair("クイックセーブ02", "Dust everywhere."));
    assert!(list_labels(&mut app, NORMAL).contains(&"Dust everywhere.".to_string()));
    app.close_system_menu();
    advance_to(&mut app, "Rain again.");
    assert!(app.save_slot(2));
    assert_eq!(stored(&game, NORMAL, 2), pair("クイックセーブ02", "Rain again."));
    advance_to(&mut app, "Later.");
    assert!(app.save_slot(3));
    assert_eq!(stored(&game, NORMAL, 3), pair("Roof", "Later."));
    // 28: the comment "Later." of a loaded slot does not reach a quick save.
    assert!(app.load_slot(3));
    for _ in 0..4 {
        assert!(app.quick_save());
    }
    assert_eq!(stored(&game, QUICK, 4), pair("クイックセーブ04", ""));
}

#[test]
fn auto_save_at_a_menu_and_the_generated_titles_in_the_lists() {
    let game = game();
    let mut app = started(&game);
    advance_to(&mut app, "Later.");
    for _ in 0..60 {
        if app.runtime.vm.current_menu.is_some() {
            break;
        }
        app.advance_text();
        app.logic_tick();
    }
    // The menu is saved once it has been drawn.
    for _ in 0..3 {
        app.logic_tick();
        app.present_frame().unwrap();
    }
    assert_eq!(stored(&game, SlotFamily::Auto, 1), pair("オートセーブ01", ""));
    assert_eq!(current_title(&app), "Roof");
    assert!(app.quick_save());
    assert_eq!(list_labels(&mut app, SlotFamily::Auto), ["オートセーブ01"]);
    assert_eq!(list_labels(&mut app, QUICK), ["クイックセーブ01"]);
    app.close_system_menu();
    app.save_load_tab = SaveLoadTab::Normal;
    // The menu's own line is now the last message body shown.
    assert!(app.save_slot(1));
    assert_eq!(stored(&game, NORMAL, 1), pair("Roof", "Morning."));
}

#[test]
fn without_any_message_both_strings_are_the_title() {
    let game = game();
    let mut app = unstarted(&game);
    app.runtime.vm.save_metadata["title"] = json!(" Attic ");
    assert!(app.runtime.vm.current_text.is_none());
    assert!(app.save_slot(1));
    // The stored title is kept as it is, spaces included.
    assert_eq!(native(&game, NORMAL, 1).title, " Attic ");
    assert_eq!(native(&game, NORMAL, 1).comment.as_deref(), Some(" Attic "));
}

#[test]
fn a_cleared_message_window_keeps_the_last_body_until_the_next_load() {
    let game = game();
    let mut app = started(&game);
    app.runtime.vm.current_text = None;
    assert!(app.save_slot(1));
    assert_eq!(stored(&game, NORMAL, 1), pair("Attic", "Morning."));
    // A state loaded without a message has displayed none since the load.
    let mut state = app.runtime.snapshot();
    state["current_text"] = serde_json::Value::Null;
    app.runtime.load_state_value(&state).unwrap();
    assert!(app.save_slot(2));
    assert_eq!(stored(&game, NORMAL, 2), pair("Attic", "Attic"));
}

#[test]
fn a_save_accepted_in_the_dialog_takes_the_last_body_too() {
    let game = game();
    let mut app = started(&game);
    app.runtime.vm.current_text = None;
    app.open_system_page(SystemPage::Save, 0);
    app.present_frame().unwrap();
    for wanted in [SAVE_LOAD_HIT_CARD_BASE, SAVE_LOAD_HIT_DIALOG_ACCEPT] {
        let hit = app.last_save_load_hits.iter().find(|hit| hit.index == wanted);
        let rect = hit.expect("save dialog control").rect;
        click(&mut app, (rect.x + rect.width / 2) as f32, (rect.y + rect.height / 2) as f32);
        app.present_frame().unwrap();
    }
    assert_eq!(stored(&game, NORMAL, 1), pair("Attic", "Morning."));
}

#[test]
fn loading_either_copy_of_a_slot_makes_its_stored_title_current() {
    let game = game();
    let mut app = started(&game);
    quick_save_twice(&mut app);
    let load = |current: &str| {
        let mut runtime = runtime(&game);
        runtime.vm.save_metadata["title"] = json!(current);
        store(&game).load_runtime_slot_family_v58(QUICK, &mut runtime, 2).unwrap();
        runtime.vm.save_metadata["title"].as_str().unwrap().to_string()
    };
    assert_eq!(load("Elsewhere"), "クイックセーブ02");
    let own = game.saves.join("qslot_0002.json");
    let mut slot: serde_json::Value = serde_json::from_str(&fs::read_to_string(&own).unwrap()).unwrap();
    // An own slot that lost its title leaves the current title alone.
    slot["metadata"].as_object_mut().unwrap().remove("title");
    fs::write(&own, slot.to_string()).unwrap();
    assert_eq!(load("Elsewhere"), "Elsewhere");
    fs::remove_file(&own).unwrap();
    assert_eq!(load("Elsewhere"), "クイックセーブ02");
}

fn click(app: &mut InteractiveApp, x: f32, y: f32) {
    for down in [true, false] {
        app.handle_event(&InputEvent::mouse_button(down, SDL_BUTTON_LEFT, x, y, None));
    }
}

/// The load confirmation of normal slot 1 holding this title and comment.
fn load_confirmation(game: &Game, title: &str, comment: &str) -> (Vec<u8>, String) {
    let store = store(game);
    let loaded = store.load_slot_family_v58(NORMAL, 1).unwrap();
    let mut metadata = loaded.metadata;
    metadata.title = title.into();
    metadata.comment = Some(comment.to_string()).filter(|c| !c.is_empty());
    metadata.date = "26/12/29 10:00".into();
    store
        .save_slot_family_v58(NORMAL, 1, &loaded.state, metadata, None, None)
        .unwrap();
    let mut app = unstarted(game);
    let labels = list_labels(&mut app, NORMAL);
    let card = app.last_save_load_hits.iter();
    let card = card
        .filter(|hit| hit.index == SAVE_LOAD_HIT_CARD_BASE)
        .map(|hit| hit.rect)
        .next()
        .expect("first card");
    click(&mut app, (card.x + card.width / 2) as f32, (card.y + card.height / 2) as f32);
    assert_eq!(app.system_page, SystemPage::ConfirmLoad);
    app.present_frame().unwrap();
    (app.last_frame.clone().unwrap().rgba, labels[0].clone())
}

#[test]
fn list_and_load_confirmation_show_the_title_of_an_empty_comment() {
    let game = game();
    let mut app = started(&game);
    assert!(app.save_slot(1));
    let by_title = load_confirmation(&game, "Attic", "");
    let by_comment = load_confirmation(&game, "Hidden", "Attic");
    let other = load_confirmation(&game, "Cellar", "");
    assert_eq!(by_title.1, "Attic");
    assert_eq!(by_comment.1, "Attic");
    assert!(by_title.0 == by_comment.0, "the confirmation shows the same text");
    assert!(by_title.0 != other.0, "the confirmation draws the caption");
}

// ---------------------------------------------------------------------------
// What the confirmation boxes show

fn set_title(app: &mut InteractiveApp, text: &str) {
    app.runtime.vm.save_metadata = json!({"title": text, "point_value": null});
}

/// Ask for a normal save to slot 1, check the message field and accept.
fn confirm_normal_save(app: &mut InteractiveApp, shown: &str) {
    app.open_system_page(SystemPage::ConfirmSave, 0);
    app.present_frame().unwrap();
    assert_eq!(app.pending_save_data().unwrap().display_caption(), shown);
    let accept = app.last_save_load_hits.iter();
    let accept = accept
        .filter(|hit| hit.index == SAVE_LOAD_HIT_DIALOG_ACCEPT)
        .map(|hit| hit.rect)
        .next()
        .expect("accept button");
    click(app, (accept.x + accept.width / 2) as f32, (accept.y + accept.height / 2) as f32);
}

#[test]
fn an_empty_window_keeps_the_last_message_in_the_box() {
    let game = game();
    let mut app = started(&game);
    advance_to(&mut app, "Dust everywhere.");
    set_title(&mut app, "Attic");
    app.runtime.vm.current_text = None;
    confirm_normal_save(&mut app, "Dust everywhere.");
    assert_eq!(stored(&game, NORMAL, 1), pair("Attic", "Dust everywhere."));
}

#[test]
fn without_any_message_the_box_shows_the_title() {
    let game = game();
    let mut app = started(&game);
    app.runtime.vm.current_text = None;
    app.runtime.vm.last_message_body = None;
    set_title(&mut app, "Attic");
    confirm_normal_save(&mut app, "Attic");
    assert_eq!(stored(&game, NORMAL, 1), pair("Attic", "Attic"));
}

#[test]
fn the_quick_save_prompt_shows_nothing_from_the_game() {
    let game = game();
    let mut app = started(&game);
    let confirm = EnvSettings { confirm_quick_save: true, ..EnvSettings::default() };
    app.env_settings = Some(Box::new(confirm));
    let path = store(&game).original_dat_path_for(QUICK, 1).unwrap();
    let mut frames = Vec::new();
    for title in ["Attic", "Cellar"] {
        set_title(&mut app, title);
        // Asked even though the slot is empty.
        assert!(!app.quick_save());
        assert_eq!(app.system_page, SystemPage::ConfirmQuickSave);
        app.present_frame().unwrap();
        assert!(app.pending_save_data().is_none());
        assert!(app.last_save_load_hits.is_empty(), "not the slot box");
        let rects: Vec<_> = app.last_system_hits.iter().map(|h| h.rect).collect();
        assert_eq!(rects, [Rect::new(473, 360, 153, 48), Rect::new(654, 360, 153, 48)]);
        frames.push(app.last_frame.clone().unwrap().rgba);
        click(&mut app, 730.0, 384.0);
        assert!(!app.system_active);
        assert!(!path.exists(), "\"no\" writes nothing");
    }
    assert!(frames[0] == frames[1], "the title is not shown");
    assert!(!app.quick_save());
    app.present_frame().unwrap();
    click(&mut app, 549.0, 384.0);
    assert_eq!(stored(&game, QUICK, 1), pair("クイックセーブ01", ""));
}

// ---------------------------------------------------------------------------
// The thumbnail shows the screen without the prompt or save screen

fn thumbnail(game: &Game, family: SlotFamily, slot: u32) -> Vec<u8> {
    let path = store(game).original_bmp_path_for(family, slot).unwrap();
    fs::read(path).unwrap()
}

fn confirm_quick_saves(app: &mut InteractiveApp, on: bool) {
    let settings = EnvSettings { confirm_quick_save: on, ..EnvSettings::default() };
    app.env_settings = Some(Box::new(settings));
}

#[test]
fn a_prompted_quick_save_pictures_the_screen_without_the_prompt() {
    for revealing in [false, true] {
        let game = game();
        let mut app = started(&game);
        confirm_quick_saves(&mut app, false);
        advance_to(&mut app, "Dust everywhere.");
        for _ in 0..60 {
            if !revealing {
                app.logic_tick();
            }
        }
        assert_eq!(app.text_revealing(), revealing);
        // The first save only settles what the command strip shows.
        assert!(app.quick_save());
        app.present_frame().unwrap();
        assert!(app.quick_save());
        app.present_frame().unwrap();
        confirm_quick_saves(&mut app, true);
        assert!(!app.quick_save());
        app.present_frame().unwrap();
        app.present_frame().unwrap();
        click(&mut app, 549.0, 384.0);
        assert!(!app.system_active);
        let (plain, prompted) = (thumbnail(&game, QUICK, 2), thumbnail(&game, QUICK, 3));
        assert!(plain == prompted, "revealing: {revealing}");
    }
}
