#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::*;
use kaguya_native::binary::Diagnostic;
use kaguya_native::game::Game;
use kaguya_native::render::{FrameBuffer, RenderHooks, compose_scene_with_hooks};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::vm::{DEFAULT_EFFECT_STEP_INDEX, LayerUpdateState, effect_step_for_config};
use serde_json::json;

fn set_inst(dest: i32, value: i32) -> Vec<u8> {
    let mut payload = vec![0u8, 0];
    payload.extend_from_slice(&u16le(dest as u16));
    payload.extend_from_slice(&i32le(0));
    payload.extend_from_slice(&i32le(value));
    instruction(0x01, &payload)
}

fn update_mode(layer: u32, mode: u8, extra: Option<u32>) -> Vec<u8> {
    let mut payload = Vec::new();
    payload.extend_from_slice(&u32le(layer));
    payload.extend_from_slice(&i32le(-1));
    payload.push(mode);
    if let Some(word) = extra {
        payload.extend_from_slice(&u32le(word));
    }
    instruction(0x06, &payload)
}

fn wait_frames(frames: u16) -> Vec<u8> {
    instruction(0x05, &concat(&[vec![0], u16le(frames)]))
}

fn bmp_solid(width: i32, height: i32, color: [u8; 4]) -> Vec<u8> {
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

fn write_game(root: &Path, params: &mut ParamsSpec, assets: &[AssetSpec], script: &[u8]) {
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("bg.base".into()),
        FileSpec::Plain("fx1.fx".into()),
        FileSpec::Plain("fx2.fx".into()),
        FileSpec::Plain("fx3.fx".into()),
    ];
    params.layer_group_table = vec![vec![1]];
    if params.archives.is_empty() {
        let mut names = vec!["scr.arc".to_string()];
        for asset in assets {
            let arc = format!("{}.arc", asset.archive);
            if !names.contains(&arc) {
                names.push(arc);
            }
        }
        params.archives = names
            .into_iter()
            .map(|name| (name, "DVD-ROM".into()))
            .collect();
    }
    let mut all = vec![AssetSpec::new("scr", "main.scr", script)];
    all.extend(assets.iter().map(|a| AssetSpec {
        archive: a.archive.clone(),
        name: a.name.clone(),
        payload: a.payload.clone(),
        flags: a.flags,
    }));
    let message = MessageBuilder::default();
    write_game_dir(root, params, &message, &all);
}

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn pixel(frame: &FrameBuffer) -> Vec<u8> {
    frame.rgba[0..4].to_vec()
}

fn base_game(tmp: &TempDir, name: &str) -> std::path::PathBuf {
    let dir = tmp.path.join(name);
    let mut params = simple_params();
    let base_record = layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0");
    let script = build_script(
        &[
            update_mode(0, 0, None), // apply base layer group 0
            update_mode(1, 4, Some(2)), // slot 1 -> fx1 (red)
            wait_frames(5),
            update_mode(2, 4, Some(3)), // slot 2 -> fx2 (green), supersedes slot 1
            wait_frames(40),
            update_mode(3, 4, Some(4)), // slot 3 -> fx3 (yellow)
            wait_frames(40),
            set_inst(7, 1),
            instruction(0x04, b""),
        ],
        2,
        Some(vec![]),
        &[
            vec![base_record.clone()],
            vec![base_record.clone()],
            vec![base_record.clone()],
            vec![base_record],
        ],
        b"",
    );
    let assets = vec![
        AssetSpec::new("base", "bg.bmp", &bmp_solid(2, 1, [0, 0, 255, 255])),
        AssetSpec::new("fx", "fx1.bmp", &bmp_solid(2, 1, [255, 0, 0, 255])),
        AssetSpec::new("fx", "fx2.bmp", &bmp_solid(2, 1, [0, 255, 0, 255])),
        AssetSpec::new("fx", "fx3.bmp", &bmp_solid(2, 1, [255, 255, 0, 255])),
    ];
    write_game(&dir, &mut params, &assets, &script);
    dir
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

#[test]
fn transition_effects_are_bounded_superseded_and_expire_to_base_scene() {
    let tmp = TempDir::new("r11_effects");
    let dir = base_game(&tmp, "game");
    let mut runtime = runtime_for(&dir);
    assert_eq!(effect_step_for_config(DEFAULT_EFFECT_STEP_INDEX), 16);
    assert_eq!(effect_step_for_config(0), 4);
    assert_eq!(effect_step_for_config(4), 4);

    // Step 1: apply base blue background only.
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    let (frame, diags) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame), vec![0, 0, 255, 255]);
    assert!(!diag_codes(&diags).contains(&"render.transition_universal_blend_unknown"));

    // Step 2: mode-4 on slot 1. The 2x1 assets do not match the screen, so the
    // transition is a blend with progress 0 -> 255 and the default step 16.
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    let slot1 = runtime.vm.layer_runtime_state.get(&1).unwrap();
    assert!(slot1.is_effect_active());
    assert_eq!(slot1.word, 0x8001);
    assert_eq!(slot1.effect_progress, 0);
    assert_eq!(slot1.effect_end, 255);
    assert_eq!(slot1.effect_step, 16);
    let (frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame), vec![0, 0, 255, 255]);
    assert!(
        diag_codes(runtime.diagnostics()).contains(&"vm.transition_mask_unavailable")
    );

    // The script waits for the effect, so the following wait instruction only
    // runs once it has finished and released its state.
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    let slot1 = runtime.vm.layer_runtime_state.get(&1).unwrap();
    assert!(!slot1.is_effect_active());
    assert_eq!(slot1.effect_progress, -1);

    // Further transitions on other slots behave the same way: active right
    // after their instruction, finished before the next one, base visible.
    for slot in [2, 3] {
        assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
        assert!(runtime.vm.layer_runtime_state[&slot].is_effect_active());
        let (frame, _) = runtime.render_frame(false, None).unwrap();
        assert_eq!(pixel(&frame), vec![0, 0, 255, 255]);
        assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
        assert!(!runtime.vm.layer_runtime_state[&slot].is_effect_active());
        assert!(
            runtime
                .events()
                .iter()
                .any(|e| e.kind == "transition_effect_expired"
                    && e.data.get("slot") == Some(&json!(slot)))
        );
        let (frame, _) = runtime.render_frame(false, None).unwrap();
        assert_eq!(pixel(&frame), vec![0, 0, 255, 255]);
    }

    // Script ends normally and the final frame still shows the base scene.
    assert_eq!(runtime.run(2, None).unwrap().reason, "scene_end");
    let (frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(pixel(&frame), vec![0, 0, 255, 255]);
    assert!(
        runtime.vm.layer_runtime_state.values().all(|state| !state.is_effect_active() && state.resource.is_none())
    );
}

