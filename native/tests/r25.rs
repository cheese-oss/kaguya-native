#[path = "common/mod.rs"]
mod common;

use std::collections::BTreeMap;
use std::path::Path;

use common::*;
use kaguya_native::alp::Image;
use kaguya_native::binary::Diagnostic;
use kaguya_native::render::{
    FrameBuffer, RenderHooks, scale_by_alpha, scale_by_inverse_alpha, apply_layer_filter,
    blend_straight_floor, blend_transition_pixel, color_key_matches_dword, color_key_matches_rgb,
    compose_scene, compose_scene_with_hooks, mask_weight, mosaic_block_size,
};
use kaguya_native::runtime::{HeadlessRuntime, RuntimeOptions, StartupOptions};
use kaguya_native::scr::{LayerRecord, parse_script};
use kaguya_native::game::Game;
use kaguya_native::vm::{
    DEFAULT_EFFECT_STEP_INDEX, EFFECT_STEP_TABLE, EffectClass, LayerUpdateState,
    effect_step_for_config,
};
use serde_json::json;

fn diag_codes(diags: &[Diagnostic]) -> Vec<&str> {
    diags.iter().map(|d| d.code.as_str()).collect()
}

fn solid_bmp(width: i32, height: i32, color: [u8; 4]) -> Vec<u8> {
    let rows: Vec<Vec<[u8; 4]>> = (0..height)
        .map(|_| vec![color; width as usize])
        .collect();
    build_bmp(width, height, &rows, 24, false, None, 0, b"")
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

fn layer_record(layer_group: u16, layer: u8, x: i16, y: i16, filter_kind: i8, params: &[u32]) -> LayerRecord {
    LayerRecord {
        offset: 0,
        tag: 0x000E,
        layer_group,
        flags: 0,
        layer,
        x,
        y,
        reserved: 0,
        record_size: 14,
        raw: vec![0; 14],
        filter_kind,
        filter_params: params.to_vec(),
        trailer: None,
        mode: Some(filter_kind as u8),
        constant: Some(params.len() as u8),
        values: if params.len() >= 3 {
            Some((params[0] as i32, params[1] as i32, params[2] as i32))
        } else {
            None
        },
    }
}

fn write_transition_game(root: &Path) -> Game {
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (4, 4);
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("bg.base".into()),
        FileSpec::Plain("fx.fx".into()),
    ];
    params.layer_group_table = vec![vec![1]];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("base.arc".into(), "DVD-ROM".into()),
        ("fx.arc".into(), "DVD-ROM".into()),
    ];
    let assets = vec![
        AssetSpec::new(
            "base",
            "bg.bmp",
            &solid_bmp(4, 4, [255, 0, 0, 255]),
        ),
        AssetSpec::new("fx", "fx.bmp", &solid_bmp(4, 4, [0, 255, 0, 255])),
    ];
    write_game_dir(root, &params, &MessageBuilder::default(), &assets);
    Game::load(root).unwrap()
}

fn render_transition(
    game: &Game,
    layers: &BTreeMap<i32, LayerRecord>,
    old: &FrameBuffer,
    state: LayerUpdateState,
) -> (FrameBuffer, Vec<Diagnostic>) {
    let mut updates = BTreeMap::new();
    updates.insert(1, state);
    let empty_vars = BTreeMap::new();
    let empty_assets = BTreeMap::new();
    compose_scene_with_hooks(
        game,
        layers,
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
        None,
        RenderHooks {
            animation: None,
            motion_offset: (0, 0),
            layer_update: Some(&updates),
            old_screen: Some(old),
        },
    )
    .unwrap()
}

fn pixel_at(frame: &FrameBuffer, x: i32, y: i32) -> [u8; 4] {
    let o = (y as usize * frame.width as usize + x as usize) * 4;
    [
        frame.rgba[o],
        frame.rgba[o + 1],
        frame.rgba[o + 2],
        frame.rgba[o + 3],
    ]
}

