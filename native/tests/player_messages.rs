//! Player messages tests: error boxes, log deduplication and failure text,
//! using made-up data only, and the rules for the texts themselves.

#[path = "common/mod.rs"]
mod common;

use std::cell::Cell;
use std::fs;
use std::path::PathBuf;
use std::rc::Rc;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions, SystemPage};
use kaguya_native::audio::{AudioBackend, ChannelKey};
use kaguya_native::gallery::{GALLERY_HIT_CELL_BASE, GALLERY_HIT_SELECTOR_BASE};
use kaguya_native::player_messages::MessageId;
use kaguya_native::ui::Rect;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_DOWN, SDLK_ESCAPE, SDLK_F8, SDLK_RETURN, SDLK_SPACE, Sdl, SyntheticSDL3,
};
use kaguya_native::title::TitlePack;
use kaguya_native::ui_pack::UiPack;
use serde_json::json;

// Files table.
const BETA: i32 = 1;
const ROOM: i32 = 2;
const BELL: i32 = 3;

fn update() -> Vec<u8> {
    instruction(0x06, &concat(&[i32le(0), i32le(-1), vec![0]]))
}

/// A text line on layer group 0 without sounds.
fn text() -> Vec<u8> {
    let words: Vec<u8> = [0, 0, -1, -1, -1, -1, -1, 1]
        .iter()
        .flat_map(|w: &i32| i32le(*w))
        .collect();
    instruction(0x07, &words)
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn sound(channel: u8, file: i32) -> Vec<u8> {
    instruction(0x09, &concat(&[vec![channel], i32le(file)]))
}

fn jump_to_index(index: i32) -> Vec<u8> {
    instruction(0x0C, &concat(&[vec![0x04], i32le(index)]))
}

fn unknown() -> Vec<u8> {
    instruction(40, b"")
}

fn register() -> Vec<u8> {
    instruction(0x16, &u16le(0))
}

fn end() -> Vec<u8> {
    instruction(0x04, b"")
}

fn script(instructions: &[Vec<u8>]) -> Vec<u8> {
    let group = vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")];
    build_script(instructions, 3, None, &[group], b"")
}

fn wav() -> Vec<u8> {
    let raw: Vec<u8> = (0..16_000).flat_map(|_| 500i16.to_le_bytes()).collect();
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

struct Game {
    _tmp: TempDir,
    dir: PathBuf,
    saves: PathBuf,
}

/// `alpha` is the story, `beta` the scene of the only gallery item; both the
/// picture and the sound they may name are absent.
fn game_at(alpha: &[Vec<u8>], beta: &[Vec<u8>], position: i32, screen: (u32, u32)) -> Game {
    build_game(alpha, beta, position, screen, true)
}

fn game_with_galleries(galleries: bool) -> Game {
    build_game(&plain(), &plain(), 0x10, (640, 360), galleries)
}

fn build_game(
    alpha: &[Vec<u8>],
    beta: &[Vec<u8>],
    position: i32,
    screen: (u32, u32),
    galleries: bool,
) -> Game {
    let tmp = TempDir::new("player_messages");
    let dir = tmp.path.join("game");
    let mut params = ParamsSpec::new((5, 8));
    params.screen = screen;
    params.name_edit_permissions = 1;
    params.given_name = "Given".into();
    params.family_name = "Family".into();
    params.character_loop_channels = 1;
    params.effect_loop_channels = 2;
    params.one_shot_channels = 1;
    params.voice_channels = 1;
    params.file_table = ["alpha.scr", "beta.scr", "room_x.bgd", "bell.ogg", "mt.bgm"]
        .iter()
        .map(|f| FileSpec::Plain((*f).into()))
        .collect();
    params.layer_group_table = vec![vec![ROOM]];
    params.scene_names = vec!["start".into(), "label".into()];
    // The first label names the script a new game starts with.
    params.named_positions = vec![("start".into(), 0, 0x10), ("label".into(), BETA, position)];
    params.scene_gallery = ["tab1", "tab2"]
        .iter()
        .filter(|_| galleries)
        .map(|name| SceneRegSpec {
            name: (*name).into(),
            items: vec![(format!("{name}_item"), "label".into(), Some(1))],
        })
        .collect();
    let assets = vec![
        AssetSpec::new("scr", "alpha.scr", &script(alpha)),
        AssetSpec::new("scr", "beta.scr", &script(beta)),
        AssetSpec::new("bgm", "mt.ogg", &wav()),
        AssetSpec::new("bgm", "mg.ogg", &wav()),
    ];
    let mut message = MessageBuilder::default();
    message.messages = vec![MessageItem::text("a"), MessageItem::text("b")];
    message.commands = vec![(-1, vec![0]), (-1, vec![1])];
    write_game_dir(&dir, &params, &message, &assets);
    let saves = tmp.path.join("save");
    Game {
        _tmp: tmp,
        dir,
        saves,
    }
}

fn game(alpha: &[Vec<u8>], beta: &[Vec<u8>]) -> Game {
    game_at(alpha, beta, 0x10, (640, 360))
}

fn plain() -> Vec<Vec<u8>> {
    vec![update(), text(), register(), end()]
}

fn app_from(game: &Game, title: bool, audio: Option<Box<dyn AudioBackend>>) -> InteractiveApp {
    let size = (640, 360);
    app_with(game, title, audio, SyntheticSDL3::new(size))
}

fn app_with(
    game: &Game,
    title: bool,
    audio: Option<Box<dyn AudioBackend>>,
    backend: SyntheticSDL3,
) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        &game.dir,
        StartupOptions {
            script_spec: Some("alpha.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let params = &runtime.vm.game.params;
    let size = (params.screen_width as i32, params.screen_height as i32);
    let mut app = InteractiveApp::new(
        runtime,
        Sdl::new(backend),
        PlayOptions {
            audio: true,
            font: false,
            window_size: Some(size),
            save_dir: Some(game.saves.to_string_lossy().into_owned()),
            config_enabled: false,
            show_title_menu: title,
            title_pack: Some(
                TitlePack::from_value(&json!({"schema_version": 1, "title": {"bgm_ref": "mt"}}))
                    .unwrap(),
            ),
            ui_pack: Some(
                UiPack::from_value(&json!({
                    "schema_version": 1,
                    "gallery": {"config": {"bgm_ref": "mg"}}
                }))
                .unwrap(),
            ),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    if let Some(backend) = audio {
        app = app.with_audio_backend(backend);
    }
    app.setup_display();
    app
}

fn app(game: &Game) -> InteractiveApp {
    app_from(game, false, None)
}

fn title_app(game: &Game) -> InteractiveApp {
    app_from(game, true, None)
}

fn tick(app: &mut InteractiveApp, count: usize) {
    for _ in 0..count {
        app.logic_tick();
        app.present_frame().unwrap();
    }
}

fn run_until(app: &mut InteractiveApp, done: impl Fn(&InteractiveApp) -> bool) {
    for _ in 0..200 {
        if done(app) {
            return;
        }
        tick(app, 1);
    }
    panic!("condition not reached: {:?}", app.logs);
}

fn key(app: &mut InteractiveApp, code: u32) {
    app.handle_event(&InputEvent::keydown(code));
    app.handle_event(&InputEvent::keyup(code));
}

/// New Game is the first title button.
fn new_game(app: &mut InteractiveApp) {
    app.player_profile.name_registration_skip = true;
    key(app, SDLK_RETURN);
    // The title closes with a wipe first.
    while app.title_menu_active && app.title_closing_transition_remaining > 0 {
        app.logic_tick();
    }
}

fn message(app: &InteractiveApp) -> Option<MessageId> {
    app.open_message().map(|(id, _)| id)
}

fn shows(app: &InteractiveApp, id: MessageId) {
    assert_eq!(app.open_message(), Some((id, id.text())), "{:?}", app.logs);
}

/// Log entries of one message id.
fn entries<'a>(app: &'a InteractiveApp, id: &str) -> Vec<&'a str> {
    let needle = format!("message={id} ");
    app.logs
        .iter()
        .filter(|line| line.contains(&needle))
        .map(String::as_str)
        .collect()
}

/// Voice heard, any effect or loop heard, and the music track.
fn audible(app: &InteractiveApp) -> (bool, bool, Option<String>) {
    let player = app.audio_player.as_ref().expect("audio player");
    let keys = player.active_keys();
    let voice = keys
        .iter()
        .any(|k| matches!(k, ChannelKey::Voice | ChannelKey::VoiceSlot(_)));
    let effect = keys.iter().any(|k| matches!(k, ChannelKey::Se(_, _)));
    (voice, effect, player.bgm_stored_filename())
}

fn at_title(app: &InteractiveApp) {
    assert_eq!(message(app), None);
    assert!(app.title_menu_active && !app.gallery_active);
    assert_eq!(app.title_menu_message, None);
    assert!(!app.auto_mode && !app.skip_mode);
    assert_eq!(app.finish_reason, None);
    assert_eq!(audible(app), (false, false, Some("mt.ogg".into())));
}

fn open_scene_replay(app: &mut InteractiveApp, tab: i32) {
    assert!(app.open_gallery_mode(kaguya_native::gallery::GalleryKind::Scene, true));
    app.present_frame().unwrap();
    for id in [GALLERY_HIT_SELECTOR_BASE + tab, GALLERY_HIT_CELL_BASE] {
        let rect = app
            .last_gallery_hits
            .iter()
            .find(|hit| hit.index == id)
            .expect("gallery hit")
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
}

#[test]
fn story_script_error_shows_a_box_then_the_title() {
    let game = game(&[update(), text(), unknown(), end()], &plain());
    let mut app = app(&game);
    run_until(&mut app, |app| app.waiting_text);
    app.auto_mode = true;
    app.skip_mode = true;
    app.advance_text();
    run_until(&mut app, |app| app.open_message().is_some());
    shows(&app, MessageId::StoryScript);
    // Nothing advances, and only OK closes the box.
    let steps = app.runtime.steps;
    tick(&mut app, 30);
    key(&mut app, b'a' as u32);
    app.handle_event(&InputEvent::mouse_button(true, SDL_BUTTON_LEFT, 2.0, 2.0, None));
    assert_eq!(app.runtime.steps, steps);
    assert!(!app.title_menu_active);
    assert!(!app.auto_mode && !app.skip_mode);
    let ok = app.message_ok_rect().unwrap();
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        (ok.x + ok.width / 2) as f32,
        (ok.y + ok.height / 2) as f32,
        None,
    ));
    at_title(&app);
    let log = entries(&app, "story-script");
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].contains("alpha.scr"), "{log:?}");
    assert!(log[0].contains("instruction=40"), "{log:?}");
    assert!(log[0].contains("position="), "{log:?}");
    assert!(log[0].contains("then=title"), "{log:?}");
    let file = fs::read_to_string(game.saves.join("kaguya-native.log")).unwrap();
    assert!(file.contains("message=story-script"));
}

