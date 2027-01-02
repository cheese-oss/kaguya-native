//! Scene replay tests: start and end transitions, leaving early, unavailable
//! controls, script-end handling and title/gallery music, using made-up data
//! only. Replays are started by clicking an item of the scene gallery.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::system::MenuCommand;
use kaguya_native::app::{
    InteractiveApp, PlayOptions, REPLAY_FADE_FRAMES, REPLAY_WIPE_FRAMES, ReplayStage, SystemPage,
};
use kaguya_native::audio::ChannelKey;
use kaguya_native::original_save::OriginalSaveDat;
use kaguya_native::persistence::SlotFamily;
use kaguya_native::gallery::{
    GALLERY_HIT_CELL_BASE, GALLERY_HIT_SELECTOR_BASE, GALLERY_HIT_SWITCH_CG,
    GALLERY_HIT_SWITCH_MUSIC, GALLERY_HIT_SWITCH_SCENE, GALLERY_HIT_SWITCH_TITLE, GalleryKind,
};
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::music::{MUSIC_HIT_ROW_BASE, MusicScreen};
use kaguya_native::title::TitlePack;
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDL_BUTTON_RIGHT, SDLK_DOWN, SDLK_ESCAPE, SDLK_LCTRL,
    SDLK_LEFT, SDLK_RETURN, SDLK_RIGHT, SDLK_TAB, Sdl, SyntheticSDL3,
};
use kaguya_native::ui_pack::UiPack;
use serde_json::json;

// Files table. Indices 4 and 5 are sounds, so no startup script is found there.
const S: i32 = 1;
const M1: i32 = 2;
const MG: i32 = 3;
const E1: i32 = 4;
const EFFECT_CHANNEL: u8 = 1;
const G1: i32 = 0;
const G2: i32 = 1;
const AT_G1: i16 = 10;
/// Offset of a script's first instruction.
const START: i32 = 0x10;
const SDLK_A: u32 = b'a' as u32;
const SDLK_S: u32 = b's' as u32;

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn update(group: i32) -> Vec<u8> {
    instruction(0x06, &concat(&[i32le(group), i32le(-1), vec![0]]))
}

fn music(file: i32) -> Vec<u8> {
    instruction(0x0A, &i32le(file))
}

fn sound(channel: u8, file: i32) -> Vec<u8> {
    instruction(0x09, &concat(&[vec![channel], i32le(file)]))
}

/// The eight words of a text or choice line: command, layer group, music,
/// character loop, effect loop, unused, motion, unused.
fn words(command: i32, group: i32, music: i32, effect: i32) -> Vec<u8> {
    [command, group, music, -1, effect, -1, -1, 1]
        .iter()
        .flat_map(|w| i32le(*w))
        .collect()
}

/// Line "a" (0) or "b" (1) on group G1 without sounds.
fn text(command: i32) -> Vec<u8> {
    instruction(0x07, &words(command, G1, -1, -1))
}

fn choice() -> Vec<u8> {
    instruction(
        0x08,
        &concat(&[vec![0xFF, 2], i32le(0), i32le(1), words(2, G1, -1, -1)]),
    )
}

/// Jump to `target` if variable 0 is not zero.
fn branch_if_second(target: u32) -> Vec<u8> {
    instruction(0x0E, &concat(&[vec![0], u16le(0), u32le(target)]))
}

fn register() -> Vec<u8> {
    instruction(0x16, &u16le(0))
}

fn end() -> Vec<u8> {
    instruction(0x04, b"")
}

/// `06 G1, T(a), 16, 06 G2, 0A -1, T(b), 04`
fn plain_scene() -> Vec<Vec<u8>> {
    vec![
        update(G1),
        text(0),
        register(),
        update(G2),
        music(-1),
        instruction(0x07, &words(1, G2, -1, -1)),
        end(),
    ]
}