#[test]
fn effect_classes_ranges_steps_and_terminal_cleanup() {
    assert_eq!(EFFECT_STEP_TABLE, [4, 8, 16, 32]);
    assert_eq!(effect_step_for_config(0), 4);
    assert_eq!(effect_step_for_config(3), 32);
    assert_eq!(effect_step_for_config(4), 4);
    assert_eq!(effect_step_for_config(255), 4);
    assert_eq!(DEFAULT_EFFECT_STEP_INDEX, 2);

    assert_eq!(EffectClass::from_word(0x8000), Some(EffectClass::Blend));
    assert_eq!(EffectClass::from_word(0x8001), Some(EffectClass::Universal));
    assert_eq!(EffectClass::from_word(0x8002), Some(EffectClass::Mosaic));
    assert_eq!(
        EffectClass::from_word(0x8003),
        Some(EffectClass::Transit(3))
    );
    assert_eq!(
        EffectClass::from_word(0x803C),
        Some(EffectClass::Transit(60))
    );
    assert_eq!(EffectClass::from_word(0x803D), None);
    assert_eq!(EffectClass::from_word(0x000C), Some(EffectClass::Move));
    assert_eq!(EffectClass::from_word(0x0000), Some(EffectClass::Shake));
    assert_eq!(EffectClass::from_word(0x0003), Some(EffectClass::Flash));
    assert_eq!(EffectClass::from_word(0x0018), Some(EffectClass::Shake));
    assert_eq!(EffectClass::from_word(0x0019), None);

    assert_eq!(EffectClass::Blend.draw_frames(4), Some(64));
    assert_eq!(EffectClass::Blend.draw_frames(32), Some(8));
    assert_eq!(EffectClass::Transit(7).draw_frames(8), Some(32));
    assert_eq!(EffectClass::Universal.draw_frames(4), Some(96));
    assert_eq!(EffectClass::Universal.draw_frames(32), Some(12));
    assert_eq!(EffectClass::Mosaic.draw_frames(4), Some(128));
    assert_eq!(EffectClass::Mosaic.draw_frames(32), Some(16));
    assert_eq!(EffectClass::Blend.draw_frames(0), None);
    assert_eq!(EffectClass::Move.draw_frames(4), None);

    // Blend: 0 -> 255, step from config; terminal endpoint pending then cleanup.
    let mut blend = LayerUpdateState {
        word: 0x8000,
        resource: Some("fx.bmp".into()),
        ..LayerUpdateState::default()
    };
    blend.start_effect_with_step_index(Some("fx.bmp".into()), 1); // step 8
    assert_eq!(blend.resolved_effect_class(), Some(EffectClass::Blend));
    assert_eq!((blend.effect_progress, blend.effect_end, blend.effect_step), (0, 255, 8));
    assert!(blend.is_effect_active());
    assert!(!blend.advance_effect(1));
    assert_eq!(blend.effect_progress, 8);
    // Crossing 255 enters pending terminal endpoint (draw new scene once).
    assert!(!blend.advance_effect(40));
    assert_eq!(blend.effect_progress, 255);
    assert!(blend.effect_terminal_pending);
    assert!(blend.is_effect_active());
    // Next controller frame releases resources.
    assert!(blend.advance_effect(1));
    assert!(!blend.is_effect_active());
    assert_eq!(blend.resource, None);
    assert!(!blend.effect_terminal_pending);

    // Universal 255 -> -128; Mosaic 0 -> 512; Transit 0 -> 255.
    let mut universal = LayerUpdateState {
        word: 0x8001,
        ..LayerUpdateState::default()
    };
    universal.start_effect_with_step_index(Some("fx.bmp".into()), 3);
    assert_eq!(
        (universal.effect_progress, universal.effect_end, universal.effect_step),
        (255, -128, 32)
    );
    assert!(!universal.advance_effect(11));
    assert_eq!(universal.effect_progress, -97);
    assert!(!universal.advance_effect(1));
    assert_eq!(universal.effect_progress, -128);
    assert!(universal.effect_terminal_pending);
    assert!(universal.advance_effect(1));
    assert!(!universal.is_effect_active());

    let mut mosaic = LayerUpdateState {
        word: 0x8002,
        ..LayerUpdateState::default()
    };
    mosaic.start_effect_with_step_index(Some("fx.bmp".into()), 0);
    assert_eq!((mosaic.effect_progress, mosaic.effect_end, mosaic.effect_step), (0, 512, 4));
    assert!(!mosaic.advance_effect(128));
    assert!(mosaic.effect_terminal_pending);
    assert_eq!(mosaic.effect_progress, 512);

    let mut transit = LayerUpdateState {
        word: 0x8000 | 5,
        ..LayerUpdateState::default()
    };
    transit.start_effect_with_step_index(Some("fx.bmp".into()), 0);
    assert_eq!(transit.resolved_effect_class(), Some(EffectClass::Transit(5)));
    assert_eq!((transit.effect_progress, transit.effect_end), (0, 255));

    // Forced terminal frame for progress classes.
    let mut forced = LayerUpdateState {
        word: 0x8000,
        ..LayerUpdateState::default()
    };
    forced.start_effect_with_step_index(Some("fx.bmp".into()), 0);
    forced.force_effect_terminal();
    assert_eq!(forced.effect_progress, 255);
    assert!(forced.effect_terminal_pending);
    let roundtrip = LayerUpdateState::from_json(&forced.to_json());
    assert_eq!(roundtrip.effect_progress, 255);
    assert!(roundtrip.effect_terminal_pending);
    assert_eq!(roundtrip.resolved_effect_class(), Some(EffectClass::Blend));
}