#[test]
fn the_same_error_in_a_replay_goes_to_the_title() {
    let game = game(&plain(), &[update(), set_inst(100, 5), text(), unknown(), end()]);
    let mut app = title_app(&game);
    open_scene_replay(&mut app, 0);
    run_until(&mut app, |app| app.waiting_text && app.replay_stage().is_none());
    app.advance_text();
    run_until(&mut app, |app| app.open_message().is_some());
    shows(&app, MessageId::ReplayScript);
    key(&mut app, SDLK_SPACE);
    at_title(&app);
    new_game(&mut app);
    assert!(!app.title_menu_active);
    assert_eq!(app.runtime.vm.vars.get(100).unwrap(), 0);
    assert_eq!(app.runtime.vm.vars.get(5).unwrap(), 0);
}

#[test]
fn a_replay_that_cannot_start_returns_to_its_tab() {
    // Past the end of beta.scr.
    let game = game_at(&plain(), &plain(), 0x4000, (640, 360));
    let mut app = title_app(&game);
    open_scene_replay(&mut app, 1);
    run_until(&mut app, |app| app.open_message().is_some());
    shows(&app, MessageId::ReplayStart);
    key(&mut app, SDLK_ESCAPE);
    assert_eq!(message(&app), None);
    assert!(app.gallery_active);
    assert_eq!(app.gallery_view.selected_group, 1);
    assert_eq!(app.gallery_view.status_message, None);
    tick(&mut app, 2);
    assert_eq!(audible(&app), (false, false, Some("mg.ogg".into())));
    assert_eq!(entries(&app, "replay-start").len(), 1);
}