fn script(instructions: &[Vec<u8>]) -> Vec<u8> {
    let group = |x: i16| vec![layer_record_0e(0, 0, 0, x, 0, 0, b"\xff\0")];
    build_script(instructions, 3, None, &[group(AT_G1), group(20)], b"")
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

struct Fixture {
    _tmp: TempDir,
    dir: PathBuf,
    saves: PathBuf,
}

/// A game whose scene gallery has one item in each of two character tabs,
/// both replaying script S from its start.
fn fixture(scene: &[Vec<u8>]) -> Fixture {
    fixture_sized(scene, (640, 360))
}

fn fixture_sized(scene: &[Vec<u8>], screen: (u32, u32)) -> Fixture {
    fixture_with(scene, screen, Vec::new())
}

fn fixture_with(scene: &[Vec<u8>], screen: (u32, u32), art: Vec<AssetSpec>) -> Fixture {
    let tmp = TempDir::new("scene_replay");
    let dir = tmp.path.join("game");
    let mut params = ParamsSpec::new((5, 8));
    params.screen = screen;
    // Eight words per text and choice line.
    params.character_loop_channels = 1;
    params.effect_loop_channels = 2;
    params.one_shot_channels = 1;
    params.voice_channels = 1;
    let files = [
        "main.scr", "s.scr", "m1.bgm", "mg.bgm", "e1.sed", "mt.bgm", "m5.bgm",
    ];
    params.file_table = files.iter().map(|f| FileSpec::Plain((*f).into())).collect();
    params.scene_names = vec!["label".into()];
    params.named_positions = vec![("label".into(), S, START)];
    params.scene_gallery = ["tab1", "tab2"]
        .iter()
        .map(|name| SceneRegSpec {
            name: (*name).into(),
            items: vec![(format!("{name}_item"), "label".into(), Some(1))],
        })
        .collect();
    params.picture_gallery = vec![CgSpec {
        name: "tab1".into(),
        items: vec![("cg".into(), (0, 0), 0)],
    }];
    let story = [
        update(G1),
        text(0),
        register(),
        text(1),
        set_inst(7, 1),
        end(),
    ];
    let mut assets = vec![
        AssetSpec::new("scr", "main.scr", &script(&story)),
        AssetSpec::new("scr", "s.scr", &script(scene)),
        AssetSpec::new("voice", "v.ogg", &wav()),
    ];
    for name in &files[2..] {
        let (stem, archive) = name.split_once('.').unwrap();
        assets.push(AssetSpec::new(archive, &format!("{stem}.ogg"), &wav()));
    }
    let mut line_a = MessageItem::text("a");
    line_a.voices = vec!["v".into()];
    let mut message = MessageBuilder::default();
    message.messages = vec![line_a, MessageItem::text("b"), MessageItem::text("which")];
    message.choices = vec![cp932("One"), cp932("Two")];
    message.commands = vec![(-1, vec![0]), (-1, vec![1]), (-1, vec![2])];
    assets.extend(art);
    write_game_dir(&dir, &params, &message, &assets);
    let saves = tmp.path.join("save");
    Fixture {
        _tmp: tmp,
        dir,
        saves,
    }
}

fn gallery_pack() -> UiPack {
    UiPack::from_value(&json!({
        "schema_version": 1,
        "gallery": {"config": {"bgm_ref": "mg"}},
        "music": {"tracks": [{"bgm_ref": "m5"}, {"bgm_ref": "mg"}, {"bgm_ref": "mt"}]}
    }))
    .unwrap()
}

fn headless(game: &Fixture, script: &str) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        &game.dir,
        StartupOptions {
            script_spec: Some(script.into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn app_with(game: &Fixture, pack: Option<UiPack>, title: bool) -> InteractiveApp {
    app_titled(game, pack, title, None)
}

fn app_titled(
    game: &Fixture,
    pack: Option<UiPack>,
    title: bool,
    title_pack: Option<TitlePack>,
) -> InteractiveApp {
    let runtime = headless(game, "main.scr");
    let params = &runtime.vm.game.params;
    let size = (params.screen_width as i32, params.screen_height as i32);
    let mut app = InteractiveApp::new(
        runtime,
        Sdl::new(SyntheticSDL3::new(size)),
        PlayOptions {
            audio: true,
            font: false,
            window_size: Some(size),
            save_dir: Some(game.saves.to_string_lossy().into_owned()),
            config_enabled: false,
            show_title_menu: title,
            ui_pack: pack,
            title_pack,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    for tab in ["tab1", "tab2"] {
        app.config.gallery_unlocks.set_unlocked(
            GalleryKind::Scene,
            tab,
            &format!("{tab}_item"),
            true,
        );
    }
    app
}

fn app(game: &Fixture) -> InteractiveApp {
    app_with(game, Some(gallery_pack()), true)
}

/// The title and the galleries change with two wipes; let them finish.
fn settle(app: &mut InteractiveApp) {
    while matches!(
        app.replay_stage(),
        Some(ReplayStage::CloseScreen | ReplayStage::OpenScreen)
    ) {
        app.logic_tick();
    }
}

fn menu_command(app: &mut InteractiveApp, command: MenuCommand) {
    app.handle_menu_command(command);
    settle(app);
}

/// One update followed by a drawn frame, as the program's loop does.
fn step(app: &mut InteractiveApp) -> FrameBuffer {
    app.logic_tick();
    app.present_frame().unwrap()
}

fn click(app: &mut InteractiveApp, button: u32, x: i32, y: i32) {
    for down in [true, false] {
        app.handle_event(&InputEvent::mouse_button(
            down, button, x as f32, y as f32, None,
        ));
    }
    settle(app);
}

fn click_gallery(app: &mut InteractiveApp, id: i32) {
    app.present_frame().unwrap();
    let rect = app
        .last_gallery_hits
        .iter()
        .find(|hit| hit.index == id)
        .unwrap_or_else(|| panic!("no gallery hit {id}: {:?}", app.last_gallery_hits))
        .rect;
    click(
        app,
        SDL_BUTTON_LEFT,
        rect.x + rect.width / 2,
        rect.y + rect.height / 2,
    );
}

fn open_scene_gallery(app: &mut InteractiveApp) {
    menu_command(app, MenuCommand::ReplayMode);
    assert!(app.gallery_active);
    assert_eq!(app.gallery_view.kind, GalleryKind::Scene);
}

fn run_until(app: &mut InteractiveApp, done: impl Fn(&InteractiveApp) -> bool) {
    for _ in 0..600 {
        if done(app) {
            return;
        }
        app.logic_tick();
    }
    panic!("condition not reached; stage {:?}", app.replay_stage());
}

/// Click the item and wait until the scene shows its first line.
fn start_replay(app: &mut InteractiveApp) {
    click_gallery(app, GALLERY_HIT_CELL_BASE);
    run_until(app, |app| {
        app.replay_stage().is_none() && (app.waiting_text || app.menu_waiting)
    });
    assert!(app.scene_replay_running());
}

fn replaying(scene: &[Vec<u8>]) -> (Fixture, InteractiveApp) {
    let game = fixture(scene);
    let mut app = app(&game);
    open_scene_gallery(&mut app);
    start_replay(&mut app);
    (game, app)
}

fn line(app: &InteractiveApp) -> Option<String> {
    let text = app.runtime.vm.current_text.as_ref()?;
    text.get("text")?.as_str().map(str::to_string)
}

fn layer_x(app: &InteractiveApp) -> Vec<i16> {
    app.runtime.vm.layer_state.values().map(|r| r.x).collect()
}

/// Finish the line and leave it.
fn advance(app: &mut InteractiveApp) {
    run_until(app, |app| app.waiting_text && !app.text_revealing());
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    app.handle_event(&InputEvent::keyup(SDLK_RETURN));
}

/// Channels that sound: (voice, effect loop, music).
fn audible(app: &InteractiveApp) -> (bool, bool, Option<String>) {
    let player = app.audio_player.as_ref().expect("audio player");
    let keys = player.active_keys();
    let voice = keys
        .iter()
        .any(|k| matches!(k, ChannelKey::Voice | ChannelKey::VoiceSlot(_)));
    let effect = keys.iter().any(|k| matches!(k, ChannelKey::Se(_, _)));
    (voice, effect, player.bgm_stored_filename())
}

fn brightness(frame: &FrameBuffer) -> u64 {
    frame
        .rgba
        .chunks_exact(4)
        .map(|p| u64::from(p[0]) + u64::from(p[1]) + u64::from(p[2]))
        .sum()
}

fn line_b_was_shown(app: &InteractiveApp) -> bool {
    app.runtime
        .events()
        .iter()
        .any(|e| e.kind == "text" && e.data.get("text") == Some(&json!("b")))
}

/// Run from the running scene back to the settled gallery.
fn finish_end(app: &mut InteractiveApp) {
    run_until(app, |app| app.gallery_active && app.replay_stage().is_none());
}

/// The start button closes the title with a wipe before the new game begins.
fn finish_title_wipe(app: &mut InteractiveApp) {
    while app.title_menu_active && app.title_closing_transition_remaining > 0 {
        app.logic_tick();
    }
}

#[test]
fn replay_ends_at_0x16_with_fade_and_wipe() {
    // 64 pixel bands are specified for a 1280 pixel wide screen.
    let game = fixture_sized(&plain_scene(), (1280, 720));
    let mut app = app(&game);
    open_scene_gallery(&mut app);
    start_replay(&mut app);
    assert_eq!(line(&app).as_deref(), Some("a"));
    assert_eq!(layer_x(&app), [AT_G1]);

    run_until(&mut app, |app| !app.text_revealing());
    let before = brightness(&app.present_frame().unwrap());
    advance(&mut app);
    run_until(&mut app, |app| app.replay_stage() == Some(ReplayStage::LeaveScene));
    // The fade starts from what was on screen.
    assert_eq!(brightness(&app.present_frame().unwrap()), before);
    // A cross-fade to black of 16 updates.
    let mut last = before;
    for _ in 1..REPLAY_FADE_FRAMES {
        let frame = step(&mut app);
        assert_eq!(app.replay_stage(), Some(ReplayStage::LeaveScene));
        assert!(brightness(&frame) <= last);
        last = brightness(&frame);
        // Input during the transition triggers nothing.
        click(&mut app, SDL_BUTTON_LEFT, 320, 150);
        click(&mut app, SDL_BUTTON_RIGHT, 320, 150);
        app.handle_event(&InputEvent::keydown(SDLK_TAB));
        app.handle_event(&InputEvent::keyup(SDLK_TAB));
        assert!(!app.system_active);
    }
    assert!(last < before / 8);

    // The wipe starts from black and uncovers 64 pixel bands left to right.
    let black = step(&mut app);
    assert_eq!(app.replay_stage(), Some(ReplayStage::RevealGallery));
    assert!(app.gallery_active);
    assert_eq!(brightness(&black), 0);
    let mut frames = Vec::new();
    for _ in 1..REPLAY_WIPE_FRAMES {
        frames.push(step(&mut app));
        click(&mut app, SDL_BUTTON_LEFT, 320, 150);
    }
    let gallery = step(&mut app);
    assert_eq!(app.replay_stage(), None);
    for (index, frame) in frames.iter().enumerate() {
        let elapsed = index as i32 + 1;
        let shown = (64 * elapsed + REPLAY_WIPE_FRAMES - 1) / REPLAY_WIPE_FRAMES;
        for x in 0..1280 {
            for y in [5, 200, 500, 715] {
                let at = ((y * 1280 + x) * 4) as usize;
                let expected: &[u8] = if x % 64 < shown {
                    &gallery.rgba[at..at + 3]
                } else {
                    &[0, 0, 0]
                };
                assert_eq!(&frame.rgba[at..at + 3], expected, "x={x} y={y} k={elapsed}");
            }
        }
    }

    // Nothing after the 0x16 ever happened.
    assert!(!line_b_was_shown(&app));
    assert_eq!(app.gallery_view.scene_error, None);
    assert_eq!(app.gallery_view.status_message, None);
    assert_eq!(app.error, None);
    assert!(
        !app.runtime
            .diagnostics()
            .iter()
            .any(|d| d.message.contains("end instruction"))
    );
}

#[test]
fn the_start_fades_out_the_gallery_and_in_the_scene() {
    let game = fixture(&plain_scene());
    let mut app = app(&game);
    open_scene_gallery(&mut app);
    let gallery = brightness(&app.present_frame().unwrap());
    click_gallery(&mut app, GALLERY_HIT_CELL_BASE);
    let mut last = gallery;
    for _ in 1..REPLAY_FADE_FRAMES {
        let frame = step(&mut app);
        assert_eq!(app.replay_stage(), Some(ReplayStage::LeaveGallery));
        assert!(app.gallery_active);
        assert!(brightness(&frame) <= last);
        last = brightness(&frame);
        app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
        click(&mut app, SDL_BUTTON_LEFT, 320, 150);
        assert!(app.gallery_active);
    }
    assert!(last < gallery / 8);
    let first = step(&mut app);
    assert_eq!(app.replay_stage(), Some(ReplayStage::EnterScene));
    assert_eq!(brightness(&first), 0);
    for _ in 1..REPLAY_FADE_FRAMES {
        step(&mut app);
        assert_eq!(app.replay_stage(), Some(ReplayStage::EnterScene));
        app.handle_event(&InputEvent::keydown(SDLK_RETURN));
        app.handle_event(&InputEvent::keyup(SDLK_RETURN));
    }
    let scene = step(&mut app);
    assert_eq!(app.replay_stage(), None);
    assert!(brightness(&scene) > 0);
    assert_eq!(line(&app).as_deref(), Some("a"));
}

#[test]
fn ctrl_completes_the_transitions_at_once() {
    let game = fixture(&plain_scene());
    let mut app = app(&game);
    open_scene_gallery(&mut app);
    click_gallery(&mut app, GALLERY_HIT_CELL_BASE);
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    step(&mut app);
    assert_eq!(app.replay_stage(), Some(ReplayStage::EnterScene));
    step(&mut app);
    assert_eq!(app.replay_stage(), None);
    // Ctrl also passes the line; the end completes just as quickly.
    for _ in 0..8 {
        step(&mut app);
    }
    assert!(app.gallery_active);
    assert_eq!(app.replay_stage(), None);
    assert!(!line_b_was_shown(&app));
}

#[test]
fn a_story_registers_and_goes_on() {
    let game = fixture(&plain_scene());
    let mut app = app_with(&game, Some(gallery_pack()), false);
    assert_eq!(app.runtime.vm.vars.get(5).unwrap(), 0);
    advance(&mut app);
    run_until(&mut app, |app| app.waiting_text);
    assert_eq!(line(&app).as_deref(), Some("b"));
    assert_eq!(app.runtime.vm.registered_scenes.len(), 1);
    assert_eq!(app.replay_stage(), None);
    assert!(!app.gallery_active);

    let mut headless = headless(&game, "s.scr");
    for _ in 0..3 {
        headless.vm.step();
    }
    let step = headless.vm.step();
    assert_eq!(step.scene_end, None);
}

fn sounding_scene() -> Vec<Vec<u8>> {
    vec![
        update(G1),
        music(M1),
        sound(EFFECT_CHANNEL, E1),
        instruction(0x07, &words(0, G1, M1, E1)),
        register(),
        text(1),
        end(),
    ]
}

#[test]
fn sounds_go_on_during_the_fade_then_the_gallery_track_plays() {
    let (_game, mut app) = replaying(&sounding_scene());
    let in_scene = (true, true, Some("m1.ogg".to_string()));
    assert_eq!(audible(&app), in_scene);
    advance(&mut app);
    run_until(&mut app, |app| app.replay_stage() == Some(ReplayStage::LeaveScene));
    for _ in 1..REPLAY_FADE_FRAMES {
        assert_eq!(audible(&app), in_scene);
        step(&mut app);
    }
    step(&mut app);
    let in_gallery = (false, false, Some("mg.ogg".to_string()));
    assert_eq!(audible(&app), in_gallery);
    finish_end(&mut app);
    assert_eq!(audible(&app), in_gallery);
}

#[test]
fn the_gallery_track_is_not_restarted_after_a_replay() {
    // The scene already plays the gallery's track.
    let (_game, mut app) = replaying(&[
        update(G1),
        music(MG),
        instruction(0x07, &words(0, G1, MG, -1)),
        register(),
        end(),
    ]);
    advance(&mut app);
    finish_end(&mut app);
    assert_eq!(audible(&app).2.as_deref(), Some("mg.ogg"));
    // The sibling CG gallery, if the game has one, and the title.
    app.present_frame().unwrap();
    if app
        .last_gallery_hits
        .iter()
        .any(|h| h.index == GALLERY_HIT_SWITCH_CG)
        && app.gallery_has_groups(GalleryKind::Cg)
    {
        click_gallery(&mut app, GALLERY_HIT_SWITCH_CG);
        assert_eq!(audible(&app).2.as_deref(), Some("mg.ogg"));
    }
    click_gallery(&mut app, GALLERY_HIT_SWITCH_TITLE);
    assert!(app.title_menu_active);
    // No title track is known, so the gallery track goes on.
    assert_eq!(audible(&app).2.as_deref(), Some("mg.ogg"));
}

#[test]
fn without_title_data_the_gallery_is_silent() {
    let game = fixture(&sounding_scene());
    let mut app = app_with(&game, None, true);
    open_scene_gallery(&mut app);
    start_replay(&mut app);
    advance(&mut app);
    finish_end(&mut app);
    assert_eq!(audible(&app), (false, false, None));
}

#[test]
fn the_same_character_tab_returns() {
    let game = fixture(&plain_scene());
    let mut app = app(&game);
    open_scene_gallery(&mut app);
    click_gallery(&mut app, GALLERY_HIT_SELECTOR_BASE + 1);
    assert_eq!(app.gallery_view.selected_group, 1);
    start_replay(&mut app);
    advance(&mut app);
    finish_end(&mut app);
    assert_eq!(app.gallery_view.selected_group, 1);
    assert_eq!(app.gallery_view.kind, GalleryKind::Scene);
}

fn save_files(game: &Fixture) -> Vec<(String, Vec<u8>)> {
    let mut files: Vec<_> = fs::read_dir(&game.saves)
        .map(|entries| {
            entries
                .flatten()
                .filter(|e| e.path().is_file())
                .map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    (name, fs::read(e.path()).unwrap())
                })
                .filter(|(name, _)| name != "native_config.json" && name != "unread.ini")
                .collect()
        })
        .unwrap_or_default();
    files.sort();
    files
}

#[test]
fn a_choice_waits_saves_nothing_and_ends_at_its_own_0x16() {
    let head = vec![update(G1), choice()];
    // Branch 0 shows "a", branch 1 shows "b"; each has its own 0x16.
    let first = vec![text(0), register(), text(1), end()];
    let second = vec![text(1), register(), text(0), end()];
    let offset: usize = START as usize
        + head.iter().chain(&first).map(Vec::len).sum::<usize>()
        + branch_if_second(0).len();
    let mut scene = head;
    scene.push(branch_if_second(offset as u32));
    scene.extend(first);
    scene.extend(second);

    let (game, mut app) = replaying(&scene);
    assert!(app.menu_waiting);
    for _ in 0..60 {
        step(&mut app);
    }
    assert!(app.runtime.vm.current_menu.is_some());
    assert_eq!(save_files(&game), []);
    for key in [SDLK_DOWN, SDLK_DOWN, SDLK_RETURN] {
        app.handle_event(&InputEvent::keydown(key));
        app.handle_event(&InputEvent::keyup(key));
    }
    run_until(&mut app, |app| app.waiting_text);
    assert_eq!(app.runtime.vm.vars.get(0).unwrap(), 1);
    assert_eq!(line(&app).as_deref(), Some("b"));
    advance(&mut app);
    finish_end(&mut app);
    assert_eq!(app.gallery_view.scene_error, None);
    assert_eq!(save_files(&game), []);
}

#[test]
fn auto_or_skip_is_off_after_the_end_and_at_the_next_replay() {
    for key in [SDLK_A, SDLK_S] {
        let (_game, mut app) = replaying(&plain_scene());
        app.handle_event(&InputEvent::keydown(key));
        app.handle_event(&InputEvent::keyup(key));
        assert!(app.auto_mode || app.skip_mode);
        // Auto and skip leave the line by themselves, or the player does.
        for _ in 0..400 {
            if app.replay_stage().is_some() {
                break;
            }
            step(&mut app);
        }
        if app.replay_stage().is_none() {
            advance(&mut app);
        }
        finish_end(&mut app);
        assert!(!app.auto_mode && !app.skip_mode);
        let steps = app.runtime.steps;
        let view = app.gallery_view.clone();
        for _ in 0..200 {
            step(&mut app);
        }
        assert!(app.gallery_active);
        assert_eq!(app.runtime.steps, steps);
        assert_eq!(app.gallery_view.selected_group, view.selected_group);

        start_replay(&mut app);
        assert!(!app.auto_mode && !app.skip_mode);
        assert!(!app.runtime.auto_mode_flag() && !app.runtime.skip_mode_flag());
    }
}

/// The ninth command-strip button.
fn click_stop_button(app: &mut InteractiveApp) {
    app.command_strip_active = true;
    app.present_frame().unwrap();
    let hit = app
        .last_command_strip_hits
        .iter()
        .find(|hit| hit.index == 9)
        .expect("command strip")
        .rect;
    // Pointer movement lets the click lock of the screen change run out.
    for _ in 0..6 {
        app.handle_event(&InputEvent {
            kind: "mousemotion".into(),
            x: Some((hit.x + hit.width / 2) as f32),
            y: Some((hit.y + hit.height / 2) as f32),
            ..InputEvent::default()
        });
    }
    click(
        app,
        SDL_BUTTON_LEFT,
        hit.x + hit.width / 2,
        hit.y + hit.height / 2,
    );
}

fn assert_stopped_like_the_end(app: &mut InteractiveApp) {
    assert_eq!(app.replay_stage(), Some(ReplayStage::LeaveScene));
    assert!(!app.title_return_confirm_active);
    let in_scene = (true, true, Some("m1.ogg".to_string()));
    for _ in 1..REPLAY_FADE_FRAMES {
        assert_eq!(audible(app), in_scene);
        step(app);
    }
    step(app);
    assert_eq!(app.replay_stage(), Some(ReplayStage::RevealGallery));
    finish_end(app);
    assert_eq!(audible(app), (false, false, Some("mg.ogg".to_string())));
    assert_eq!(app.gallery_view.kind, GalleryKind::Scene);
    assert_eq!(app.gallery_view.scene_error, None);
    assert!(!line_b_was_shown(app));
}

#[test]
fn the_stop_button_ends_the_replay_mid_line() {
    let (_game, mut app) = replaying(&sounding_scene());
    step(&mut app);
    click_stop_button(&mut app);
    assert_stopped_like_the_end(&mut app);
}

#[test]
fn the_system_menu_item_stops_the_replay() {
    let (_game, mut app) = replaying(&sounding_scene());
    app.handle_event(&InputEvent::keydown(SDLK_TAB));
    assert!(app.system_active);
    assert_eq!(
        app.system_menu_options(),
        [
            "Config",
            "Backlog",
            "Auto: OFF",
            "Skip: OFF",
            "Voice replay",
            "Hide window",
            "Stop scene replay",
            "Resume",
        ]
    );
    for _ in 0..6 {
        app.handle_event(&InputEvent::keydown(SDLK_DOWN));
        app.handle_event(&InputEvent::keyup(SDLK_DOWN));
    }
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(!app.system_active);
    assert_stopped_like_the_end(&mut app);
}

#[test]
fn right_click_and_esc_do_not_end_the_replay() {
    let (_game, mut app) = replaying(&plain_scene());
    click(&mut app, SDL_BUTTON_RIGHT, 320, 150);
    step(&mut app);
    // Their in-story meaning: hide the window, and bring it back.
    click(&mut app, SDL_BUTTON_LEFT, 320, 150);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.handle_event(&InputEvent::keyup(SDLK_ESCAPE));
    step(&mut app);
    app.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    app.handle_event(&InputEvent::keyup(SDLK_ESCAPE));
    for _ in 0..40 {
        step(&mut app);
    }
    assert!(app.scene_replay_running());
    assert_eq!(app.replay_stage(), None);
    assert_eq!(line(&app).as_deref(), Some("a"));
    assert!(!app.gallery_active);
}

#[test]
fn save_load_and_likability_are_unavailable() {
    let (game, mut app) = replaying(&plain_scene());
    assert!(!app.quick_save());
    assert!(!app.quick_load());
    app.command_strip_active = true;
    for slot in [0, 1, 2, 3, 8] {
        app.command_strip_activate(slot);
        assert!(!app.system_active && !app.likability_active, "slot {slot}");
    }
    app.open_likability_screen();
    assert!(!app.likability_active);
    for message in [MenuCommand::CgMode, MenuCommand::ReplayMode, MenuCommand::MusicMode, MenuCommand::Title] {
        menu_command(&mut app, message);
        assert!(app.scene_replay_running() && !app.gallery_active);
    }
    assert_eq!(save_files(&game), []);
}

#[test]
fn a_script_end_without_0x16_shows_an_error_then_the_title() {
    let (_game, mut app) = replaying(&[update(G1), text(0), end()]);
    advance(&mut app);
    run_until(&mut app, |app| app.replay_script_error().is_some());
    assert_eq!(app.replay_script_error(), Some("s.scr"));
    for _ in 0..30 {
        step(&mut app);
    }
    assert!(!app.title_menu_active && !app.gallery_active);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    assert!(app.title_menu_active);
    assert!(!app.gallery_active);
    assert_eq!(app.replay_script_error(), None);
    assert_eq!(app.runtime.vm.vars.get(5).unwrap(), 0);
}

#[test]
fn another_end_action_value_goes_to_the_title_without_a_message() {
    let (_game, mut app) = replaying(&[update(G1), text(0), set_inst(7, 1), end()]);
    advance(&mut app);
    run_until(&mut app, |app| app.title_menu_active);
    assert_eq!(app.replay_script_error(), None);
    assert!(!app.gallery_active);
}

#[test]
fn no_variable_carries_over_into_a_new_game() {
    let (_game, mut app) = replaying(&plain_scene());
    app.runtime.vm.vars.set(200, 7).unwrap();
    app.runtime.vm.vars.set(511, -3).unwrap();
    advance(&mut app);
    finish_end(&mut app);
    let count = app.runtime.vm.vars.values.len();
    assert!(count >= 512);
    assert_eq!(app.runtime.vm.vars.values, vec![0; count]);
    assert!(app.runtime.vm.registered_scenes.is_empty());

    click_gallery(&mut app, GALLERY_HIT_SWITCH_TITLE);
    assert!(app.title_menu_active);
    for _ in 0..20 {
        step(&mut app);
    }
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    finish_title_wipe(&mut app);
    assert!(!app.title_menu_active);
    run_until(&mut app, |app| app.waiting_text);
    for index in [5, 200, 511] {
        assert_eq!(app.runtime.vm.vars.get(index).unwrap(), 0, "variable {index}");
    }
}

#[test]
fn a_headless_replay_ends_at_0x16_with_its_own_reason() {
    let game = fixture(&plain_scene());
    let mut runtime = headless(&game, "s.scr");
    runtime.vm.vars.set(5, 1).unwrap();
    runtime.auto_menu_choice = Some(0);
    let mut reason = runtime.run(1, None).unwrap().reason;
    for _ in 0..50 {
        if reason == "scene_replay_end" {
            break;
        }
        reason = runtime.run(1000, None).unwrap().reason;
    }
    let result = runtime.run(1, None).unwrap();
    assert_eq!(reason, "scene_replay_end", "{result:?}");
}

#[test]
fn variable_5_is_zero_after_loading_a_save_made_during_a_replay() {
    let game = fixture(&plain_scene());
    let mut saved = headless(&game, "main.scr");
    saved.vm.step();
    saved.vm.vars.set(5, 1).unwrap();
    saved.vm.vars.set(200, 9).unwrap();
    let path = game.dir.join("state.json");
    saved.save_state(&path).unwrap();
    let mut loaded = headless(&game, "main.scr");
    loaded.load_state(&path).unwrap();
    assert_eq!(loaded.vm.vars.get(5).unwrap(), 0);
    assert_eq!(loaded.vm.vars.get(200).unwrap(), 9);
    // The story goes on past its 0x16.
    let result = loaded.run(1000, None).unwrap();
    assert_ne!(result.reason, "scene_replay_end");
}

#[test]
fn variable_5_is_zero_after_loading_an_original_format_save() {
    let game = fixture(&plain_scene());
    let mut vars = [0i32; 512];
    vars[5] = 1;
    vars[200] = 9;
    // Save point 0 of main.scr is its first text line, after the layer update.
    vars[54] = START + update(G1).len() as i32;
    let dat = OriginalSaveDat::from_text([7; 32], 1, "t", "", 0, 0, &vars, vec![]).unwrap();
    let mut runtime = headless(&game, "main.scr");
    runtime
        .load_original_save_dat(&dat, SlotFamily::Quick)
        .unwrap();
    assert_eq!(runtime.vm.vars.get(5).unwrap(), 0);
    assert_eq!(runtime.vm.vars.get(200).unwrap(), 9);
}

/// Solid positioned art of one command-strip state.
fn strip_art(name: &str, x: i32, y: i32, w: u32, h: u32, color: [u8; 4]) -> AssetSpec {
    let rows: Vec<Vec<[u8; 4]>> = vec![vec![color; w as usize]; h as usize];
    AssetSpec::new("vrm", name, &build_ap2(x, y, w, h, &rows, 24, b""))
}

#[test]
fn the_stop_button_uses_the_named_art_only_in_a_replay() {
    const TITLE: [u8; 4] = [10, 200, 10, 255];
    const STOP: [u8; 4] = [200, 10, 10, 255];
    let game = fixture_with(
        &plain_scene(),
        (1280, 720),
        vec![
            strip_art("made_title.ap2", 1145, 695, 49, 19, TITLE),
            strip_art("made_stop.ap2", 1146, 695, 45, 19, STOP),
        ],
    );
    let pack = UiPack::from_value(&json!({
        "schema_version": 1,
        "selection": {"assets": {"command_strip": {"buttons": {
            "stop": {"on": "made_stop.ap2"}
        }}}}
    }))
    .unwrap();
    let pixel = |app: &mut InteractiveApp| {
        app.command_strip_active = true;
        let frame = app.present_frame().unwrap();
        let at = (705 * 1280 + 1160) * 4;
        [frame.rgba[at], frame.rgba[at + 1], frame.rgba[at + 2]]
    };

    let mut story = app_with(&game, Some(pack.clone()), false);
    run_until(&mut story, |app| app.waiting_text);
    assert_eq!(pixel(&mut story), [TITLE[0], TITLE[1], TITLE[2]]);

    let mut replay = app_with(&game, Some(pack), true);
    open_scene_gallery(&mut replay);
    start_replay(&mut replay);
    assert_eq!(pixel(&mut replay), [STOP[0], STOP[1], STOP[2]]);
}

// -- Music of the title screen and the galleries -----------------------------

const CG_MODE: MenuCommand = MenuCommand::CgMode;
const SCENE_MODE: MenuCommand = MenuCommand::ReplayMode;
const MUSIC_MODE: MenuCommand = MenuCommand::MusicMode;
const TITLE_COMMAND: MenuCommand = MenuCommand::Title;

fn title_pack(reference: &str) -> TitlePack {
    TitlePack::from_value(&json!({"schema_version": 1, "title": {"bgm_ref": reference}}))
        .unwrap()
}

fn music_app(game: &Fixture) -> InteractiveApp {
    let title = Some(title_pack("mt"));
    let mut app = app_titled(game, Some(gallery_pack()), true, title);
    // New games start without the name dialog.
    app.player_profile.name_registration_skip = true;
    app
}

fn playing(app: &InteractiveApp) -> Option<String> {
    app.audio_player.as_ref().unwrap().bgm_stored_filename()
}

/// Play for `seconds`; the last sample rises with the track's position.
fn listen(app: &mut InteractiveApp, seconds: f64) -> i16 {
    let pcm = app.update_audio(Some((seconds * 44_100.0) as usize));
    let tail = &pcm[pcm.len() - 2..];
    i16::from_le_bytes([tail[0], tail[1]])
}

/// The level near the start of a track.
const FROM_START: i16 = 520;

#[track_caller]
fn assert_starts(app: &mut InteractiveApp, track: &str) {
    assert_eq!(playing(app).as_deref(), Some(track));
    let level = listen(app, 0.01);
    assert!(level <= FROM_START, "{track} did not start over: {level}");
}

/// The track goes on from `level`; returns where it is now.
#[track_caller]
fn assert_goes_on(app: &mut InteractiveApp, track: &str, level: i16) -> i16 {
    assert_eq!(playing(app).as_deref(), Some(track));
    let now = listen(app, 0.01);
    assert!(now >= level, "{track} restarted: {now} < {level}");
    now
}

#[track_caller]
fn assert_silent(app: &InteractiveApp) {
    assert_eq!(playing(app), None);
    assert_eq!(app.runtime.vm.audio_state.bgm, None);
}

fn pick(app: &mut InteractiveApp, stem: &str) {
    app.present_frame().unwrap();
    let screen = MusicScreen::build(app.runtime.game(), app.ui_pack.as_ref());
    let row = screen
        .tracks
        .iter()
        .position(|t| t.bgm_ref.to_lowercase().starts_with(stem))
        .unwrap_or_else(|| panic!("no track {stem}: {:?}", screen.tracks));
    let id = MUSIC_HIT_ROW_BASE + row as i32;
    let rect = app
        .last_music_hits
        .iter()
        .find(|hit| hit.index == id)
        .expect("track row")
        .rect;
    click(app, SDL_BUTTON_LEFT, rect.x + rect.width / 2, rect.y + rect.height / 2);
}

fn click_music_switch(app: &mut InteractiveApp, id: i32) {
    app.present_frame().unwrap();
    let rect = app
        .last_music_hits
        .iter()
        .find(|hit| hit.index == id)
        .expect("switch button")
        .rect;
    click(app, SDL_BUTTON_LEFT, rect.x + rect.width / 2, rect.y + rect.height / 2);
}

fn key(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown(key));
    app.handle_event(&InputEvent::keyup(key));
    settle(app);
}

#[test]
fn the_title_track_gives_way_to_the_gallery_track() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    assert_starts(&mut app, "mt.ogg");
    listen(&mut app, 2.0);
    open_scene_gallery(&mut app);
    assert_starts(&mut app, "mg.ogg");
}

#[test]
fn the_gallery_track_goes_on_between_galleries_tabs_and_pages() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    open_scene_gallery(&mut app);
    let mut level = listen(&mut app, 4.0);
    click_gallery(&mut app, GALLERY_HIT_SELECTOR_BASE + 1);
    level = assert_goes_on(&mut app, "mg.ogg", level);
    click_gallery(&mut app, GALLERY_HIT_SWITCH_CG);
    assert_eq!(app.gallery_view.kind, GalleryKind::Cg);
    level = assert_goes_on(&mut app, "mg.ogg", level);
    key(&mut app, SDLK_DOWN);
    menu_command(&mut app, SCENE_MODE);
    level = assert_goes_on(&mut app, "mg.ogg", level);
    menu_command(&mut app, CG_MODE);
    assert_goes_on(&mut app, "mg.ogg", level);
}