#[test]
fn transition_rendering_snapshots_classes_and_no_stale_overlay() {
    let tmp = TempDir::new("r25_transition");
    let dir = tmp.path.join("game");
    let game = write_transition_game(&dir);
    let layers = BTreeMap::from([(0, layer_record(0, 0, 0, 0, -1, &[]))]);
    let old = FrameBuffer::new_with_clear(4, 4, [0, 0, 255, 255]).unwrap();

    // Blend: 0 old snapshot, intermediate floor crossfade, 255 new scene.
    let mut blend = LayerUpdateState {
        word: 0x8000,
        ..LayerUpdateState::default()
    };
    blend.start_effect_with_step_index(Some("fx.bmp".into()), 0);
    blend.effect_progress = 0;
    let (f0, _) = render_transition(&game, &layers, &old, blend.clone());
    assert_eq!(pixel_at(&f0, 0, 0), [0, 0, 255, 255]);
    blend.effect_progress = 128;
    let (f128, _) = render_transition(&game, &layers, &old, blend.clone());
    assert_eq!(
        pixel_at(&f128, 0, 0),
        blend_transition_pixel(
            [0, 0, 255, 255],
            [255, 0, 0, 255],
            128
        )
    );
    blend.effect_progress = 255;
    let (f255, diags) = render_transition(&game, &layers, &old, blend.clone());
    assert_eq!(pixel_at(&f255, 0, 0), [255, 0, 0, 255]);
    assert!(!diag_codes(&diags).contains(&"render.transition_effect_unknown"));
    // Expired/inactive state never draws a stale overlay.
    blend.effect_progress = 255;
    blend.effect_terminal_pending = false;
    blend.effect_class = Some(EffectClass::Blend);
    blend.effect_end = 255;
    let (expired, diags) = render_transition(&game, &layers, &old, blend);
    assert_eq!(pixel_at(&expired, 0, 0), [255, 0, 0, 255]);
    assert!(!diag_codes(&diags).contains(&"render.transition_universal_blend_unknown"));

    // Transit uses old/new endpoints and logs per-style pattern unknown.
    let mut transit = LayerUpdateState {
        word: 0x8000 | 7,
        ..LayerUpdateState::default()
    };
    transit.start_effect_with_step_index(Some("fx.bmp".into()), 0);
    transit.effect_progress = 0;
    let (t0, _) = render_transition(&game, &layers, &old, transit.clone());
    assert_eq!(pixel_at(&t0, 0, 0), [0, 0, 255, 255]);
    transit.effect_progress = 128;
    let (tmid, _) = render_transition(&game, &layers, &old, transit.clone());
    assert_eq!(
        pixel_at(&tmid, 0, 0),
        blend_transition_pixel([0, 0, 255, 255], [255, 0, 0, 255], 128)
    );
    transit.effect_progress = 255;
    let (t255, _) = render_transition(&game, &layers, &old, transit);
    assert_eq!(pixel_at(&t255, 0, 0), [255, 0, 0, 255]);

    // Universal: asset is a transition mask, never drawn as raw green stripes.
    let mut universal = LayerUpdateState {
        word: 0x8001,
        ..LayerUpdateState::default()
    };
    universal.start_effect_with_step_index(Some("fx.bmp".into()), 3);
    universal.effect_progress = 255;
    let (u255, _) = render_transition(&game, &layers, &old, universal.clone());
    assert_eq!(pixel_at(&u255, 0, 0), [0, 0, 255, 255]);
    universal.effect_progress = -128;
    universal.effect_terminal_pending = true;
    let (u_end, _) = render_transition(&game, &layers, &old, universal);
    assert_eq!(pixel_at(&u_end, 0, 0), [255, 0, 0, 255]);
    assert_ne!(pixel_at(&u_end, 0, 0), [0, 255, 0, 255]);

    // Mosaic block formula and endpoint/midpoint behavior.
    assert_eq!(mosaic_block_size(0), 0);
    assert_eq!(mosaic_block_size(32), 4);
    assert_eq!(mosaic_block_size(256), 32);
    assert_eq!(mosaic_block_size(480), 4);
    assert_eq!(mosaic_block_size(512), 0);
    let mut mosaic = LayerUpdateState {
        word: 0x8002,
        ..LayerUpdateState::default()
    };
    mosaic.start_effect_with_step_index(Some("fx.bmp".into()), 0);
    mosaic.effect_progress = 0;
    let (m0, _) = render_transition(&game, &layers, &old, mosaic.clone());
    // Below progress 256 the old picture is the one being mosaiced.
    assert_eq!(pixel_at(&m0, 0, 0), [0, 0, 255, 255]);
    mosaic.effect_progress = 512;
    let (m512, _) = render_transition(&game, &layers, &old, mosaic);
    assert_eq!(pixel_at(&m512, 0, 0), [255, 0, 0, 255]);
    // Mask transition: graded weight over the zone p..p+128.
    assert_eq!(mask_weight(255, 0), 255);
    assert_eq!(mask_weight(0, 0), 0);
    assert_eq!(mask_weight(255, 255), 0);
    assert_eq!(mask_weight(0, -128), 255);
}

