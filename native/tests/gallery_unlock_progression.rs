#[path = "common/mod.rs"]
mod common;

use kaguya_native::app::ReplayStage;
use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::gallery::*;
use kaguya_native::game::Game;
use kaguya_native::persistence::{
    CONFIG_FORMAT, GameConfig, SlotFamily, picture_key_byte_zero_substituted,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{
    InputEvent, SDL_BUTTON_LEFT, SDLK_ESCAPE, Sdl, SyntheticSDL3,
};
use kaguya_native::system::SaveLoadTab;
use kaguya_native::ui_pack::UiPack;
use serde_json::{Map, Value, json};

const KEY: [u8; 64] = [
    0x11, 0x23, 0x35, 0x47, 0x59, 0x6b, 0x7d, 0x8f, 0xa1, 0xb3, 0xc5, 0xd7, 0xe9, 0xfb, 0x1d,
    0x2f, 0x41, 0x53, 0x65, 0x77, 0x89, 0x9b, 0xad, 0xbf, 0xd1, 0xe3, 0xf5, 0x07, 0x19, 0x2b,
    0x3d, 0x4f, 0x61, 0x73, 0x85, 0x97, 0xa9, 0xbb, 0xcd, 0xdf, 0x13, 0x25, 0x37, 0x49, 0x5b,
    0x6d, 0x7f, 0x91, 0xa3, 0xb5, 0xc7, 0xd9, 0xeb, 0xfd, 0x0f, 0x21, 0x33, 0x45, 0x57, 0x69,
    0x7b, 0x8d, 0x9f, 0xb1,
];

#[derive(Clone)]
struct Fixture {
    dir: PathBuf,
    save_dir: PathBuf,
}

impl Fixture {
    fn config_path(&self) -> PathBuf {
        self.save_dir.join("native_config.json")
    }
    fn secret_path(&self) -> PathBuf {
        self.save_dir.join("secret.ini")
    }
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn text_payload(command_index: i32, layer_index: i32, line: i32) -> Vec<u8> {
    let words = [
        command_index,
        layer_index,
        -1,
        -1,
        -1,
        -1,
        -1,
        -1,
        -1,
        -1,
        line,
    ];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn menu_payload(option_count: u8, layer_index: i32, line: i32) -> Vec<u8> {
    let word_count = option_count as usize + 11;
    let mut words = vec![-1i32; word_count];
    for index in 0..option_count as usize {
        words[index] = 0;
    }
    let n = option_count as usize;
    words[n] = 0; // command row
    words[n + 1] = layer_index;
    words[n + 2] = -1; // BGM
    words[word_count - 1] = line;
    // Flags 0xFF (-1): ordinary choice menu.
    let mut payload = vec![0xFFu8, option_count];
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn update_payload(layer_index: i32, mode: u8, extra: Option<u32>) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&u32le(layer_index as u32));
    payload.extend_from_slice(&i32le(-1));
    payload.push(mode);
    if let Some(extra) = extra {
        payload.extend_from_slice(&u32le(extra));
    }
    instruction(0x06, &payload)
}

fn scene_inst(scene_id: u16) -> Vec<u8> {
    instruction(0x16, &u16le(scene_id))
}

fn program_inst(program_id: u16) -> Vec<u8> {
    instruction(0x14, &concat(&[vec![1], u16le(program_id)]))
}

fn layer0(layer_group: u16) -> Vec<u8> {
    layer_record_0e(layer_group, 0, 0, 0, 0, 0, b"\xff\0")
}

fn layer1(layer_group: u16) -> Vec<u8> {
    layer_record_0e(layer_group, 0, 1, 0, 0, 0, b"\xff\0")
}

fn thumb(name: &str) -> ThumbSpec {
    ThumbSpec {
        name: name.into(),
        labels: vec![
            format!("{name}.vrm"),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
            String::new(),
        ],
        unknown_value_2: 0,
        unknown_value_3: 0,
        unknown_value_4: -1,
    }
}

fn base_params() -> ParamsSpec {
    let mut params = ParamsSpec::new((5, 8));
    params.screen = (1280, 720);
    params.picture_key = KEY.to_vec();
    params.archives = vec![("scr.arc".into(), "DVD-ROM".into())];
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    params.layer_group_table = (0..32).map(|_| vec![0]).collect();
    params.picture_groups = vec![
        ("g1".into(), vec![10, 11, 10]),
        ("g2".into(), vec![20, 21]),
        ("g3".into(), vec![10, 30]),
    ];
    params.thumbnails = vec![thumb("g2"), thumb("g1"), thumb("g3")];
    params.picture_gallery = vec![
        CgSpec {
            name: "cgroup1".into(),
            items: vec![
                ("g1".into(), (0, 0), 0),
                ("g2".into(), (0, 0), 0),
            ],
        },
        CgSpec {
            name: "cgroup2".into(),
            items: vec![("g3".into(), (0, 0), 0)],
        },
    ];
    params.scene_names = vec!["s1".into(), "s2".into(), "s3".into(), "s_amb".into()];
    params.named_positions = vec![
        ("s2".into(), 0, 0x10),
        ("s1".into(), 0, 0x10),
        ("s3".into(), 0, 0x10),
        ("s_amb".into(), 0, 0x10),
    ];
    params.scene_gallery = vec![
        SceneRegSpec {
            name: "sg1".into(),
            items: vec![
                ("c_s1".into(), "s1".into(), Some(1)),
                ("c_s2".into(), "s2".into(), Some(1)),
            ],
        },
        SceneRegSpec {
            name: "sg2".into(),
            items: vec![
                ("c_s3".into(), "s3".into(), Some(1)),
                ("c_amb1".into(), "s_amb".into(), Some(1)),
                ("c_amb2".into(), "s_amb".into(), Some(1)),
            ],
        },
    ];
    params
}

fn message_fixture() -> MessageBuilder {
    let mut message = MessageBuilder::default();
    message.choices = vec![cp932("opt1")];
    message.messages = vec![MessageItem::text("line1")];
    message.commands = vec![(-1, vec![0])];
    message
}

fn write_fixture_with(
    tmp: &TempDir,
    name: &str,
    instructions: &[Vec<u8>],
    layer_groups: &[Vec<Vec<u8>>],
    mutate: impl FnOnce(&mut ParamsSpec),
) -> Fixture {
    let dir = tmp.path.join(name);
    let save_dir = tmp.path.join(format!("{name}_save"));
    fs::create_dir_all(&save_dir).unwrap();
    let mut params = base_params();
    mutate(&mut params);
    let script = build_script(instructions, 3, None, layer_groups, b"");
    let assets = vec![AssetSpec::new("scr", "main.scr", &script)];
    write_game_dir(&dir, &params, &message_fixture(), &assets);
    Fixture { dir, save_dir }
}

fn write_fixture(
    tmp: &TempDir,
    name: &str,
    instructions: &[Vec<u8>],
    layer_groups: &[Vec<Vec<u8>>],
) -> Fixture {
    write_fixture_with(tmp, name, instructions, layer_groups, |_| {})
}

fn app_for(
    fixture: &Fixture,
    ui_pack: Option<UiPack>,
    config_enabled: bool,
    show_title: bool,
) -> InteractiveApp {
    let runtime = HeadlessRuntime::from_game_dir(
        &fixture.dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    let sdl = Sdl::new(SyntheticSDL3::new((1280, 720)));
    let mut app = InteractiveApp::new(
        runtime,
        sdl,
        PlayOptions {
            audio: false,
            font: false,
            window_size: Some((1280, 720)),
            save_dir: Some(fixture.save_dir.to_string_lossy().into_owned()),
            config_enabled,
            show_title_menu: show_title,
            ui_pack,
            ..PlayOptions::default()
        },
    )
    .unwrap();
    app.setup_display();
    app
}

fn write_config(fixture: &Fixture, value: Value) {
    fs::write(
        fixture.config_path(),
        serde_json::to_string_pretty(&value).unwrap(),
    )
    .unwrap();
}

fn policy_pack(policy: &str) -> UiPack {
    UiPack::from_json_str(
        &json!({"gallery": {"config": {"unlock_update_policy": policy}}}).to_string(),
    )
    .unwrap()
}

fn unlock_events<'a>(app: &'a InteractiveApp) -> Vec<&'a kaguya_native::vm::Event> {
    app.runtime
        .events()
        .iter()
        .filter(|event| event.kind == "gallery_unlock")
        .collect()
}

fn event_count(app: &InteractiveApp, kind: &str) -> usize {
    app.runtime
        .events()
        .iter()
        .filter(|event| event.kind == kind)
        .count()
}

fn diag_count(app: &InteractiveApp, code: &str) -> usize {
    app.runtime
        .diagnostics()
        .iter()
        .filter(|diag| diag.code == code)
        .count()
}

fn click_gallery_hit(app: &mut InteractiveApp, id: i32) {
    let hit = app
        .last_gallery_hits
        .iter()
        .find(|hit| hit.index == id)
        .cloned()
        .unwrap_or_else(|| panic!("missing gallery hit {id} in {:?}", app.last_gallery_hits));
    let x = (hit.rect.x + hit.rect.width / 2) as f32;
    let y = (hit.rect.y + hit.rect.height / 2) as f32;
    app.handle_event(&InputEvent::mouse_button(
        true,
        SDL_BUTTON_LEFT,
        x,
        y,
        None,
    ));
    app.handle_event(&InputEvent::mouse_button(
        false,
        SDL_BUTTON_LEFT,
        x,
        y,
        None,
    ));
}

/// A replay starts once the gallery has faded out.
fn finish_gallery_fade(app: &mut InteractiveApp) {
    while app.replay_stage() == Some(ReplayStage::LeaveGallery) {
        app.logic_tick();
    }
}

fn secret_ini(cg_true: &[usize], scene_true: &[usize], cg_count: usize, scene_count: usize) -> Vec<u8> {
    let mut stream1 = vec![0u8; cg_count];
    for &index in cg_true {
        stream1[index] = picture_key_byte_zero_substituted(&KEY, index).unwrap();
    }
    let mut stream2 = vec![0u8; scene_count];
    for &index in scene_true {
        stream2[index] = picture_key_byte_zero_substituted(&KEY, index).unwrap();
    }
    let mut out = u32le(cg_count as u32);
    out.extend_from_slice(&stream1);
    out.extend_from_slice(&u32le(scene_count as u32));
    out.extend_from_slice(&stream2);
    out
}

fn expected_cg_unlocks_for_layer_group_10() -> Vec<(&'static str, &'static str)> {
    vec![("g1", "fm:10#0"), ("g1", "fm:10#1"), ("g3", "fm:10")]
}

#[test]
fn gameplay_cg_layer_unlock_sources_duplicates_idempotence_and_false_positives() {
    let tmp = TempDir::new("gallery_unlock_cg_layers");
    let layers = vec![
        vec![layer0(10)],
        vec![layer1(20)],
        vec![layer0(31)], // Bg/icon layer group not referenced by any Cg group
        vec![layer0(10), layer0(11)], // duplicate slot-0 records: first wins
        vec![],                      // clears slots; no unlock
    ];
    let fixture = write_fixture(
        &tmp,
        "game",
        &[
            update_payload(0, 0, None),
            update_payload(0, 0, None), // duplicate identical event
            update_payload(1, 0, None), // layer 1 must not unlock
            update_payload(2, 0, None), // unrelated layer group must not unlock
            update_payload(3, 0, None), // duplicate layer-0 diagnostic
            update_payload(4, 0, None), // cleared slots do not unlock
            instruction(0x04, b""),
        ],
        &layers,
    );
    let mut app = app_for(&fixture, None, true, false);
    app.logic_tick();

    for (group, item) in expected_cg_unlocks_for_layer_group_10() {
        assert!(
            app.config
                .gallery_unlocks
                .is_unlocked(GalleryKind::Cg, group, item),
            "missing unlock {group}/{item}"
        );
    }
    // Duplicate layer group marks all variations across groups, but layer_group 11
    // (second duplicate layer-0 record) and layer-1 layer_group 20 stay locked.
    assert!(
        !app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, "g1", "fm:11")
    );
    assert!(
        !app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, "g2", "fm:20")
    );
    assert!(
        !app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, "g2", "fm:21")
    );
    assert!(
        !app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, "g3", "fm:30")
    );
    let unlocks = unlock_events(&app);
    assert_eq!(unlocks.len(), 3, "idempotent duplicate layer events");
    for event in &unlocks {
        assert_eq!(event.data.get("kind"), Some(&json!("cg")));
        assert_eq!(event.data.get("reason"), Some(&json!("gameplay_layer")));
        assert_eq!(event.data.get("source"), Some(&json!("gameplay")));
        assert_eq!(event.data.get("layer_group"), Some(&json!(10)));
        assert_eq!(event.data.get("event_source"), Some(&json!("update")));
        assert_eq!(event.data.get("persisted"), Some(&json!(true)));
        assert_eq!(event.data.get("script_index"), Some(&json!(0)));
    }
    assert_eq!(diag_count(&app, "gallery.gameplay_duplicate_layer0"), 1);
    assert_eq!(diag_count(&app, "gallery.gameplay_layer_group_unmapped"), 1);
    assert_eq!(diag_count(&app, "gallery.gameplay_layer_record_invalid"), 0);

    // Persisted immediately under gallery_unlocks and reloadable.
    let saved = GameConfig::load(&fixture.config_path()).unwrap();
    assert_eq!(saved.gallery_unlocks, app.config.gallery_unlocks);
    let game = Game::load(&fixture.dir).unwrap();
    let screen = GalleryScreen::build(&game, None);
    assert_eq!(screen.data.cg_total, 7);
    assert_eq!(
        screen.data.unlocked_total(GalleryKind::Cg, &saved.gallery_unlocks),
        3
    );
    assert_eq!(
        screen.data.percentage(
            GalleryKind::Cg,
            &saved.gallery_unlocks,
            kaguya_native::ui_pack::PercentageRoundingPolicy::Floor
        ),
        42
    );
    app.close();

    // text instruction applies the same layer-0 hook.
    let text_layers = vec![vec![layer0(20)]];
    let text_fixture = write_fixture(
        &tmp,
        "game_text",
        &[instruction(0x07, &text_payload(0, 0, 1))],
        &text_layers,
    );
    // Only while a save is being restored; ordinary lines show no layers.
    let mut text_app = app_for(&text_fixture, None, true, false);
    text_app.runtime.vm.scene.restoring = true;
    text_app.logic_tick();
    assert!(
        text_app
            .config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, "g2", "fm:20")
    );
    let text_events = unlock_events(&text_app);
    assert_eq!(text_events.len(), 1);
    assert_eq!(text_events[0].data.get("event_source"), Some(&json!("text")));
    text_app.close();

    // choice instruction applies the same layer-0 hook.
    let menu_layers = vec![vec![layer0(21)]];
    let menu_fixture = write_fixture(
        &tmp,
        "game_menu",
        &[instruction(0x08, &menu_payload(1, 0, 1))],
        &menu_layers,
    );
    let mut menu_app = app_for(&menu_fixture, None, true, false);
    menu_app.runtime.vm.scene.restoring = true;
    menu_app.logic_tick();
    assert!(
        menu_app
            .config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, "g2", "fm:21")
    );
    let menu_events = unlock_events(&menu_app);
    assert_eq!(menu_events.len(), 1);
    assert_eq!(menu_events[0].data.get("event_source"), Some(&json!("menu")));
    menu_app.close();

    // The picture prompt rebuild source is consumed too (no replay gate).
    let rebuild_layers = vec![vec![layer0(10)]];
    let rebuild_fixture = write_fixture(
        &tmp,
        "game_rebuild",
        &[instruction(0x04, b"")],
        &rebuild_layers,
    );
    let mut rebuild_app = app_for(&rebuild_fixture, None, true, false);
    rebuild_app.runtime.vm.apply_layer_group(0, "picture_choice");
    rebuild_app.process_gallery_events();
    assert!(
        rebuild_app
            .config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, "g1", "fm:10#0")
    );
    assert_eq!(
        unlock_events(&rebuild_app)[0]
            .data
            .get("event_source"),
        Some(&json!("picture_choice"))
    );
    rebuild_app.close();
}

