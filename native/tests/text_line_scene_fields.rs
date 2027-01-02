//! Scene fields of text and choice instructions: ordinary play, loading,
//! recollection playback and edge cases, using made-up data only.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::persistence::{SlotFamily, metadata_from_runtime};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use kaguya_native::system::MenuCommand;
use serde_json::{Value, json};

const HEADER: [u8; 32] = [7; 32];
// Files table. Indices 4 and 5 are sounds, so no startup script is found there.
const OTHER: i32 = 1;
const M1: i32 = 2;
const M2: i32 = 3;
const L1: i32 = 4;
const E1: i32 = 5;
const E2: i32 = 6;
const S1: i32 = 7;
const NONE: i32 = -1;
// Layer groups.
const G1: i32 = 0;
const G2: i32 = 1;
// Channels: character loop, effect loop (two), one-shot.
const CHARACTER_CHANNEL: u8 = 0;
const EFFECT_CHANNEL: u8 = 1;
const ONE_SHOT_CHANNEL: u8 = 3;

fn update(group: i32) -> Vec<u8> {
    instruction(0x06, &concat(&[i32le(group), i32le(-1), vec![0]]))
}

fn move_layer(group: i32, layer: u8, x: i16, y: i16) -> Vec<u8> {
    let payload = concat(&[i32le(group), i32le(-1), vec![8, 1, layer], i16le(x), i16le(y)]);
    instruction(0x06, &payload)
}

fn music(file: i32) -> Vec<u8> {
    instruction(0x0A, &i32le(file))
}

fn sound(channel: u8, file: i32) -> Vec<u8> {
    instruction(0x09, &concat(&[vec![channel], i32le(file)]))
}

#[derive(Clone, Copy)]
struct Fields {
    group: i32,
    music: i32,
    character: i32,
    effect: i32,
    motion: i32,
}

/// T(G, m, e)
fn fields(group: i32, music: i32, effect: i32) -> Fields {
    Fields { group, music, character: NONE, effect, motion: NONE }
}

fn words(command: i32, f: Fields) -> Vec<u8> {
    [command, f.group, f.music, f.character, f.effect, NONE, f.motion, 1]
        .iter()
        .flat_map(|w| i32le(*w))
        .collect()
}

fn text(f: Fields) -> Vec<u8> {
    instruction(0x07, &words(0, f))
}

fn choice(f: Fields) -> Vec<u8> {
    let payload = concat(&[vec![0xFF, 2], i32le(0), i32le(1), words(1, f)]);
    instruction(0x08, &payload)
}

fn save_point() -> Vec<u8> {
    instruction(0x19, &i32le(0))
}

fn goto_script(index: i32) -> Vec<u8> {
    instruction(0x0C, &concat(&[vec![4], i32le(index)]))
}

fn end() -> Vec<u8> {
    instruction(0x04, b"")
}

fn script(instructions: &[Vec<u8>]) -> Vec<u8> {
    let group = |x0: i16, x1: i16| {
        vec![
            layer_record_0e(0, 0, 0, x0, 0, 0, b"\xff\0"),
            layer_record_0e(0, 0, 1, x1, 0, 0, b"\xff\0"),
        ]
    };
    build_script(instructions, 3, None, &[group(10, 11), group(20, 21)], b"")
}

fn named(name: &str, values: &[(&str, &str)], children: Vec<SettingSpec>) -> SettingSpec {
    SettingSpec {
        name: name.into(),
        values: values.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
        children,
    }
}

