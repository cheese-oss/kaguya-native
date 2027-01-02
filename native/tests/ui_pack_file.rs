//! One pack file for a game: sharing one JSON file across the UI, title and
//! selection roles, synthetic data only.

#[path = "common/mod.rs"]
mod common;

use std::fs;
use std::path::PathBuf;

use common::*;
use kaguya_native::app::{InteractiveApp, PlayOptions};
use kaguya_native::gallery::GalleryScreen;
use kaguya_native::music::MusicScreen;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::sdl3::{Sdl, SyntheticSDL3};
use serde_json::{Value, json};

fn all_pack() -> Value {
    json!({
        "schema_version": 1,
        "variables": {"replay": 9, "result": {"index": 200}, "likability": {}},
        "selection": {"bgm_ref": "BGM43.ogg"},
        "assets": {"selection": {"base": "syn_base.bmp"}, "likability": {}},
        "title": {"assets": {"buttons": {"start": {"rect": [10, 20, 30, 40]}}}},
        "name_dialog": {"display_labels": {"heading": "Syn heading"}},
        "gallery": {},
        "music": {},
        "save_load": {},
        "map": {},
    })
}

struct Files {
    tmp: TempDir,
    game: PathBuf,
}

impl Files {
    fn new(name: &str) -> Self {
        let tmp = TempDir::new(name);
        let game = tmp.path.join("game");
        let mut params = ParamsSpec::new((5, 7));
        params.screen = (1280, 720);
        params.file_table = vec![FileSpec::Plain("main.scr".into())];
        let script = build_script(&[instruction(0x04, b"")], 0, None, &[], b"");
        write_game_dir(
            &game,
            &params,
            &MessageBuilder::default(),
            &[AssetSpec::new("scr", "main.scr", &script)],
        );
        Self { tmp, game }
    }

    fn write(&self, name: &str, value: &Value) -> String {
        let path = self.tmp.path.join(name);
        fs::write(&path, value.to_string()).unwrap();
        path.to_string_lossy().into_owned()
    }

    fn app(
        &self,
        selection: Option<&str>,
        title: Option<&str>,
        ui: Option<&str>,
    ) -> InteractiveApp {
        let runtime = HeadlessRuntime::from_game_dir(
            &self.game,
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
                show_title_menu: true,
                window_size: Some((1280, 720)),
                save_dir: Some(self.tmp.path.join("saves").to_string_lossy().into_owned()),
                config_enabled: false,
                selection_pack_path: selection.map(str::to_string),
                title_pack_path: title.map(str::to_string),
                ui_pack_path: ui.map(str::to_string),
                ..PlayOptions::default()
            },
        )
        .unwrap();
        app.setup_display();
        app
    }
}

/// Every warning about an unknown key, from startup and from each screen.
fn unknown_key_reports(app: &InteractiveApp) -> Vec<String> {
    let mut found: Vec<String> = app
        .runtime
        .vm
        .diagnostics
        .iter()
        .map(|d| d.message.clone())
        .collect();
    let ui = app.ui_pack.as_ref();
    found.extend(GalleryScreen::build(app.runtime.game(), ui).warnings);
    found.extend(MusicScreen::build(app.runtime.game(), ui).warnings);
    found.retain(|message| message.contains("unknown key"));
    found
}

fn title_start_rect(app: &InteractiveApp) -> Option<i32> {
    let title = app.title_pack.as_ref()?;
    title.title.assets.buttons.get("start")?.rect.map(|r| r.x)
}

fn selection_base(app: &InteractiveApp) -> bool {
    app.selection_pack
        .as_ref()
        .is_some_and(|pack| pack.assets.selection.base.is_some())
}

fn dialog_heading(app: &InteractiveApp) -> Option<String> {
    app.title_pack
        .as_ref()?
        .name_dialog
        .display_labels
        .heading
        .clone()
}

#[test]
fn one_file_in_all_three_roles() {
    let files = Files::new("pack_case1");
    let all = files.write("all.json", &all_pack());
    let app = files.app(Some(&all), Some(&all), Some(&all));
    assert_eq!(title_start_rect(&app), Some(10));
    assert_eq!(dialog_heading(&app).as_deref(), Some("Syn heading"));
    assert!(selection_base(&app));
    let ui = app.ui_pack.as_ref().unwrap();
    assert!(ui.gallery.is_some() && ui.music_pack.is_some() && ui.map.is_some());
    assert_eq!(app.replay_variable, Some(9));
    assert_eq!(unknown_key_reports(&app), Vec::<String>::new());
}