#[test]
fn the_music_gallery_is_silent_and_the_title_track_starts_over() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    listen(&mut app, 2.0);
    menu_command(&mut app, CG_MODE);
    menu_command(&mut app, MUSIC_MODE);
    assert!(app.music_gallery_active);
    assert_silent(&app);
    pick(&mut app, "m5");
    assert_starts(&mut app, "m5.ogg");
    click_music_switch(&mut app, GALLERY_HIT_SWITCH_TITLE);
    assert!(app.title_menu_active && !app.music_gallery_active);
    assert_starts(&mut app, "mt.ogg");
}

#[test]
fn the_gallery_track_replaces_the_picked_one() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    menu_command(&mut app, MUSIC_MODE);
    assert_silent(&app);
    pick(&mut app, "m5");
    click_music_switch(&mut app, GALLERY_HIT_SWITCH_SCENE);
    assert!(app.gallery_active);
    assert_starts(&mut app, "mg.ogg");

    // Picking the very track the next screen wants: it carries on.
    for (stem, track, button) in [
        ("mg", "mg.ogg", GALLERY_HIT_SWITCH_CG),
        ("mt", "mt.ogg", GALLERY_HIT_SWITCH_TITLE),
    ] {
        menu_command(&mut app, MUSIC_MODE);
        assert_silent(&app);
        pick(&mut app, stem);
        let level = listen(&mut app, 2.0);
        click_music_switch(&mut app, button);
        assert_goes_on(&mut app, track, level);
    }
}