fn sound_tree() -> SettingSpec {
    let key = |value: &str| SettingSpec::leaf("キー", &[("Value", value), ("Ext", "ogg")]);
    let masters = ["BGM", "効果音", "音声"]
        .into_iter()
        .map(|name| SettingSpec::leaf(name, &[("Value", "80")]))
        .collect();
    let character = named(
        "キャラクタ",
        &[("Name", "Alice")],
        vec![named(
            "登録",
            &[("Name", "Alice"), ("Volume", "100"), ("Master", "音声"), ("Using", "1")],
            vec![named("ファイル", &[("File", "voice")], vec![key("l")])],
        )],
    );
    let effects = named(
        "タイプ",
        &[("Name", "Fx"), ("Volume", "100")],
        vec![named("ファイル", &[("File", "sed")], vec![key("e"), key("s")])],
    );
    named(
        "サウンド設定",
        &[],
        vec![
            named("マスター音量", &[], masters),
            named("キャラクタ別", &[("Enabled", "1"), ("Using", "1")], vec![character]),
            named("タイプ別効果音", &[("Master", "効果音")], vec![effects]),
        ],
    )
}

struct Game {
    tmp: TempDir,
    dir: PathBuf,
    saves: PathBuf,
}

fn game_with(main: &[Vec<u8>], other: &[Vec<u8>], mutate: impl FnOnce(&mut ParamsSpec)) -> Game {
    let tmp = TempDir::new("scene_fields");
    let dir = tmp.path.join("game");
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.character_loop_channels = 1;
    params.effect_loop_channels = 2;
    params.one_shot_channels = 1;
    params.voice_channels = 1;
    params.sound_tree = Some(sound_tree());
    let files = [
        "main.scr", "other.scr", "m1.bgm", "m2.bgm", "l1.sed", "e1.sed", "e2.sed", "s1.sed",
    ];
    params.file_table = files.iter().map(|f| FileSpec::Plain((*f).into())).collect();
    let mut assets = vec![
        AssetSpec::new("scr", "main.scr", &script(main)),
        AssetSpec::new("scr", "other.scr", &script(other)),
    ];
    for name in &files[2..] {
        let (stem, archive) = name.split_once('.').unwrap();
        assets.push(AssetSpec::new(archive, &format!("{stem}.ogg"), b"OggS made up"));
    }
    let mut message = MessageBuilder::default();
    message.names = vec![cp932("Alice")];
    message.messages = vec![MessageItem::text("A line"), MessageItem::text("A prompt")];
    message.choices = vec![cp932("Yes"), cp932("No")];
    message.commands = vec![(0, vec![0]), (0, vec![1])];
    mutate(&mut params);
    write_game_dir(&dir, &params, &message, &assets);
    let saves = tmp.path.join("save");
    Game { tmp, dir, saves }
}

fn game(main: &[Vec<u8>]) -> Game {
    game_with(main, &[end()], |_| {})
}