#[test]
fn a_replay_whose_first_stop_is_not_a_picture_returns_to_the_gallery() {
    for scene in [vec![text(), update(), register()], vec![unknown()], vec![end()]] {
        let game = game(&plain(), &scene);
        let mut app = title_app(&game);
        open_scene_replay(&mut app, 0);
        run_until(&mut app, |app| app.open_message().is_some());
        shows(&app, MessageId::ReplayStart);
        key(&mut app, SDLK_RETURN);
        assert!(app.gallery_active && !app.title_menu_active);
        assert!(!app.scene_replay_running());
    }
}

#[test]
fn a_jump_outside_the_file_list_gives_one_box() {
    let game = game(&[update(), jump_to_index(99), end()], &plain());
    let mut app = app(&game);
    run_until(&mut app, |app| app.open_message().is_some());
    shows(&app, MessageId::StoryScript);
    key(&mut app, SDLK_RETURN);
    at_title(&app);
    tick(&mut app, 5);
    assert_eq!(message(&app), None);
    assert!(entries(&app, "story-script")[0].contains("99"));
}

#[test]
fn a_missing_picture_is_logged_once() {
    let game = game(&[update(), text(), update(), text(), end()], &plain());
    let mut app = app(&game);
    run_until(&mut app, |app| app.waiting_text);
    tick(&mut app, 5);
    assert_eq!(message(&app), None);
    app.advance_text();
    run_until(&mut app, |app| app.waiting_text);
    tick(&mut app, 5);
    assert_eq!(message(&app), None);
    let log = entries(&app, "silent");
    assert_eq!(log.len(), 1, "{log:?}");
    assert!(log[0].contains("room_x"), "{log:?}");
}