#[test]
fn every_way_back_to_the_title_starts_the_title_track_over() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    let ways: [(MenuCommand, fn(&mut InteractiveApp)); 8] = [
        (SCENE_MODE, |app| key(app, SDLK_ESCAPE)),
        (CG_MODE, |app| click(app, SDL_BUTTON_RIGHT, 5, 5)),
        (SCENE_MODE, |app| click_gallery(app, GALLERY_HIT_SWITCH_TITLE)),
        (CG_MODE, |app| {
            menu_command(app, TITLE_COMMAND);
        }),
        (MUSIC_MODE, |app| key(app, SDLK_ESCAPE)),
        (MUSIC_MODE, |app| click(app, SDL_BUTTON_RIGHT, 5, 5)),
        (MUSIC_MODE, |app| {
            menu_command(app, TITLE_COMMAND);
        }),
        (MUSIC_MODE, |app| {
            menu_command(app, MenuCommand::MenuShow);
        }),
    ];
    for (mode, leave) in ways {
        app.system_active = false;
        listen(&mut app, 2.0);
        menu_command(&mut app, mode);
        app.present_frame().unwrap();
        leave(&mut app);
        assert!(app.title_menu_active);
        assert!(!app.gallery_active && !app.music_gallery_active);
        assert_starts(&mut app, "mt.ogg");
    }
}