fn headless(game: &Game) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        &game.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn app(game: &Game) -> InteractiveApp {
    let mut app = InteractiveApp::new(
        headless(game),
        Sdl::new(SyntheticSDL3::new((1280, 720))),
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(game.saves.to_string_lossy().into_owned()),
            config_enabled: false,
            original_save_banner: Some(HEADER),
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

/// What is shown and audible.
#[derive(Debug, Clone, PartialEq)]
struct Scene {
    /// Positions of layers 0 and 1; G1 is (10, 11) and G2 is (20, 21).
    layers: Vec<i16>,
    music: Option<String>,
    character: Option<String>,
    effect: Option<String>,
    one_shot: Option<String>,
}

fn name_of(value: Option<&Value>) -> Option<String> {
    let name = value?.get("name")?.as_str()?;
    Some(name.split('.').next()?.to_string())
}

fn scene(runtime: &HeadlessRuntime) -> Scene {
    let vm = &runtime.vm;
    let audio = &vm.audio_state;
    Scene {
        layers: vm.layer_state.values().map(|r| r.x).collect(),
        music: name_of(audio.bgm.as_ref()),
        character: name_of(audio.se_first_bank.get(&0)),
        effect: name_of(audio.se_second_bank.get(&0)),
        one_shot: name_of(audio.se_third_bank.values().next()),
    }
}

fn expect(layers: &[i16], music: Option<&str>, effect: Option<&str>) -> Scene {
    Scene {
        layers: layers.to_vec(),
        music: music.map(str::to_string),
        character: None,
        effect: effect.map(str::to_string),
        one_shot: None,
    }
}

const AT_G1: &[i16] = &[10, 11];
const AT_G2: &[i16] = &[20, 21];

/// Run to the next text line or choice.
fn to_line(runtime: &mut HeadlessRuntime) {
    for _ in 0..50 {
        if matches!(runtime.vm.step().status, 4 | 5) {
            return;
        }
    }
    panic!("no further line");
}

/// Audio and layer events since `from` that a text or choice line caused.
fn line_events(runtime: &HeadlessRuntime, from: usize) -> usize {
    runtime.vm.events[from..]
        .iter()
        .filter(|e| matches!(e.kind.as_str(), "audio" | "layer"))
        .filter(|e| {
            matches!(e.data.get("source").and_then(Value::as_str), Some("text" | "menu"))
        })
        .count()
}

#[test]
fn a_line_does_not_replace_layers_music_or_loops() {
    let game = game(&[
        update(G1),
        music(M1),
        sound(EFFECT_CHANNEL, E1),
        text(fields(G2, M2, E2)),
        end(),
    ]);
    let mut runtime = headless(&game);
    to_line(&mut runtime);
    assert_eq!(scene(&runtime), expect(AT_G1, Some("m1"), Some("e1")));
    assert_eq!(line_events(&runtime, 0), 0);
    assert_eq!(runtime.vm.current_text.as_ref().unwrap()["text"], "A line");
}

#[test]
fn minus_one_stops_nothing() {
    let game = game(&[
        music(M1),
        sound(EFFECT_CHANNEL, E1),
        text(fields(G1, NONE, NONE)),
        end(),
    ]);
    let mut runtime = headless(&game);
    to_line(&mut runtime);
    assert_eq!(scene(&runtime), expect(&[], Some("m1"), Some("e1")));
    assert_eq!(line_events(&runtime, 0), 0);
}

#[test]
fn character_loop_and_one_shot_are_left_alone() {
    let game = game(&[
        sound(CHARACTER_CHANNEL, L1),
        sound(ONE_SHOT_CHANNEL, S1),
        text(fields(G1, NONE, NONE)),
        end(),
    ]);
    let mut runtime = headless(&game);
    to_line(&mut runtime);
    let heard = scene(&runtime);
    assert_eq!(heard.character.as_deref(), Some("l1"));
    assert_eq!(heard.one_shot.as_deref(), Some("s1"));
    assert_eq!(line_events(&runtime, 0), 0);
}

#[test]
fn a_choice_starts_nothing() {
    let game = game(&[update(G1), choice(fields(G2, M2, E2)), end()]);
    let mut runtime = headless(&game);
    to_line(&mut runtime);
    assert!(runtime.vm.current_menu.is_some());
    assert_eq!(scene(&runtime), expect(AT_G1, None, None));
    assert_eq!(line_events(&runtime, 0), 0);
}

#[test]
fn a_moved_layer_stays_where_the_move_left_it() {
    let game = game(&[
        update(G1),
        move_layer(G1, 1, 300, 40),
        text(fields(G2, NONE, NONE)),
        end(),
    ]);
    let mut runtime = headless(&game);
    to_line(&mut runtime);
    assert_eq!(scene(&runtime).layers, [10, 300]);
}

#[test]
fn the_motion_operand_always_applies() {
    let toss = Fields { motion: 0, ..fields(G2, M2, E2) };
    let game = game(&[
        text(toss),
        text(fields(G2, M2, E2)),
        choice(toss),
        choice(fields(G2, M2, E2)),
        end(),
    ]);
    let mut runtime = headless(&game);
    for expected in [0, -1, 0, -1] {
        to_line(&mut runtime);
        assert_eq!(runtime.vm.scene.motion.value(), expected);
        assert_eq!(line_events(&runtime, 0), 0);
    }
}

fn then_next_line_script() -> Vec<Vec<u8>> {
    vec![
        update(G1),
        music(M1),
        sound(EFFECT_CHANNEL, E1),
        text(fields(G2, M2, E2)),
        text(fields(G1, M1, E1)),
        end(),
    ]
}

#[derive(Debug, Clone, Copy)]
enum Route {
    OwnSlot,
    /// Normal slot with only the original-format files.
    OriginalSlot,
    /// Quick save and quick load, which reads the original-format file.
    Quick,
    /// Quick load from the title screen.
    TitleQuick,
    /// The program's own quick slot file.
    OwnQuick,
    Auto,
    /// The auto save a choice makes, with only its original-format files.
    OriginalAuto,
    /// The headless state file.
    State,
}

/// The routes for a save made at a text line, where no auto save is made.
const ROUTES: [Route; 7] = [
    Route::OwnSlot,
    Route::OriginalSlot,
    Route::Quick,
    Route::TitleQuick,
    Route::OwnQuick,
    Route::Auto,
    Route::State,
];

fn ticks(app: &mut InteractiveApp, count: usize) {
    for _ in 0..count {
        app.logic_tick();
    }
}

fn remove_native_slots(game: &Game) {
    for entry in fs::read_dir(&game.saves).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|e| e == "json") {
            fs::remove_file(path).unwrap();
        }
    }
}