#[test]
fn a_missing_sound_is_logged_once() {
    let game = game(
        // Slot counts 1, 2, 1: channel 3 is the one-shot slot, 0 a loop slot.
        &[update(), sound(3, BELL), text(), sound(0, BELL), sound(3, BELL), text(), end()],
        &plain(),
    );
    let mut app = app(&game);
    run_until(&mut app, |app| app.waiting_text);
    app.advance_text();
    run_until(&mut app, |app| app.waiting_text);
    tick(&mut app, 3);
    assert_eq!(message(&app), None, "{:?}", app.logs);
    let bell: Vec<_> = entries(&app, "silent")
        .into_iter()
        .filter(|line| line.contains("bell"))
        .collect();
    assert_eq!(bell.len(), 1, "{:?}", app.logs);
}

#[test]
fn quick_load_without_a_quick_save() {
    let game = game(&plain(), &plain());
    let mut app = title_app(&game);
    tick(&mut app, 30);
    key(&mut app, SDLK_F8);
    tick(&mut app, 1);
    shows(&app, MessageId::QuickNone);
    key(&mut app, SDLK_RETURN);
    assert_eq!(message(&app), None);
    assert!(app.title_menu_active && !app.system_active);
}

#[test]
fn new_game_with_a_damaged_start_script() {
    let game = game(&[unknown(), end()], &plain());
    let mut app = title_app(&game);
    new_game(&mut app);
    run_until(&mut app, |app| app.open_message().is_some());
    shows(&app, MessageId::NewGame);
    key(&mut app, SDLK_RETURN);
    at_title(&app);
    // The buttons work: New Game can be tried again.
    new_game(&mut app);
    run_until(&mut app, |app| app.open_message().is_some());
    shows(&app, MessageId::NewGame);
    key(&mut app, SDLK_RETURN);
    at_title(&app);
}