#[test]
fn galleries_shown_after_a_replay_keep_the_same_routes() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    open_scene_gallery(&mut app);
    start_replay(&mut app);
    advance(&mut app);
    finish_end(&mut app);
    let level = listen(&mut app, 2.0);
    menu_command(&mut app, CG_MODE);
    assert_goes_on(&mut app, "mg.ogg", level);
    key(&mut app, SDLK_ESCAPE);
    assert!(app.title_menu_active);
    assert_starts(&mut app, "mt.ogg");
}

#[test]
fn either_spelling_of_a_track_is_the_same_track() {
    let game = fixture(&plain_scene());
    let title = Some(title_pack("mg.bgm"));
    let mut app = app_titled(&game, Some(gallery_pack()), true, title);
    let mut level = listen(&mut app, 2.0);
    open_scene_gallery(&mut app);
    level = assert_goes_on(&mut app, "mg.ogg", level);
    key(&mut app, SDLK_ESCAPE);
    assert_goes_on(&mut app, "mg.ogg", level);
}

#[test]
fn story_start_load_and_return_to_title() {
    let game = fixture(&plain_scene());
    // The start script has no music instruction.
    let mut app = music_app(&game);
    app.handle_event(&InputEvent::keydown(SDLK_RETURN));
    app.handle_event(&InputEvent::keyup(SDLK_RETURN));
    finish_title_wipe(&mut app);
    assert!(!app.title_menu_active);
    assert_silent(&app);

    // Galleries opened during the story leave its music alone.
    for mode in [SCENE_MODE, CG_MODE] {
        menu_command(&mut app, mode);
        assert_silent(&app);
        key(&mut app, SDLK_ESCAPE);
        assert_silent(&app);
    }

    menu_command(&mut app, TITLE_COMMAND);
    assert!(app.title_menu_active);
    assert_starts(&mut app, "mt.ogg");
}