/// Save at the line being shown, then load it. Unless `fresh`, the load happens
/// in the running program after the scene has been changed.
fn save_and_load(game: &Game, app: &mut InteractiveApp, route: Route, fresh: bool) {
    let state = app.runtime.snapshot();
    let family = match route {
        Route::OwnQuick => Some(SlotFamily::Quick),
        Route::Auto | Route::OriginalAuto => Some(SlotFamily::Auto),
        _ => None,
    };
    match route {
        Route::OwnSlot | Route::OriginalSlot => assert!(app.save_slot(1)),
        Route::Quick | Route::TitleQuick => assert!(app.quick_save()),
        Route::OwnQuick | Route::Auto => {
            let family = family.unwrap();
            let metadata = metadata_from_runtime(&mut app.runtime, 1);
            app.save_store
                .save_slot_family_v58(family, 1, &state, metadata, None, None)
                .unwrap();
        }
        // Made by the choice itself.
        Route::OriginalAuto | Route::State => {}
    }
    if matches!(route, Route::OriginalSlot | Route::OriginalAuto) {
        remove_native_slots(game);
    }
    // Something else is audible when the load happens.
    app.runtime.vm.apply_bgm(i64::from(M2), "test");
    app.runtime.vm.apply_se(i64::from(EFFECT_CHANNEL) + 1, i64::from(E2), "test");
    if fresh {
        *app = self::app(game);
    }
    match route {
        Route::OwnSlot | Route::OriginalSlot => assert!(app.load_slot(1)),
        Route::Quick => assert!(app.quick_load_now()),
        Route::TitleQuick => {
            app.open_title_menu();
            assert!(app.quick_load_now());
            ticks(app, 120);
            assert!(!app.title_menu_active);
        }
        Route::OwnQuick | Route::Auto | Route::OriginalAuto => {
            app.save_store
                .load_runtime_slot_family_v58(family.unwrap(), &mut app.runtime, 1)
                .unwrap();
        }
        Route::State => app.runtime.load_state_value(&state).unwrap(),
    }
    // Original-format saves run the line again.
    if matches!(route, Route::OriginalSlot | Route::Quick | Route::OriginalAuto) {
        ticks(app, 3);
    }
}

#[test]
fn loading_applies_the_saved_lines_fields() {
    for route in ROUTES {
        for fresh in [false, true] {
            let game = game(&then_next_line_script());
            let mut app = app(&game);
            ticks(&mut app, 2);
            assert_eq!(scene(&app.runtime), expect(AT_G1, Some("m1"), Some("e1")));
            save_and_load(&game, &mut app, route, fresh);
            let restored = expect(AT_G2, Some("m2"), Some("e2"));
            assert_eq!(scene(&app.runtime), restored, "{route:?} fresh={fresh}");
            // The slot of the second effect loop is stated as empty.
            assert_eq!(app.runtime.vm.audio_state.se_second_bank.len(), 1, "{route:?}");
            // The following line is an ordinary one.
            to_line(&mut app.runtime);
            assert_eq!(scene(&app.runtime), restored, "{route:?} fresh={fresh}");
        }
    }
}