#[test]
fn runtime_mode4_snapshot_progress_cleanup_and_asset_mask() {
    let tmp = TempDir::new("r25_runtime");
    let dir = tmp.path.join("game");
    let script = build_script(
        &[
            update_mode(0, 0, None),
            update_mode(1, 4, Some(3)),
        ],
        2,
        Some(vec![]),
        &[
            vec![layer_record_0e(0, 0, 0, 0, 0, 0, b"\xff\0")],
            vec![layer_record_0e(1, 0, 0, 0, 0, 0, b"\xff\0")],
        ],
        b"",
    );
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (8, 8);
    params.file_table = vec![
        FileSpec::Plain("main.scr".into()),
        FileSpec::Plain("blue.base".into()),
        FileSpec::Plain("red.base".into()),
        FileSpec::Plain("fx.fx".into()),
    ];
    params.layer_group_table = vec![vec![1], vec![2]];
    params.archives = vec![
        ("scr.arc".into(), "DVD-ROM".into()),
        ("base.arc".into(), "DVD-ROM".into()),
        ("fx.arc".into(), "DVD-ROM".into()),
    ];
    let assets = vec![
        AssetSpec::new("scr", "main.scr", &script),
        AssetSpec::new("base", "blue.bmp", &solid_bmp(8, 8, [0, 0, 255, 255])),
        AssetSpec::new("base", "red.bmp", &solid_bmp(8, 8, [255, 0, 0, 255])),
        AssetSpec::new("fx", "fx.bmp", &solid_bmp(8, 8, [0, 255, 0, 255])),
    ];
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    let mut runtime = HeadlessRuntime::from_game_dir(
        &dir,
        StartupOptions {
            script_spec: Some("main.scr".into()),
            ..StartupOptions::default()
        },
        RuntimeOptions::default(),
    )
    .unwrap();
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    let (base_frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(&base_frame.rgba[0..4], &[0, 0, 255, 255]);
    assert_eq!(runtime.run(1, None).unwrap().reason, "step_budget");
    let slot = runtime.vm.layer_runtime_state.get(&1).unwrap();
    assert_eq!(slot.word, 0x8001);
    assert_eq!(slot.resolved_effect_class(), Some(EffectClass::Universal));
    assert_eq!(
        (slot.effect_progress, slot.effect_end, slot.effect_step),
        (255, -128, 16)
    );
    // Old snapshot (blue) vs new scene (red) with white-mask green asset:
    // p=255 uses old snapshot, and the asset's green is never drawn raw.
    let (start_frame, _) = runtime.render_frame(false, None).unwrap();
    assert_eq!(&start_frame.rgba[0..4], &[0, 0, 255, 255]);

    // Frame-by-frame ticks pass through progress -1 without premature stale clear.
    for _ in 0..16 {
        runtime.advance_transition_effects(1);
    }
    assert_eq!(runtime.vm.layer_runtime_state[&1].effect_progress, -1);
    assert!(runtime.vm.layer_runtime_state[&1].is_effect_active());
    assert!(runtime.vm.layer_runtime_state[&1].resource.is_some());
    runtime.advance_transition_effects(4); // p = 255 - 20*16 = -65 < mask threshold 63
    assert_eq!(runtime.vm.layer_runtime_state[&1].effect_progress, -65);
    let (mid_frame, _) = runtime.render_frame(false, None).unwrap();
    // Mask byte 0 and p = -65 give the new picture weight 65 * 255 / 128.
    assert_eq!(&mid_frame.rgba[0..4], &[129, 0, 126, 255]);
    assert_ne!(&mid_frame.rgba[0..4], &[0, 255, 0, 255]);

    // Enough frames reach terminal pending and then release resources; expired
    // effect leaves the new scene and never becomes a permanent overlay.
    runtime.advance_transition_effects(20);
    assert!(runtime.vm.layer_runtime_state.values().all(|s| !s.is_effect_active() && s.resource.is_none()));
    assert!(runtime
        .events()
        .iter()
        .any(|e| e.kind == "transition_effect_expired" && e.data.get("slot") == Some(&json!(1))));
    let (final_frame, final_diags) = runtime.render_frame(false, None).unwrap();
    assert_eq!(&final_frame.rgba[0..4], &[255, 0, 0, 255]);
    assert!(!diag_codes(&final_diags).contains(&"render.transition_universal_blend_unknown"));
}

#[test]
fn unified_layer_record_filters_and_color_records() {
    // Unified length/tag schema: 14+4*N; 0x001A helper decodes kind8 color.
    let scripts = build_script(
        &[instruction(0x05, &concat(&[vec![0], u16le(1)]))],
        2,
        Some(vec![]),
        &[
            vec![layer_record_0e(0, 0, 0, -5, -2, 0, b"\xff\0")],
            vec![layer_record_1a(7, 0, 2, -100, -200, 0, 8, 3, (145, 150, 255))],
        ],
        b"",
    );
    let parsed = parse_script(&scripts).unwrap();
    assert_eq!(parsed.layers[0].filter_kind, -1);
    assert!(parsed.layers[0].filter_params.is_empty());
    assert_eq!(parsed.layers[1].tag, 0x001A);
    assert_eq!(parsed.layers[1].filter_kind, 8);
    assert_eq!(parsed.layers[1].filter_params, vec![145, 150, 255]);

    // Generic length/tag with N=1 and N=3 parses identically.
    let rec_n1 = {
        let mut out = u16le(18);
        out.extend_from_slice(&u16le(0));
        out.extend_from_slice(&u16le(0));
        out.push(0);
        out.extend_from_slice(&i16le(0));
        out.extend_from_slice(&i16le(0));
        out.push(0);
        out.push(7u8); // kind 7 mosaic
        out.push(1); // N=1
        out.extend_from_slice(&u32le(2));
        out
    };
    let raw_n1 = build_script(
        &[instruction(0x05, &concat(&[vec![0], u16le(1)]))],
        2,
        Some(vec![]),
        &[vec![rec_n1]],
        b"",
    );
    let parsed_n1 = parse_script(&raw_n1).unwrap();
    assert_eq!(parsed_n1.layers[0].tag, 18);
    assert_eq!(parsed_n1.layers[0].filter_kind, 7);
    assert_eq!(parsed_n1.layers[0].filter_params, vec![2]);
    // Tag says 14 bytes but N at +0x0D asks for one parameter (expected18).
    let mut bad = u16le(14);
    bad.extend_from_slice(&u16le(0));
    bad.extend_from_slice(&u16le(0));
    bad.push(0);
    bad.extend_from_slice(&i16le(0));
    bad.extend_from_slice(&i16le(0));
    bad.push(0);
    bad.push(7);
    bad.push(1);
    let raw_bad = build_script(
        &[instruction(0x05, &concat(&[vec![0], u16le(1)]))],
        2,
        Some(vec![]),
        &[vec![bad]],
        b"",
    );
    assert!(parse_script(&raw_bad).is_err());

    // Filter no-ops <=0 or >9.
    let mut frame = FrameBuffer::new_with_clear(1, 1, [100, 150, 200, 255]).unwrap();
    let mut diags = Vec::new();
    apply_layer_filter(&mut frame, -1, &[1, 2, 3], &mut diags);
    apply_layer_filter(&mut frame, 0, &[], &mut diags);
    apply_layer_filter(&mut frame, 10, &[], &mut diags);
    assert_eq!(pixel_at(&frame, 0, 0), [100, 150, 200, 255]);
    assert!(diags.is_empty());

    // Kinds 1/8 pack p0,p1,p2 into 24-bit color and multiply RGB floor.
    let mut packed = FrameBuffer::new_with_clear(1, 1, [100, 150, 200, 77]).unwrap();
    let mut diags = Vec::new();
    apply_layer_filter(&mut packed, 8, &[128, 64, 32], &mut diags);
    assert_eq!(
        pixel_at(&packed, 0, 0),
        [
            scale_by_alpha(128, 100),
            scale_by_alpha(64, 150),
            scale_by_alpha(32, 200),
            77
        ]
    );
    let mut kind1 = FrameBuffer::new_with_clear(1, 1, [255, 255, 255, 255]).unwrap();
    let mut k1diags = Vec::new();
    apply_layer_filter(&mut kind1, 1, &[1, 2, 3], &mut k1diags);
    assert_eq!(pixel_at(&kind1, 0, 0), [1, 2, 3, 255]);

    // Malformed parameter counts are engine errors (diagnostic, no silent skip).
    let mut malformed = FrameBuffer::new_with_clear(1, 1, [1, 2, 3, 255]).unwrap();
    let mut mal_diags = Vec::new();
    apply_layer_filter(&mut malformed, 8, &[255], &mut mal_diags);
    assert_eq!(pixel_at(&malformed, 0, 0), [1, 2, 3, 255]);
    assert!(diag_codes(&mal_diags).contains(&"render.layer_filter_malformed"));

    // Kind 4 add/sub signed color; kind 5 mul alpha/clear/passthrough; kind 7 mosaic.
    let mut addsub = FrameBuffer::new_with_clear(1, 1, [100, 150, 200, 255]).unwrap();
    let mut tmp_diags = Vec::new();
    apply_layer_filter(&mut addsub, 4, &[10, 20u32.wrapping_sub(40), 5], &mut tmp_diags);
    assert_eq!(pixel_at(&addsub, 0, 0), [110, 130, 205, 255]);
    let mut alpha = FrameBuffer::new_with_clear(1, 1, [10, 20, 30, 255]).unwrap();
    apply_layer_filter(&mut alpha, 5, &[128], &mut tmp_diags);
    assert_eq!(pixel_at(&alpha, 0, 0), [10, 20, 30, 128]);
    apply_layer_filter(&mut alpha, 5, &[255], &mut tmp_diags);
    assert_eq!(pixel_at(&alpha, 0, 0), [10, 20, 30, 128]);
    apply_layer_filter(&mut alpha, 5, &[0], &mut tmp_diags);
    assert_eq!(pixel_at(&alpha, 0, 0), [0, 0, 0, 0]);

    let mut mosaic = FrameBuffer::new_with_clear(4, 2, [0, 0, 0, 255]).unwrap();
    for y in 0..2 {
        for x in 0..4 {
            let color = if x < 2 {
                [255, 0, 0, 255]
            } else {
                [0, 255, 0, 255]
            };
            let o = (y * 4 + x) * 4;
            mosaic.rgba[o..o + 4].copy_from_slice(&color);
        }
    }
    apply_layer_filter(&mut mosaic, 7, &[2], &mut tmp_diags);
    assert_eq!(pixel_at(&mosaic, 0, 0), pixel_at(&mosaic, 1, 1));
    assert_eq!(pixel_at(&mosaic, 2, 0), pixel_at(&mosaic, 3, 1));
    assert_ne!(pixel_at(&mosaic, 0, 0), pixel_at(&mosaic, 2, 0));

    // Post-draw filter applied to a composed layer surface (layer group parts in listed order).
    let tmp = TempDir::new("r25_filter_layer");
    let dir = tmp.path.join("game");
    let mut params = ParamsSpec::new((5, 7));
    params.screen = (2, 1);
    params.file_table = vec![
        FileSpec::Plain("first.base".into()),
        FileSpec::Plain("second.base".into()),
    ];
    params.layer_group_table = vec![vec![0, 1]];
    params.archives = vec![("base.arc".into(), "DVD-ROM".into())];
    let assets = vec![
        AssetSpec::new("base", "first.bmp", &solid_bmp(2, 1, [200, 100, 50, 255])),
        AssetSpec::new("base", "second.bmp", &solid_bmp(2, 1, [0, 100, 200, 255])),
    ];
    write_game_dir(&dir, &params, &MessageBuilder::default(), &assets);
    let game = Game::load(&dir).unwrap();
    let layers = BTreeMap::from([(
        0,
        layer_record(0, 0, 0, 0, 8, &[128, 64, 32]),
    )]);
    let empty_vars = BTreeMap::new();
    let empty_assets = BTreeMap::new();
    let (filtered, _) = compose_scene(
        &game,
        &layers,
        2,
        1,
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
    // layer group listed order: second part (opaque) overlays first, then the
    // record-order post-draw color multiply filter applies to the layer surface.
    assert_eq!(
        pixel_at(&filtered, 0, 0),
        [
            scale_by_alpha(128, 0),
            scale_by_alpha(64, 100),
            scale_by_alpha(32, 200),
            255
        ]
    );
}

#[test]
fn alpha_tables_blend_formula_and_binary_color_key() {
    assert_eq!(scale_by_alpha(255, 255), 255);
    assert_eq!(scale_by_alpha(128, 255), 128);
    assert_eq!(scale_by_alpha(100, 50), 19);
    assert_eq!(scale_by_inverse_alpha(128, 10), 4);
    assert_eq!(scale_by_alpha(0, 255), 0);
    assert_eq!(scale_by_inverse_alpha(0, 255), 255);
    assert_eq!(scale_by_inverse_alpha(255, 255), 0);

    // out = T1[a][src] + T2[a][dst], straight alpha floor quantization.
    let src = [200, 100, 50, 255];
    let dst = [10, 20, 30, 255];
    let out = blend_straight_floor(src, dst, 128);
    assert_eq!(out, [104, 59, 39, 255]);

    // The scalar alpha first scales the source alpha.
    let half_src = [200, 100, 50, 128];
    let effective = scale_by_alpha(128, 128);
    assert_eq!(effective, 64);
    assert_eq!(
        blend_straight_floor(half_src, dst, 128),
        [
            scale_by_alpha(64, 200) + scale_by_inverse_alpha(64, 10),
            scale_by_alpha(64, 100) + scale_by_inverse_alpha(64, 20),
            scale_by_alpha(64, 50) + scale_by_inverse_alpha(64, 30),
            255
        ]
    );

    // The RGB key ignores alpha; the other key compares all four channels.
    let pixel_rgba = 0x11_33_22_11u32; // A=0x11, B=0x33, G=0x22, R=0x11
    assert!(color_key_matches_rgb(pixel_rgba, 0xFF_33_22_11));
    assert!(!color_key_matches_rgb(pixel_rgba, 0xFF_33_22_12));
    assert!(color_key_matches_dword(0x1122_3344, 0x1122_3344));
    assert!(!color_key_matches_dword(pixel_rgba, pixel_rgba & 0x00FF_FFFF));

    let image = Image {
        format: "BMP".into(),
        width: 2,
        height: 1,
        rgba: vec![
            10, 20, 30, 0, // key RGB match at alpha0 is still skipped
            40, 50, 60, 77,
        ],
        offset_x: 0,
        offset_y: 0,
        positioned: false,
        bits_per_pixel: Some(32),
        header_bits_per_pixel: None,
        diagnostics: Vec::new(),
    };
    let mut frame = FrameBuffer::new_with_clear(2, 1, [1, 2, 3, 255]).unwrap();
    frame.draw_image_color_keyed(&image, 0, 0, (10 << 16) | (20 << 8) | 30);
    assert_eq!(pixel_at(&frame, 0, 0), [1, 2, 3, 255]);
    assert_eq!(pixel_at(&frame, 1, 0), [40, 50, 60, 77]);

    // Composite uses the same straight-alpha floor formula.
    let mut composite = FrameBuffer::new_with_clear(1, 1, [10, 20, 30, 255]).unwrap();
    composite.fill_rect(0, 0, 1, 1, [200, 100, 50, 128]);
    assert_eq!(
        pixel_at(&composite, 0, 0),
        blend_straight_floor([200, 100, 50, 128], [10, 20, 30, 255], 255)
    );
}