#[test]
fn renderer_draws_only_active_effects_and_ignores_stale_or_expired_state() {
    let tmp = TempDir::new("r11_render");
    let dir = base_game(&tmp, "game");
    let mut runtime = runtime_for(&dir);
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    let game: Game = runtime.vm.game.clone();
    let layers = runtime.vm.layer_state.clone();
    let empty_assets = BTreeMap::new();
    let layout = BTreeMap::new();

    let render_with = |updates: &BTreeMap<i32, LayerUpdateState>| {
        compose_scene_with_hooks(
            &game,
            &layers,
            320,
            240,
            None,
            None,
            false,
            None,
            &layout,
            &empty_assets,
            0,
            None,
            None,
            RenderHooks {
                animation: None,
                motion_offset: (0, 0),
                layer_update: Some(updates),
                ..RenderHooks::default()
            },
        )
        .unwrap()
    };

    // Stale resource without active progress never draws over the base.
    let mut stale = BTreeMap::new();
    stale.insert(
        0,
        LayerUpdateState {
            resource: Some("fx1.bmp".into()),
            effect_progress: -1,
            effect_end: 0,
            effect_step: 0,
            ..LayerUpdateState::default()
        },
    );
    let (frame, diags) = render_with(&stale);
    assert_eq!(pixel(&frame), vec![0, 0, 255, 255]);
    assert!(!diag_codes(&diags).contains(&"render.transition_universal_blend_unknown"));

    // Active progress is rendered as a transition (old/new composed) with the
    // Universal mask approximation diagnostic.
    let mut active = BTreeMap::new();
    active.insert(
        1,
        LayerUpdateState {
            word: 0x8001,
            resource: Some("fx2.bmp".into()),
            effect_progress: 0,
            effect_end: 10,
            effect_step: 1,
            ..LayerUpdateState::default()
        },
    );
    let (frame, _) = render_with(&active);
    assert_eq!(pixel(&frame), vec![0, 0, 255, 255]);

    // At/past end is expired and does not draw.
    let mut expired = BTreeMap::new();
    expired.insert(
        1,
        LayerUpdateState {
            resource: Some("fx2.bmp".into()),
            effect_progress: 10,
            effect_end: 10,
            effect_step: 1,
            ..LayerUpdateState::default()
        },
    );
    let (frame, _) = render_with(&expired);
    assert_eq!(pixel(&frame), vec![0, 0, 255, 255]);

    // Active but unresolved resource yields diagnostic and leaves base visible.
    let mut unresolved = BTreeMap::new();
    unresolved.insert(
        2,
        LayerUpdateState {
            word: 0x8001,
            resource: Some("missing.bmp".into()),
            effect_progress: 0,
            effect_end: 10,
            effect_step: 1,
            ..LayerUpdateState::default()
        },
    );
    let (frame, diags) = render_with(&unresolved);
    assert_eq!(pixel(&frame), vec![0, 0, 255, 255]);
    assert!(diag_codes(&diags).contains(&"render.transition_effect_unresolved"));

    // Legacy JSON state without progress fields is treated as inactive and
    // legacy stale resources cannot cover the frame.
    let legacy = LayerUpdateState::from_json(&json!({
        "word": 0x8001,
        "flags": 5,
        "resource": "fx1.bmp"
    }));
    assert!(!legacy.is_effect_active());
    assert_eq!(legacy.effect_progress, -1);
    let mut json_round = LayerUpdateState::default();
    json_round.word = 0x8001;
    json_round.flags = 5;
    json_round.start_effect(Some("fx1.bmp".into()));
    assert_eq!((json_round.effect_progress, json_round.effect_end, json_round.effect_step), (255, -128, 16));
    json_round.advance_effect(1);
    let roundtrip = LayerUpdateState::from_json(&json_round.to_json());
    assert!(roundtrip.is_effect_active());
    assert_eq!(roundtrip.effect_progress, 239);
    assert_eq!(roundtrip.effect_end, -128);
    let mut finished = roundtrip;
    // Crossing terminal keeps one endpoint frame pending, then cleanup releases.
    assert!(!finished.advance_effect(40));
    assert!(finished.effect_terminal_pending);
    assert_eq!(finished.effect_progress, -128);
    assert!(finished.is_effect_active());
    assert!(finished.advance_effect(1));
    assert!(!finished.is_effect_active());
    assert_eq!(finished.resource, None);
}
