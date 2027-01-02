#[path = "common/mod.rs"]
mod common;

use std::path::{Path, PathBuf};

use common::*;
use kaguya_native::render::FrameBuffer;
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::vm::VM;
use serde_json::{Value, json};

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn update_group(group: u32, mode: u8, extra: Option<u32>) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&u32le(group));
    payload.extend_from_slice(&i32le(-1));
    payload.push(mode);
    if let Some(word) = extra {
        payload.extend_from_slice(&u32le(word));
    }
    instruction(0x06, &payload)
}

fn mode8_target(group: u32, target: u8, v1: i16, v2: i16) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&u32le(group));
    payload.extend_from_slice(&i32le(-1));
    payload.push(8);
    payload.push(1);
    payload.push(target);
    payload.extend_from_slice(&i16le(v1));
    payload.extend_from_slice(&i16le(v2));
    instruction(0x06, &payload)
}

fn text_payload(command_index: i32, layer_index: i32, line: i32) -> Vec<u8> {
    let words = [command_index, layer_index, -1, -1, -1, -1, -1, -1, -1, line];
    let mut payload = Vec::new();
    for word in words {
        payload.extend_from_slice(&i32le(word));
    }
    payload
}

fn menu_payload(layer_index: i32) -> Vec<u8> {
    let flat = [
        0i32, 1, // choices
        0, // command index
        layer_index,
        -1, -1, -1, -1, -1, -1, -1, // BGM + banks
        1, // line number
    ];
    let mut payload = vec![0x01, 2];
    for value in flat {
        payload.extend_from_slice(&i32le(value));
    }
    payload
}

fn solid(width: i32, height: i32, color: [u8; 4]) -> Vec<u8> {
    let rows: Vec<Vec<[u8; 4]>> = (0..height)
        .map(|_| vec![color; width as usize])
        .collect();
    build_bmp(width, height, &rows, 24, false, None, 0, b"")
}

fn simple_params() -> ParamsSpec {
    let mut p = ParamsSpec::new((5, 7));
    p.screen = (320, 240);
    p
}

fn layer_groups() -> Vec<Vec<Vec<u8>>> {
    let base = layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0");
    let c1 = layer_record_0e(1, 0, 1, 0, 0, 0, b"\xff\0");
    let c2 = layer_record_0e(2, 0, 2, 0, 0, 0, b"\xff\0");
    let c3 = layer_record_0e(3, 0, 2, 0, 0, 0, b"\xff\0");
    vec![
        // group 0: base + two characters (slots 0,1,2)
        vec![base.clone(), c1.clone(), c2],
        // group 1: base + character 1 only (slot 2 omitted -> cleared)
        vec![base.clone(), c1],
        // group 2: base + character 3 in slot 2 (slot 1 omitted -> cleared)
        vec![base, c3],
    ]
}

fn write_char_game(
    root: &Path,
    groups: &[Vec<Vec<u8>>],
    instructions: &[Vec<u8>],
    message: &MessageBuilder,
) -> PathBuf {
    let script = build_script(instructions, 2, Some(vec![]), groups, b"");
    let mut params = simple_params();
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("bg.base".into()),
        FileSpec::Plain("c1.ch".into()),
        FileSpec::Plain("c2.ch".into()),
        FileSpec::Plain("c3.ch".into()),
    ];
    params.layer_group_table = vec![vec![1], vec![2], vec![3], vec![4]];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("base.arc".into(), "DVD-ROM".into()),
        ("ch.arc".into(), "DVD-ROM".into()),
    ];
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &script),
        AssetSpec::new("base", "bg.bmp", &solid(2, 1, [0, 0, 255, 255])),
        AssetSpec::new("ch", "c1.bmp", &solid(2, 1, [255, 0, 0, 255])),
        AssetSpec::new("ch", "c2.bmp", &solid(2, 1, [0, 255, 0, 255])),
        AssetSpec::new("ch", "c3.bmp", &solid(2, 1, [255, 255, 0, 255])),
    ];
    write_game_dir(root, &params, message, &assets);
    root.to_path_buf()
}

fn runtime_for(dir: &Path) -> HeadlessRuntime {
    HeadlessRuntime::from_game_dir(
        dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap()
}

fn event_layer(runtime: &HeadlessRuntime, source: &str) -> Value {
    Value::Object(
        runtime
            .events()
            .iter()
            .rev()
            .find(|e| e.kind == "layer" && e.data.get("source") == Some(&json!(source)))
            .unwrap()
            .data
            .clone(),
    )
}

fn keys(runtime: &HeadlessRuntime) -> Vec<i32> {
    runtime.vm.layer_state.keys().copied().collect()
}

fn pixel(frame: &FrameBuffer) -> Vec<u8> {
    frame.rgba[0..4].to_vec()
}

#[test]
fn layer_groups_replace_active_slots_and_renderer_drops_stale_characters() {
    let tmp = TempDir::new("r13_layers");
    let message = MessageBuilder::default();
    let dir = tmp.path.join("game");
    let groups = layer_groups();
    // group0 -> base+c1+c2, mode8 target state on slot2, group1 -> base+c1,
    // group2 -> base+c3.
    let instructions = vec![
        update_group(0, 0, None),
        mode8_target(0, 2, -7, 9),
        update_group(1, 0, None),
        update_group(2, 0, None),
        set_inst(7, 1),
        instruction(0x04, b""),
    ];
    write_char_game(&dir, &groups, &instructions, &message);
    let mut runtime = runtime_for(&dir);

    // Group 0 activates slots {0,1,2}; c2 (green) is on top.
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    assert_eq!(keys(&runtime), vec![0, 1, 2]);
    let (frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame), vec![0, 255, 0, 255]);

    // Mode 8 writes runtime state for active slot 2 (group 0 snapshot retained).
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    assert_eq!(runtime.vm.layer_runtime_state[&2].v1, Some(-7));
    assert_eq!(runtime.vm.layer_runtime_state[&2].v2, Some(9));

    // Smaller group {0,1} clears slot 2 from layer_state and associated runtime
    // state; c2 (green) no longer renders, c1 (red) is visible over base.
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    assert_eq!(keys(&runtime), vec![0, 1]);
    assert!(!runtime.vm.layer_state.contains_key(&2));
    assert!(!runtime.vm.layer_runtime_state.contains_key(&2));
    let layer_event = event_layer(&runtime, "update");
    assert_eq!(layer_event["updated_slots"], json!([0, 1]));
    assert_eq!(layer_event["cleared_slots"], json!([2]));
    assert_eq!(layer_event["active_slots"], json!([0, 1]));
    let (frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame), vec![255, 0, 0, 255]);

    // Group 2 replaces {0,1} with {0,2}: slot 1 cleared, slot 2 now c3 (yellow).
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    assert_eq!(keys(&runtime), vec![0, 2]);
    let layer_event = event_layer(&runtime, "update");
    assert_eq!(layer_event["cleared_slots"], json!([1]));
    let (frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame), vec![255, 255, 0, 255]);
    assert_eq!(runtime.run(2, None).unwrap().reason, "scene_end");
}