#[test]
fn loading_from_the_title_restores_the_saved_music() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    key(&mut app, SDLK_RETURN);
    finish_title_wipe(&mut app);
    assert!(app.save_slot(1));
    menu_command(&mut app, TITLE_COMMAND);

    // A failed load leaves the title track where it was.
    let level = listen(&mut app, 2.0);
    assert!(!app.load_slot(9));
    app.system_active = false;
    assert_goes_on(&mut app, "mt.ogg", level);

    assert!(app.load_slot(1));
    assert!(!app.title_menu_active);
    assert_silent(&app);
}

#[test]
fn a_story_gallery_switched_to_the_title_gets_the_title_track() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    key(&mut app, SDLK_RETURN);
    menu_command(&mut app, SCENE_MODE);
    click_gallery(&mut app, GALLERY_HIT_SWITCH_TITLE);
    assert!(app.title_menu_active);
    assert_starts(&mut app, "mt.ogg");
}

#[test]
fn the_end_of_a_story_brings_the_title_track() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    key(&mut app, SDLK_RETURN);
    for _ in 0..600 {
        if app.title_menu_active {
            break;
        }
        if app.waiting_text && !app.text_revealing() {
            key(&mut app, SDLK_RETURN);
        }
        app.logic_tick();
    }
    assert!(app.title_menu_active);
    assert_starts(&mut app, "mt.ogg");
}