#[test]
fn saving_to_an_unwritable_folder() {
    let game = game(&plain(), &plain());
    let mut app = app(&game);
    run_until(&mut app, |app| app.waiting_text);
    assert!(app.save_slot(1));
    // A folder that cannot be written: a file stands where it should be.
    let blocked = game.saves.join("blocked");
    fs::write(&blocked, b"file").unwrap();
    app.save_store.save_dir = blocked.clone();
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Save, 0);
    assert!(!app.save_slot(1));
    app.present_frame().unwrap();
    shows(&app, MessageId::Save);
    let folder = game.saves.to_string_lossy().into_owned();
    assert!(!app.open_message().unwrap().1.contains(&folder));
    assert!(entries(&app, "save")[0].contains("blocked"));
    key(&mut app, SDLK_RETURN);
    assert_eq!(message(&app), None);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Save);
    assert_eq!(fs::read(&blocked).unwrap(), b"file");
}

#[test]
fn a_damaged_slot_loads_nothing_and_leaves_the_load_screen() {
    let game = game(&[update(), text(), end()], &plain());
    let mut app = app(&game);
    run_until(&mut app, |app| app.waiting_text);
    fs::create_dir_all(&game.saves).unwrap();
    fs::write(game.saves.join("slot_0002.json"), "not a save").unwrap();
    let audio = app.runtime.vm.audio_state.to_json();
    app.open_system_page(SystemPage::Load, 0);
    assert!(!app.load_slot(2));
    shows(&app, MessageId::Load);
    key(&mut app, SDLK_RETURN);
    assert!(app.system_active);
    assert_eq!(app.system_page, SystemPage::Load);
    assert_eq!(app.runtime.vm.audio_state.to_json(), audio);
    assert!(entries(&app, "load")[0].contains("slot_0002.json"));
}

#[derive(Debug)]
struct FailingBackend {
    failures: Rc<Cell<u32>>,
}

impl AudioBackend for FailingBackend {
    fn name(&self) -> &str {
        "failing"
    }
    fn open(&mut self, _sample_rate: u32, _channels: u16) -> bool {
        true
    }
    fn write(&mut self, _pcm: &[u8]) -> bool {
        true
    }
    fn clear(&mut self) {
        if self.failures.get() > 0 {
            self.failures.set(self.failures.get() - 1);
            panic!("index -3 out of range");
        }
    }
    fn set_volume(&mut self, _volume: f32) {}
    fn close(&mut self) {}
}

fn failing_app(game: &Game) -> (InteractiveApp, Rc<Cell<u32>>) {
    let failures = Rc::new(Cell::new(0));
    let backend = FailingBackend {
        failures: failures.clone(),
    };
    (app_from(game, true, Some(Box::new(backend))), failures)
}

#[test]
fn an_unforeseen_failure_shows_only_the_general_text() {
    let game = game(&plain(), &plain());
    let (mut app, failures) = failing_app(&game);
    failures.set(1);
    // New Game stops the title's sounds, where the made-up failure happens.
    new_game(&mut app);
    shows(&app, MessageId::General);
    app.present_frame().unwrap();
    assert!(entries(&app, "general")[0].contains("index -3 out of range"));
    key(&mut app, SDLK_RETURN);
    assert_eq!(message(&app), None);
    assert!(app.title_menu_active);
    assert_eq!(app.finish_reason, None);
}

