//! Saves, settings and packs written for earlier versions of this program still
//! load with the same result. Old member names are stood in for by made-up keys
//! of the same form.

mod common;

use common::*;
use kaguya_native::persistence::GameConfig;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::selection::SelectionPack;
use kaguya_native::title::TitlePack;
use serde_json::{Value, json};

fn runtime_for(tmp: &TempDir) -> HeadlessRuntime {
    let dir = tmp.path.join("game");
    let mut params = ParamsSpec::new((5, 8));
    params.file_table = vec![FileSpec::Plain("main.scr".into())];
    let script = build_script(
        &[instruction(0x04, b"")],
        1,
        Some(vec![]),
        &[vec![layer_record_0e(0, 7, 0, 0, 0, 0, b"\xff\0")]],
        b"",
    );
    write_game_dir(
        &dir,
        &params,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            build_profile: Some("D".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn rename(value: &mut Value, from: &str, to: &str) {
    let object = value.as_object_mut().unwrap();
    let member = object.remove(from).unwrap_or_else(|| panic!("no member {from}"));
    object.insert(to.into(), member);
}

#[test]
fn a_state_with_earlier_member_names_loads_without_loss() {
    let tmp = TempDir::new("earlier_state");
    let mut runtime = runtime_for(&tmp);
    let mut state = runtime.snapshot();

    state["variables"][20] = json!(1234);
    state["layer_state"] = json!({"0": {"tag": 14, "layer_group": 7, "x": 3, "y": 4}});
    state["audio_state"]["script_voices"] = json!(["voice_a"]);
    state["current_text"] = json!({"text": "hello", "resume_position": 64});
    state["current_menu"] = json!({"prompt": "which", "call_result": 2});
    state["runtime"]["given_name"] = json!("Made");
    state["runtime"]["family_name"] = json!("Up");
    state["runtime"]["selection_menu"]["entered"] = json!(true);
    state["runtime"]["selection_menu"]["saved_skip_flags"] = json!(3);
    let mut earlier = state.clone();

    rename(&mut earlier["layer_state"]["0"], "layer_group", "zz_map");
    rename(&mut earlier["audio_state"], "script_voices", "zz_voices");
    rename(&mut earlier["current_text"], "resume_position", "zz_point");
    rename(&mut earlier["current_menu"], "call_result", "zz_result");
    rename(&mut earlier["runtime"], "given_name", "zz_first_name");
    rename(&mut earlier["runtime"], "family_name", "zz_last_name");
    rename(&mut earlier["runtime"], "selection_menu", "zz_menu");
    // Made-up screen keys of the same form, one of them unknown.
    earlier["runtime"]["zz_menu"]["queued"] = json!([
        "セーブ試験",
        "ロード試験",
        "ロード試験処理",
        "クイック試験セーブ",
        "クイック試験ロード",
        "設定試験",
        "タイトル試験へ",
        "好感度試験",
        "不明な試験",
    ]);

    runtime.load_state_value(&earlier).unwrap();
    let loaded = runtime.snapshot();
    assert_eq!(loaded["variables"][20], 1234);
    assert_eq!(loaded["layer_state"]["0"]["layer_group"], 7);
    assert_eq!(loaded["layer_state"]["0"]["x"], 3);
    assert_eq!(loaded["audio_state"]["script_voices"], json!(["voice_a"]));
    assert_eq!(loaded["current_text"], state["current_text"]);
    assert_eq!(loaded["current_menu"]["call_result"], 2);
    assert!(loaded["current_menu"].get("zz_result").is_none());
    assert_eq!(loaded["runtime"]["given_name"], "Made");
    assert_eq!(loaded["runtime"]["family_name"], "Up");
    let menu = &loaded["runtime"]["selection_menu"];
    assert_eq!(menu["entered"], true);
    assert_eq!(menu["saved_skip_flags"], 3);
    let mut queued: Vec<&str> = menu["queued"]
        .as_array()
        .unwrap()
        .iter()
        .map(|key| key.as_str().unwrap())
        .collect();
    queued.sort_unstable();
    assert_eq!(
        queued,
        [
            "after load",
            "likability screen",
            "load screen",
            "quick load",
            "quick save",
            "return to title",
            "save screen",
            "settings screen",
        ]
    );

    // The new keys round-trip as they are.
    runtime.load_state_value(&loaded).unwrap();
    assert_eq!(runtime.snapshot()["runtime"], loaded["runtime"]);
}

#[test]
fn an_older_selection_state_with_fewer_members_is_restored() {
    let tmp = TempDir::new("earlier_selection");
    let mut runtime = runtime_for(&tmp);
    for (state_number, entered, exit_prompt_active) in [(2, true, false), (12, true, true)] {
        let mut earlier = runtime.snapshot();
        let object = earlier["runtime"].as_object_mut().unwrap();
        object.remove("selection_menu").unwrap();
        object.insert(
            "zz_menu".into(),
            json!({
                "state": state_number,
                "entered": entered,
                "exit_prompt_active": exit_prompt_active,
                "queued": ["ロード試験処理"],
            }),
        );

        runtime.load_state_value(&earlier).unwrap();
        assert_eq!(
            runtime.snapshot()["runtime"]["selection_menu"],
            json!({
                "state": state_number,
                "entered": entered,
                "saved_skip_flags": 0,
                "saved_overlay_visible": 0,
                "exit_prompt_active": exit_prompt_active,
                "queued": ["after load"],
                "save_chosen": 0,
            })
        );
    }
}

#[test]
fn settings_with_earlier_name_keys_keep_names_and_gallery_progress() {
    let mut current = GameConfig {
        given_name: Some("Made".into()),
        family_name: Some("Up".into()),
        name_registration_skip: true,
        ..GameConfig::default()
    };
    current
        .gallery_unlocks
        .cg
        .entry("group".into())
        .or_default()
        .insert("item".into());
    let mut earlier = current.to_json();
    rename(&mut earlier, "given_name", "zz_first_name");
    rename(&mut earlier, "family_name", "zz_last_name");
    let loaded = GameConfig::from_json(&earlier).unwrap();
    assert_eq!(loaded, current);
}

#[test]
fn older_pack_members_are_ignored_without_warnings() {
    let pack = TitlePack::from_value(&json!({
        "name_dialog": {
            "mask": {"params_field": 5, "family_bit": 2, "given_bit": 1, "default": 3},
            "fields": {
                "family": {"index": 0, "default_source": "anything"},
                "given": {"index": 1, "default_source": ""}
            }
        }
    }))
    .unwrap();
    assert_eq!(pack.warnings, Vec::<String>::new());

    let pack = SelectionPack::from_value(&json!({
        "schema_version": 1,
        "variables": {
            "result": {"index": 200, "name": 7},
            "time": {"index": 201, "name": "anything"}
        }
    }))
    .unwrap();
    assert_eq!(pack.warnings, Vec::<String>::new());
    assert_eq!(pack.variables.result, Some(200));
    assert_eq!(pack.variables.time, Some(201));
}