#[test]
fn a_replay_that_cannot_end_brings_the_title_track() {
    let game = fixture(&[update(G1), text(0), end()]);
    let mut app = music_app(&game);
    open_scene_gallery(&mut app);
    start_replay(&mut app);
    advance(&mut app);
    run_until(&mut app, |app| app.replay_script_error().is_some());
    key(&mut app, SDLK_RETURN);
    assert!(app.title_menu_active);
    assert_starts(&mut app, "mt.ogg");
}

#[test]
fn without_a_title_track_the_music_goes_on_at_the_title() {
    let game = fixture(&plain_scene());
    let mut app = app(&game);
    assert_silent(&app);
    menu_command(&mut app, MUSIC_MODE);
    pick(&mut app, "m5");
    let level = listen(&mut app, 2.0);
    key(&mut app, SDLK_ESCAPE);
    assert!(app.title_menu_active);
    assert_goes_on(&mut app, "m5.ogg", level);
}

#[test]
fn title_track_entry_is_validated() {
    let pack = title_pack(" bgm:mt.ogg ");
    assert_eq!(pack.title.bgm_ref.as_deref(), Some("bgm:mt.ogg"));
    assert!(pack.warnings.is_empty());
    for bad in [json!(""), json!(3)] {
        let pack = TitlePack::from_value(&json!({"title": {"bgm_ref": bad}})).unwrap();
        assert_eq!(pack.title.bgm_ref, None);
        assert_eq!(pack.warnings.len(), 1, "{:?}", pack.warnings);
    }
    let pack = TitlePack::from_value(&json!({"title": {}})).unwrap();
    assert!(pack.warnings.is_empty());
}

// -- Music named while muted -------------------------------------------------

fn set_music_muted(app: &mut InteractiveApp, muted: bool) {
    let mut settings = app.runtime.audio_settings.clone();
    settings.bgm_muted = Some(muted);
    app.runtime.set_audio_settings(settings.clone());
    app.audio_player.as_mut().unwrap().set_audio_settings(settings);
}

/// Open the settings, unmute there and leave them.
fn unmute_in_settings(app: &mut InteractiveApp) {
    app.open_system_page(SystemPage::Config, 0);
    set_music_muted(app, false);
    app.close_system_menu();
}

#[test]
fn closing_settings_starts_the_music_named_while_muted() {
    let line = instruction(0x07, &words(0, G1, M1, -1));
    let game = fixture(&[update(G1), music(M1), line, register(), end()]);

    let mut app = music_app(&game);
    // The music gallery is silent; go from there to the title.
    menu_command(&mut app, MUSIC_MODE);
    set_music_muted(&mut app, true);
    menu_command(&mut app, TITLE_COMMAND);
    assert_eq!(playing(&app), None);
    unmute_in_settings(&mut app);
    assert_starts(&mut app, "mt.ogg");
    // Music that plays is not restarted.
    let level = listen(&mut app, 2.0);
    unmute_in_settings(&mut app);
    assert_goes_on(&mut app, "mt.ogg", level);

    set_music_muted(&mut app, true);
    open_scene_gallery(&mut app);
    assert_eq!(playing(&app), None);
    unmute_in_settings(&mut app);
    assert_starts(&mut app, "mg.ogg");

    // The script's music instruction.
    let mut app = music_app(&game);
    open_scene_gallery(&mut app);
    set_music_muted(&mut app, true);
    start_replay(&mut app);
    assert_eq!(playing(&app), None);
    unmute_in_settings(&mut app);
    // The line's voice is mixed in, so only the track is checked.
    assert_eq!(playing(&app).as_deref(), Some("m1.ogg"));
}

#[test]
fn the_audio_switch_starts_the_screen_music_named_while_off() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    app.open_system_page(SystemPage::Config, 0);
    key(&mut app, SDLK_LEFT);
    app.close_system_menu();
    assert!(app.audio_player.is_none());
    menu_command(&mut app, TITLE_COMMAND);
    app.open_system_page(SystemPage::Config, 0);
    key(&mut app, SDLK_RIGHT);
    app.close_system_menu();
    assert_starts(&mut app, "mt.ogg");
}

// -- The wipes between the title and the galleries ---------------------------

/// Press `key` without waiting for what it starts.
fn press(app: &mut InteractiveApp, key: u32) {
    app.handle_event(&InputEvent::keydown(key));
    app.handle_event(&InputEvent::keyup(key));
}

fn mouse(app: &mut InteractiveApp, button: u32, at: (i32, i32)) {
    for down in [true, false] {
        app.handle_event(&InputEvent::mouse_button(
            down, button, at.0 as f32, at.1 as f32, None,
        ));
    }
}

fn centre_of(hits: &[kaguya_native::render::MenuHitRegion], id: i32) -> (i32, i32) {
    let rect = hits.iter().find(|h| h.index == id).expect("control").rect;
    (rect.x + rect.width / 2, rect.y + rect.height / 2)
}

/// Which of the title (0), picture gallery (1), scene gallery (2) and music
/// gallery (3) is the screen.
fn screen_of(app: &InteractiveApp) -> u8 {
    if app.music_gallery_active {
        3
    } else if app.gallery_active {
        if app.gallery_view.kind == GalleryKind::Cg { 1 } else { 2 }
    } else {
        assert!(app.title_menu_active);
        0
    }
}