#[test]
fn text_and_menu_layer_application_use_snapshot_replacement() {
    let tmp = TempDir::new("r13_text_menu");
    let message = {
        let mut m = MessageBuilder::default();
        m.names = vec![cp932("Alice")];
        m.choices = vec![cp932("Yes"), cp932("No")];
        m.messages = vec![MessageItem::text("Line")];
        m.commands = vec![(0, vec![0])];
        m
    };
    let dir = tmp.path.join("game");
    let groups = layer_groups();
    // update group0 {0,1,2} -> text group1 {0,1} -> update group0 {0,1,2}
    // -> menu group1 {0,1}.
    let instructions = vec![
        update_group(0, 0, None),
        instruction(0x07, &text_payload(0, 1, 1)),
        update_group(0, 0, None),
        instruction(0x08, &menu_payload(1)),
        set_inst(7, 1),
        instruction(0x04, b""),
    ];
    write_char_game(&dir, &groups, &instructions, &message);
    let runtime = runtime_for(&dir);
    let mut vm: VM = runtime.vm;
    assert_eq!(vm.step().status, 3);
    assert_eq!(vm.layer_state.keys().copied().collect::<Vec<_>>(), vec![0, 1, 2]);

    // Text and choice layer groups apply while a save is being restored.
    vm.scene.restoring = true;
    assert_eq!(vm.step().status, 5);
    assert_eq!(vm.layer_state.keys().copied().collect::<Vec<_>>(), vec![0, 1]);
    let text_event = vm
        .events
        .iter()
        .rev()
        .find(|e| e.kind == "layer" && e.data.get("source") == Some(&json!("text")))
        .unwrap();
    assert_eq!(text_event.data.get("cleared_slots"), Some(&json!([2])));
    assert_eq!(text_event.data.get("active_slots"), Some(&json!([0, 1])));

    assert_eq!(vm.step().status, 3);
    assert_eq!(vm.layer_state.keys().copied().collect::<Vec<_>>(), vec![0, 1, 2]);
    vm.scene.restoring = true;

    assert_eq!(vm.step().status, 4);
    assert_eq!(vm.layer_state.keys().copied().collect::<Vec<_>>(), vec![0, 1]);
    let menu_event = vm
        .events
        .iter()
        .rev()
        .find(|e| e.kind == "layer" && e.data.get("source") == Some(&json!("menu")))
        .unwrap();
    assert_eq!(menu_event.data.get("cleared_slots"), Some(&json!([2])));
    assert_eq!(menu_event.data.get("active_slots"), Some(&json!([0, 1])));
}

#[test]
fn save_load_roundtrip_preserves_replaced_layer_snapshot() {
    let tmp = TempDir::new("r13_save");
    let message = MessageBuilder::default();
    let dir = tmp.path.join("game");
    let groups = layer_groups();
    let instructions = vec![
        update_group(0, 0, None),
        update_group(1, 0, None),
        set_inst(7, 1),
        instruction(0x04, b""),
    ];
    write_char_game(&dir, &groups, &instructions, &message);
    let state1 = tmp.path.join("state1.json");
    let state2 = tmp.path.join("state2.json");
    let mut runtime = runtime_for(&dir);

    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    assert_eq!(keys(&runtime), vec![0, 1, 2]);
    let (frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame), vec![0, 255, 0, 255]);
    runtime.save_state(&state1).unwrap();

    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    assert_eq!(keys(&runtime), vec![0, 1]);
    let (frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame), vec![255, 0, 0, 255]);
    runtime.save_state(&state2).unwrap();

    // Loading state1 restores the full three-slot snapshot.
    runtime.load_state(&state1).unwrap();
    assert_eq!(keys(&runtime), vec![0, 1, 2]);
    let (frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame), vec![0, 255, 0, 255]);

    // Loading state2 does not revive the cleared slot 2.
    runtime.load_state(&state2).unwrap();
    assert_eq!(keys(&runtime), vec![0, 1]);
    assert!(!runtime.vm.layer_state.contains_key(&2));
    let (frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame), vec![255, 0, 0, 255]);

    // The exported state JSON itself stores only active slots (no stale slot2).
    let exported = runtime.vm.export_state();
    assert!(exported["layer_state"].get("0").is_some());
    assert!(exported["layer_state"].get("1").is_some());
    assert!(exported["layer_state"].get("2").is_none());
    assert_eq!(runtime.run(2, None).unwrap().reason, "scene_end");
}