#[test]
fn a_failure_while_handling_the_failure_closes_instead_of_looping() {
    let game = game(&plain(), &plain());
    let failures = Rc::new(Cell::new(0));
    let audio = FailingBackend {
        failures: failures.clone(),
    };
    let backend = SyntheticSDL3::new((640, 360));
    let control = backend.control();
    let mut app = app_with(&game, true, Some(Box::new(audio)), backend);
    failures.set(u32::MAX);
    new_game(&mut app);
    shows(&app, MessageId::General);
    key(&mut app, SDLK_RETURN);
    assert_eq!(message(&app), None);
    assert_eq!(app.finish_reason.as_deref(), Some("error"));
    assert_eq!(entries(&app, "startup").len(), 1);
    assert!(
        control
            .calls()
            .iter()
            .any(|call| call.ends_with(MessageId::Startup.text()))
    );
}

#[test]
fn several_reports_of_one_failure_give_one_box() {
    let game = game(&plain(), &plain());
    let mut app = app(&game);
    app.report_internal_error("first");
    app.report_internal_error("second");
    shows(&app, MessageId::General);
    key(&mut app, SDLK_RETURN);
    assert_eq!(message(&app), None);
}

#[test]
fn settings_that_cannot_be_read_are_kept_and_reported() {
    let game = game(&plain(), &plain());
    fs::create_dir_all(&game.saves).unwrap();
    fs::write(game.saves.join("env.ini"), b"damaged").unwrap();
    let app = title_app(&game);
    shows(&app, MessageId::SystemData);
    assert_eq!(fs::read(game.saves.join("env.ini")).unwrap(), b"damaged");
}

#[test]
fn the_box_fits_small_screens_with_the_built_in_font() {
    for screen in [(1280, 720), (640, 360), (320, 240)] {
        let game = game_at(&[unknown()], &plain(), 0x10, screen);
        let mut app = app(&game);
        run_until(&mut app, |app| app.open_message().is_some());
        let (width, height) = (screen.0 as i32, screen.1 as i32);
        let ok = app.message_ok_rect().unwrap();
        let (panel, lines) = app.message_text_layout(width, height).unwrap();
        assert!(inside(panel, Rect::new(0, 0, width, height)), "{panel:?}");
        assert!(inside(ok, panel), "{ok:?} {panel:?}");
        for (line, rect) in &lines {
            assert!(inside(*rect, panel), "{line:?} {rect:?} {panel:?}");
            assert!(rect.y + rect.height <= ok.y, "{line:?} {rect:?} {ok:?}");
        }
        let shown: Vec<&str> = lines.iter().map(|(line, _)| line.as_str()).collect();
        assert_eq!(shown.join(" "), MessageId::StoryScript.text());
    }
}

fn inside(inner: Rect, outer: Rect) -> bool {
    inner.x >= outer.x
        && inner.y >= outer.y
        && inner.x + inner.width <= outer.x + outer.width
        && inner.y + inner.height <= outer.y + outer.height
}

fn voice(files: &[i32]) -> Vec<u8> {
    let mut payload = vec![files.len() as u8];
    payload.extend(files.iter().flat_map(|file| i32le(*file)));
    instruction(0x1B, &payload)
}

#[test]
fn a_voice_instruction_with_a_missing_file_goes_on_without_voice() {
    let game = game(
        &[update(), voice(&[BELL]), text(), voice(&[BELL]), voice(&[999]), text(), end()],
        &plain(),
    );
    let mut app = app(&game);
    run_until(&mut app, |app| app.waiting_text);
    app.advance_text();
    run_until(&mut app, |app| app.waiting_text);
    tick(&mut app, 3);
    assert_eq!(message(&app), None, "{:?}", app.logs);
    let log = entries(&app, "silent");
    for file in ["file=\"bell\"", "file=\"files index 999\""] {
        let found = log.iter().filter(|line| line.contains(file)).count();
        assert_eq!(found, 1, "{file}: {log:?}");
    }
}