#[test]
fn gameplay_scene_register_label_mapping_replay_invalid_and_ambiguous() {
    let tmp = TempDir::new("gallery_unlock_scene");
    let fixture = write_fixture(
        &tmp,
        "game",
        &[
            scene_inst(0), // NamedPosition[0] = s2 -> cell sg1/c_s2, not first cell
            scene_inst(0), // idempotent
            scene_inst(99), // invalid label id
            scene_inst(3), // s_amb matches two cells -> first + warning
            instruction(0x04, b""),
        ],
        &[],
    );
    let mut app = app_for(&fixture, None, true, false);
    app.logic_tick();
    assert!(
        app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Scene, "sg1", "c_s2")
    );
    assert!(
        !app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Scene, "sg1", "c_s1")
    );
    assert!(
        app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Scene, "sg2", "c_amb1")
    );
    assert!(
        !app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Scene, "sg2", "c_amb2")
    );
    let events = unlock_events(&app);
    assert_eq!(events.len(), 2);
    assert_eq!(events[0].data.get("kind"), Some(&json!("scene")));
    assert_eq!(events[0].data.get("reason"), Some(&json!("gameplay_scene_register")));
    assert_eq!(events[0].data.get("source"), Some(&json!("gameplay")));
    assert_eq!(events[0].data.get("scene_id"), Some(&json!(0)));
    assert_eq!(events[0].data.get("label"), Some(&json!("s2")));
    assert_eq!(events[0].data.get("group"), Some(&json!("sg1")));
    assert_eq!(events[0].data.get("item"), Some(&json!("c_s2")));
    assert_eq!(diag_count(&app, "gallery.gameplay_named_position_invalid"), 1);
    assert_eq!(diag_count(&app, "gallery.gameplay_named_position_ambiguous"), 1);
    let saved = GameConfig::load(&fixture.config_path()).unwrap();
    assert_eq!(saved.gallery_unlocks, app.config.gallery_unlocks);
    app.close();

    // replay != 0 ends the replay without reading the operand, registering or
    // unlocking.
    let replay_fixture = write_fixture(
        &tmp,
        "game_replay",
        &[set_inst(5, 1), scene_inst(0), instruction(0x04, b"")],
        &[],
    );
    let mut replay_app = app_for(&replay_fixture, None, true, false);
    replay_app.logic_tick();
    assert!(replay_app.runtime.vm.registered_scenes.is_empty());
    assert!(replay_app.config.gallery_unlocks.is_empty());
    assert!(unlock_events(&replay_app).is_empty());
    let scene_events: Vec<_> = replay_app
        .runtime
        .events()
        .iter()
        .filter(|event| event.kind == "scene")
        .collect();
    assert!(!scene_events.is_empty());
    assert!(scene_events
        .iter()
        .all(|event| event.data.get("action") == Some(&json!("replay_end"))));
    assert_eq!(
        replay_app.runtime.last_reason.as_deref(),
        Some("scene_replay_end"),
        "scene register instruction under replay ends the replay"
    );
    assert!(!replay_fixture.config_path().exists());
    replay_app.close();
}