#[test]
fn loading_silences_what_the_line_does_not_list() {
    for route in ROUTES {
        let game = game(&[
            update(G1),
            music(M1),
            sound(EFFECT_CHANNEL, E1),
            sound(ONE_SHOT_CHANNEL, S1),
            text(fields(G1, NONE, NONE)),
            end(),
        ]);
        let mut app = app(&game);
        ticks(&mut app, 2);
        assert_eq!(scene(&app.runtime).effect.as_deref(), Some("e1"));
        save_and_load(&game, &mut app, route, false);
        assert_eq!(scene(&app.runtime), expect(AT_G1, None, None), "{route:?}");
    }
}

#[test]
fn loading_a_choice_applies_its_fields() {
    for route in ROUTES.into_iter().chain([Route::OriginalAuto]) {
        let game = game(&[update(G1), music(M1), choice(fields(G2, M2, E2)), end()]);
        let mut app = app(&game);
        ticks(&mut app, 2);
        assert!(app.menu_waiting);
        assert_eq!(scene(&app.runtime), expect(AT_G1, Some("m1"), None));
        save_and_load(&game, &mut app, route, false);
        assert!(app.runtime.vm.current_menu.is_some(), "{route:?}");
        assert_eq!(scene(&app.runtime), expect(AT_G2, Some("m2"), Some("e2")), "{route:?}");
    }
}

#[test]
fn a_choice_after_an_earlier_line_is_saved_as_the_choice() {
    for route in [Route::OriginalSlot, Route::Quick] {
        let game = game(&[
            text(fields(G1, M1, NONE)),
            save_point(),
            choice(fields(G2, M2, E2)),
            end(),
        ]);
        let mut app = app(&game);
        ticks(&mut app, 2);
        for _ in 0..5 {
            if app.menu_waiting {
                break;
            }
            app.advance_input();
            ticks(&mut app, 3);
        }
        assert!(app.menu_waiting);
        save_and_load(&game, &mut app, route, true);
        assert!(app.runtime.vm.current_menu.is_some(), "{route:?}");
        assert_eq!(scene(&app.runtime), expect(AT_G2, Some("m2"), Some("e2")), "{route:?}");
    }
}

#[test]
fn a_save_point_takes_no_fields_from_a_later_line() {
    let game = game(&[
        text(fields(G2, M2, E2)),
        save_point(),
        update(G1),
        text(fields(G2, M2, E2)),
        end(),
    ]);
    let mut app = app(&game);
    ticks(&mut app, 2);
    assert!(app.save_slot(1));
    remove_native_slots(&game);
    // Name the save point rather than the line.
    let path = game.saves.join("save0001_01.dat");
    let bytes = fs::read(&path).unwrap();
    let mut dat = kaguya_native::original_save::parse_original_save_dat(&bytes, &HEADER).unwrap();
    dat.save_point_index = 1;
    let bytes = kaguya_native::original_save::encode_original_save_dat(&dat).unwrap();
    fs::write(&path, bytes).unwrap();
    let mut app = self::app(&game);
    assert!(app.load_slot(1));
    ticks(&mut app, 3);
    assert!(app.waiting_text);
    assert_eq!(scene(&app.runtime), expect(AT_G1, None, None));
}