#[test]
fn a_malformed_voice_instruction_is_still_a_script_error() {
    // Two voices announced, one given.
    let broken = instruction(0x1B, &concat(&[vec![2], i32le(BELL)]));
    let game = game(&[update(), broken, end()], &plain());
    let mut app = app(&game);
    run_until(&mut app, |app| app.open_message().is_some());
    shows(&app, MessageId::StoryScript);
}

#[test]
fn a_failed_quick_save_has_its_own_text() {
    let game = game(&plain(), &plain());
    let mut app = app(&game);
    run_until(&mut app, |app| app.waiting_text);
    fs::create_dir_all(&game.saves).unwrap();
    let blocked = game.saves.join("blocked");
    fs::write(&blocked, b"file").unwrap();
    app.save_store.save_dir = blocked;
    app.invalidate_slot_entries_cache();
    assert!(!app.quick_save());
    tick(&mut app, 1);
    shows(&app, MessageId::QuickSave);
    assert_eq!(entries(&app, "quick-save").len(), 1);
    key(&mut app, SDLK_RETURN);
    assert_eq!(message(&app), None);
    assert!(app.waiting_text && !app.title_menu_active);
}

#[test]
fn an_unavailable_gallery_on_the_title_screen_says_so_plainly() {
    let game = game_with_galleries(false);
    // The second and third buttons after New Game are the two galleries.
    let mut seen = 0;
    for downs in 1..=4 {
        let mut app = title_app(&game);
        for _ in 0..downs {
            key(&mut app, SDLK_DOWN);
        }
        key(&mut app, SDLK_RETURN);
        if let Some(shown) = &app.title_menu_message {
            assert_eq!(shown, MessageId::GalleryUnavailable.text(), "{:?}", app.logs);
            // The styled screen's own path, not the older one.
            assert!(
                app.runtime
                    .vm
                    .diagnostics
                    .iter()
                    .any(|d| d.code == "app.title_gallery_placeholder")
            );
            seen += 1;
        }
    }
    assert!(seen > 0);
}

#[test]
fn a_damaged_slot_in_the_system_menu_shows_no_parser_error() {
    let game = game(&[update(), text(), end()], &plain());
    let mut app = app(&game);
    run_until(&mut app, |app| app.waiting_text);
    fs::create_dir_all(&game.saves).unwrap();
    fs::write(game.saves.join("slot_0001.json"), "not a save").unwrap();
    app.invalidate_slot_entries_cache();
    app.open_system_page(SystemPage::Load, 0);
    app.present_frame().unwrap();
    let options = &app.last_system_options;
    assert!(!options.iter().any(|option| option.contains("unreadable")), "{options:?}");
}

#[test]
fn no_player_text_holds_internal_detail() {
    const FORBIDDEN: [&str; 22] = [
        "/", "\\", "0x", "::", "_", "{", "[", "error", "runtime", "native", "opcode", "vm ",
        " ui", "placeholder", "unknown", "clean-room", "params", "status ", "offset",
        "exception", "panic", "quick family",
    ];
    for id in MessageId::ALL {
        let shown = id.with_number(3).replace("{file}", "alpha.scr");
        let lower = shown.to_lowercase();
        for word in FORBIDDEN {
            assert!(!lower.contains(word), "{}: {shown:?} holds {word:?}", id.id());
        }
        assert_eq!(*id == MessageId::Silent, shown.is_empty());
    }
    let named = MessageId::StoryEnd.with_file("some/folder\\alpha.scr");
    assert!(named.ends_with("Script: alpha.scr"), "{named}");
}