#[test]
fn gameplay_unlocks_global_persistence_save_load_restart_and_legacy_secret() {
    let tmp = TempDir::new("gallery_unlock_persist");
    let layers = vec![vec![layer0(10)]];
    let fixture = write_fixture(
        &tmp,
        "game",
        &[
            update_payload(0, 0, None),
            scene_inst(0),
            instruction(0x07, &text_payload(0, 0, 1)),
            instruction(0x04, b""),
        ],
        &layers,
    );
    // Seed a legacy secret file that must remain untouched by native saves.
    let secret_bytes = secret_ini(&[0], &[0], 7, 5);
    fs::write(fixture.secret_path(), &secret_bytes).unwrap();

    let mut app = app_for(&fixture, None, true, false);
    app.logic_tick();
    assert!(
        app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, "g1", "fm:10#0")
    );
    assert!(
        app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Scene, "sg1", "c_s2")
    );
    let expected = app.config.gallery_unlocks.clone();
    let events_after_unlock = unlock_events(&app).len();
    assert_eq!(events_after_unlock, 4);

    // Save normal, quick, auto slots; slots contain no gallery unlock state.
    assert!(app.save_slot(1));
    assert!(app.quick_save());
    app.save_load_tab = SaveLoadTab::Auto;
    assert!(app.save_slot(1));
    let normal_path = app
        .save_store
        .slot_path_for_v58(SlotFamily::Normal, 1)
        .unwrap();
    let quick_path = app
        .save_store
        .slot_path_for_v58(SlotFamily::Quick, 1)
        .unwrap();
    let auto_path = app
        .save_store
        .slot_path_for_v58(SlotFamily::Auto, 1)
        .unwrap();
    for path in [&normal_path, &quick_path, &auto_path] {
        let text = fs::read_to_string(path).unwrap();
        assert!(!text.contains("gallery_unlocks"), "slot leaked unlocks: {path:?}");
        assert!(!text.contains("fm:10#0"));
        let value: Value = serde_json::from_str(&text).unwrap();
        assert!(value.get("state").is_some());
    }
    assert_eq!(fs::read(fixture.secret_path()).unwrap(), secret_bytes);

    // Loading each slot / new game / replay load does not change global unlocks.
    app.save_load_tab = SaveLoadTab::Normal;
    assert!(app.load_slot(1), "load normal failed: logs={:?} err={:?}", app.logs, app.error);
    assert_eq!(app.config.gallery_unlocks, expected);
    app.save_load_tab = SaveLoadTab::Quick;
    assert!(app.load_slot(1), "load quick failed: logs={:?} err={:?}", app.logs, app.error);
    assert_eq!(app.config.gallery_unlocks, expected);
    app.save_load_tab = SaveLoadTab::Auto;
    assert!(app.load_slot(1), "load auto failed: logs={:?} err={:?}", app.logs, app.error);
    assert_eq!(app.config.gallery_unlocks, expected);
    app.runtime.start_new_game(None).unwrap();
    app.process_gallery_events();
    assert_eq!(app.config.gallery_unlocks, expected);
    app.runtime.start_load_replay(0, 0x10).unwrap();
    app.process_gallery_events();
    assert_eq!(app.config.gallery_unlocks, expected);
    assert_eq!(unlock_events(&app).len(), events_after_unlock);
    assert_eq!(fs::read(fixture.secret_path()).unwrap(), secret_bytes);
    let saved_config = GameConfig::load(&fixture.config_path()).unwrap();
    assert_eq!(saved_config.gallery_unlocks, expected);
    app.close();

    // Restart app with same config: unlocks reload, counters/percentage match.
    let mut restarted = app_for(&fixture, None, true, false);
    assert_eq!(restarted.config.gallery_unlocks, expected);
    let game = Game::load(&fixture.dir).unwrap();
    let screen = GalleryScreen::build(&game, None);
    assert_eq!(screen.data.unlocked_total(GalleryKind::Cg, &expected), 3);
    assert_eq!(screen.data.unlocked_total(GalleryKind::Scene, &expected), 1);
    restarted.close();

    // Missing and corrupt config start empty.
    let missing_fixture = write_fixture(
        &tmp,
        "game_missing",
        &[instruction(0x04, b"")],
        &[],
    );
    let mut missing = app_for(&missing_fixture, None, true, false);
    assert!(missing.config.gallery_unlocks.is_empty());
    missing.close();
    fs::write(missing_fixture.config_path(), "{ not valid json").unwrap();
    let mut corrupt = app_for(&missing_fixture, None, true, false);
    assert!(corrupt.config.gallery_unlocks.is_empty());
    corrupt.close();

    // Legacy secret.ini import uses thumbnail record order (g2,g1,g3) -> Cg group/
    // item order and scene gallery flatten order, raw keyed byte semantics.
    let legacy_fixture = write_fixture(
        &tmp,
        "game_legacy",
        &[instruction(0x04, b"")],
        &[],
    );
    write_config(
        &legacy_fixture,
        json!({"format": CONFIG_FORMAT, "config_version": 2}),
    );
    // Order: g2[fm:20,fm:21], g1[fm:10#0,fm:11,fm:10#1], g3[fm:10,fm:30]
    // Scenes order: sg1[c_s1,c_s2], sg2[c_s3,c_amb1,c_amb2]
    let legacy_bytes = secret_ini(&[0, 4, 5], &[1, 3], 7, 5);
    fs::write(legacy_fixture.secret_path(), &legacy_bytes).unwrap();
    let mut legacy_app = app_for(&legacy_fixture, None, true, false);
    assert!(legacy_app.open_gallery_mode(GalleryKind::Cg, false));
    let state = &legacy_app.config.gallery_unlocks;
    assert!(state.is_unlocked(GalleryKind::Cg, "g2", "fm:20"));
    assert!(!state.is_unlocked(GalleryKind::Cg, "g2", "fm:21"));
    assert!(!state.is_unlocked(GalleryKind::Cg, "g1", "fm:10#0"));
    assert!(state.is_unlocked(GalleryKind::Cg, "g1", "fm:10#1"));
    assert!(!state.is_unlocked(GalleryKind::Cg, "g1", "fm:11"));
    assert!(state.is_unlocked(GalleryKind::Cg, "g3", "fm:10"));
    assert!(!state.is_unlocked(GalleryKind::Cg, "g3", "fm:30"));
    assert!(!state.is_unlocked(GalleryKind::Scene, "sg1", "c_s1"));
    assert!(state.is_unlocked(GalleryKind::Scene, "sg1", "c_s2"));
    assert!(!state.is_unlocked(GalleryKind::Scene, "sg2", "c_s3"));
    assert!(state.is_unlocked(GalleryKind::Scene, "sg2", "c_amb1"));
    assert!(!state.is_unlocked(GalleryKind::Scene, "sg2", "c_amb2"));
    assert_eq!(diag_count(&legacy_app, "gallery.secret_ini_imported"), 1);
    assert_eq!(fs::read(legacy_fixture.secret_path()).unwrap(), legacy_bytes);
    legacy_app.close();

    // Count mismatch warns and leaves state empty; native config key (even
    // empty) suppresses legacy import entirely.
    let mismatch_fixture = write_fixture(
        &tmp,
        "game_legacy_mismatch",
        &[instruction(0x04, b"")],
        &[],
    );
    write_config(
        &mismatch_fixture,
        json!({"format": CONFIG_FORMAT, "config_version": 2}),
    );
    fs::write(
        mismatch_fixture.secret_path(),
        secret_ini(&[0], &[0], 6, 5),
    )
    .unwrap();
    let mut mismatch_app = app_for(&mismatch_fixture, None, true, false);
    assert!(mismatch_app.open_gallery_mode(GalleryKind::Cg, false));
    assert!(mismatch_app.config.gallery_unlocks.is_empty());
    assert_eq!(
        diag_count(&mismatch_app, "gallery.secret_ini_cg_count_mismatch"),
        1
    );
    mismatch_app.close();

    let authoritative_fixture = write_fixture(
        &tmp,
        "game_legacy_authoritative",
        &[instruction(0x04, b"")],
        &[],
    );
    write_config(
        &authoritative_fixture,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "gallery_unlocks": {"cg": [], "scene": []}
        }),
    );
    fs::write(
        authoritative_fixture.secret_path(),
        secret_ini(&[0, 4, 5], &[1, 3], 7, 5),
    )
    .unwrap();
    let mut auth_app = app_for(&authoritative_fixture, None, true, false);
    assert!(auth_app.open_gallery_mode(GalleryKind::Cg, false));
    assert!(auth_app.config.gallery_unlocks.is_empty());
    assert_eq!(diag_count(&auth_app, "gallery.secret_ini_imported"), 0);
    auth_app.close();
}