/// Start a change with `leave` and follow it through both wipes.
#[track_caller]
fn follow(
    app: &mut InteractiveApp,
    to: u8,
    leave: impl FnOnce(&mut InteractiveApp),
    expected: Option<&str>,
) {
    let from = screen_of(app);
    let old = playing(app);
    let mut level = old.as_ref().map(|_| listen(app, 0.5));
    leave(app);
    // The old screen stays, with its music, while it closes.
    for update in 0..=REPLAY_WIPE_FRAMES {
        assert_eq!(app.replay_stage(), Some(ReplayStage::CloseScreen), "{update}");
        assert_eq!(screen_of(app), from, "{update}");
        assert_eq!(playing(app), old, "{update}");
        if let (Some(track), Some(at)) = (old.as_deref(), level) {
            level = Some(assert_goes_on(app, track, at));
        }
        app.logic_tick();
    }
    // The new screen and its music arrive with the first opening frame.
    assert_eq!(app.replay_stage(), Some(ReplayStage::OpenScreen));
    assert_eq!(screen_of(app), to);
    match expected {
        None => assert_silent(app),
        Some(track) if old.as_deref() == Some(track) => {
            assert_goes_on(app, track, level.unwrap());
        }
        Some(track) => assert_starts(app, track),
    }
    for update in 0..REPLAY_WIPE_FRAMES {
        assert_eq!(app.replay_stage(), Some(ReplayStage::OpenScreen), "{update}");
        app.logic_tick();
    }
    assert_eq!(app.replay_stage(), None);
    assert_eq!(screen_of(app), to);
}

fn title_key(app: &mut InteractiveApp, selected: usize) {
    app.title_menu_selected = selected;
    press(app, SDLK_RETURN);
}

fn gallery_switch(app: &mut InteractiveApp, id: i32) {
    app.present_frame().unwrap();
    let hits = if app.music_gallery_active {
        app.last_music_hits.clone()
    } else {
        app.last_gallery_hits.clone()
    };
    mouse(app, SDL_BUTTON_LEFT, centre_of(&hits, id));
}

#[test]
fn every_route_closes_one_screen_and_opens_the_next() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    let (mt, mg) = (Some("mt.ogg"), Some("mg.ogg"));
    // Title buttons: picture gallery, scene gallery, music gallery.
    follow(&mut app, 1, |app| title_key(app, 2), mg);
    follow(&mut app, 2, |app| gallery_switch(app, GALLERY_HIT_SWITCH_SCENE), mg);
    follow(&mut app, 1, |app| gallery_switch(app, GALLERY_HIT_SWITCH_CG), mg);
    follow(&mut app, 0, |app| press(app, SDLK_ESCAPE), mt);
    follow(&mut app, 2, |app| title_key(app, 3), mg);
    follow(&mut app, 3, |app| gallery_switch(app, GALLERY_HIT_SWITCH_MUSIC), None);
    follow(&mut app, 1, |app| gallery_switch(app, GALLERY_HIT_SWITCH_CG), mg);
    follow(&mut app, 0, |app| mouse(app, SDL_BUTTON_RIGHT, (5, 5)), mt);
    follow(&mut app, 3, |app| title_key(app, 4), None);
    pick(&mut app, "m5");
    follow(&mut app, 2, |app| gallery_switch(app, GALLERY_HIT_SWITCH_SCENE), mg);
    follow(&mut app, 0, |app| gallery_switch(app, GALLERY_HIT_SWITCH_TITLE), mt);
    follow(&mut app, 3, |app| title_key(app, 4), None);
    pick(&mut app, "m5");
    follow(&mut app, 0, |app| press(app, SDLK_ESCAPE), mt);
    follow(
        &mut app,
        3,
        |app| {
            app.handle_menu_command(MUSIC_MODE);
        },
        None,
    );
    follow(&mut app, 0, |app| mouse(app, SDL_BUTTON_RIGHT, (5, 5)), mt);
}

#[test]
fn the_wipes_cover_and_uncover_bands_from_the_left() {
    let game = fixture_sized(&plain_scene(), (1280, 720));
    let mut app = music_app(&game);
    let black = |frame: &FrameBuffer, x: i32| {
        let at = (300 * frame.width + x) as usize * 4;
        frame.rgba[at..at + 3] == [0, 0, 0]
    };
    // The same two screens without a wipe, to tell bands from black art.
    let title = app.present_frame().unwrap();
    // A pixel the title does not draw black in two neighbouring bands.
    let x = (0..19)
        .map(|band| band * 64)
        .find(|left| !black(&title, *left) && !black(&title, left + 63))
        .expect("a lit band");
    title_key(&mut app, 3);
    let first = step(&mut app);
    assert!(black(&first, x) && !black(&first, x + 63));
    for _ in 1..REPLAY_WIPE_FRAMES {
        step(&mut app);
    }
    let closed = app.present_frame().unwrap();
    assert_eq!(brightness(&closed), 0);
    assert!(!app.gallery_active);

    let opening = step(&mut app);
    assert!(app.gallery_active);
    assert_eq!(brightness(&opening), 0);
    let early = step(&mut app);
    let mut open = early.clone();
    while app.replay_stage().is_some() {
        open = step(&mut app);
    }
    let lit = (0..19)
        .map(|band| band * 64)
        .find(|left| !black(&open, *left) && !black(&open, left + 63))
        .expect("a lit band");
    assert!(!black(&early, lit) && black(&early, lit + 63));
}

#[test]
fn a_wipe_takes_no_input_and_ctrl_completes_it() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    app.present_frame().unwrap();
    title_key(&mut app, 2);
    press(&mut app, SDLK_ESCAPE);
    mouse(&mut app, SDL_BUTTON_RIGHT, (5, 5));
    assert!(app.handle_menu_command(MUSIC_MODE).is_none());
    assert_eq!(app.replay_stage(), Some(ReplayStage::CloseScreen));
    settle(&mut app);
    assert_eq!(screen_of(&app), 1);

    press(&mut app, SDLK_ESCAPE);
    app.handle_event(&InputEvent::keydown(SDLK_LCTRL));
    app.logic_tick();
    assert_eq!(screen_of(&app), 0);
    app.logic_tick();
    assert_eq!(app.replay_stage(), None);
}

#[test]
fn a_story_gallery_and_an_unavailable_one_have_no_wipe() {
    let game = fixture(&plain_scene());
    let mut story = app_with(&game, Some(gallery_pack()), false);
    run_until(&mut story, |app| app.waiting_text);
    story.handle_menu_command(SCENE_MODE);
    assert!(story.gallery_active);
    assert_eq!(story.replay_stage(), None);
    press(&mut story, SDLK_ESCAPE);
    assert!(!story.gallery_active);
    assert_eq!(story.replay_stage(), None);
}

#[test]
fn the_wheel_does_nothing_on_the_title_and_music_gallery() {
    let game = fixture(&plain_scene());
    let mut app = music_app(&game);
    let wheel = |app: &mut InteractiveApp| {
        for notches in [1.0, -1.0, -2.0] {
            app.handle_event(&InputEvent::mouse_wheel(640.0, 360.0, 0.0, notches));
            step(app);
        }
    };
    let selected = app.title_menu_selected;
    wheel(&mut app);
    assert_eq!(app.title_menu_selected, selected);

    menu_command(&mut app, MUSIC_MODE);
    assert!(app.music_gallery_active);
    app.present_frame().unwrap();
    // With no track picked, then with one playing.
    let focus = app.music_view.focus_row;
    wheel(&mut app);
    assert_eq!(app.music_view.focus_row, focus);
    pick(&mut app, "mg");
    let (track, focus, level) = (playing(&app), app.music_view.focus_row, listen(&mut app, 0.5));
    assert!(track.is_some());
    wheel(&mut app);
    assert_eq!(playing(&app), track);
    assert_eq!(app.music_view.focus_row, focus);
    assert!(listen(&mut app, 0.1) > level, "the track goes on");
}
