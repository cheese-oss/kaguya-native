#[path = "common/mod.rs"]
mod common;

use kaguya_native::variables::ScriptVariable;
use kaguya_native::vm::SceneEnd;
use std::collections::BTreeMap;
use std::fs;
use std::process::Command;

use common::*;
use kaguya_native::game::Game;
use kaguya_native::render::{FrameBuffer, compose_scene, draw_text};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::scr::{LayerRecord, parse_script};
use kaguya_native::ui::{
    CHOICE_STRIP, CONFIRMATION_V57, CONFIRMATION_V58, MENU_BAR, MENU_BUTTON, MESSAGE_WINDOW, Rect,
    extract_ui_theme, geometry_for_version, scaled_rect,
};
use kaguya_native::variables::{
    BUILD_TO_LAYOUT, DEFAULT_VARIABLE_CAPACITY, MAX_VARIABLE_COUNT, layout_for_build,
    normalize_layout_name, variable_layout,
};
use kaguya_native::vm::{VM, VMOptions};
use serde_json::{Value, json};

fn diag_codes(diags: &[kaguya_native::binary::Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn event_kinds(vm: &VM) -> Vec<&str> {
    vm.events.iter().map(|e| e.kind.as_str()).collect()
}

fn make_game(
    tmp: &TempDir,
    scripts: &[(&str, Vec<u8>)],
    files: Vec<FileSpec>,
    layer_group: Vec<Vec<i32>>,
    mut params: ParamsSpec,
    message: MessageBuilder,
    assets: Vec<AssetSpec>,
) {
    params.file_table = files;
    params.layer_group_table = layer_group;
    let mut all_assets = assets;
    for (name, data) in scripts {
        all_assets.push(AssetSpec::new("scr", name, data));
    }
    let mut archive_labels: Vec<String> = Vec::new();
    for asset in &all_assets {
        if !archive_labels.contains(&asset.archive) {
            archive_labels.push(asset.archive.clone());
        }
    }
    if params.archives.is_empty() {
        params.archives = archive_labels
            .iter()
            .map(|name| (format!("{name}.arc"), "DVD-ROM".into()))
            .collect();
    }
    write_game_dir(&tmp.path, &params, &message, &all_assets);
}

fn simple_params(version: (u8, u8)) -> ParamsSpec {
    let mut p = ParamsSpec::new(version);
    p.screen = (320, 240);
    p
}

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn layer_group0() -> Vec<Vec<Vec<u8>>> {
    vec![vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")]]
}

#[test]
fn variable_layouts_build_profiles_and_storage() {
    let old_a = variable_layout("old_a").unwrap();
    let old_b = variable_layout("old_b").unwrap();
    let new_cd = variable_layout("new_cd").unwrap();
    assert_eq!((old_a.count, old_a.generic_end), (70, 40));
    assert_eq!((old_b.count, old_b.generic_end), (53, 39));
    assert_eq!((new_cd.count, new_cd.generic_end), (85, 55));
    use ScriptVariable::*;
    for (variable, older, newer) in [
        (CallResult, 12, 12),
        (FreeTextSelector, 16, 33),
        (SkippedWait, 25, 40),
        (WindowStyle, 26, 41),
        (Date, 28, 43),
        (Place, 32, 47),
        (GaugeShown, 35, 50),
        (ResumePosition, 39, 54),
    ] {
        assert_eq!(variable.index(&old_a), older);
        assert_eq!(variable.index(&old_b), older);
        assert_eq!(variable.index(&new_cd), newer);
    }
    assert_eq!(normalize_layout_name("C").unwrap(), "new_cd");
    assert_eq!(BUILD_TO_LAYOUT[1], ("B", "old_b"));
    assert_eq!(layout_for_build("D").unwrap().unwrap().name, "new_cd");

    let mut store = kaguya_native::variables::VariableStore::new("old_b", None).unwrap();
    assert_eq!(store.values.len(), DEFAULT_VARIABLE_CAPACITY);
    store.set(53, 0x1234).unwrap();
    assert_eq!(store.get(53).unwrap(), 0x1234);
    // max immediate u16 index is valid; 0xFFFFFFFF and negatives error.
    store.set(65535, 7).unwrap();
    assert_eq!(store.get(65535).unwrap(), 7);
    assert_eq!(store.values.len(), MAX_VARIABLE_COUNT);
    assert!(store.get(-1).is_err());
    assert!(store.get(0xFFFF_FFFF).is_err());
    let snap = store.snapshot();
    store.set(53, 0).unwrap();
    store.restore(&snap).unwrap();
    assert_eq!(store.get(53).unwrap(), 0x1234);

    let tmp = TempDir::new("layouts");
    let script_a = build_script(
        &[instruction(0x18, b""), set_inst(32, 55)],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let _script_b = build_script(
        &[set_inst(32, 55), instruction(0x18, b"")],
        1,
        Some(vec![]),
        &[],
        b"",
    );
    let script_new = build_script(
        &[
            instruction(0x18, b""),
            instruction(0x14, &concat(&[vec![1], u16le(18)])),
        ],
        3,
        Some(vec![]),
        &[],
        b"",
    );
    let mut p = simple_params((5, 7));
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut m = MessageBuilder::default();
    m.messages = vec![MessageItem::text("x")];
    write_game_dir(
        &tmp.path.join("a"),
        &p,
        &m,
        &[AssetSpec::new("scr", "main.scr", &script_a)],
    );
    let game_a = Game::load(tmp.path.join("a")).unwrap();
    assert_eq!(game_a.variable_layout_name, "old_a");
    assert_eq!(game_a.build_profile, "A");
    let mut vm = VM::new_default(game_a).unwrap();
    vm.vars.set(32, 55).unwrap();
    vm.load_script(
        parse_script(&script_a).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        true,
    )
    .unwrap();
    vm.step();
    assert_eq!(vm.vars.get(32).unwrap(), -1); // old place index 32
    vm.vars.set(35, 4321).unwrap();
    let vm_script_b = build_script(
        &[instruction(0x14, &concat(&[vec![1], u16le(18)]))],
        1,
        Some(vec![]),
        &[],
        b"",
    );
    write_game_dir(
        &tmp.path.join("b"),
        &p,
        &m,
        &[AssetSpec::new("scr", "main.scr", &vm_script_b)],
    );
    let game_b = Game::load(tmp.path.join("b")).unwrap();
    assert_eq!(game_b.variable_layout_name, "old_b");
    let mut vm_b = VM::new_default(game_b).unwrap();
    vm_b.vars.set(35, 4321).unwrap();
    vm_b.load_script(
        parse_script(&vm_script_b).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        true,
    )
    .unwrap();
    vm_b.step();
    let read_events: Vec<_> = vm_b
        .events
        .iter()
        .filter(|e| e.kind == "program_read")
        .collect();
    assert_eq!(
        read_events.last().unwrap().data.get("gauge_shown"),
        Some(&json!(4321))
    );

    write_game_dir(
        &tmp.path.join("c"),
        &p,
        &m,
        &[AssetSpec::new("scr", "main.scr", &script_new)],
    );
    let game_c = Game::load(tmp.path.join("c")).unwrap();
    assert_eq!(game_c.variable_layout_name, "new_cd");
    let mut vm_c = VM::new_default(game_c).unwrap();
    vm_c.vars.set(32, 55).unwrap();
    vm_c.vars.set(47, 66).unwrap();
    vm_c.vars.set(50, 7654).unwrap();
    vm_c.load_script(
        parse_script(&script_new).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        true,
    )
    .unwrap();
    vm_c.step();
    assert_eq!(vm_c.vars.get(1).unwrap(), -1);
    assert_eq!(vm_c.vars.get(32).unwrap(), 55);
    assert_eq!(vm_c.vars.get(47).unwrap(), -1);
    vm_c.step();
    let read_events: Vec<_> = vm_c
        .events
        .iter()
        .filter(|e| e.kind == "program_read")
        .collect();
    assert_eq!(
        read_events.last().unwrap().data.get("gauge_shown"),
        Some(&json!(7654))
    );

    // Title-specific indices above generic/table regions reserve and round-trip state.
    for (version, minor, layout, index, value) in [
        ((5, 7), 2, "old_a", 87, 111),
        ((5, 7), 1, "old_b", 53, 222),
        ((5, 8), 3, "new_cd", 87, 333),
    ] {
        let td = TempDir::new("title");
        let script = build_script(
            &[
                set_inst(index, value),
                set_inst(7, 1),
                instruction(0x04, b""),
            ],
            minor,
            Some(vec![]),
            &[],
            b"",
        );
        let mut pp = simple_params(version);
        pp.file_table = vec![FileSpec::Plain("main.scr".into())];
        write_game_dir(
            &td.path,
            &pp,
            &m,
            &[AssetSpec::new("scr", "main.scr", &script)],
        );
        let game = Game::load(&td.path).unwrap();
        assert_eq!(game.variable_layout_name, layout);
        let mut vm = VM::new(
            game,
            VMOptions {
                variable_count: Some(64),
                ..Default::default()
            },
        )
        .unwrap();
        vm.load_script(
            parse_script(&script).unwrap(),
            Some(0),
            Some("main.scr".into()),
            None,
            None,
            true,
        )
        .unwrap();
        assert_eq!(vm.step().status, 0);
        assert_eq!(vm.vars.get(i64::from(index)).unwrap(), value);
        let state: Value = serde_json::to_value(vm.export_state()).unwrap();
        let mut restored = VM::new(
            Game::load(&td.path).unwrap(),
            VMOptions {
                variable_count: Some(64),
                ..Default::default()
            },
        )
        .unwrap();
        restored.import_state(&state).unwrap();
        assert_eq!(restored.vars.get(i64::from(index)).unwrap(), value);
    }
}

fn empty_game(tmp: &TempDir) -> Game {
    let p = simple_params((5, 7));
    write_game_dir(&tmp.path, &p, &MessageBuilder::default(), &[]);
    Game::load(&tmp.path).unwrap()
}

fn run_steps(vm: &mut VM, count: usize) -> Vec<kaguya_native::vm::StepResult> {
    (0..count).map(|_| vm.step()).collect()
}

fn offsets_for(instructions: &[Vec<u8>]) -> Vec<u16> {
    let mut out = Vec::new();
    let mut pos = 0x10usize;
    for raw in instructions {
        out.push(pos as u16);
        let length = u16::from_le_bytes([raw[2], raw[3]]) as usize;
        pos += length;
    }
    out
}

#[test]
fn vm_value_comparison_wait_update_and_branches() {
    let tmp = TempDir::new("vm_ops");
    let game = empty_game(&tmp);
    let value_payload = |flags: u8, op: u8, dest: u16, a: i32, b: i32| -> Vec<u8> {
        concat(&[vec![flags, op], u16le(dest), i32le(a), i32le(b)])
    };
    let instructions = vec![
        set_inst(5, 7),
        set_inst(6, 4),
        instruction(0x01, &value_payload(0x22, 2, 7, 5, 6)),
        instruction(0x01, &value_payload(0x00, 3, 8, 6, 7)),
        instruction(0x01, &value_payload(0x00, 4, 9, -7, 2)),
        instruction(0x01, &value_payload(0x00, 5, 10, -7, 2)),
        instruction(0x01, &value_payload(0x00, 6, 11, 0x0F, 3)),
        instruction(0x01, &value_payload(0x00, 7, 12, 8, 3)),
        instruction(0x01, &value_payload(0x00, 8, 13, 15, 3)),
        instruction(0x01, &value_payload(0x00, 9, 14, 0, 123)),
        instruction(0x01, &value_payload(0x00, 10, 15, 1, 33)),
        instruction(0x01, &value_payload(0x00, 11, 16, -8, 1)),
        instruction(0x01, &value_payload(0x08, 0, 17, 99, 9)),
        instruction(0x01, &value_payload(0x00, 3, 18, 0x40000000, 2)),
        instruction(0x0D, &value_payload(0x00, 0, 19, 5, 5)),
        instruction(0x0D, &value_payload(0x00, 1, 20, 5, 6)),
        instruction(0x0D, &value_payload(0x00, 2, 21, 5, 6)),
        instruction(0x0D, &value_payload(0x00, 3, 22, 5, 5)),
        instruction(0x0D, &value_payload(0x00, 4, 23, 7, 6)),
        instruction(0x0D, &value_payload(0x00, 5, 24, 5, 5)),
        instruction(0x0D, &value_payload(0x00, 6, 25, 1, 2)),
        instruction(0x0D, &value_payload(0x00, 7, 26, 0, 2)),
    ];
    let script = parse_script(&build_script(&instructions, 2, Some(vec![]), &[], b"")).unwrap();
    let mut vm = VM::new_default(game).unwrap();
    vm.load_script(script, None, Some("ops.scr".into()), None, None, true)
        .unwrap();
    let results = run_steps(&mut vm, instructions.len());
    assert!(results.iter().all(|r| r.status == 0));
    let expected = [
        (5, 7),
        (6, 4),
        (7, 3),
        (8, 42),
        (9, -3),
        (10, -1),
        (11, 3),
        (12, 11),
        (13, 12),
        (14, -124),
        (15, 2),
        (16, -4),
        (17, 9),
        (18, -2147483648),
        (19, 1),
        (20, 1),
        (21, 1),
        (22, 1),
        (23, 1),
        (24, 1),
        (25, 1),
        (26, 1),
    ];
    for (idx, value) in expected {
        assert_eq!(vm.vars.get(i64::from(idx)).unwrap(), value, "var {idx}");
    }
    // Division by zero and invalid operation diagnostics.
    let bad_div = build_script(
        &[instruction(0x01, &value_payload(0, 4, 5, 10, 0))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut vm2 = VM::new_default(empty_game(&TempDir::new("div0"))).unwrap();
    vm2.load_script(
        parse_script(&bad_div).unwrap(),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    let res = vm2.step();
    assert_eq!(res.status, 2);
    assert!(diag_codes(&vm2.diagnostics).contains(&"vm.operation_error"));

    // Wait modes and variable wait + negative clamp.
    let wait_payload = |mode: u8, frames: u16| concat(&[vec![mode], u16le(frames)]);
    let waits = vec![
        instruction(0x05, &wait_payload(0, 30)),
        instruction(0x05, &wait_payload(0x40, 1)),
        instruction(0x05, &wait_payload(0x80, 1)),
        instruction(0x05, &wait_payload(0x20, 1)),
        instruction(0x05, &wait_payload(0x10, 1)),
    ];
    let script = build_script(&waits, 2, Some(vec![]), &[], b"");
    let mut vm = VM::new_default(empty_game(&TempDir::new("wait"))).unwrap();
    vm.load_script(
        parse_script(&script).unwrap(),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().wait_frames, 30);
    assert_eq!(vm.step().wait_state, 1);
    assert_eq!(vm.step().wait_state, 3);
    assert_eq!(vm.step().wait_state, 4);
    assert_eq!(vm.step().wait_state, 5);
    let wait_events: Vec<_> = vm.events.iter().filter(|e| e.kind == "wait").collect();
    assert_eq!(wait_events.len(), 5);
    assert_eq!(wait_events[0].data.get("frames"), Some(&json!(30)));

    // Updates with layer group application and mode 8 extension.
    let update_script = build_script(
        &[
            set_inst(5, 12),
            instruction(0x05, &wait_payload(0x02, 5)),
            instruction(
                0x06,
                &concat(&[u32le(0), i32le(-1), vec![8, 1, 2], i16le(-3), i16le(4)]),
            ),
            instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![1], u32le(42)])),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut vm = VM::new_default(empty_game(&TempDir::new("upd"))).unwrap();
    vm.load_script(
        parse_script(&update_script).unwrap(),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    vm.step();
    let wait_res = vm.step();
    assert_eq!((wait_res.status, wait_res.wait_frames), (7, 12));
    let upd = vm.step();
    assert_eq!(upd.status, 3);
    assert_eq!(vm.background_field, -1);
    let update_ev = vm
        .events
        .iter()
        .filter(|e| e.kind == "update")
        .next()
        .unwrap();
    assert_eq!(update_ev.data.get("mode"), Some(&json!(8)));
    assert_eq!(update_ev.data.get("count"), Some(&json!(1)));
    assert_eq!(
        update_ev.data.get("entries"),
        Some(&json!([{"target": 2, "v1": -3, "v2": 4}]))
    );
    assert_eq!(update_ev.data.get("flags"), Some(&json!(0x80)));
    assert_eq!(
        update_ev.data.get("mode_bits_unknown"),
        Some(&json!(false))
    );
    assert_eq!(
        update_ev.data.get("renderer_approximated"),
        Some(&json!(false))
    );
    assert!(vm.layer_state.contains_key(&0));
    assert_eq!(vm.layer_runtime_state[&0].flags, 0x80);
    assert_eq!(vm.layer_runtime_state[&2].v1, Some(-3));
    assert_eq!(vm.layer_runtime_state[&2].v2, Some(4));
    assert!(diag_codes(&vm.diagnostics).contains(&"vm.update_mode_unknown"));
    assert_eq!(vm.step().status, 3);
    let bad_update = build_script(
        &[instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![2]]))],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut vm_bad = VM::new_default(empty_game(&TempDir::new("badupd"))).unwrap();
    vm_bad
        .load_script(
            parse_script(&bad_update).unwrap(),
            None,
            None,
            None,
            None,
            false,
        )
        .unwrap();
    assert_eq!(vm_bad.step().status, 2);
    assert!(
        diag_codes(&vm_bad.diagnostics).contains(&"vm.operation_error")
            || diag_codes(&vm_bad.diagnostics).contains(&"vm.malformed_instruction")
            || diag_codes(&vm_bad.diagnostics).contains(&"vm.update_error")
    );

    // Branch/jump validation and executed flow.
    let base = vec![
        set_inst(5, 1),
        instruction(0x0E, &concat(&[vec![2], u16le(5), u32le(0)])),
        set_inst(7, 99),
        set_inst(8, 2),
        instruction(0x0F, &concat(&[vec![2], u16le(5), u32le(0)])),
        set_inst(9, 3),
        instruction(0x0B, &u32le(0)),
        set_inst(10, 4),
    ];
    let offs = offsets_for(&base);
    let mut patched = base.clone();
    patched[1] = instruction(
        0x0E,
        &concat(&[vec![2], u16le(5), u32le(u32::from(offs[3]))]),
    );
    patched[4] = instruction(
        0x0F,
        &concat(&[vec![2], u16le(5), u32le(u32::from(offs[5]))]),
    );
    patched[6] = instruction(0x0B, &u32le(u32::from(offs[7])));
    let script = build_script(&patched, 2, Some(vec![]), &[], b"");
    let mut vm = VM::new_default(empty_game(&TempDir::new("branches"))).unwrap();
    vm.load_script(
        parse_script(&script).unwrap(),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    run_steps(&mut vm, patched.len());
    assert_eq!(vm.vars.get(7).unwrap(), 0); // skipped by taken branch
    assert_eq!(vm.vars.get(8).unwrap(), 2);
    assert_eq!(vm.vars.get(9).unwrap(), 3);
    assert_eq!(vm.vars.get(10).unwrap(), 4);
    let branch_events: Vec<_> = vm.events.iter().filter(|e| e.kind == "branch").collect();
    assert_eq!(branch_events.len(), 2);
    assert_eq!(branch_events[0].data.get("taken"), Some(&json!(true)));
    assert_eq!(branch_events[1].data.get("taken"), Some(&json!(false)));
    let bad_jump = build_script(
        &[instruction(0x0B, &u32le(0x1234))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut vm = VM::new_default(empty_game(&TempDir::new("badjump"))).unwrap();
    vm.load_script(
        parse_script(&bad_jump).unwrap(),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().status, 2);
    assert!(diag_codes(&vm.diagnostics).contains(&"vm.invalid_jump_target"));
}

fn content_game(tmp: &TempDir, script_bytes: &[u8]) -> Game {
    content_game_version(tmp, script_bytes, (5, 7))
}

fn content_game_version(tmp: &TempDir, script_bytes: &[u8], version: (u8, u8)) -> Game {
    let bg_rows = vec![
        vec![[255, 0, 0, 255], [0, 255, 0, 255]],
        vec![[0, 0, 255, 255], [255, 255, 255, 255]],
    ];
    let bg = build_bmp(2, 2, &bg_rows, 24, false, None, 0, b"");
    let params = simple_params(version);
    let files = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("bg.bgd".into()),
        FileSpec::Plain("bgm.bgm".into()),
        FileSpec::Plain("se.sed".into()),
        FileSpec::Plain("se2.sed".into()),
        FileSpec::Plain("se3.sed".into()),
    ];
    let mut message = MessageBuilder::default();
    message.names = vec![b"Alice".to_vec()];
    message.choices = vec![
        {
            let mut raw = cp932("Yes ");
            raw.extend_from_slice(b"\xF0\x40");
            raw
        },
        cp932("No"),
    ];
    message.messages = vec![
        {
            let mut raw = cp932("Hello ");
            raw.extend_from_slice(b"\xF0\x40 ");
            raw.extend_from_slice(b"\xF0\x41");
            raw.extend_from_slice(b"\nSecond");
            MessageItem::raw(&raw).voices(&["v1.ogg"])
        },
        MessageItem::text("Prompt"),
    ];
    message.commands = vec![(0, vec![0]), (-1, vec![1])];
    let assets = vec![
        AssetSpec::new("bgd", "bg.bmp", &bg),
        AssetSpec::new("bgm", "bgm.ogg", b"OggS-bgm"),
        AssetSpec::new("sed", "se.ogg", b"OggS-se"),
        AssetSpec::new("sed", "se2.ogg", b"OggS-se2"),
        AssetSpec::new("sed", "se3.ogg", b"OggS-se3"),
    ];
    make_game(
        tmp,
        &[("main.scr", script_bytes.to_vec())],
        files,
        vec![vec![1]],
        params,
        message,
        assets,
    );
    Game::load(&tmp.path).unwrap()
}

#[test]
fn vm_text_menu_audio_and_voice_events() {
    let tmp = TempDir::new("vm_text");
    let words = [0i32, 0, 2, 3, -1, -1, -1, -1, -1, 17];
    let mut words_payload = Vec::new();
    for w in words {
        words_payload.extend_from_slice(&i32le(w));
    }
    let script_bytes = build_script(
        &[instruction(0x07, &words_payload)],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let game = content_game(&tmp, &script_bytes);
    let mut vm = VM::new_default(game).unwrap();
    vm.load_script(
        parse_script(&script_bytes).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        true,
    )
    .unwrap();
    // As while restoring a save, so that the line's scene words act.
    vm.scene.restoring = true;
    let result = vm.step();
    assert_eq!(result.status, 5);
    assert_eq!(vm.vars.get(39).unwrap(), 0x10); // resume_position
    assert_eq!(vm.current_command, Some(0));
    let text = result.text.unwrap();
    assert_eq!(text.get("speaker"), Some(&json!("Alice")));
    assert_eq!(
        text.get("text"),
        Some(&json!("Hello PlayerFirst PlayerLast\nSecond"))
    );
    assert_eq!(text.get("line_number"), Some(&json!(17)));
    assert_eq!(text.get("trailing_word"), Some(&json!(-1)));
    assert_eq!(text.get("first_bank"), Some(&json!([3, -1])));
    assert_eq!(text.get("second_bank"), Some(&json!([-1, -1, -1])));
    assert_eq!(
        vm.current_text.as_ref().unwrap().get("text"),
        text.get("text")
    );
    let kinds = event_kinds(&vm);
    for kind in ["layer", "audio", "text"] {
        assert!(kinds.contains(&kind), "missing {kind}: {kinds:?}");
    }
    // Voice starts on the first text-presentation frame, not text instruction execution.
    assert!(vm
        .events
        .iter()
        .all(|e| !(e.kind == "voice" && e.data.get("action") == Some(&json!("play")))));
    assert!(vm.present_text_voice_frame());
    assert!(!vm.present_text_voice_frame());
    let voices: Vec<_> = vm
        .events
        .iter()
        .filter(|e| e.kind == "voice" && e.data.get("action") == Some(&json!("play")))
        .collect();
    assert_eq!(voices.len(), 1);
    assert_eq!(voices[0].data.get("file"), Some(&json!("v1.ogg")));
    assert_eq!(voices[0].data.get("channel"), Some(&json!("voice")));
    assert_eq!(voices[0].data.get("one_shot"), Some(&json!(true)));
    assert_eq!(voices[0].data.get("looped"), Some(&json!(false)));
    assert_eq!(voices[0].data.get("slot"), Some(&json!(0)));
    assert!(vm.audio_state.bgm.is_some());
    assert!(vm.audio_state.se_first_bank.contains_key(&0));
    let audio_events: Vec<_> = vm.events.iter().filter(|e| e.kind == "audio").collect();
    let bgm_play = audio_events
        .iter()
        .find(|e| {
            e.data.get("command") == Some(&json!("bgm"))
                && e.data.get("action") == Some(&json!("play"))
        })
        .unwrap();
    assert_eq!(bgm_play.data.get("bank"), Some(&json!("bgm")));
    assert_eq!(bgm_play.data.get("routing"), Some(&json!("bgm_loop")));
    assert_eq!(bgm_play.data.get("looped"), Some(&json!(true)));
    assert_eq!(bgm_play.data.get("format"), Some(&json!("ogg")));
    let se_play = audio_events
        .iter()
        .find(|e| {
            e.data.get("command") == Some(&json!("se"))
                && e.data.get("action") == Some(&json!("play"))
        })
        .unwrap();
    assert_eq!(se_play.data.get("bank"), Some(&json!("first")));
    assert_eq!(se_play.data.get("slot"), Some(&json!(0)));
    assert_eq!(se_play.data.get("file_index"), Some(&json!(3)));

    // Menu v5.2 + complete_menu choice event.
    let flat = [0i32, 1, 1, 0, -1, -1, -1, -1, -1, -1, -1, 7];
    let mut menu_payload = vec![0x01, 2];
    for v in flat {
        menu_payload.extend_from_slice(&i32le(v));
    }
    let menu_script = build_script(
        &[instruction(0x08, &menu_payload)],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let game2 = content_game(&TempDir::new("vm_menu"), &menu_script);
    let mut vm = VM::new_default(game2).unwrap();
    vm.load_script(
        parse_script(&menu_script).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        true,
    )
    .unwrap();
    let result = vm.step();
    assert_eq!(result.status, 4);
    let menu = result.menu.unwrap();
    assert_eq!(menu.get("options"), Some(&json!(["Yes PlayerFirst", "No"])));
    assert_eq!(menu.get("prompt"), Some(&json!("Prompt")));
    assert_eq!(menu.get("line_number"), Some(&json!(7)));
    assert!(vm.current_menu.is_some());
    assert!(vm.last_menu.is_some());
    vm.complete_menu(1).unwrap();
    assert_eq!(vm.variable(ScriptVariable::MenuChoice).unwrap(), 1);
    assert!(vm.current_menu.is_none());
    let choice = vm.events.iter().find(|e| e.kind == "choice").unwrap();
    assert_eq!(choice.data.get("selected_index"), Some(&json!(1)));
    assert_eq!(choice.data.get("selected_option"), Some(&json!("No")));

    // v5.3 menu banks (third first-bank slot).
    let flat53 = [0i32, 1, 1, 0, -1, 3, -1, 4, 5, -1, -1, -1];
    let mut menu53_payload = vec![0x01, 2];
    for v in flat53 {
        menu53_payload.extend_from_slice(&i32le(v));
    }
    menu53_payload.extend_from_slice(&i32le(9));
    let script53 = build_script(
        &[instruction(0x08, &menu53_payload)],
        3,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let game3 = content_game_version(&TempDir::new("vm_menu53"), &script53, (5, 8));
    let mut vm = VM::new_default(game3).unwrap();
    vm.load_script(
        parse_script(&script53).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        true,
    )
    .unwrap();
    vm.scene.restoring = true;
    let result = vm.step();
    assert_eq!(result.status, 4);
    let menu = result.menu.unwrap();
    assert_eq!(menu.get("first_bank"), Some(&json!([3, -1, 4])));
    assert_eq!(menu.get("second_bank"), Some(&json!([5, -1, -1])));
    assert_eq!(
        menu.get("aux_slots"),
        Some(&json!([3, -1, 4, 5, -1, -1]))
    );
    assert_eq!(menu.get("trailing_word"), Some(&json!(-1)));
    assert_eq!(menu.get("line_number"), Some(&json!(9)));
    let audio: Vec<_> = vm.events.iter().filter(|e| e.kind == "audio").collect();
    assert!(
        audio
            .iter()
            .any(|e| e.data.get("bank") == Some(&json!("first"))
                && e.data.get("file_index") == Some(&json!(4))
                && e.data.get("slot") == Some(&json!(2)))
    );
    assert!(
        audio
            .iter()
            .any(|e| e.data.get("bank") == Some(&json!("second"))
                && e.data.get("file_index") == Some(&json!(5))
                && e.data.get("slot") == Some(&json!(0)))
    );

    // v5.3 text bank layout.
    let words53 = [0i32, 0, 2, 3, -1, 4, 5, -1, -1, 13, 23];
    let mut words53_payload = Vec::new();
    for w in words53 {
        words53_payload.extend_from_slice(&i32le(w));
    }
    let script_text53 = build_script(
        &[instruction(0x07, &words53_payload)],
        3,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let game4 = content_game_version(&TempDir::new("vm_text53"), &script_text53, (5, 8));
    let mut vm = VM::new_default(game4).unwrap();
    vm.load_script(
        parse_script(&script_text53).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        true,
    )
    .unwrap();
    let result = vm.step();
    assert_eq!(result.status, 5);
    let text = result.text.unwrap();
    assert_eq!(text.get("first_bank"), Some(&json!([3, -1, 4])));
    assert_eq!(text.get("second_bank"), Some(&json!([5, -1, -1])));
    assert_eq!(text.get("trailing_word"), Some(&json!(13)));
    assert_eq!(text.get("line_number"), Some(&json!(23)));

    // Audio suppression, stop-all, BGM stop, and 0x1B voice list.
    let audio_script = build_script(
        &[
            instruction(0x09, &concat(&[vec![1], i32le(3)])),
            instruction(0x09, &concat(&[vec![0xFF], i32le(-1)])),
            instruction(0x0A, &i32le(-1)),
            instruction(0x1B, &concat(&[vec![2], u32le(3), u32le(4)])),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let game5 = content_game(&TempDir::new("vm_audio"), &audio_script);
    let mut vm = VM::new_default(game5).unwrap();
    vm.shared_option_bits = 0x20;
    vm.runtime_skip_flags = 0x03;
    vm.load_script(
        parse_script(&audio_script).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().status, 0);
    let suppressed = vm
        .events
        .iter()
        .filter(|e| e.kind == "audio")
        .last()
        .unwrap();
    assert_eq!(suppressed.data.get("action"), Some(&json!("suppressed")));
    assert_eq!(suppressed.data.get("bank"), Some(&json!("first")));
    assert_eq!(suppressed.data.get("suppressed"), Some(&json!(true)));
    assert!(vm.audio_state.se_first_bank.is_empty());
    assert_eq!(vm.step().status, 0);
    let stop_all = vm
        .events
        .iter()
        .filter(|e| e.kind == "audio")
        .last()
        .unwrap();
    assert_eq!(stop_all.data.get("action"), Some(&json!("stop_all")));
    assert_eq!(stop_all.data.get("channel"), Some(&json!(255)));
    assert_eq!(
        stop_all.data.get("cleared_banks"),
        Some(&json!(["first", "second", "third"]))
    );
    assert_eq!(vm.step().status, 0);
    let bgm_stop = vm
        .events
        .iter()
        .filter(|e| e.kind == "audio")
        .last()
        .unwrap();
    assert_eq!(bgm_stop.data.get("command"), Some(&json!("bgm")));
    assert_eq!(bgm_stop.data.get("action"), Some(&json!("stop")));
    assert!(vm.audio_state.bgm.is_none());
    let voice_result = vm.step();
    assert_eq!(voice_result.status, 2);
    assert!(diag_codes(&vm.diagnostics).contains(&"vm.script_voice_error"));
    assert!(vm
        .events
        .iter()
        .all(|e| !(e.kind == "voice" && e.data.get("action") == Some(&json!("play")))));
    assert!(vm.audio_state.script_voices.is_empty());
    // Suppression cleared allows first-bank play.
    let allowed_script = build_script(
        &[instruction(0x09, &concat(&[vec![2], i32le(3)]))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let tmp6 = TempDir::new("vm_audio2");
    let game6 = content_game(&tmp6, &allowed_script);
    let mut vm = VM::new_default(game6).unwrap();
    vm.shared_option_bits = 0;
    vm.load_script(
        parse_script(&allowed_script).unwrap(),
        Some(0),
        Some("main.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().status, 0);
    assert!(vm.audio_state.se_second_bank.contains_key(&0));
    assert!(!vm.audio_state.se_first_bank.contains_key(&2));
}

#[test]
fn vm_control_flow_programs_scenes_and_metadata() {
    let tmp = TempDir::new("vm_flow");
    let callee = build_script(
        &[set_inst(5, 77), instruction(0x11, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let call_main = build_script(
        &[
            instruction(0x10, &concat(&[vec![4], u32le(1)])),
            set_inst(6, 88),
            instruction(0x1C, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let follow_child = build_script(
        &[set_inst(10, 77), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let follow_main = build_script(
        &[
            set_inst(5, 1),
            instruction(0x1A, &concat(&[vec![4], u32le(3)])),
            set_inst(6, 99),
            instruction(0x1C, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let exec_target = build_script(
        &[set_inst(10, 5), instruction(0x1C, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let exec_main = build_script(
        &[instruction(0x0C, &concat(&[vec![4], u32le(4)]))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let exec_target_script = parse_script(&exec_target).unwrap();
    let exec_second_pc = exec_target_script.instructions[1].file_offset as u32;
    let replay_exec = build_script(
        &[instruction(
            0x0C,
            &concat(&[vec![0x52], u32le(3), u32le(4)]),
        )],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let save_instrs = vec![
        set_inst(5, 1),
        instruction(0x12, &u32le(0)),
        set_inst(6, 99),
        set_inst(7, 77),
        instruction(0x13, b""),
        instruction(0x1C, b""),
    ];
    let save_offs = offsets_for(&save_instrs);
    let mut save_instrs2 = save_instrs.clone();
    save_instrs2[1] = instruction(0x12, &u32le(u32::from(save_offs[3])));
    let save_script = build_script(&save_instrs2, 2, Some(vec![]), &[], b"");

    let files = vec![
        FileSpec::Plain("main_call.scr".into()),
        FileSpec::Plain("callee.scr".into()),
        FileSpec::Plain("main_follow.scr".into()),
        FileSpec::Plain("follow_child.scr".into()),
        FileSpec::Plain("exec_target.scr".into()),
        FileSpec::Plain("exec_main.scr".into()),
    ];
    make_game(
        &tmp,
        &[
            ("main_call.scr", call_main.clone()),
            ("callee.scr", callee.clone()),
            ("main_follow.scr", follow_main.clone()),
            ("follow_child.scr", follow_child.clone()),
            ("exec_target.scr", exec_target.clone()),
            ("exec_main.scr", exec_main.clone()),
        ],
        files,
        vec![],
        simple_params((5, 7)),
        MessageBuilder::default(),
        vec![],
    );
    // Call + return.
    let game = Game::load(&tmp.path).unwrap();
    let mut vm = VM::new_default(game.clone()).unwrap();
    vm.load_script(
        parse_script(&call_main).unwrap(),
        Some(0),
        Some("main_call.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().status, 0); // call
    assert_eq!(vm.script_index, Some(1));
    assert_eq!(vm.call_stack.len(), 1);
    assert_eq!(vm.step().status, 0); // callee set var5
    assert_eq!(vm.vars.get(5).unwrap(), 77);
    assert_eq!(vm.step().status, 0); // return
    assert_eq!(vm.script_index, Some(0));
    assert!(vm.call_stack.is_empty());
    assert_eq!(vm.step().status, 0); // set var6
    assert_eq!(vm.vars.get(6).unwrap(), 88);
    assert!(event_kinds(&vm).contains(&"call"));
    assert!(event_kinds(&vm).contains(&"return"));

    // Follow + end follow-return.
    let mut vm = VM::new_default(game.clone()).unwrap();
    vm.load_script(
        parse_script(&follow_main).unwrap(),
        Some(2),
        Some("main_follow.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().status, 0); // set 5
    let follow_res = vm.step();
    assert_eq!(follow_res.status, 0);
    assert_eq!(vm.script_index, Some(3));
    assert_eq!(vm.vars.get(8).unwrap(), 2); // return_script
    assert_eq!(vm.vars.get(7).unwrap(), 3); // end_action
    assert_eq!(vm.step().status, 0); // set var10
    assert_eq!(vm.vars.get(10).unwrap(), 77);
    let end_res = vm.step(); // 0x04 end_action=3 -> follow return
    assert_eq!(end_res.status, 0);
    assert_eq!(vm.script_index, Some(2));
    assert_eq!(vm.variable(ScriptVariable::EndAction).unwrap(), 0);
    assert_eq!(vm.step().status, 0); // set var6
    assert_eq!(vm.vars.get(6).unwrap(), 99);
    let follow_ev = vm.events.iter().find(|e| e.kind == "follow").unwrap();
    assert_eq!(follow_ev.data.get("return_script"), Some(&json!(2)));
    let end_ev = vm.events.iter().find(|e| e.kind == "end").unwrap();
    assert_eq!(end_ev.data.get("action"), Some(&json!("return_script")));

    // Exec direct and replay-style 0x52.
    let mut vm = VM::new_default(game.clone()).unwrap();
    vm.load_script(
        parse_script(&exec_main).unwrap(),
        Some(5),
        Some("exec_main.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    let res = vm.step();
    assert_eq!(res.status, 0);
    assert_eq!(vm.script_index, Some(4));
    assert_eq!(vm.vm_flags, 0);
    assert_eq!(vm.step().status, 0);
    assert_eq!(vm.vars.get(10).unwrap(), 5);
    let exec_ev = vm.events.iter().find(|e| e.kind == "exec").unwrap();
    assert_eq!(exec_ev.data.get("target_script_index"), Some(&json!(4)));
    let mut vm = VM::new_default(game.clone()).unwrap();
    vm.set_variable(ScriptVariable::ReplayScript, 4).unwrap();
    vm.set_variable(ScriptVariable::ReplayOffset, i64::from(exec_second_pc))
        .unwrap();
    vm.load_script(
        parse_script(&replay_exec).unwrap(),
        Some(5),
        Some("exec_main.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().status, 0);
    assert_eq!(vm.script_index, Some(4));
    assert_eq!(vm.pc, exec_second_pc as usize);
    // New-game replay_offset=-1 selects default script instruction.
    let mut vm = VM::new_default(game.clone()).unwrap();
    vm.set_variable(ScriptVariable::ReplayScript, 4).unwrap();
    vm.set_variable(ScriptVariable::ReplayOffset, -1).unwrap();
    vm.load_script(
        parse_script(&replay_exec).unwrap(),
        Some(5),
        Some("exec_main.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().status, 0);
    assert_eq!(vm.pc, 0x10);

    // Save/restore position 0x12/0x13.
    let mut vm = VM::new_default(game.clone()).unwrap();
    vm.load_script(
        parse_script(&save_script).unwrap(),
        None,
        Some("savepos.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    assert_eq!(vm.step().status, 0); // set 5
    assert_eq!(vm.step().status, 0); // save position jumps to target
    assert_eq!(vm.pc, save_offs[3] as usize);
    assert_eq!(vm.step().status, 0); // set var7
    assert_eq!(vm.step().status, 0); // restore position
    assert_eq!(vm.pc, save_offs[2] as usize);
    assert_eq!(vm.step().status, 0); // set var6
    assert_eq!(vm.vars.get(6).unwrap(), 99);
    assert_eq!(vm.vars.get(7).unwrap(), 77);
    assert!(event_kinds(&vm).contains(&"save_position"));
    assert!(event_kinds(&vm).contains(&"restore_position"));
    assert!(diag_codes(&vm.diagnostics).contains(&"vm.save_position_assumed"));

    // Program IDs, metadata, scene registration.
    let title_bytes = cp932("セーブ");
    let meta_instrs = vec![
        instruction(
            0x15,
            &concat(&[vec![title_bytes.len() as u8], title_bytes.clone()]),
        ),
        instruction(0x17, b""),
        set_inst(5, 1),
        instruction(0x17, b""),
        set_inst(5, 0),
        instruction(0x18, b""),
        instruction(0x19, &u32le(0x1234)),
        instruction(0x16, &u16le(5)),
        instruction(0x14, &concat(&[vec![1], u16le(1)])),
        instruction(0x14, &concat(&[vec![1], u16le(9)])),
        set_inst(35, 4321),
        instruction(0x14, &concat(&[vec![1], u16le(18)])),
        instruction(0x14, &concat(&[vec![1], u16le(4)])),
        set_inst(13, 2),
        set_inst(12, 0x12345),
        instruction(0x14, &concat(&[vec![1], u16le(13)])),
        set_inst(12, 0),
        instruction(0x14, &concat(&[vec![1], u16le(12)])),
        set_inst(13, 3),
        set_inst(14, 1),
        instruction(0x14, &concat(&[vec![1], u16le(16)])),
        set_inst(12, 0),
        instruction(0x14, &concat(&[vec![1], u16le(17)])),
        instruction(0x1C, b""),
    ];
    let meta_script = build_script(&meta_instrs, 2, Some(vec![]), &[], b"");
    let mut vm = VM::new_default(game.clone()).unwrap();
    vm.load_script(
        parse_script(&meta_script).unwrap(),
        None,
        Some("meta.scr".into()),
        None,
        None,
        false,
    )
    .unwrap();
    let results = run_steps(&mut vm, meta_instrs.len());
    assert!(results.iter().all(|r| r.status == 0));
    assert_eq!(vm.save_metadata.get("title"), Some(&json!("セーブ")));
    assert_eq!(vm.save_metadata.get("point_value"), Some(&json!(0x1234)));
    assert_eq!(vm.vars.get(1).unwrap(), -1); // date_display after 0x18
    assert_eq!(vm.vars.get(32).unwrap(), -1); // place old index
    assert_eq!(vm.registered_scenes, vec![5]);
    assert_eq!(vm.first_program_word, 1);
    assert_eq!(vm.vars.get(10).unwrap(), 0); // program1 does not directly write var10
    assert_eq!(vm.shared_skip_flags, 1);
    let read_events: Vec<_> = vm
        .events
        .iter()
        .filter(|e| e.kind == "program_read")
        .collect();
    assert_eq!(
        read_events.last().unwrap().data.get("gauge_shown"),
        Some(&json!(4321))
    );
    assert!(vm.program_state_flags.contains_key("object_toggle_argument"));
    assert_eq!(vm.program_table[2], 0x2345);
    assert_eq!(vm.vars.get(12).unwrap(), 1);
    assert_eq!(vm.flag_array.get(&3), Some(&true));
    assert!(vm.save_metadata.get("title").is_some());

    // During a replay 0x16 ends the scene.
    let replay_scene_script = build_script(
        &[set_inst(5, 1), instruction(0x16, &u16le(5))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut vm = VM::new_default(game.clone()).unwrap();
    vm.load_script(
        parse_script(&replay_scene_script).unwrap(),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    vm.step();
    let end = vm.step();
    assert_eq!(end.status, 2);
    assert_eq!(end.scene_end, Some(SceneEnd::Replay));
    let scene_ev = vm.events.iter().find(|e| e.kind == "scene").unwrap();
    assert_eq!(scene_ev.data.get("action"), Some(&json!("replay_end")));

    // All program IDs status mapping.
    let expected_program_status = [
        (0, 8),
        (1, 0),
        (2, 9),
        (3, 10),
        (4, 0),
        (5, 0),
        (6, 0),
        (7, 0),
        (8, 11),
        (9, 0),
        (10, 0),
        (11, 12),
        (12, 0),
        (13, 0),
        (14, 13),
        (15, 0),
        (16, 0),
        (17, 0),
        (18, 0),
        (19, 0),
        (20, 15),
        (21, 0),
        (22, 0),
        (23, 2),
        (99, 2),
    ];
    for (program_id, expected) in expected_program_status {
        let script = build_script(
            &[instruction(0x14, &concat(&[vec![1], u16le(program_id)]))],
            2,
            Some(vec![]),
            &[],
            b"",
        );
        let mut vm = VM::new_default(game.clone()).unwrap();
        vm.load_script(
            parse_script(&script).unwrap(),
            None,
            None,
            None,
            None,
            false,
        )
        .unwrap();
        let result = vm.step();
        assert_eq!(result.status, expected, "program {program_id}");
    }
}

struct StartupInfo {
    dir: std::path::PathBuf,
    target_index: Option<i32>,
    target_second_offset: Option<i32>,
}

fn write_startup_game(tmp: &TempDir, with_target: bool) -> StartupInfo {
    let normal = build_script(
        &[
            set_inst(5, 0),
            set_inst(7, 0),
            set_inst(3, 2),
            set_inst(4, -1),
            instruction(0x0C, &concat(&[vec![4], u32le(3)])),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let settings = build_script(
        &[
            set_inst(48, 111),
            instruction(0x0C, &concat(&[vec![0x52], u32le(3), u32le(4)])),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let prologue = build_script(
        &[
            set_inst(49, 222),
            instruction(0x0A, &i32le(-1)),
            instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![0]])),
            instruction(0x14, &concat(&[vec![1], u16le(1)])),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let wrapper = build_script(
        &[
            set_inst(5, 1),
            set_inst(7, 0),
            instruction(0x0C, &concat(&[vec![4], u32le(3)])),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut target_instrs = vec![set_inst(49, 999)];
    let message = {
        let mut m = MessageBuilder::default();
        m.messages = vec![MessageItem::text("Hello target")];
        m.commands = vec![(0, vec![0])];
        m
    };
    if with_target {
        let words = [0i32, 0, -1, -1, -1, -1, -1, -1, -1, 1];
        let mut payload = Vec::new();
        for w in words {
            payload.extend_from_slice(&i32le(w));
        }
        target_instrs.push(instruction(0x07, &payload));
        target_instrs.push(set_inst(48, 30));
        target_instrs.push(set_inst(7, 1));
        target_instrs.push(instruction(0x04, b""));
    }
    let target_layers = if with_target {
        layer_group0()
    } else {
        Vec::new()
    };
    let target = build_script(&target_instrs, 2, Some(vec![]), &target_layers, b"");
    let target_offsets = parse_script(&target)
        .unwrap()
        .instructions
        .iter()
        .map(|i| i.file_offset as i32)
        .collect::<Vec<_>>();
    let mut files = vec![
        FileSpec::Plain("".into()),
        FileSpec::Plain("stub.scr".into()),
        FileSpec::Plain("prologue.scr".into()),
        FileSpec::Plain("settings.scr".into()),
        FileSpec::Plain("normal.scr".into()),
        FileSpec::Plain("wrapper.scr".into()),
    ];
    let mut scripts = vec![
        (
            "stub.scr",
            build_script(&[instruction(0x04, b"")], 2, Some(vec![]), &[], b""),
        ),
        ("prologue.scr", prologue),
        ("settings.scr", settings),
        ("normal.scr", normal),
        ("wrapper.scr", wrapper),
    ];
    if with_target {
        files.push(FileSpec::Plain("target.scr".into()));
        scripts.push(("target.scr", target));
    }
    let mut params = simple_params((5, 7));
    params.layer_group_table = vec![vec![]];
    make_game(tmp, &scripts, files, vec![vec![]], params, message, vec![]);
    StartupInfo {
        dir: tmp.path.clone(),
        target_index: if with_target { Some(6) } else { None },
        target_second_offset: if with_target {
            target_offsets.get(1).copied()
        } else {
            None
        },
    }
}

#[test]
fn runtime_startup_wait_menu_budget_and_stubs() {
    let tmp = TempDir::new("startup_new");
    let info = write_startup_game(&tmp, false);
    let startup = StartupOptions {
        startup_mode: "new".into(),
        ..StartupOptions::default()
    };
    let mut runtime =
        HeadlessRuntime::from_game_dir(&info.dir, startup, RuntimeOptions::default_with_auto())
            .unwrap();
    assert_eq!(runtime.startup_mode.as_deref(), Some("new"));
    assert_eq!(runtime.vm.script_index, Some(4));
    assert_eq!(runtime.vm.script_name.as_deref(), Some("normal.scr"));
    assert_eq!(runtime.vm.variable(ScriptVariable::Replay).unwrap(), 0);
    assert_eq!(runtime.vm.variable(ScriptVariable::PrologueSeen).unwrap(), 0);
    let startup_events: Vec<_> = runtime
        .events()
        .iter()
        .filter(|e| e.kind == "startup")
        .collect();
    assert_eq!(startup_events.len(), 1);
    assert_eq!(startup_events[0].data.get("mode"), Some(&json!("new")));
    assert_eq!(startup_events[0].data.get("script_index"), Some(&json!(4)));
    let result = runtime.run(100, None).unwrap();
    assert_eq!(result.reason, "scene_end");
    assert!(result.ended);
    assert_eq!(runtime.vm.vars.get(48).unwrap(), 111);
    assert_eq!(runtime.vm.vars.get(49).unwrap(), 222);
    assert_eq!(runtime.vm.vars.get(3).unwrap(), 2);
    assert_eq!(runtime.vm.vars.get(4).unwrap(), -1);
    assert_eq!(runtime.vm.vars.get(7).unwrap(), 1);
    assert_eq!(runtime.vm.first_program_word, 1);
    assert_eq!(runtime.vm.variable(ScriptVariable::PrologueSeen).unwrap(), 0);
    let kinds = event_kinds(&runtime.vm);
    for kind in ["layer", "audio", "program", "end"] {
        assert!(kinds.contains(&kind), "missing {kind}");
    }
    assert_eq!(result.ticks, 0);

    // New-game reset preserves global record word and copies it into prologue_seen.
    runtime.vm.vars.set(48, 999).unwrap();
    runtime.vm.first_program_word = 0x1234;
    runtime.start_new_game(None).unwrap();
    assert_eq!(runtime.vm.variable(ScriptVariable::PrologueSeen).unwrap(), 0x1234);
    assert_eq!(runtime.vm.first_program_word, 0x1234);
    assert_eq!(runtime.vm.vars.get(48).unwrap(), 0);
    assert!(runtime.vm.layer_state.is_empty());
    assert!(runtime.vm.current_text.is_none());
    assert!(runtime.vm.audio_state.bgm.is_none());
    assert_eq!(runtime.vm.script_index, Some(4));

    // Load/replay startup via Files[5] wrapper.
    let tmp_load = TempDir::new("startup_load");
    let load_info = write_startup_game(&tmp_load, true);
    let load_startup = StartupOptions {
        startup_mode: "load".into(),
        replay_script: load_info.target_index,
        replay_offset: load_info.target_second_offset,
        ..StartupOptions::default()
    };
    let mut runtime = HeadlessRuntime::from_game_dir(
        &load_info.dir,
        load_startup,
        RuntimeOptions::default_with_auto(),
    )
    .unwrap();
    assert_eq!(runtime.startup_mode.as_deref(), Some("load"));
    assert_eq!(runtime.vm.script_index, Some(5));
    assert_eq!(runtime.vm.script_name.as_deref(), Some("wrapper.scr"));
    assert_eq!(runtime.vm.vars.get(3).unwrap(), 6);
    assert_eq!(
        runtime.vm.vars.get(4).unwrap(),
        load_info.target_second_offset.unwrap()
    );
    let startup = runtime
        .events()
        .iter()
        .filter(|e| e.kind == "startup")
        .last()
        .unwrap();
    assert_eq!(startup.data.get("mode"), Some(&json!("load")));
    assert_eq!(startup.data.get("wrapper_index"), Some(&json!(5)));
    // run 6 steps to pause on the target text command
    let first = runtime.run(6, None).unwrap();
    assert_eq!(first.reason, "step_budget");
    assert_eq!(first.steps, 6);
    assert!(runtime.vm.current_text.is_some());
    assert_eq!(runtime.vm.script_index, Some(6));
    assert_eq!(runtime.vm.vars.get(48).unwrap(), 111);
    assert_eq!(runtime.vm.vars.get(49).unwrap(), 0); // target's first instruction skipped
    // Finish normally on a fresh load replay (without manual stepping).
    let mut runtime_full = HeadlessRuntime::from_game_dir(
        &load_info.dir,
        StartupOptions {
            startup_mode: "load".into(),
            replay_script: load_info.target_index,
            replay_offset: load_info.target_second_offset,
            ..StartupOptions::default()
        },
        RuntimeOptions::default_with_auto(),
    )
    .unwrap();
    let full = runtime_full.run(100, None).unwrap();
    assert_eq!(full.reason, "scene_end");
    assert_eq!(runtime_full.vm.vars.get(48).unwrap(), 30);
    assert_eq!(runtime_full.vm.vars.get(49).unwrap(), 0);
    assert_eq!(runtime_full.vm.vars.get(7).unwrap(), 1);
    assert_eq!(full.ticks, 0);

    // State save/load re-enters via the load wrapper and resumes after the text.
    runtime.vm.first_program_word = 7;
    let state_path = tmp_load.path.join("state.json");
    runtime.save_state(&state_path).unwrap();
    let saved: Value = serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    assert_eq!(saved["format"], "kaguya-headless-state-v1");
    assert_eq!(saved["runtime"]["steps"], 6);
    assert_eq!(saved["variables"][48], 111);
    let mut resumed = HeadlessRuntime::from_game_dir(
        &load_info.dir,
        StartupOptions::default(),
        RuntimeOptions::default_with_auto(),
    )
    .unwrap();
    resumed.load_state(&state_path).unwrap();
    assert_eq!(resumed.vm.first_program_word, 7);
    assert_eq!(resumed.vm.script_name.as_deref(), Some("target.scr"));
    assert_eq!(resumed.vm.script_index, Some(6));
    assert_eq!(resumed.vm.vars.get(3).unwrap(), 6);
    // Exact native restore preserves the saved replay_offset variable
    // instead of rewriting it with the resumed pc via a load wrapper.
    assert_eq!(
        resumed.vm.vars.get(4).unwrap(),
        saved["variables"][4].as_i64().unwrap() as i32
    );
    assert_eq!(resumed.vm.vars.get(48).unwrap(), 111);
    assert_eq!(
        resumed.vm.current_text.as_ref().unwrap().get("text"),
        Some(&json!("Hello target"))
    );
    assert!(diag_codes(resumed.diagnostics()).contains(&"runtime.state_load_direct"));
    let result = resumed.run(100, None).unwrap();
    assert_eq!(result.reason, "scene_end");
    assert_eq!(resumed.vm.vars.get(48).unwrap(), 30);
    assert_eq!(resumed.vm.vars.get(49).unwrap(), 0);
    assert_eq!(resumed.vm.vars.get(7).unwrap(), 1);
    assert_eq!(resumed.vm.first_program_word, 7);
    // Malformed state rejected cleanly.
    let bad_state = tmp_load.path.join("bad_state.json");
    fs::write(&bad_state, "{}").unwrap();
    assert!(resumed.load_state(&bad_state).is_err());

    // Load fallback without Files[5].
    let tmp_fallback = TempDir::new("load_fallback");
    let target_script = build_script(
        &[set_inst(48, 5), instruction(0x04, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut params = simple_params((5, 7));
    params.file_table = vec![FileSpec::Plain("t.scr".into())];
    write_game_dir(
        &tmp_fallback.path,
        &params,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "t.scr", &target_script)],
    );
    let mut runtime = HeadlessRuntime::from_game_dir(
        &tmp_fallback.path,
        StartupOptions {
            startup_mode: "load".into(),
            replay_script: Some(0),
            replay_offset: Some(0x10),
            ..StartupOptions::default()
        },
        RuntimeOptions {
            auto_menu_choice: Some(1),
            stub_status_frames: 1,
            ..RuntimeOptions::default()
        },
    )
    .unwrap();
    assert_eq!(runtime.vm.script_index, Some(0));
    assert!(diag_codes(runtime.diagnostics()).contains(&"runtime.startup_fallback"));
    let fallback_res = runtime.run(20, None).unwrap();
    assert_eq!(fallback_res.reason, "scene_end");
    assert_eq!(runtime.vm.vars.get(48).unwrap(), 5);

    // Wait timing with time limit, resume, menu gating and auto choice, step budget, stubs.
    let tmp_wait = TempDir::new("wait");
    let wait_script = build_script(
        &[
            instruction(0x05, &concat(&[vec![0], u16le(120)])),
            set_inst(5, 99),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut p = simple_params((5, 7));
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(
        &tmp_wait.path,
        &p,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &wait_script)],
    );
    let startup_spec = || StartupOptions {
        script_spec: Some("main.scr".into()),
        ..StartupOptions::default()
    };
    let mut runtime = HeadlessRuntime::from_game_dir(
        &tmp_wait.path,
        startup_spec(),
        RuntimeOptions::default_with_auto(),
    )
    .unwrap();
    let res = runtime.run(100, Some(1.0)).unwrap();
    assert_eq!(res.reason, "time_limit");
    assert_eq!(res.ticks, 60);
    assert!((res.time - 1.0).abs() < 1e-9);
    assert_eq!(runtime.wait_frames, 60);
    assert_eq!(runtime.vm.vars.get(5).unwrap(), 0);
    let resumed_res = runtime.run(100, None).unwrap();
    assert_eq!(resumed_res.reason, "scene_end");
    assert_eq!(resumed_res.ticks, 120);
    assert_eq!(runtime.vm.vars.get(5).unwrap(), 99);

    // Menu input required / invalid / auto choice.
    let flat = [0i32, 1, 1, 0, -1, -1, -1, -1, -1, -1, -1, 1];
    let mut menu_payload = vec![0x01, 2];
    for v in flat {
        menu_payload.extend_from_slice(&i32le(v));
    }
    let menu_script = build_script(
        &[
            instruction(0x08, &menu_payload),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let tmp_menu = TempDir::new("menu_rt");
    let mut pm = simple_params((5, 7));
    pm.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut mm = MessageBuilder::default();
    mm.choices = vec![cp932("Yes"), cp932("No")];
    mm.messages = vec![MessageItem::text("Prompt")];
    mm.commands = vec![(0, vec![0]), (-1, vec![0])];
    write_game_dir(
        &tmp_menu.path,
        &pm,
        &mm,
        &[AssetSpec::new("scr", "main.scr", &menu_script)],
    );
    let mut runtime =
        HeadlessRuntime::from_game_dir(&tmp_menu.path, startup_spec(), RuntimeOptions::default())
            .unwrap();
    let res = runtime.run(10, None).unwrap();
    assert_eq!(res.reason, "menu_input_required");
    assert!(!runtime.ended);
    assert!(runtime.vm.current_menu.is_some());
    runtime.menu_inputs = vec![1];
    let res2 = runtime.run(10, None).unwrap();
    assert_eq!(res2.reason, "scene_end");
    assert_eq!(runtime.vm.vars.get(0).unwrap(), 1);
    assert!(
        runtime
            .events()
            .iter()
            .any(|e| e.kind == "choice" && e.data.get("selected_index") == Some(&json!(1)))
    );
    let mut invalid = HeadlessRuntime::from_game_dir(
        &tmp_menu.path,
        startup_spec(),
        RuntimeOptions {
            menu_inputs: vec![5],
            ..RuntimeOptions::default()
        },
    )
    .unwrap();
    let bad = invalid.run(10, None).unwrap();
    assert_eq!(bad.reason, "error");
    assert!(diag_codes(invalid.diagnostics()).contains(&"runtime.invalid_menu_choice"));
    let mut auto = HeadlessRuntime::from_game_dir(
        &tmp_menu.path,
        startup_spec(),
        RuntimeOptions {
            auto_menu_choice: Some(0),
            ..RuntimeOptions::default()
        },
    )
    .unwrap();
    let auto_res = auto.run(10, None).unwrap();
    assert_eq!(auto_res.reason, "scene_end");
    assert!(diag_codes(auto.diagnostics()).contains(&"runtime.menu_auto_selected"));
    assert!(
        auto.events()
            .iter()
            .any(|e| e.kind == "choice" && e.data.get("selected_index") == Some(&json!(0)))
    );

    // Step budget infinite loop.
    let loop_script = build_script(
        &[instruction(0x0B, &u32le(0x10))],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let tmp_loop = TempDir::new("loop");
    let mut pl = simple_params((5, 7));
    pl.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(
        &tmp_loop.path,
        &pl,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &loop_script)],
    );
    let mut runtime =
        HeadlessRuntime::from_game_dir(&tmp_loop.path, startup_spec(), RuntimeOptions::default())
            .unwrap();
    let budget = runtime.run(5, None).unwrap();
    assert_eq!(budget.reason, "step_budget");
    assert_eq!(budget.steps, 5);
    assert_eq!(budget.ticks, 0);

    // Controller status stubs.
    let stub_script = build_script(
        &[
            instruction(0x14, &concat(&[vec![1], u16le(0)])),
            instruction(0x14, &concat(&[vec![1], u16le(2)])),
            instruction(0x14, &concat(&[vec![1], u16le(1)])),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let tmp_stub = TempDir::new("stub");
    let mut ps = simple_params((5, 7));
    ps.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(
        &tmp_stub.path,
        &ps,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &stub_script)],
    );
    let mut runtime = HeadlessRuntime::from_game_dir(
        &tmp_stub.path,
        startup_spec(),
        RuntimeOptions {
            auto_menu_choice: Some(0),
            stub_status_frames: 1,
            ..RuntimeOptions::default()
        },
    )
    .unwrap();
    let res = runtime.run(100, None).unwrap();
    assert_eq!(res.reason, "scene_end");
    assert_eq!(res.ticks, 1);
    let stubs: Vec<i64> = runtime
        .events()
        .iter()
        .filter(|e| e.kind == "controller_stub")
        .filter_map(|e| e.data.get("status").and_then(Value::as_i64))
        .collect();
    assert_eq!(stubs, vec![9]);
    assert!(diag_codes(runtime.diagnostics()).contains(&"runtime.controller_status_stub"));
    assert!(diag_codes(runtime.diagnostics()).contains(&"runtime.sequence_ending_missing"));
}

#[test]
fn renderer_ui_theme_compositing_and_text() {
    // FrameBuffer alpha blending, clipping, text.
    let mut frame = FrameBuffer::new_with_clear(2, 1, [0, 0, 0, 255]).unwrap();
    let white_half = kaguya_native::alp::Image {
        format: "test".into(),
        width: 1,
        height: 1,
        rgba: vec![255, 255, 255, 128],
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: None,
        header_bits_per_pixel: None,
        diagnostics: Vec::new(),
    };
    frame.draw_image(&white_half, 0, 0);
    assert_eq!(&frame.rgba[..8], &[128, 128, 128, 255, 0, 0, 0, 255]);
    let mut transparent = FrameBuffer::new(1, 1).unwrap();
    transparent.draw_image(&white_half, 0, 0);
    assert_eq!(transparent.rgba, vec![255, 255, 255, 128]);
    let mut clip = FrameBuffer::new(2, 2).unwrap();
    let two_by_two = kaguya_native::alp::Image {
        format: "test".into(),
        width: 2,
        height: 2,
        rgba: vec![1, 2, 3, 255].repeat(4),
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: None,
        header_bits_per_pixel: None,
        diagnostics: Vec::new(),
    };
    clip.draw_image(&two_by_two, -1, -1);
    assert_eq!(&clip.rgba[..4], &[1, 2, 3, 255]);
    assert_eq!(&clip.rgba[4..], &[0u8; 12]);
    let mut rect_frame = FrameBuffer::new(3, 2).unwrap();
    rect_frame.fill_rect(1, 1, 5, 5, [9, 8, 7, 255]);
    assert_eq!(&rect_frame.rgba[16..20], &[9, 8, 7, 255]);
    assert_eq!(&rect_frame.rgba[0..4], &[0, 0, 0, 0]);
    let mut text_frame = FrameBuffer::new(80, 32).unwrap();
    let box_ = draw_text(&mut text_frame, "A\n1", 2, 2, [255, 255, 255, 255], 1, 2);
    assert!(box_.2 > box_.0);
    assert!(text_frame.rgba.iter().any(|&b| b != 0));
    let mut empty = FrameBuffer::new(16, 16).unwrap();
    let box2 = draw_text(&mut empty, "テスト", 0, 0, [255, 0, 0, 255], 1, 2);
    assert!(box2.2 > box2.0);

    // Theme extraction from settings trees.
    let mut spec = ParamsSpec::new((5, 8));
    let colour = |name, value| SettingSpec::leaf(name, &[("Value", value)]);
    spec.colour_tree = Some(SettingSpec {
        name: "カラー設定".into(),
        values: vec![],
        children: vec![
            SettingSpec {
                name: "可変設定".into(),
                values: vec![],
                children: vec![
                    colour("文字色", "RGB(255,255,255)"),
                    colour("既読色", "RGB(245,255,99)"),
                ],
            },
            colour("選択肢文字色", "RGB(255,255,255)"),
            colour("既選択文字色", "RGB(247,101,197)"),
            colour("選択肢飾り色", "RGB(0,0,0)"),
            colour("ウィンドウ背景色", "RGB(255,255,255)"),
            colour("選択肢文字色2", "RGB(0,0,0)"),
            colour("既選択文字色2", "RGB(247,130,88)"),
        ],
    });
    spec.window_tree = Some(SettingSpec::leaf(
        "window tree",
        &[
            ("MainTransparency", "65"),
            ("SecondTransparency", "40"),
            ("ChoiceTransparency", "60"),
        ],
    ));
    let parsed = kaguya_native::params::parse_params(&spec.build()).unwrap();
    let theme = extract_ui_theme(&parsed);
    assert_eq!(theme.text_color, [255, 255, 255]);
    assert_eq!(theme.read_text_color, [245, 255, 99]);
    assert_eq!(theme.selected_choice_color, [247, 101, 197]);
    assert_eq!(theme.choice_decoration_color, [0, 0, 0]);
    assert_eq!(theme.choice_text2_color, Some([0, 0, 0]));
    assert_eq!(theme.selected_choice2_color, Some([247, 130, 88]));
    assert_eq!(
        (
            theme.main_transparency,
            theme.second_transparency,
            theme.choice_transparency
        ),
        (65, 40, 60)
    );
    assert!(theme.colors_from_settings && theme.transparencies_from_settings);
    // transparency 50 -> stored 128 subtracted from 255 -> alpha 127
    assert_eq!(theme.rgba([200, 100, 50], Some(50)), [200, 100, 50, 127]);
    // Geometry constants and scaling that rounds halves to even.
    assert_eq!(MESSAGE_WINDOW, Rect::new(0, 475, 1280, 245));
    assert_eq!(CHOICE_STRIP, Rect::new(0, 0, 962, 68));
    assert_eq!(MENU_BAR, Rect::new(446, 0, 834, 59));
    assert_eq!(MENU_BUTTON, Rect::new(468, 5, 205, 42));
    assert_eq!(
        CONFIRMATION_V57,
        (Rect::new(407, 316, 475, 105), Rect::new(289, 264, 711, 157))
    );
    assert_eq!(
        CONFIRMATION_V58,
        (Rect::new(399, 298, 491, 122), Rect::new(289, 253, 701, 173))
    );
    assert_eq!(geometry_for_version((5, 7)), CONFIRMATION_V57);
    assert_eq!(geometry_for_version((5, 8)), CONFIRMATION_V58);
    assert_eq!(
        scaled_rect(MESSAGE_WINDOW, 640, 360),
        Rect::new(0, 238, 640, 122)
    );

    // Layer composition / blending / diagnostics.
    let tmp = TempDir::new("render");
    let bg_rows = vec![
        vec![[255, 0, 0, 255], [0, 255, 0, 255]],
        vec![[0, 0, 255, 255], [255, 255, 255, 255]],
    ];
    let bg = build_bmp(2, 2, &bg_rows, 24, false, None, 0, b"");
    let sprite = build_ap2(1, 1, 1, 1, &vec![vec![[255, 255, 255, 128]]], 24, b"");
    let mut params = simple_params((5, 7));
    params.screen = (4, 4);
    make_game(
        &tmp,
        &[],
        vec![
            FileSpec::Plain("bg.bgd".into()),
            FileSpec::Plain("sprite.sp00".into()),
        ],
        vec![vec![0, 1], vec![1]],
        params,
        MessageBuilder::default(),
        vec![
            AssetSpec::new("bgd", "bg.bmp", &bg),
            AssetSpec::new("sp00", "sprite.ap2", &sprite),
        ],
    );
    let game = Game::load(&tmp.path).unwrap();
    let record = |layer_group: u16, layer: u8, x: i16, y: i16, tag: u16| LayerRecord {
        offset: 0,
        tag,
        layer_group,
        flags: 0,
        layer,
        x,
        y,
        reserved: 0,
        record_size: if tag == 0x001A { 26 } else { 14 },
        raw: vec![0; if tag == 0x001A { 26 } else { 14 }],
        filter_kind: if tag == 0x001A { 1 } else { -1 },
        filter_params: if tag == 0x001A {
            vec![200, 200, 200]
        } else {
            Vec::new()
        },
        trailer: if tag == 0x001A {
            None
        } else {
            Some(b"\xff\x00".to_vec())
        },
        mode: if tag == 0x001A { Some(1) } else { None },
        constant: if tag == 0x001A { Some(3) } else { None },
        values: if tag == 0x001A {
            Some((200, 200, 200))
        } else {
            None
        },
    };
    let mut layers = BTreeMap::new();
    layers.insert(0, record(0, 0, 0, 0, 0x000E));
    layers.insert(1, record(1, 1, 1, 1, 0x000E));
    let empty_vars = BTreeMap::new();
    let empty_assets = BTreeMap::new();
    let (frame, diagnostics) = compose_scene(
        &game,
        &layers,
        4,
        4,
        None,
        None,
        false,
        None,
        &empty_vars,
        &empty_assets,
        0,
        None,
    )
    .unwrap();
    let pixel = |f: &FrameBuffer, x: usize, y: usize| -> Vec<u8> {
        let o = (y * f.width as usize + x) * 4;
        f.rgba[o..o + 4].to_vec()
    };
    assert_eq!(pixel(&frame, 0, 0), vec![255, 0, 0, 255]);
    assert_eq!(pixel(&frame, 1, 0), vec![0, 255, 0, 255]);
    assert_eq!(pixel(&frame, 0, 1), vec![0, 0, 255, 255]);
    // The screen starts as opaque black.
    assert_eq!(pixel(&frame, 2, 2), vec![128, 128, 128, 255]);
    assert_eq!(pixel(&frame, 3, 3), vec![0, 0, 0, 255]);
    assert!(!diag_codes(&diagnostics).contains(&"render.layer_trailer_unknown"));
    assert!(!diag_codes(&diagnostics).contains(&"render.layer_order_unknown"));
    assert!(!diag_codes(&diagnostics).contains(&"render.layer_group_composition_unknown"));

    // Overlay with text/menu hit regions and diagnostics.
    let text_state = json!({"speaker": "S", "text": "Hello {FN}"});
    let menu_state = json!({"options": ["Yes", "No"]});
    let mut hits = Vec::new();
    let (overlay_frame, overlay_diags) = compose_scene(
        &game,
        &layers,
        4,
        4,
        Some(&text_state),
        Some(&menu_state),
        true,
        None,
        &empty_vars,
        &empty_assets,
        0,
        Some(&mut hits),
    )
    .unwrap();
    assert_ne!(overlay_frame.rgba, frame.rgba);
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].label, "Yes");
    for code in [
        "render.overlay_fallback_note",
        "render.ui_order_note",
        "render.choice_slot_geometry_note",
        "render.text_effect_mode23_approximated",
    ] {
        assert!(diag_codes(&overlay_diags).contains(&code), "missing {code}");
    }
    assert!(!diag_codes(&overlay_diags).contains(&"render.transparency_scale_unknown"));

    // Runtime rendering to PNG.
    let tmp_png = TempDir::new("render_png");
    let words = [0i32, 0, 2, 3, -1, -1, -1, -1, -1, 2];
    let mut words_payload = Vec::new();
    for w in words {
        words_payload.extend_from_slice(&i32le(w));
    }
    let text_script = build_script(
        &[instruction(0x07, &words_payload)],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let game_d = content_game(&tmp_png, &text_script);
    let mut game = game_d;
    // Remove any script selection side-effect: runtime uses the explicit script reference.
    let game_dir = tmp_png.path.clone();
    let _ = &mut game;
    let mut runtime = HeadlessRuntime::from_game_dir(
        &game_dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default_with_auto(),
    )
    .unwrap();
    runtime.run(1, None).unwrap();
    let (frame, render_diags) = runtime.render_frame(true, None).unwrap();
    assert_eq!((frame.width, frame.height), (320, 240));
    assert!(
        render_diags
            .iter()
            .any(|d| d.code == "render.overlay_fallback_note")
    );
    let png_path = tmp_png.path.join("frame.png");
    runtime.render_to_png(&png_path, true).unwrap();
    assert!(
        fs::read(&png_path)
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );
}

fn run_native_cli(args: &[&str]) -> (i32, String, String) {
    let output = Command::new(env!("CARGO_BIN_EXE_kaguya-native"))
        .args(args)
        .output()
        .expect("run kaguya-native");
    (
        output.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&output.stdout).into_owned(),
        String::from_utf8_lossy(&output.stderr).into_owned(),
    )
}

#[test]
fn cli_run_json_png_startup_replay_budgets_and_state() {
    let tmp = TempDir::new("cli_run");
    let words = [0i32, 0, 2, 3, -1, -1, -1, -1, -1, 17];
    let mut words_payload = Vec::new();
    for w in words {
        words_payload.extend_from_slice(&i32le(w));
    }
    let flat = [0i32, 1, 1, 0, -1, -1, -1, -1, -1, -1, -1, 7];
    let mut menu_payload = vec![0x01, 2];
    for v in flat {
        menu_payload.extend_from_slice(&i32le(v));
    }
    let script = build_script(
        &[
            instruction(0x06, &concat(&[u32le(0), i32le(-1), vec![0]])),
            instruction(0x0A, &i32le(2)),
            instruction(0x07, &words_payload),
            instruction(0x05, &concat(&[vec![0], u16le(2)])),
            set_inst(5, 123),
            instruction(0x08, &menu_payload),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let game_dir = {
        let td = TempDir::new("cli_content");
        content_game(&td, &script);
        // Keep directory alive by leaking into local path under main temp.
        let target = tmp.path.join("content");
        fs::create_dir_all(&target).unwrap();
        for entry in fs::read_dir(&td.path).unwrap() {
            let entry = entry.unwrap();
            fs::copy(entry.path(), target.join(entry.file_name())).unwrap();
        }
        target
    };
    let png_path = tmp.path.join("frame.png");
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        game_dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--steps",
        "100",
        "--choices",
        "1",
        "--frame-out",
        png_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "scene_end");
    assert_eq!(data["run"]["ticks"], 2);
    let kinds: Vec<&str> = data["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e.get("kind").and_then(Value::as_str))
        .collect();
    for kind in ["text", "voice", "audio", "layer", "wait", "menu", "choice"] {
        assert!(kinds.contains(&kind), "missing {kind}");
    }
    assert_eq!(data["state"]["variables"]["values"][0], 1);
    assert_eq!(data["state"]["variables"]["values"][5], 123);
    assert_eq!(data["state"]["script_name"], "main.scr");
    assert_eq!(data["frame"]["width"], 320);
    assert_eq!(data["frame"]["height"], 240);
    assert_eq!(data["frame"]["overlay"], true);
    assert!(
        fs::read(&png_path)
            .unwrap()
            .starts_with(b"\x89PNG\r\n\x1a\n")
    );

    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        game_dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--choices",
        "0",
        "--frame-out",
        png_path.to_str().unwrap(),
    ]);
    assert_eq!(code, 0, "{stderr}");
    assert!(stdout.contains("reason=scene_end"));
    assert!(stdout.contains("text"));
    assert!(stdout.contains("wrote frame"));

    // Default new-game startup chain via startup fixture.
    let tmp_start = TempDir::new("cli_start");
    let start_info = write_startup_game(&tmp_start, false);
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        start_info.dir.to_str().unwrap(),
        "--steps",
        "100",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "scene_end");
    let startup_events: Vec<_> = data["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["kind"] == "startup")
        .collect();
    assert_eq!(startup_events[0]["data"]["mode"], "new");
    assert_eq!(startup_events[0]["data"]["script_index"], 4);
    assert_eq!(data["state"]["variables"]["values"][48], 111);
    assert_eq!(data["state"]["variables"]["values"][49], 222);
    assert_eq!(data["state"]["first_program_word"], 1);

    // Load/replay startup with wrapper.
    let tmp_replay = TempDir::new("cli_replay");
    let replay_info = write_startup_game(&tmp_replay, true);
    let idx = replay_info.target_index.unwrap();
    let pos = replay_info.target_second_offset.unwrap();
    let replay_arg = format!("{idx}:0x{pos:X}");
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        replay_info.dir.to_str().unwrap(),
        "--startup",
        "load",
        "--replay",
        &replay_arg,
        "--steps",
        "100",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "scene_end");
    assert_eq!(data["state"]["variables"]["values"][48], 30);
    assert_eq!(data["state"]["variables"]["values"][49], 0);
    assert_eq!(data["state"]["variables"]["values"][7], 1);
    let startup = data["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|e| e["kind"] == "startup")
        .unwrap();
    assert_eq!(startup["data"]["mode"], "load");
    assert_eq!(startup["data"]["wrapper_index"], 5);

    // Step budget / load-state round trip.
    let state_path = tmp.path.join("cli_state.json");
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        game_dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--steps",
        "3",
        "--save-state",
        state_path.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "step_budget");
    assert_eq!(data["run"]["steps"], 3);
    assert!(state_path.is_file());
    let saved: Value = serde_json::from_str(&fs::read_to_string(&state_path).unwrap()).unwrap();
    assert_eq!(saved["format"], "kaguya-headless-state-v1");
    assert_eq!(
        saved["current_text"]["text"],
        "Hello PlayerFirst PlayerLast\nSecond"
    );
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        game_dir.to_str().unwrap(),
        "--load-state",
        state_path.to_str().unwrap(),
        "--steps",
        "100",
        "--choices",
        "1",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "scene_end");
    assert_eq!(data["state"]["variables"]["values"][5], 123);
    assert_eq!(data["state"]["variables"]["values"][0], 1);

    // Time limit / wait budget.
    let tmp_wait = TempDir::new("cli_wait");
    let wait_script = build_script(
        &[
            instruction(0x05, &concat(&[vec![0], u16le(120)])),
            set_inst(5, 99),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut pw = simple_params((5, 7));
    pw.file_table = vec![FileSpec::Plain("wait.scr".into())];
    write_game_dir(
        &tmp_wait.path,
        &pw,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "wait.scr", &wait_script)],
    );
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        tmp_wait.path.to_str().unwrap(),
        "--script",
        "wait.scr",
        "--time-limit",
        "1.0",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "time_limit");
    assert_eq!(data["run"]["ticks"], 60);
    assert_eq!(data["state"]["variables"]["values"][5], 0);

    // Menu input required / no auto choice.
    let tmp_menu = TempDir::new("cli_menu");
    let menu_script = build_script(
        &[
            instruction(0x08, &menu_payload),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    let mut pm = simple_params((5, 7));
    pm.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut mm = MessageBuilder::default();
    mm.choices = vec![cp932("Yes"), cp932("No")];
    mm.messages = vec![MessageItem::text("Prompt")];
    mm.commands = vec![(0, vec![0]), (-1, vec![0])];
    write_game_dir(
        &tmp_menu.path,
        &pm,
        &mm,
        &[AssetSpec::new("scr", "main.scr", &menu_script)],
    );
    let (code, stdout, stderr) = run_native_cli(&[
        "run",
        tmp_menu.path.to_str().unwrap(),
        "--script",
        "main.scr",
        "--no-auto-choice",
        "--json",
    ]);
    assert_eq!(code, 0, "{stderr}");
    let data: Value = serde_json::from_str(&stdout).unwrap();
    assert_eq!(data["run"]["reason"], "menu_input_required");

    // Error paths and help.
    let (code, _, stderr) = run_native_cli(&["run", "/definitely/missing/game"]);
    assert_eq!(code, 2);
    assert!(stderr.contains("error:"));
    let (code, _, stderr) = run_native_cli(&[
        "run",
        game_dir.to_str().unwrap(),
        "--script",
        "main.scr",
        "--steps",
        "0",
    ]);
    assert_eq!(code, 2);
    assert!(stderr.contains("--steps must be positive"));
    let (code, stdout, _) = run_native_cli(&["run", "--help"]);
    assert_eq!(code, 0);
    assert!(stdout.contains("--replay"));
    assert!(stdout.contains("--frame-out"));
}

#[test]
fn vm_malformed_and_state_edges() {
    let tmp = TempDir::new("vm_bad");
    let game = empty_game(&tmp);
    // No script loaded.
    let mut vm = VM::new_default(game.clone()).unwrap();
    let res = vm.step();
    assert_eq!(res.status, 2);
    assert!(diag_codes(&vm.diagnostics).contains(&"vm.no_script"));
    // unknown opcodes 0x02/0x03 and malformed operand layouts.
    for opcode in [0x02u16, 0x03, 0x01, 0x1B] {
        let script = build_script(&[instruction(opcode, b"")], 2, Some(vec![]), &[], b"");
        let mut vm = VM::new_default(game.clone()).unwrap();
        vm.load_script(
            parse_script(&script).unwrap(),
            None,
            None,
            None,
            None,
            false,
        )
        .unwrap();
        let result = vm.step();
        assert_eq!(result.status, 2, "opcode {opcode:#x}");
    }
    // State layout mismatch rejected; malformed state rejected.
    let script = build_script(
        &[set_inst(5, 42), instruction(0x1C, b"")],
        2,
        Some(vec![]),
        &[],
        b"",
    );
    let mut vm = VM::new_default(game.clone()).unwrap();
    vm.load_script(
        parse_script(&script).unwrap(),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    vm.step();
    let state = vm.export_state();
    let mut other_game = empty_game(&TempDir::new("vm_bad_new"));
    // Force a different layout through Game::load_with_options.
    let tmp_alt = TempDir::new("alt_layout");
    let mut p = simple_params((5, 7));
    p.file_table = vec![FileSpec::Plain("main.scr".into())];
    write_game_dir(
        &tmp_alt.path,
        &p,
        &MessageBuilder::default(),
        &[AssetSpec::new("scr", "main.scr", &script)],
    );
    let alt_game = Game::load_with_options(&tmp_alt.path, Some("new_cd"), None).unwrap();
    let mut vm_alt = VM::new_default(alt_game).unwrap();
    assert!(vm_alt.import_state(&state).is_err());
    let mut bad = state.clone();
    bad["format"] = json!("bad");
    assert!(vm.import_state(&bad).is_err());
    let _ = &mut other_game;
    // Invalid menu choice errors.
    let mut p2 = simple_params((5, 7));
    p2.file_table = vec![FileSpec::Plain("main.scr".into())];
    let mut mm = MessageBuilder::default();
    mm.choices = vec![cp932("A")];
    mm.messages = vec![MessageItem::text("P")];
    mm.commands = vec![(0, vec![0]), (-1, vec![0])];
    let flat = [0i32, 1, 0, -1, -1, -1, -1, -1, -1, -1, 1];
    let mut payload = vec![0x01, 1];
    for v in flat {
        payload.extend_from_slice(&i32le(v));
    }
    let menu_script = build_script(
        &[instruction(0x08, &payload)],
        2,
        Some(vec![]),
        &layer_group0(),
        b"",
    );
    write_game_dir(
        &tmp_alt.path,
        &p2,
        &mm,
        &[AssetSpec::new("scr", "main.scr", &menu_script)],
    );
    let rt_game = Game::load(&tmp_alt.path).unwrap();
    let mut vm = VM::new_default(rt_game).unwrap();
    vm.load_script(
        parse_script(&menu_script).unwrap(),
        None,
        None,
        None,
        None,
        false,
    )
    .unwrap();
    let menu_res = vm.step();
    assert_eq!(
        menu_res.status, 4,
        "error={:?} diags={:?}",
        menu_res.error, vm.diagnostics
    );
    assert!(vm.complete_menu(5).is_err());
}