#[test]
fn gameplay_unlocks_custom_pack_key_and_missing_visuals() {
    let tmp = TempDir::new("gallery_unlock_custom");
    let layers = vec![vec![layer0(10)]];
    let fixture = write_fixture(
        &tmp,
        "game",
        &[
            update_payload(0, 0, None),
            scene_inst(0),
            instruction(0x04, b""),
        ],
        &layers,
    );
    write_config(
        &fixture,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "custom_unlocks": {
                "cg": [{"group": "g1", "item": "fm:11"}],
                "scene": [{"group": "sg2", "item": "c_s3"}]
            }
        }),
    );
    let pack = UiPack::from_json_str(
        &json!({"gallery": {"config": {"unlocks_key": "custom_unlocks"}}}).to_string(),
    )
    .unwrap();
    let mut app = app_for(&fixture, Some(pack), true, false);
    assert!(
        app.config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, "g1", "fm:11")
    );
    app.logic_tick();
    // Logical unlocks work even though the fixture has no gallery artwork.
    for (group, item) in expected_cg_unlocks_for_layer_group_10() {
        assert!(app
            .config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, group, item));
    }
    assert!(app
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Scene, "sg1", "c_s2"));
    let raw: Value = serde_json::from_str(&fs::read_to_string(fixture.config_path()).unwrap()).unwrap();
    assert!(raw.get("custom_unlocks").is_some());
    assert!(raw.get("gallery_unlocks").is_none());
    let custom = raw["custom_unlocks"].clone();
    let (restored, _) = GalleryUnlockState::from_json_value(&custom);
    assert_eq!(restored, app.config.gallery_unlocks);
    assert!(restored.is_unlocked(GalleryKind::Cg, "g1", "fm:11"));
    assert!(restored.is_unlocked(GalleryKind::Cg, "g1", "fm:10#0"));
    assert!(restored.is_unlocked(GalleryKind::Scene, "sg1", "c_s2"));
    assert!(app.open_gallery_mode(GalleryKind::Cg, false));
    app.close();
}