#[test]
fn saves_made_before_an_imported_save_has_run_still_restore() {
    let game = game(&then_next_line_script());
    let mut app = app(&game);
    ticks(&mut app, 2);
    assert!(app.save_slot(1));
    let dat = game.saves.join("save0001_01.dat");
    let target = game.tmp.path.join("import");
    let store = kaguya_native::persistence::SaveStore::new(&game.dir, Some(&target));
    let mut runtime = headless(&game);
    store
        .import_original_save_to_native(&dat, Some(&HEADER), SlotFamily::Normal, 1, false, &mut runtime)
        .unwrap();
    let slot = store.load_slot_family_v58(SlotFamily::Normal, 1).unwrap();
    assert_eq!(slot.state["restore_pending"], json!(true));
    // Earlier versions wrote no marker, and could keep stale sounds.
    let mut old = slot.state.clone();
    old.as_object_mut().unwrap().remove("restore_pending");
    old["audio_state"]["bgm"] = json!({"name": "m1.ogg"});
    for state in [slot.state, old] {
        let mut runtime = headless(&game);
        runtime.load_state_value(&state).unwrap();
        assert_eq!(scene(&runtime).music, None);
        to_line(&mut runtime);
        assert_eq!(scene(&runtime), expect(AT_G2, Some("m2"), Some("e2")));
        to_line(&mut runtime);
        assert_eq!(scene(&runtime), expect(AT_G2, Some("m2"), Some("e2")));
    }
}

#[test]
fn a_failed_load_leaves_the_scene_audible() {
    let game = game(&then_next_line_script());
    let mut app = app(&game);
    ticks(&mut app, 2);
    let before = scene(&app.runtime);
    fs::create_dir_all(&game.saves).unwrap();
    fs::write(game.saves.join("slot_0001.json"), b"not a save").unwrap();
    assert!(!app.load_slot(1));
    assert_eq!(scene(&app.runtime), before);
}

#[test]
fn closing_the_music_gallery_over_the_story_resumes_its_music() {
    let game = game(&[music(M1), text(fields(G1, NONE, NONE)), end()]);
    let mut app = app(&game);
    ticks(&mut app, 2);
    assert!(app.open_music_gallery());
    // Stands for the gallery playing or stopping something of its own.
    app.runtime.vm.audio_state.bgm = None;
    app.close_music_gallery("test");
    assert_eq!(scene(&app.runtime).music.as_deref(), Some("m1"));
}

/// Recollection script: the replay starts at the first instruction.
fn replay_script(with_choice: bool) -> Vec<Vec<u8>> {
    let mut script = vec![end(), update(G1)];
    if with_choice {
        script.push(choice(fields(G2, M2, E2)));
    }
    script.extend([text(fields(G2, M1, E1)), text(fields(G1, M2, NONE)), end()]);
    script
}

/// Byte offset of the instruction after the leading `end`.
const REPLAY_START: i32 = 0x10 + 4;

fn start_replay(runtime: &mut HeadlessRuntime) {
    // Whatever was audible before does not carry into the replay.
    runtime.vm.apply_bgm(i64::from(M2), "test");
    runtime.vm.apply_se(i64::from(EFFECT_CHANNEL), i64::from(E2), "test");
    runtime.start_load_replay(0, REPLAY_START).unwrap();
    assert_eq!(scene(runtime).music, None);
    assert_eq!(scene(runtime).effect, None);
}

#[test]
fn recollection_applies_the_first_text_line() {
    let game = game(&replay_script(false));
    let mut runtime = headless(&game);
    start_replay(&mut runtime);
    runtime.vm.step();
    assert_eq!(scene(&runtime), expect(AT_G1, None, None));
    for _ in 0..2 {
        to_line(&mut runtime);
        assert_eq!(scene(&runtime), expect(AT_G2, Some("m1"), Some("e1")));
    }
}

#[test]
fn a_choice_does_not_use_up_the_first_line() {
    let game = game(&replay_script(true));
    let mut runtime = headless(&game);
    start_replay(&mut runtime);
    to_line(&mut runtime);
    assert!(runtime.vm.current_menu.is_some());
    assert_eq!(scene(&runtime), expect(AT_G1, None, None));
    runtime.vm.complete_menu(0).unwrap();
    to_line(&mut runtime);
    assert_eq!(scene(&runtime), expect(AT_G2, Some("m1"), Some("e1")));
}