#[test]
fn the_ui_pack_alone_supplies_title_and_selection_data() {
    let files = Files::new("pack_case2");
    let all = files.write("all.json", &all_pack());
    let app = files.app(None, None, Some(&all));
    assert_eq!(title_start_rect(&app), Some(10));
    assert_eq!(dialog_heading(&app).as_deref(), Some("Syn heading"));
    assert!(selection_base(&app));
    let selection = app.selection_pack.as_ref().unwrap();
    assert_eq!(selection.variables.result, Some(200));
    assert_eq!(selection.bgm_ref, vec![Some("BGM43.ogg".to_string())]);
    assert_eq!(app.replay_variable, Some(9));
    assert_eq!(unknown_key_reports(&app), Vec::<String>::new());
}

#[test]
fn an_explicit_title_pack_wins_as_a_whole() {
    let files = Files::new("pack_case3");
    let all = files.write("all.json", &all_pack());
    let other = files.write(
        "T.json",
        &json!({
            "schema_version": 1,
            "title": {"assets": {"buttons": {"start": {"rect": [77, 1, 2, 3]}}}},
        }),
    );
    let app = files.app(None, Some(&other), Some(&all));
    assert_eq!(title_start_rect(&app), Some(77));
    assert_eq!(dialog_heading(&app), None);
    assert!(selection_base(&app));
    assert!(app.ui_pack.as_ref().unwrap().map.is_some());
    // `replay` comes from another pack when the title pack has none.
    assert_eq!(app.replay_variable, Some(9));
}

#[test]
fn an_explicit_selection_pack_wins_as_a_whole() {
    let files = Files::new("pack_case4");
    let all = files.write("all.json", &all_pack());
    let empty = files.write("S.json", &json!({"schema_version": 1}));
    let app = files.app(Some(&empty), None, Some(&all));
    assert!(app.selection_pack.as_ref().unwrap().is_empty());
    assert!(app.selection_pack.as_ref().unwrap().bgm_ref.is_empty());
    assert_eq!(title_start_rect(&app), Some(10));
    assert_eq!(dialog_heading(&app).as_deref(), Some("Syn heading"));
}

#[test]
fn an_unknown_root_key_is_reported_once() {
    let files = Files::new("pack_case5");
    let mut value = all_pack();
    value["syn_extra"] = json!(1);
    let all = files.write("all.json", &value);
    let app = files.app(Some(&all), Some(&all), Some(&all));
    let reports = unknown_key_reports(&app);
    assert_eq!(reports.len(), 1, "{reports:?}");
    assert!(reports[0].contains("syn_extra"));
    assert_eq!(title_start_rect(&app), Some(10));
    assert!(selection_base(&app));
}

#[test]
fn the_file_as_selection_pack_only() {
    let files = Files::new("pack_case6");
    let all = files.write("all.json", &all_pack());
    let app = files.app(Some(&all), None, None);
    assert!(selection_base(&app));
    assert!(app.title_pack.is_none());
    assert!(app.ui_pack.is_none());
    assert_eq!(unknown_key_reports(&app), Vec::<String>::new());
}

#[test]
fn a_fault_in_another_readers_section_is_ignored() {
    let files = Files::new("pack_case7");
    let mut value = all_pack();
    value["map"] = json!("not an object");
    let all = files.write("all.json", &value);
    let app = files.app(Some(&all), Some(&all), None);
    assert_eq!(title_start_rect(&app), Some(10));
    assert!(selection_base(&app));
    assert!(
        !app.runtime
            .vm
            .diagnostics
            .iter()
            .any(|d| d.message.contains("map") && d.level == "warning"),
    );
}

#[test]
fn assets_without_a_selection_section_are_used() {
    let files = Files::new("pack_case9");
    let ui = files.write(
        "ui.json",
        &json!({"schema_version": 1, "assets": {"selection": {"base": "syn_base.bmp"}}}),
    );
    let app = files.app(None, None, Some(&ui));
    assert!(selection_base(&app));
    assert_eq!(unknown_key_reports(&app), Vec::<String>::new());
}

#[test]
fn variables_and_title_alone_give_no_selection_data() {
    let files = Files::new("pack_case10");
    let mut value = json!({
        "schema_version": 1,
        "variables": {"replay": 9, "result": {"index": 200}},
        "title": all_pack()["title"],
    });
    let ui = files.write("ui.json", &value);
    let app = files.app(None, None, Some(&ui));
    assert!(app.selection_pack.is_none());
    assert_eq!(title_start_rect(&app), Some(10));
    // Nor do display labels count.
    value["display_labels"] = json!({"screen_title": "Syn"});
    let ui = files.write("labels.json", &value);
    assert!(files.app(None, None, Some(&ui)).selection_pack.is_none());
}