#[test]
fn gameplay_unlock_policy_matrix_and_program_all_flags() {
    let tmp = TempDir::new("gallery_unlock_policy");
    let layers = vec![vec![layer0(10)]];

    // OnDisplay: gameplay CG + scene unlock, gallery CG detail + scene replay
    // launch still unlock.
    let display_fixture = write_fixture(
        &tmp,
        "game_display",
        &[
            update_payload(0, 0, None),
            scene_inst(0),
            instruction(0x04, b""),
        ],
        &layers,
    );
    let mut display = app_for(&display_fixture, Some(policy_pack("on_display")), true, false);
    display.logic_tick();
    assert!(display
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Cg, "g1", "fm:10#0"));
    assert!(display
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Scene, "sg1", "c_s2"));
    // Gallery UI CG detail navigation and scene replay launch.
    let ui_fixture = write_fixture(
        &tmp,
        "game_display_ui",
        &[instruction(0x04, b"")],
        &layers,
    );
    write_config(
        &ui_fixture,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "gallery_unlocks": {
                "cg": [{"group": "g1", "item": "fm:10#0"}],
                "scene": []
            }
        }),
    );
    let mut ui_display = app_for(&ui_fixture, Some(policy_pack("on_display")), true, false);
    assert!(ui_display.open_gallery_mode(GalleryKind::Cg, false));
    ui_display.present_frame().unwrap();
    click_gallery_hit(&mut ui_display, GALLERY_HIT_CELL_BASE);
    assert!(ui_display.gallery_view.detail.is_some());
    ui_display.present_frame().unwrap();
    click_gallery_hit(&mut ui_display, GALLERY_HIT_DETAIL_DIFF_NEXT);
    assert!(ui_display
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Cg, "g1", "fm:11"));
    ui_display.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    ui_display.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(ui_display.open_gallery_mode(GalleryKind::Scene, false));
    ui_display.present_frame().unwrap();
    click_gallery_hit(&mut ui_display, GALLERY_HIT_CELL_BASE);
    finish_gallery_fade(&mut ui_display);
    assert!(ui_display
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Scene, "sg1", "c_s1"));
    ui_display.close();
    display.close();

    // OnReplay: gameplay CG layers blocked, scene register allowed; CG detail
    // blocked, scene replay launch allowed; program 4 sets Scene only.
    let replay_fixture = write_fixture(
        &tmp,
        "game_replay_policy",
        &[
            update_payload(0, 0, None),
            scene_inst(0),
            program_inst(4),
            instruction(0x04, b""),
        ],
        &layers,
    );
    let mut replay = app_for(&replay_fixture, Some(policy_pack("on_replay")), true, false);
    replay.logic_tick();
    assert!(!replay
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Cg, "g1", "fm:10#0"));
    assert!(replay
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Scene, "sg1", "c_s2"));
    // Program id 4 under OnReplay sets all scene cells but no CG variations.
    let game = Game::load(&replay_fixture.dir).unwrap();
    let index = GalleryGameplayIndex::from_game(&game);
    assert_eq!(index.scene_cells.len(), 5);
    assert_eq!(
        replay
            .config
            .gallery_unlocks
            .scene
            .values()
            .map(|items| items.len())
            .sum::<usize>(),
        5
    );
    assert!(replay.config.gallery_unlocks.cg.is_empty());
    let all_events: Vec<_> = replay
        .runtime
        .events()
        .iter()
        .filter(|event| event.kind == "gallery_unlock_all")
        .collect();
    assert_eq!(all_events.len(), 1);
    assert_eq!(all_events[0].data.get("kinds"), Some(&json!(["scene"])));
    replay.close();

    // OnReplay gallery CG detail navigation remains blocked; scene launch allowed.
    write_config(
        &ui_fixture,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "gallery_unlocks": {
                "cg": [{"group": "g1", "item": "fm:10#0"}],
                "scene": []
            }
        }),
    );
    let mut ui_replay = app_for(&ui_fixture, Some(policy_pack("on_replay")), true, false);
    assert!(ui_replay.open_gallery_mode(GalleryKind::Cg, false));
    ui_replay.present_frame().unwrap();
    click_gallery_hit(&mut ui_replay, GALLERY_HIT_CELL_BASE);
    ui_replay.present_frame().unwrap();
    click_gallery_hit(&mut ui_replay, GALLERY_HIT_DETAIL_DIFF_NEXT);
    assert_eq!(ui_replay.gallery_view.detail.as_ref().unwrap().variation_index, 1);
    assert!(!ui_replay
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Cg, "g1", "fm:11"));
    ui_replay.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    ui_replay.handle_event(&InputEvent::keydown(SDLK_ESCAPE));
    assert!(ui_replay.open_gallery_mode(GalleryKind::Scene, false));
    ui_replay.present_frame().unwrap();
    click_gallery_hit(&mut ui_replay, GALLERY_HIT_CELL_BASE);
    finish_gallery_fade(&mut ui_replay);
    assert!(ui_replay
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Scene, "sg1", "c_s1"));
    ui_replay.close();

    // Explicit: no automatic gameplay/UI/program updates; preloaded config survives.
    let explicit_fixture = write_fixture(
        &tmp,
        "game_explicit",
        &[
            update_payload(0, 0, None),
            scene_inst(0),
            program_inst(4),
            program_inst(5),
            instruction(0x04, b""),
        ],
        &layers,
    );
    write_config(
        &explicit_fixture,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "gallery_unlocks": {
                "cg": [{"group": "g1", "item": "fm:11"}],
                "scene": [{"group": "sg2", "item": "c_s3"}]
            }
        }),
    );
    let mut explicit = app_for(&explicit_fixture, Some(policy_pack("explicit")), true, false);
    let preloaded = explicit.config.gallery_unlocks.clone();
    explicit.logic_tick();
    assert_eq!(explicit.config.gallery_unlocks, preloaded);
    assert!(unlock_events(&explicit).is_empty());
    assert_eq!(event_count(&explicit, "gallery_unlock_all"), 0);
    assert_eq!(event_count(&explicit, "gallery_clear_all"), 0);
    explicit.close();

    // Program 4/5 under OnDisplay sets/clears all CG+Scene keys, preserves
    // separate VM display flags, emits summary events, and is idempotent.
    let program4_fixture = write_fixture(
        &tmp,
        "game_program4",
        &[program_inst(4), program_inst(4), instruction(0x04, b"")],
        &layers,
    );
    let mut program4 = app_for(&program4_fixture, None, true, false);
    program4.logic_tick();
    let game = Game::load(&program4_fixture.dir).unwrap();
    let expected_index = GalleryGameplayIndex::from_game(&game);
    assert_eq!(expected_index.cg_variations.len(), 7);
    assert_eq!(expected_index.scene_cells.len(), 5);
    for target in &expected_index.cg_variations {
        assert!(program4
            .config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Cg, &target.group, &target.item));
    }
    for target in &expected_index.scene_cells {
        assert!(program4
            .config
            .gallery_unlocks
            .is_unlocked(GalleryKind::Scene, &target.group, &target.item));
    }
    assert_eq!(
        program4.runtime.vm.program_state_flags.get("object_toggle_argument"),
        Some(&json!(1))
    );
    assert_eq!(event_count(&program4, "gallery_unlock_all"), 1);
    let event = program4
        .runtime
        .events()
        .iter()
        .find(|event| event.kind == "gallery_unlock_all")
        .unwrap();
    assert_eq!(event.data.get("program_id"), Some(&json!(4)));
    assert_eq!(event.data.get("source"), Some(&json!("gameplay")));
    assert_eq!(event.data.get("kinds"), Some(&json!(["cg", "scene"])));
    assert_eq!(event.data.get("changed"), Some(&json!(12)));
    let saved = GameConfig::load(&program4_fixture.config_path()).unwrap();
    assert_eq!(saved.gallery_unlocks, program4.config.gallery_unlocks);
    program4.close();

    // Program 5 clears all Cg+Scene keys; the toggle argument follows.
    let program5_fixture = write_fixture(
        &tmp,
        "game_program5",
        &[program_inst(5), instruction(0x04, b"")],
        &layers,
    );
    write_config(
        &program5_fixture,
        json!({
            "format": CONFIG_FORMAT,
            "config_version": 2,
            "gallery_unlocks": program4_snapshot_json()
        }),
    );
    let mut program5 = app_for(&program5_fixture, None, true, false);
    program5.logic_tick();
    assert!(program5.config.gallery_unlocks.is_empty());
    assert_eq!(
        program5.runtime.vm.program_state_flags.get("object_toggle_argument"),
        Some(&json!(0))
    );
    assert_eq!(event_count(&program5, "gallery_clear_all"), 1);
    let clear = program5
        .runtime
        .events()
        .iter()
        .find(|event| event.kind == "gallery_clear_all")
        .unwrap();
    assert_eq!(clear.data.get("program_id"), Some(&json!(5)));
    assert_eq!(clear.data.get("changed"), Some(&json!(12)));
    assert_eq!(
        GameConfig::load(&program5_fixture.config_path())
            .unwrap()
            .gallery_unlocks,
        GalleryUnlockState::default()
    );
    program5.close();
}