#[test]
fn recollection_through_a_load_wrapper() {
    let wrapper = [goto_script(0)];
    let main = replay_script(false)[1..].to_vec();
    let game = game_with(&main, &wrapper, |params| {
        // Put a script where the load wrapper is looked up.
        while params.file_table.len() < 6 {
            params.file_table.push(FileSpec::Plain("unused".into()));
        }
        params.file_table.swap(OTHER as usize, 5);
    });
    let mut runtime = headless(&game);
    runtime.start_load_replay(0, 0x10).unwrap();
    assert_eq!(runtime.vm.script_name.as_deref(), Some("other.scr"));
    runtime.vm.step();
    runtime.vm.step();
    assert_eq!(scene(&runtime), expect(AT_G1, None, None));
    to_line(&mut runtime);
    // Files indices 1 and 5 traded places, so E1 now sits at index 1.
    assert_eq!(scene(&runtime).layers, AT_G2);
    assert_eq!(scene(&runtime).music.as_deref(), Some("m1"));
}

#[test]
fn a_loop_keeps_playing_across_a_script_change() {
    let script_a = [
        sound(EFFECT_CHANNEL, E1),
        text(fields(G1, NONE, E1)),
        goto_script(OTHER),
    ];
    let script_b = [text(fields(G1, NONE, NONE)), end()];
    let game = game_with(&script_a, &script_b, |_| {});
    let mut runtime = headless(&game);
    to_line(&mut runtime);
    to_line(&mut runtime);
    assert_eq!(runtime.vm.script_name.as_deref(), Some("other.scr"));
    assert_eq!(scene(&runtime).effect.as_deref(), Some("e1"));
}

/// A new game, then its first line must change nothing.
fn assert_new_game_line_is_ordinary(runtime: &mut HeadlessRuntime) {
    runtime.start_new_game_with_script_spec(Some("other.scr")).unwrap();
    to_line(runtime);
    assert_eq!(scene(runtime), expect(&[], None, None));
}

#[test]
fn the_exception_does_not_outlive_the_replay() {
    let other = [text(fields(G2, M2, E2)), text(fields(G2, M2, E2)), end()];
    let main = replay_script(false);
    let game = game_with(&main, &other, |_| {});

    // Played to the end.
    let mut runtime = headless(&game);
    start_replay(&mut runtime);
    while runtime.vm.step().status != 2 {}
    assert_new_game_line_is_ordinary(&mut runtime);

    // Aborted before the first line, then a new game.
    let mut runtime = headless(&game);
    start_replay(&mut runtime);
    runtime.vm.step();
    assert_new_game_line_is_ordinary(&mut runtime);

    // Aborted before the first line, then a load of a later position.
    let mut runtime = headless(&game);
    runtime.start_new_game_with_script_spec(Some("other.scr")).unwrap();
    to_line(&mut runtime);
    let state = runtime.snapshot();
    start_replay(&mut runtime);
    runtime.load_state_value(&state).unwrap();
    let loaded = scene(&runtime);
    runtime.vm.apply_bgm(i64::from(M1), "test");
    to_line(&mut runtime);
    assert_eq!(scene(&runtime), Scene { music: Some("m1".into()), ..loaded });
}

#[test]
fn a_replay_aborted_to_the_title_leaves_nothing_behind() {
    let game = game(&replay_script(false));
    let mut app = app(&game);
    start_replay(&mut app.runtime);
    assert!(app.handle_menu_command(kaguya_native::system::MenuCommand::Title) == Some(MenuCommand::Title));
    assert!(app.title_menu_active);
    assert!(!app.runtime.vm.scene.restoring);
    assert!(!app.runtime.vm.scene.replay_first_text);
}

#[test]
fn a_failed_load_during_a_replay_keeps_the_exception() {
    let game = game(&replay_script(false));
    let mut runtime = headless(&game);
    start_replay(&mut runtime);
    runtime.vm.step();
    let mut broken = runtime.snapshot();
    broken["script"] = json!({"script_index": 999});
    assert!(runtime.load_state_value(&broken).is_err());
    to_line(&mut runtime);
    assert_eq!(scene(&runtime), expect(AT_G2, Some("m1"), Some("e1")));
}