fn program4_snapshot_json() -> Value {
    let mut cg = Vec::new();
    for (group, items) in [
        ("g1", vec!["fm:10#0", "fm:11", "fm:10#1"]),
        ("g2", vec!["fm:20", "fm:21"]),
        ("g3", vec!["fm:10", "fm:30"]),
    ] {
        for item in items {
            cg.push(json!({"group": group, "item": item}));
        }
    }
    let scene = [
        ("sg1", "c_s1"),
        ("sg1", "c_s2"),
        ("sg2", "c_s3"),
        ("sg2", "c_amb1"),
        ("sg2", "c_amb2"),
    ]
    .into_iter()
    .map(|(group, item)| json!({"group": group, "item": item}))
    .collect::<Vec<_>>();
    json!({"cg": cg, "scene": scene})
}

#[test]
fn gameplay_unlock_robustness_no_registry_malformed_and_config_disabled() {
    let tmp = TempDir::new("gallery_unlock_robust");

    // Minimal params with no gallery tables: hooks no-op with one info diagnostic,
    // app/game still runs.
    let minimal_fixture = write_fixture_with(
        &tmp,
        "game_minimal",
        &[
            update_payload(0, 0, None),
            scene_inst(0),
            instruction(0x04, b""),
        ],
        &[vec![layer0(10)]],
        |params| {
            params.picture_groups.clear();
            params.thumbnails.clear();
            params.picture_gallery.clear();
            params.scene_gallery.clear();
            params.named_positions.clear();
            params.scene_names.clear();
        },
    );
    let mut minimal = app_for(&minimal_fixture, None, true, false);
    minimal.logic_tick();
    assert!(minimal.config.gallery_unlocks.is_empty());
    assert_eq!(diag_count(&minimal, "gallery.gameplay_no_registry"), 1);
    assert!(!minimal_fixture.config_path().exists());
    minimal.close();

    // Invalid Cg mapping/out-of-range layer group and missing picture gallery Cg entry:
    // warn once, skip invalid, valid entries still unlock.
    let malformed_fixture = write_fixture_with(
        &tmp,
        "game_malformed",
        &[update_payload(0, 0, None), instruction(0x04, b"")],
        &[vec![layer0(10)]],
        |params| {
            params.picture_groups.push(("g_bad".into(), vec![999, 10]));
            params.picture_gallery.push(CgSpec {
                name: "cgroup3".into(),
                items: vec![("missing_cg".into(), (0, 0), 0)],
            });
            params.named_positions.push(("orphan_label".into(), 0, 0x10));
        },
    );
    let mut malformed = app_for(&malformed_fixture, None, true, false);
    malformed.logic_tick();
    assert!(malformed
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Cg, "g1", "fm:10#0"));
    assert!(malformed
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Cg, "g_bad", "fm:10"));
    assert_eq!(
        diag_count(&malformed, "gallery.gameplay_cg_layer_group_invalid"),
        1
    );
    assert_eq!(diag_count(&malformed, "gallery.gameplay_cg_mapping_missing"), 1);
    // Inject malformed layer event and unmapped named position event directly;
    // both skip safely with throttled diagnostics and no panic.
    malformed.runtime.vm.emit(
        "layer",
        Map::from_iter([
            ("group_index".to_string(), json!(0)),
            (
                "records".to_string(),
                json!([42, {"layer": 0, "layer_group": "not-int"}]),
            ),
        ]),
    );
    malformed.runtime.vm.emit(
        "scene",
        Map::from_iter([
            ("action".to_string(), json!("register")),
            ("scene_id".to_string(), json!(4)),
        ]),
    );
    let before = unlock_events(&malformed).len();
    malformed.process_gallery_events();
    assert_eq!(unlock_events(&malformed).len(), before);
    assert_eq!(diag_count(&malformed, "gallery.gameplay_layer_record_invalid"), 1);
    assert_eq!(diag_count(&malformed, "gallery.gameplay_named_position_unmapped"), 1);
    malformed.close();

    // Config disabled: state updates in memory, no config file is written and
    // events report persisted=false.
    let disabled_fixture = write_fixture(
        &tmp,
        "game_config_disabled",
        &[
            update_payload(0, 0, None),
            scene_inst(0),
            instruction(0x04, b""),
        ],
        &[vec![layer0(10)]],
    );
    let mut disabled = app_for(&disabled_fixture, None, false, false);
    disabled.logic_tick();
    assert!(disabled
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Cg, "g1", "fm:10#0"));
    assert!(disabled
        .config
        .gallery_unlocks
        .is_unlocked(GalleryKind::Scene, "sg1", "c_s2"));
    assert!(!disabled_fixture.config_path().exists());
    assert!(unlock_events(&disabled)
        .iter()
        .all(|event| event.data.get("persisted") == Some(&json!(false))));
    disabled.close();
}

#[test]
fn legacy_secret_cg_order_fallback_diagnostic_without_thumbnails() {
    let tmp = TempDir::new("gallery_secret_fallback");
    let fixture = write_fixture_with(
        &tmp,
        "game_no_thumbs",
        &[instruction(0x04, b"")],
        &[],
        |params| {
            params.thumbnails.clear();
        },
    );
    let game = Game::load(&fixture.dir).unwrap();
    let screen = GalleryScreen::build(&game, None);
    assert_eq!(
        screen.data.secret_cg_order,
        vec![
            ("g1".to_string(), "fm:10#0".to_string()),
            ("g1".to_string(), "fm:11".to_string()),
            ("g1".to_string(), "fm:10#1".to_string()),
            ("g2".to_string(), "fm:20".to_string()),
            ("g2".to_string(), "fm:21".to_string()),
            ("g3".to_string(), "fm:10".to_string()),
            ("g3".to_string(), "fm:30".to_string()),
        ]
    );
    assert!(screen.data.secret_cg_order_fallback_reason.is_some());
    let bytes = secret_ini(&[0], &[0], 7, 5);
    let parsed =
        kaguya_native::persistence::parse_secret_ini_with_key(&bytes, Some(&KEY)).unwrap();
    let mut diags = Vec::new();
    let imported = unlocks_from_secret(&screen.data, &parsed, &mut diags);
    assert!(imported.is_unlocked(GalleryKind::Cg, "g1", "fm:10#0"));
    assert!(diags
        .iter()
        .any(|diag| diag.code == "gallery.secret_ini_cg_order_fallback"));
}
